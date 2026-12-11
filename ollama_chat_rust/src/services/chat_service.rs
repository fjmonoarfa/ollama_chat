use std::{sync::Arc, time::Instant};

use futures::StreamExt;
use serde_json::{json, Value};
use tokio::sync::{mpsc, watch};
use tracing::error;
use uuid::Uuid;

use crate::{
    db::{
        conn_repo::DbConnectionRepo,
        notebook_repo::NotebookRepo,
        repo::{ConversationRepo, MessageRepo, SettingsRepo},
    },
    error::AppError,
    models::{
        AttachmentInput, AttachmentRecord, ChatStreamRequest, ConversationRecord,
        EditMessageRequest, MessageRecord, OllamaChunk, RegenerateRequest, SettingsRecord,
        ToolOptionsInput,
    },
    security::{
        rate_limit::StreamSlotGuard,
        validation::{validate_attachment, ValidatedAttachment},
    },
    services::{
        notebook_service::build_notebook_grounding_prompt,
        ollama_client::OllamaBackend,
        stream_registry::ActiveStreamRegistry,
        thinking_parser::{ThinkChannel, ThinkingStreamParser},
        tools_service::{build_ollama_tools, execute_tool_call},
    },
};

const MAX_OUTPUT_CHARS: usize = 1_000_000;
const MAX_TOOL_ROUNDS: usize = 6;

#[derive(Debug, Clone)]
pub struct SseFrame {
    pub event: &'static str,
    pub data: Value,
}

pub fn generate_title(content: &str, attachments: &[ValidatedAttachment]) -> String {
    let cleaned: String = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = if cleaned.is_empty() && !attachments.is_empty() {
        format!("Lampiran: {}", attachments[0].name)
    } else {
        cleaned
    };
    if base.is_empty() {
        return "Obrolan Baru".into();
    }
    if base.chars().count() <= 56 {
        return base;
    }
    let truncated: String = base.chars().take(55).collect();
    format!("{}…", truncated.trim_end())
}

fn code_fence_for(text: &str) -> String {
    let mut max_run = 0usize;
    let mut cur = 0usize;
    for b in text.bytes() {
        if b == b'`' {
            cur += 1;
            max_run = max_run.max(cur);
        } else {
            cur = 0;
        }
    }
    "`".repeat((max_run + 1).max(3))
}

fn format_user_turn_parts(
    content: &str,
    attachments: &[(String, String, String, String)],
) -> Value {
    let mut text_blocks = Vec::new();
    let mut images = Vec::new();
    for (kind, name, text, b64) in attachments {
        if kind == "text" && !text.is_empty() {
            let fence = code_fence_for(text);
            text_blocks.push(format!("--- Lampiran: {name} ---\n{fence}\n{text}\n{fence}"));
        } else if kind == "image" && !b64.is_empty() {
            images.push(b64.clone());
        }
    }

    let trimmed = content.trim();
    let combined = if text_blocks.is_empty() {
        trimmed.to_string()
    } else {
        let joined = text_blocks.join("\n\n");
        if trimmed.is_empty() {
            joined
        } else {
            format!("{trimmed}\n\n{joined}")
        }
    };

    let mut obj = json!({
        "role": "user",
        "content": if combined.is_empty() { "(Lampiran)" } else { &combined },
    });
    if !images.is_empty() {
        obj["images"] = json!(images);
    }
    obj
}

pub fn build_ollama_messages(system_prompt: &str, history: &[MessageRecord]) -> Vec<Value> {
    let mut messages = Vec::new();
    if !system_prompt.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": system_prompt.trim() }));
    }
    for msg in history {
        if msg.role == "user" {
            let parts: Vec<_> = msg
                .attachments
                .iter()
                .map(|a| (a.kind.clone(), a.name.clone(), a.text_content.clone(), a.data_base64.clone()))
                .collect();
            messages.push(format_user_turn_parts(&msg.content, &parts));
        } else if msg.role == "assistant" && !msg.content.trim().is_empty() {
            messages.push(json!({ "role": "assistant", "content": msg.content }));
        }
    }
    messages
}

