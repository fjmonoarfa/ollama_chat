use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures::{stream, Stream, StreamExt};
use reqwest::{redirect::Policy, Client, StatusCode};
use serde_json::{json, Value};
use tokio::sync::Mutex as AsyncMutex;
use tracing::warn;

use crate::models::{HealthStatus, ModelInfo, OllamaChunk};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type ChunkStream = Pin<Box<dyn Stream<Item = Result<OllamaChunk, String>> + Send>>;

const CACHE_TTL_SECS: u64 = 45;
const MAX_ERROR_MESSAGE_CHARS: usize = 240;

pub trait OllamaBackend: Send + Sync {
    fn base_url(&self) -> &str;
    fn health_check(&self) -> BoxFuture<'_, HealthStatus>;
    fn list_models(&self, force_refresh: bool) -> BoxFuture<'_, Result<Vec<ModelInfo>, String>>;
    fn get_model_info(&self, model_name: &str) -> BoxFuture<'_, Option<ModelInfo>>;
    fn stream_chat(
        &self,
        model: String,
        messages: Vec<Value>,
        options: Value,
        think: Option<bool>,
        supports_thinking: bool,
        tools: Option<Vec<Value>>,
    ) -> BoxFuture<'_, Result<ChunkStream, String>>;
}

pub fn sanitize_upstream_error(raw: &str) -> String {
    let lowered = raw.to_ascii_lowercase();
    if lowered.contains("not found") && lowered.contains("model") {
        return "Model tidak ditemukan di server Ollama. Segarkan daftar model.".into();
    }
    if lowered.contains("out of memory") || lowered.contains("cuda") || lowered.contains("insufficient") {
        return "Memori GPU/RAM server Ollama tidak cukup untuk model ini. Coba model yang lebih kecil atau kurangi num_ctx.".into();
    }
    if lowered.contains("context") && lowered.contains("length") {
        return "Percakapan melebihi batas context window model.".into();
    }
    let trimmed: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_ERROR_MESSAGE_CHARS)
        .collect();
    if trimmed.is_empty() {
        "Server Ollama melaporkan galat.".into()
    } else {
        format!("Server Ollama melaporkan galat: {trimmed}")
    }
}