pub fn build_ollama_options(settings: &SettingsRecord) -> Value {
    let mut opts = json!({
        "temperature": settings.temperature,
        "top_p": settings.top_p,
        "top_k": settings.top_k,
        "num_ctx": settings.num_ctx,
        "repeat_penalty": settings.repeat_penalty,
    });
    if settings.num_predict > 0 {
        opts["num_predict"] = json!(settings.num_predict);
    }
    opts
}

fn validate_attachments(inputs: &[AttachmentInput]) -> Result<Vec<ValidatedAttachment>, AppError> {
    inputs
        .iter()
        .map(|item| validate_attachment(item).map_err(AppError::validation))
        .collect()
}

fn copy_attachments(records: &[AttachmentRecord]) -> Vec<ValidatedAttachment> {
    records
        .iter()
        .map(|a| ValidatedAttachment {
            name: a.name.clone(),
            kind: a.kind.clone(),
            mime_type: a.mime_type.clone(),
            size_bytes: a.size_bytes,
            text_content: a.text_content.clone(),
            data_base64: a.data_base64.clone(),
        })
        .collect()
}

struct StreamJob {
    user_id: String,
    stream_id: String,
    assistant_message_id: Option<String>,
    model: String,
    think: bool,
    tool_opts: ToolOptionsInput,
    ollama_messages: Vec<Value>,
    options: Value,
    meta: Value,
}

#[derive(Clone)]
pub struct ChatService {
    conv_repo: ConversationRepo,
    msg_repo: MessageRepo,
    settings_repo: SettingsRepo,
    notebook_repo: NotebookRepo,
    conn_repo: DbConnectionRepo,
    ollama: Arc<dyn OllamaBackend>,
    registry: ActiveStreamRegistry,
}

impl ChatService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        conv_repo: ConversationRepo,
        msg_repo: MessageRepo,
        settings_repo: SettingsRepo,
        notebook_repo: NotebookRepo,
        conn_repo: DbConnectionRepo,
        ollama: Arc<dyn OllamaBackend>,
        registry: ActiveStreamRegistry,
    ) -> Self {
        Self {
            conv_repo,
            msg_repo,
            settings_repo,
            notebook_repo,
            conn_repo,
            ollama,
            registry,
        }
    }

    pub fn stop_stream(&self, stream_id: &str) -> bool {
        self.registry.cancel(stream_id)
    }

    pub async fn start_new_turn(
        &self,
        user_id: &str,
        req: ChatStreamRequest,
        slot_guard: StreamSlotGuard,
    ) -> Result<mpsc::Receiver<SseFrame>, AppError> {
        let attachments = validate_attachments(&req.attachments)?;
        let settings = self.settings_repo.get_settings()?;

        if req.temporary {
            let job = self.build_temporary_job(user_id, &req, &attachments, &settings)?;
            return Ok(self.spawn_stream_job(job, slot_guard));
        }

        let (conversation_opt, is_new, parent_id) = self.resolve_target(user_id, &req)?;
        let conversation = if is_new {
            self.conv_repo.create(
                user_id,
                &generate_title(&req.content, &attachments),
                &req.model,
                req.system_prompt.as_deref().unwrap_or(""),
            )?
        } else {
            self.sync_model(user_id, conversation_opt.expect("checked"), &req.model)?
        };

        let user_msg = self.msg_repo.create_message(
            &conversation.id,
            parent_id.as_deref(),
            "user",
            req.content.trim(),
            Some(&req.model),
            "",
            0,
            "completed",
            &attachments,
            true,
        )?;

        let effective_sys = req
            .system_prompt
            .as_deref()
            .unwrap_or(&conversation.system_prompt);
        let job = self.build_persisted_job(
            user_id,
            &conversation,
            is_new,
            &user_msg,
            &req.model,
            req.think.unwrap_or(settings.think_default),
            req.tools,
            effective_sys,
            &settings,
        )?;
        Ok(self.spawn_stream_job(job, slot_guard))
    }

    pub async fn start_edit_message(
        &self,
        user_id: &str,
        message_id: &str,
        req: EditMessageRequest,
        slot_guard: StreamSlotGuard,
    ) -> Result<mpsc::Receiver<SseFrame>, AppError> {
        let original = self
            .msg_repo
            .get_message(message_id)?
            .filter(|m| m.role == "user")
            .ok_or_else(|| AppError::not_found("Pesan pengguna yang akan diedit tidak ditemukan."))?;

        let conversation = self
            .conv_repo
            .get_for_user(user_id, &original.conversation_id)?
            .ok_or_else(|| AppError::not_found("Obrolan tidak ditemukan."))?;

        let settings = self.settings_repo.get_settings()?;
        let model = req.model.as_deref().unwrap_or(&conversation.model).to_string();
        let conversation = self.sync_model(user_id, conversation, &model)?;
        let copied = copy_attachments(&original.attachments);

        let edited_user = self.msg_repo.create_message(
            &conversation.id,
            original.parent_id.as_deref(),
            "user",
            &req.content,
            Some(&model),
            "",
            0,
            "completed",
            &copied,
            true,
        )?;

        let system_prompt = conversation.system_prompt.clone();
        let job = self.build_persisted_job(
            user_id,
            &conversation,
            false,
            &edited_user,
            &model,
            req.think.unwrap_or(settings.think_default),
            req.tools,
            &system_prompt,
            &settings,
        )?;
        Ok(self.spawn_stream_job(job, slot_guard))
    }

    pub async fn start_regenerate(
        &self,
        user_id: &str,
        conversation_id: &str,
        req: RegenerateRequest,
        slot_guard: StreamSlotGuard,
    ) -> Result<mpsc::Receiver<SseFrame>, AppError> {
        let conversation = self
            .conv_repo
            .get_for_user(user_id, conversation_id)?
            .ok_or_else(|| AppError::not_found("Obrolan tidak ditemukan."))?;

        let target = self
            .msg_repo
            .get_message(&req.message_id)?
            .filter(|m| m.conversation_id == conversation_id)
            .ok_or_else(|| AppError::not_found("Pesan yang akan dibuat ulang tidak ditemukan."))?;

        let user_parent = if target.role == "assistant" {
            match target.parent_id.as_deref() {
                Some(pid) => self.msg_repo.get_message(pid)?,
                None => None,
            }
        } else {
            Some(target)
        };
        let user_parent = user_parent
            .filter(|m| m.role == "user")
            .ok_or_else(|| AppError::validation("Tidak dapat membuat ulang pesan tanpa pesan pengguna sebelumnya."))?;

        let settings = self.settings_repo.get_settings()?;
        let model = req.model.as_deref().unwrap_or(&conversation.model).to_string();
        let conversation = self.sync_model(user_id, conversation, &model)?;
        let system_prompt = conversation.system_prompt.clone();
        let job = self.build_persisted_job(
            user_id,
            &conversation,
            false,
            &user_parent,
            &model,
            req.think.unwrap_or(settings.think_default),
            req.tools,
            &system_prompt,
            &settings,
        )?;
        Ok(self.spawn_stream_job(job, slot_guard))
    }

    fn resolve_target(
        &self,
        user_id: &str,
        req: &ChatStreamRequest,
    ) -> Result<(Option<ConversationRecord>, bool, Option<String>), AppError> {
        let Some(ref conv_id) = req.conversation_id else {
            if req.parent_id.is_some() {
                return Err(AppError::validation("parent_id tidak valid untuk obrolan baru."));
            }
            return Ok((None, true, None));
        };

        let conversation = self
            .conv_repo
            .get_for_user(user_id, conv_id)?
            .ok_or_else(|| AppError::not_found("Obrolan tidak ditemukan."))?;

        let parent_id = req.parent_id.clone().or_else(|| conversation.active_leaf_id.clone());
        if let Some(ref pid) = parent_id {
            let parent = self.msg_repo.get_message(pid)?;
            let valid = parent.is_some_and(|m| m.conversation_id == conversation.id);
            if !valid {
                return Err(AppError::validation("Pesan induk (parent_id) tidak ditemukan pada obrolan ini."));
            }
        }
        Ok((Some(conversation), false, parent_id))
    }

    fn sync_model(&self, user_id: &str, conversation: ConversationRecord, model: &str) -> Result<ConversationRecord, AppError> {
        if conversation.model == model {
            return Ok(conversation);
        }
        let patch = crate::models::ConversationUpdate {
            title: None,
            pinned: None,
            model: Some(model.to_string()),
            system_prompt: None,
            active_leaf_id: None,
        };
        Ok(self
            .conv_repo
            .update_for_user(user_id, &conversation.id, &patch)?
            .unwrap_or(conversation))
    }

    fn compose_system_prompt(
        &self,
        user_id: &str,
        base_prompt: &str,
        user_query: &str,
        tool_opts: &ToolOptionsInput,
    ) -> Result<String, AppError> {
        let mut sections = vec![base_prompt.trim().to_string()];
        if tool_opts.notebook {
            if let Some(grounding) = build_notebook_grounding_prompt(&self.notebook_repo, user_id, user_query)? {
                sections.push(grounding);
            }
        }
        if tool_opts.database || tool_opts.internet || tool_opts.lan {
            sections.push(
                "Anda memiliki akses tools aktif. Gunakan tool hanya bila diperlukan untuk menjawab akurat, dan jelaskan hasil temuan dari tool secara ringkas dalam Bahasa Indonesia."
                    .into(),
            );
        }
        Ok(sections
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_persisted_job(
        &self,
        user_id: &str,
        conversation: &ConversationRecord,
        is_new: bool,
        user_msg: &MessageRecord,
        model: &str,
        think: bool,
        tool_opts: ToolOptionsInput,
        system_prompt: &str,
        settings: &SettingsRecord,
    ) -> Result<StreamJob, AppError> {
        let history = self.msg_repo.get_linear_path(&conversation.id, Some(&user_msg.id))?;
        let assistant_msg = self.msg_repo.create_message(
            &conversation.id,
            Some(&user_msg.id),
            "assistant",
            "",
            Some(model),
            "",
            0,
            "streaming",
            &[],
            true,
        )?;

        let base_sys = if system_prompt.trim().is_empty() {
            settings.system_prompt.as_str()
        } else {
            system_prompt
        };
        let composed_sys = self.compose_system_prompt(user_id, base_sys, &user_msg.content, &tool_opts)?;

        Ok(StreamJob {
            user_id: user_id.to_string(),
            stream_id: assistant_msg.id.clone(),
            assistant_message_id: Some(assistant_msg.id.clone()),
            model: model.to_string(),
            think,
            tool_opts,
            ollama_messages: build_ollama_messages(&composed_sys, &history),
            options: build_ollama_options(settings),
            meta: json!({
                "stream_id": assistant_msg.id,
                "temporary": false,
                "conversation_id": conversation.id,
                "conversation_title": conversation.title,
                "is_new_conversation": is_new,
                "user_message_id": user_msg.id,
                "user_parent_id": user_msg.parent_id,
                "assistant_message_id": assistant_msg.id,
                "model": model,
            }),
        })
    }

    fn build_temporary_job(
        &self,
        user_id: &str,
        req: &ChatStreamRequest,
        attachments: &[ValidatedAttachment],
        settings: &SettingsRecord,
    ) -> Result<StreamJob, AppError> {
        let stream_id = format!("tmp-{}", Uuid::new_v4().simple());
        let base_sys = req.system_prompt.as_deref().unwrap_or(&settings.system_prompt).trim();
        let composed_sys = self.compose_system_prompt(user_id, base_sys, &req.content, &req.tools)?;

        let mut messages = Vec::new();
        if !composed_sys.is_empty() {
            messages.push(json!({ "role": "system", "content": composed_sys }));
        }
        for turn in &req.ephemeral_history {
            messages.push(json!({ "role": turn.role, "content": turn.content }));
        }
        let parts: Vec<_> = attachments
            .iter()
            .map(|a| (a.kind.clone(), a.name.clone(), a.text_content.clone(), a.data_base64.clone()))
            .collect();
        messages.push(format_user_turn_parts(&req.content, &parts));

        let user_tmp_id = format!("tmp-u-{}", &Uuid::new_v4().simple().to_string()[..12]);
        Ok(StreamJob {
            user_id: user_id.to_string(),
            stream_id: stream_id.clone(),
            assistant_message_id: None,
            model: req.model.clone(),
            think: req.think.unwrap_or(settings.think_default),
            tool_opts: req.tools.clone(),
            ollama_messages: messages,
            options: build_ollama_options(settings),
            meta: json!({
                "stream_id": stream_id,
                "temporary": true,
                "conversation_id": Value::Null,
                "user_message_id": user_tmp_id,
                "assistant_message_id": stream_id,
                "model": req.model,
            }),
        })
    }

    fn spawn_stream_job(&self, job: StreamJob, slot_guard: StreamSlotGuard) -> mpsc::Receiver<SseFrame> {
        let (tx, rx) = mpsc::channel(64);
        let cancel_rx = self.registry.register(&job.stream_id);
        let ollama = Arc::clone(&self.ollama);
        let msg_repo = self.msg_repo.clone();
        let notebook_repo = self.notebook_repo.clone();
        let conn_repo = self.conn_repo.clone();
        let registry = self.registry.clone();

        tokio::spawn(async move {
            let _slot = slot_guard;
            run_stream_job(
                job,
                cancel_rx,
                tx,
                ollama,
                msg_repo,
                notebook_repo,
                conn_repo,
                registry,
            )
            .await;
        });

        rx
    }
}

struct StreamAccumulator {
    thinking: String,
    content: String,
    tool_events: Vec<Value>,
    thinking_started: Option<Instant>,
    thinking_ended: Option<Instant>,
    prompt_tokens: Option<i64>,
    eval_tokens: Option<i64>,
    eval_duration_ms: Option<i64>,
    status: &'static str,
    error_message: Option<String>,
}

impl StreamAccumulator {
    fn new() -> Self {
        Self {
            thinking: String::new(),
            content: String::new(),
            tool_events: Vec::new(),
            thinking_started: None,
            thinking_ended: None,
            prompt_tokens: None,
            eval_tokens: None,
            eval_duration_ms: None,
            status: "completed",
            error_message: None,
        }
    }

    fn thinking_ms(&self) -> i64 {
        match self.thinking_started {
            Some(start) => {
                let end = self.thinking_ended.unwrap_or_else(Instant::now);
                end.duration_since(start).as_millis() as i64
            }
            None => 0,
        }
    }

    fn tokens_per_sec(&self) -> Option<f64> {
        match (self.eval_tokens, self.eval_duration_ms) {
            (Some(t), Some(ms)) if t > 0 && ms > 0 => {
                Some(((t as f64 / (ms as f64 / 1000.0)) * 100.0).round() / 100.0)
            }
            _ => None,
        }
    }
}

async fn emit_parsed(
    acc: &mut StreamAccumulator,
    round_content: &mut String,
    tx: &mpsc::Sender<SseFrame>,
    items: Vec<(ThinkChannel, String)>,
) -> bool {
    for (channel, text) in items {
        match channel {
            ThinkChannel::Thinking => {
                if acc.thinking_started.is_none() {
                    acc.thinking_started = Some(Instant::now());
                }
                acc.thinking.push_str(&text);
                if tx.send(SseFrame { event: "thinking", data: json!({ "delta": text }) }).await.is_err() {
                    return false;
                }
            }
            ThinkChannel::Content => {
                if acc.thinking_started.is_some() && acc.thinking_ended.is_none() {
                    acc.thinking_ended = Some(Instant::now());
                }
                round_content.push_str(&text);
                acc.content.push_str(&text);
                if tx.send(SseFrame { event: "content", data: json!({ "delta": text }) }).await.is_err() {
                    return false;
                }
            }
        }
    }
    true
}

fn record_done_metrics(acc: &mut StreamAccumulator, chunk: &OllamaChunk) {
    if chunk.done {
        acc.prompt_tokens = chunk.prompt_tokens;
        acc.eval_tokens = chunk.eval_tokens;
        acc.eval_duration_ms = chunk.eval_duration_ms;
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_stream_job(
    job: StreamJob,
    mut cancel_rx: watch::Receiver<bool>,
    tx: mpsc::Sender<SseFrame>,
    ollama: Arc<dyn OllamaBackend>,
    msg_repo: MessageRepo,
    notebook_repo: NotebookRepo,
    conn_repo: DbConnectionRepo,
    registry: ActiveStreamRegistry,
) {
    let mut acc = StreamAccumulator::new();

    if tx.send(SseFrame { event: "meta", data: job.meta.clone() }).await.is_err() {
        acc.status = "stopped";
        finalize_stream(&job, &acc, &msg_repo, &registry);
        return;
    }

    if *cancel_rx.borrow() {
        acc.status = "stopped";
        send_final_frame(&job, &acc, &tx).await;
        finalize_stream(&job, &acc, &msg_repo, &registry);
        return;
    }

    let model_info = ollama.get_model_info(&job.model).await;
    let supports_thinking = model_info
        .as_ref()
        .map(|m| m.supports_thinking)
        .unwrap_or_else(|| job.model.to_ascii_lowercase().contains("twil"));
    let supports_tools = model_info.as_ref().map(|m| m.supports_tools).unwrap_or(false);

    let tool_defs = if supports_tools {
        build_ollama_tools(&job.tool_opts)
    } else {
        Vec::new()
    };
    let mut messages = job.ollama_messages.clone();

    for _round in 0..MAX_TOOL_ROUNDS {
        if *cancel_rx.borrow() {
            acc.status = "stopped";
            break;
        }
        let tools_opt = if tool_defs.is_empty() {
            None
        } else {
            Some(tool_defs.clone())
        };

        let stream_res = tokio::select! {
            res = ollama.stream_chat(job.model.clone(), messages.clone(), job.options.clone(), Some(job.think), supports_thinking, tools_opt) => Some(res),
            _ = cancel_rx.changed() => None,
        };

        let mut parser = ThinkingStreamParser::new();
        let mut round_content = String::new();
        let mut round_tool_calls: Vec<Value> = Vec::new();

        match stream_res {
            None => {
                acc.status = "stopped";
                break;
            }
            Some(Err(err_msg)) => {
                acc.status = "error";
                acc.error_message = Some(err_msg);
                break;
            }
            Some(Ok(mut chunk_stream)) => {
                loop {
                    tokio::select! {
                        _ = cancel_rx.changed() => {
                            acc.status = "stopped";
                            break;
                        }
                        _ = tx.closed() => {
                            acc.status = "stopped";
                            break;
                        }
                        item = chunk_stream.next() => {
                            match item {
                                None => break,
                                Some(Err(err_msg)) => {
                                    acc.status = "error";
                                    acc.error_message = Some(err_msg);
                                    break;
                                }
                                Some(Ok(chunk)) => {
                                    if !chunk.tool_calls.is_empty() {
                                        round_tool_calls.extend(chunk.tool_calls.clone());
                                    }
                                    let emitted = parser.feed(&chunk.content, &chunk.thinking);
                                    if !emit_parsed(&mut acc, &mut round_content, &tx, emitted).await {
                                        acc.status = "stopped";
                                        break;
                                    }
                                    record_done_metrics(&mut acc, &chunk);
                                    if acc.content.len() + acc.thinking.len() > MAX_OUTPUT_CHARS {
                                        acc.status = "stopped";
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                if !emit_parsed(&mut acc, &mut round_content, &tx, parser.flush()).await && acc.status == "completed" {
                    acc.status = "stopped";
                }
            }
        }

        if acc.status != "completed" || round_tool_calls.is_empty() {
            break;
        }

        // Execute requested tool calls and continue the conversation loop
        messages.push(json!({
            "role": "assistant",
            "content": round_content,
            "tool_calls": round_tool_calls,
        }));

        for tc in &round_tool_calls {
            let fn_obj = tc.get("function").and_then(Value::as_object);
            let tool_name = fn_obj
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args = fn_obj
                .and_then(|f| f.get("arguments"))
                .cloned()
                .unwrap_or_else(|| json!({}));

            let _ = tx
                .send(SseFrame {
                    event: "tool_call",
                    data: json!({ "name": tool_name, "arguments": args }),
                })
                .await;

            let (ok, output_val) = execute_tool_call(
                &job.user_id,
                &job.tool_opts,
                &notebook_repo,
                &conn_repo,
                &tool_name,
                &args,
            )
            .await;

            let output_str = serde_json::to_string(&output_val).unwrap_or_else(|_| "{}".into());
            let capped_preview: String = output_str.chars().take(1200).collect();
            let tool_event_record = json!({
                "name": tool_name,
                "arguments": args,
                "ok": ok,
                "preview": capped_preview,
            });
            acc.tool_events.push(tool_event_record.clone());

            let _ = tx
                .send(SseFrame {
                    event: "tool_result",
                    data: tool_event_record,
                })
                .await;

            let tool_msg_content: String = output_str.chars().take(20_000).collect();
            messages.push(json!({
                "role": "tool",
                "tool_name": tool_name,
                "content": tool_msg_content,
            }));
        }
    }

    send_final_frame(&job, &acc, &tx).await;
    finalize_stream(&job, &acc, &msg_repo, &registry);
}

async fn send_final_frame(job: &StreamJob, acc: &StreamAccumulator, tx: &mpsc::Sender<SseFrame>) {
    let message_id = job.assistant_message_id.as_deref().unwrap_or(&job.stream_id);
    let frame = if acc.status == "error" {
        SseFrame {
            event: "error",
            data: json!({
                "stream_id": job.stream_id,
                "message_id": message_id,
                "code": "OLLAMA_ERROR",
                "message": acc.error_message.as_deref().unwrap_or("Gagal menerima respons model."),
            }),
        }
    } else {
        SseFrame {
            event: "done",
            data: json!({
                "stream_id": job.stream_id,
                "message_id": message_id,
                "status": acc.status,
                "thinking_duration_ms": acc.thinking_ms(),
                "metrics": {
                    "prompt_tokens": acc.prompt_tokens,
                    "eval_tokens": acc.eval_tokens,
                    "eval_duration_ms": acc.eval_duration_ms,
                    "tokens_per_sec": acc.tokens_per_sec(),
                }
            }),
        }
    };
    let _ = tx.send(frame).await;
}

fn finalize_stream(
    job: &StreamJob,
    acc: &StreamAccumulator,
    msg_repo: &MessageRepo,
    registry: &ActiveStreamRegistry,
) {
    registry.unregister(&job.stream_id);
    if let Some(ref msg_id) = job.assistant_message_id {
        let tool_json = serde_json::to_string(&acc.tool_events).unwrap_or_else(|_| "[]".into());
        if let Err(err) = msg_repo.finalize_message(
            msg_id,
            &acc.content,
            &acc.thinking,
            acc.thinking_ms(),
            &tool_json,
            acc.status,
            acc.error_message.as_deref(),
            acc.prompt_tokens,
            acc.eval_tokens,
            acc.eval_duration_ms,
        ) {
            error!("Gagal menyimpan hasil akhir pesan {msg_id}: {err:?}");
        }
    }
}