pub fn format_size(size_bytes: u64) -> String {
    if size_bytes == 0 {
        return "—".into();
    }
    let gb = size_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", size_bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn build_display_profile(
    name: &str,
    family: &str,
    parameter_size: &str,
    supports_thinking: bool,
) -> (String, String, bool, u32) {
    match name {
        "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M" => {
            return (
                "TwIL-LM3-Pro".into(),
                "Granite 4.2 · 3.66B · Logika & Reasoning Cepat".into(),
                true,
                0,
            );
        }
        "hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced" => {
            return (
                "TwIL-8B Balanced".into(),
                "Granite 4.2 · 8.79B · Matematika, Coding & Reasoning".into(),
                true,
                1,
            );
        }
        _ => {}
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("twil-lm3-pro") {
        return ("TwIL-LM3-Pro".into(), "Granite 4.2 · Logika & Reasoning Cepat".into(), true, 0);
    }
    if lower.contains("twil-8b") {
        return ("TwIL-8B Balanced".into(), "Granite 4.2 · Matematika, Coding & Reasoning".into(), true, 1);
    }

    let base = name.rsplit('/').next().unwrap_or(name);
    let display = if let Some((model_part, tag_part)) = base.split_once(':') {
        if tag_part == "latest" {
            model_part.to_string()
        } else {
            format!("{model_part} ({tag_part})")
        }
    } else {
        base.to_string()
    };

    let mut parts = Vec::new();
    if !family.is_empty() {
        let mut chars = family.chars();
        if let Some(first) = chars.next() {
            parts.push(format!("{}{}", first.to_ascii_uppercase(), chars.as_str()));
        }
    }
    if !parameter_size.is_empty() {
        parts.push(parameter_size.to_string());
    }
    if supports_thinking {
        parts.push("Reasoning".into());
    }
    let subtitle = if parts.is_empty() {
        "Model Ollama Lokal".into()
    } else {
        parts.join(" · ")
    };
    (display, subtitle, false, 10)
}

#[derive(Debug)]
struct ModelCache {
    models: Vec<ModelInfo>,
    expires_at: Option<Instant>,
    capabilities: HashMap<(String, String), Vec<String>>,
}

pub struct HttpOllamaClient {
    base_url: String,
    read_timeout: Duration,
    client: Client,
    cache: Arc<Mutex<ModelCache>>,
    refresh_lock: Arc<AsyncMutex<()>>,
}

impl HttpOllamaClient {
    pub fn new(base_url: String, connect_timeout_secs: u64, read_timeout_secs: u64) -> Result<Self, String> {
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(connect_timeout_secs))
            .pool_max_idle_per_host(10)
            .build()
            .map_err(|e| format!("Gagal menginisialisasi HTTP client: {e}"))?;

        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            read_timeout: Duration::from_secs(read_timeout_secs),
            client,
            cache: Arc::new(Mutex::new(ModelCache {
                models: Vec::new(),
                expires_at: None,
                capabilities: HashMap::new(),
            })),
            refresh_lock: Arc::new(AsyncMutex::new(())),
        })
    }

    async fn fetch_running_models(&self) -> Vec<String> {
        let url = format!("{}/api/ps", self.base_url);
        let Ok(resp) = self.client.get(url).timeout(Duration::from_secs(3)).send().await else {
            return Vec::new();
        };
        if resp.status() != StatusCode::OK {
            return Vec::new();
        }
        let Ok(payload) = resp.json::<Value>().await else {
            return Vec::new();
        };
        payload
            .get("models")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn fetch_model_capabilities(&self, model_name: &str) -> Vec<String> {
        let url = format!("{}/api/show", self.base_url);
        let Ok(resp) = self
            .client
            .post(url)
            .timeout(Duration::from_secs(4))
            .json(&json!({ "name": model_name }))
            .send()
            .await
        else {
            return Vec::new();
        };
        if resp.status() != StatusCode::OK {
            return Vec::new();
        }
        let Ok(payload) = resp.json::<Value>().await else {
            return Vec::new();
        };
        payload
            .get("capabilities")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    fn get_cached_models(&self) -> Option<Vec<ModelInfo>> {
        let guard = self.cache.lock().expect("model cache mutex poisoned");
        if let Some(exp) = guard.expires_at {
            if Instant::now() < exp && !guard.models.is_empty() {
                return Some(guard.models.clone());
            }
        }
        None
    }

    async fn fetch_models_uncached(&self) -> Result<Vec<ModelInfo>, String> {
        let url = format!("{}/api/tags", self.base_url);
        let resp = self
            .client
            .get(url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .map_err(|_| "Gagal mengambil daftar model dari server Ollama.".to_string())?;
        if resp.status() != StatusCode::OK {
            return Err(format!("Server Ollama mengembalikan status HTTP {}.", resp.status().as_u16()));
        }
        let payload: Value = resp
            .json()
            .await
            .map_err(|_| "Respons daftar model dari Ollama tidak valid.".to_string())?;
        let raw_models = payload
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let running_set: HashSet<String> = self.fetch_running_models().await.into_iter().collect();

        // Determine missing capabilities outside lock
        let mut caps_map: HashMap<String, Vec<String>> = HashMap::new();
        let mut missing: Vec<(String, String)> = Vec::new();
        {
            let guard = self.cache.lock().expect("model cache mutex poisoned");
            for item in &raw_models {
                let name = item
                    .get("name")
                    .or_else(|| item.get("model"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if name.is_empty() {
                    continue;
                }
                if let Some(inline) = item.get("capabilities").and_then(Value::as_array) {
                    caps_map.insert(
                        name.to_string(),
                        inline.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
                    );
                    continue;
                }
                let digest = item.get("digest").and_then(Value::as_str).unwrap_or("").to_string();
                let key = (name.to_string(), digest);
                if let Some(cached) = guard.capabilities.get(&key) {
                    caps_map.insert(name.to_string(), cached.clone());
                } else {
                    missing.push(key);
                }
            }
        }

        if !missing.is_empty() {
            let fetched: Vec<((String, String), Vec<String>)> = stream::iter(missing)
                .map(|key| async move {
                    let caps = self.fetch_model_capabilities(&key.0).await;
                    (key, caps)
                })
                .buffer_unordered(4)
                .collect()
                .await;

            let mut guard = self.cache.lock().expect("model cache mutex poisoned");
            for (key, caps) in fetched {
                caps_map.insert(key.0.clone(), caps.clone());
                guard.capabilities.insert(key, caps);
            }
        }

        let mut ranked: Vec<(u32, String, ModelInfo)> = Vec::new();
        for item in &raw_models {
            let name = item
                .get("name")
                .or_else(|| item.get("model"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let details = item.get("details").and_then(Value::as_object);
            let family = details.and_then(|d| d.get("family")).and_then(Value::as_str).unwrap_or("");
            let param_size = details
                .and_then(|d| d.get("parameter_size"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let quant = details
                .and_then(|d| d.get("quantization_level"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let ctx_len = details
                .and_then(|d| d.get("context_length"))
                .and_then(Value::as_u64)
                .unwrap_or(8192);
            let size_bytes = item.get("size").and_then(Value::as_u64).unwrap_or(0);
            let caps = caps_map.remove(name).unwrap_or_default();
            let supports_thinking = caps.iter().any(|c| c == "thinking") || name.to_ascii_lowercase().contains("twil");
            let supports_vision = caps.iter().any(|c| c == "vision");
            let supports_tools = caps.iter().any(|c| c == "tools");

            let (display_name, subtitle, featured, sort_rank) =
                build_display_profile(name, family, param_size, supports_thinking);

            let info = ModelInfo {
                name: name.to_string(),
                display_name: display_name.clone(),
                subtitle,
                size_bytes,
                size_label: format_size(size_bytes),
                parameter_size: if param_size.is_empty() { "—".into() } else { param_size.to_string() },
                quantization_level: if quant.is_empty() { "—".into() } else { quant.to_string() },
                family: if family.is_empty() { "unknown".into() } else { family.to_string() },
                context_length: ctx_len,
                capabilities: caps,
                supports_thinking,
                supports_vision,
                supports_tools,
                is_loaded: running_set.contains(name),
                featured,
            };
            ranked.push((sort_rank, display_name.to_ascii_lowercase(), info));
        }

        ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        Ok(ranked.into_iter().map(|(_, _, info)| info).collect())
    }
}

impl OllamaBackend for HttpOllamaClient {
    fn base_url(&self) -> &str {
        &self.base_url
    }

    fn health_check(&self) -> BoxFuture<'_, HealthStatus> {
        Box::pin(async move {
            let started = Instant::now();
            let url = format!("{}/api/version", self.base_url);
            match self.client.get(url).timeout(Duration::from_secs(4)).send().await {
                Ok(resp) if resp.status() == StatusCode::OK => {
                    if let Ok(payload) = resp.json::<Value>().await {
                        let version = payload.get("version").and_then(Value::as_str).map(str::to_string);
                        let running_models = self.fetch_running_models().await;
                        return HealthStatus {
                            connected: true,
                            base_url: self.base_url.clone(),
                            version,
                            latency_ms: Some(started.elapsed().as_millis() as u64),
                            running_models,
                            error: None,
                        };
                    }
                }
                _ => {}
            }
            HealthStatus {
                connected: false,
                base_url: self.base_url.clone(),
                version: None,
                latency_ms: None,
                running_models: Vec::new(),
                error: Some("Tidak dapat terhubung ke server Ollama.".into()),
            }
        })
    }

    fn list_models(&self, force_refresh: bool) -> BoxFuture<'_, Result<Vec<ModelInfo>, String>> {
        Box::pin(async move {
            if !force_refresh {
                if let Some(cached) = self.get_cached_models() {
                    return Ok(cached);
                }
            }
            let _guard = self.refresh_lock.lock().await;
            if !force_refresh {
                if let Some(cached) = self.get_cached_models() {
                    return Ok(cached);
                }
            }
            let models = self.fetch_models_uncached().await?;
            {
                let mut cache = self.cache.lock().expect("model cache mutex poisoned");
                cache.models = models.clone();
                cache.expires_at = Some(Instant::now() + Duration::from_secs(CACHE_TTL_SECS));
            }
            Ok(models)
        })
    }

    fn get_model_info(&self, model_name: &str) -> BoxFuture<'_, Option<ModelInfo>> {
        let name = model_name.to_string();
        Box::pin(async move {
            let Ok(models) = self.list_models(false).await else {
                return None;
            };
            models.into_iter().find(|m| m.name == name)
        })
    }

    fn stream_chat(
        &self,
        model: String,
        messages: Vec<Value>,
        options: Value,
        think: Option<bool>,
        supports_thinking: bool,
        tools: Option<Vec<Value>>,
    ) -> BoxFuture<'_, Result<ChunkStream, String>> {
        Box::pin(async move {
            let mut body = json!({
                "model": model,
                "messages": messages,
                "stream": true,
                "options": options,
            });
            if supports_thinking {
                if let Some(t) = think {
                    body["think"] = Value::Bool(t);
                }
            }
            if let Some(tool_list) = tools {
                if !tool_list.is_empty() {
                    body["tools"] = Value::Array(tool_list);
                }
            }

            let url = format!("{}/api/chat", self.base_url);
            let resp = self
                .client
                .post(url)
                .timeout(self.read_timeout)
                .json(&body)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        "Waktu tunggu respons dari server Ollama habis. Coba lagi atau pilih model yang lebih ringan.".to_string()
                    } else {
                        "Koneksi ke server Ollama terputus.".to_string()
                    }
                })?;

            if resp.status() != StatusCode::OK {
                let status_code = resp.status().as_u16();
                let raw_text = resp.text().await.unwrap_or_default();
                if let Ok(parsed) = serde_json::from_str::<Value>(&raw_text) {
                    if let Some(err_str) = parsed.get("error").and_then(Value::as_str) {
                        warn!("Ollama HTTP {status_code}: {err_str}");
                        return Err(sanitize_upstream_error(err_str));
                    }
                }
                return Err(format!("Server Ollama mengembalikan status HTTP {status_code}."));
            }

            let byte_stream = resp.bytes_stream();
            Ok(ndjson_chunk_stream(byte_stream))
        })
    }
}

fn ndjson_chunk_stream(
    byte_stream: impl Stream<Item = Result<axum::body::Bytes, reqwest::Error>> + Send + Unpin + 'static,
) -> ChunkStream {
    let unfolded = futures::stream::unfold(
        NdjsonState {
            stream: byte_stream,
            buf: Vec::new(),
            eof: false,
            pending: std::collections::VecDeque::new(),
        },
        |mut st| async move {
            loop {
                if let Some(item) = st.pending.pop_front() {
                    return Some((item, st));
                }
                if st.eof {
                    return None;
                }
                match st.stream.next().await {
                    Some(Ok(bytes)) => {
                        st.buf.extend_from_slice(&bytes);
                        while let Some(pos) = st.buf.iter().position(|&b| b == b'\n') {
                            let line_bytes: Vec<u8> = st.buf.drain(..=pos).collect();
                            let line = String::from_utf8_lossy(&line_bytes);
                            if let Some(res) = parse_ndjson_line(line.trim()) {
                                st.pending.push_back(res);
                            }
                        }
                    }
                    Some(Err(_)) => {
                        st.eof = true;
                        st.pending.push_back(Err("Koneksi streaming dari Ollama terputus.".into()));
                    }
                    None => {
                        st.eof = true;
                        if !st.buf.is_empty() {
                            let tail = String::from_utf8_lossy(&st.buf);
                            if let Some(res) = parse_ndjson_line(tail.trim()) {
                                st.pending.push_back(res);
                            }
                            st.buf.clear();
                        }
                    }
                }
            }
        },
    );
    Box::pin(unfolded)
}

struct NdjsonState<S> {
    stream: S,
    buf: Vec<u8>,
    eof: bool,
    pending: std::collections::VecDeque<Result<OllamaChunk, String>>,
}

fn parse_ndjson_line(line: &str) -> Option<Result<OllamaChunk, String>> {
    if line.is_empty() {
        return None;
    }
    let Ok(frame) = serde_json::from_str::<Value>(line) else {
        return None;
    };
    if let Some(err_str) = frame.get("error").and_then(Value::as_str) {
        warn!("Ollama stream error: {err_str}");
        return Some(Err(sanitize_upstream_error(err_str)));
    }
    let msg = frame.get("message").and_then(Value::as_object);
    let content = msg
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let thinking = msg
        .and_then(|m| m.get("thinking"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let tool_calls = msg
        .and_then(|m| m.get("tool_calls"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let done = frame.get("done").and_then(Value::as_bool).unwrap_or(false);
    let prompt_tokens = frame.get("prompt_eval_count").and_then(Value::as_i64);
    let eval_tokens = frame.get("eval_count").and_then(Value::as_i64);
    let eval_duration_ms = frame
        .get("eval_duration")
        .and_then(Value::as_i64)
        .map(|ns| ns / 1_000_000);

    Some(Ok(OllamaChunk {
        content,
        thinking,
        tool_calls,
        done,
        prompt_tokens,
        eval_tokens,
        eval_duration_ms,
    }))
}
