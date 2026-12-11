use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use uuid::Uuid;

use crate::{
    db::{utc_now_iso, Database},
    error::AppError,
    models::{
        AttachmentRecord, ConversationRecord, ConversationUpdate, MessageRecord, SettingsRecord,
        SettingsUpdate,
    },
    security::validation::ValidatedAttachment,
};

pub const DEFAULT_SYSTEM_PROMPT: &str = "Anda adalah asisten AI yang cerdas, akurat, dan ramah. Jawab pertanyaan dengan jelas, terstruktur, dan gunakan Markdown bila membantu.";

fn db_err(err: rusqlite::Error) -> AppError {
    AppError::internal(format!("Galat basis data lokal: {err}"))
}

fn escape_like(term: &str) -> String {
    term.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn row_to_conversation(row: &Row<'_>) -> rusqlite::Result<ConversationRecord> {
    Ok(ConversationRecord {
        id: row.get("id")?,
        user_id: row.get("user_id")?,
        title: row.get("title")?,
        model: row.get("model")?,
        system_prompt: row.get("system_prompt")?,
        pinned: row.get::<_, i64>("pinned")? != 0,
        active_leaf_id: row.get("active_leaf_id")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn row_to_attachment(row: &Row<'_>) -> rusqlite::Result<AttachmentRecord> {
    Ok(AttachmentRecord {
        id: row.get("id")?,
        message_id: row.get("message_id")?,
        name: row.get("name")?,
        kind: row.get("kind")?,
        mime_type: row.get("mime_type")?,
        size_bytes: row.get::<_, i64>("size_bytes")?.max(0) as usize,
        text_content: row.get("text_content")?,
        data_base64: row.get("data_base64")?,
        created_at: row.get("created_at")?,
    })
}

fn row_to_message(row: &Row<'_>, att_map: &mut HashMap<String, Vec<AttachmentRecord>>) -> rusqlite::Result<MessageRecord> {
    let id: String = row.get("id")?;
    let attachments = att_map.remove(&id).unwrap_or_default();
    Ok(MessageRecord {
        id,
        conversation_id: row.get("conversation_id")?,
        parent_id: row.get("parent_id")?,
        role: row.get("role")?,
        content: row.get("content")?,
        thinking: row.get("thinking")?,
        thinking_duration_ms: row.get::<_, Option<i64>>("thinking_duration_ms")?.unwrap_or(0),
        tool_events_json: row.get::<_, Option<String>>("tool_events_json")?.unwrap_or_else(|| "[]".into()),
        model: row.get("model")?,
        status: row.get("status")?,
        error_message: row.get("error_message")?,
        prompt_tokens: row.get("prompt_tokens")?,
        eval_tokens: row.get("eval_tokens")?,
        eval_duration_ms: row.get("eval_duration_ms")?,
        created_at: row.get("created_at")?,
        attachments,
    })
}

#[derive(Debug, Clone)]
pub struct ConversationRepo {
    db: Database,
}

impl ConversationRepo {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(&self, user_id: &str, title: &str, model: &str, system_prompt: &str) -> Result<ConversationRecord, AppError> {
        let conv_id = Uuid::new_v4().simple().to_string();
        let now = utc_now_iso();
        let clean_title = if title.trim().is_empty() { "Obrolan Baru" } else { title.trim() };

        let mut conn = self.db.open_connection().map_err(db_err)?;
        let tx = conn.transaction().map_err(db_err)?;
        tx.execute(
            "INSERT INTO conversations (id, user_id, title, model, system_prompt, pinned, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7)",
            params![conv_id, user_id, clean_title, model, system_prompt, now, now],
        )
        .map_err(db_err)?;
        tx.execute(
            "INSERT INTO chat_cursors (conversation_id, active_leaf_id) VALUES (?1, NULL)",
            params![conv_id],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;

        Ok(ConversationRecord {
            id: conv_id,
            user_id: Some(user_id.to_string()),
            title: clean_title.to_string(),
            model: model.to_string(),
            system_prompt: system_prompt.to_string(),
            pinned: false,
            active_leaf_id: None,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn get_for_user(&self, user_id: &str, conversation_id: &str) -> Result<Option<ConversationRecord>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.query_row(
            "SELECT c.*, cc.active_leaf_id FROM conversations c LEFT JOIN chat_cursors cc ON cc.conversation_id = c.id WHERE c.id = ?1 AND c.user_id = ?2",
            params![conversation_id, user_id],
            row_to_conversation,
        )
        .optional()
        .map_err(db_err)
    }

    pub fn list_for_user(&self, user_id: &str, query: Option<&str>, limit: usize) -> Result<Vec<ConversationRecord>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let cleaned = query.map(str::trim).unwrap_or("");
        let mut results = Vec::new();
        if cleaned.is_empty() {
            let mut stmt = conn
                .prepare("SELECT c.*, cc.active_leaf_id FROM conversations c LEFT JOIN chat_cursors cc ON cc.conversation_id = c.id WHERE c.user_id = ?1 ORDER BY c.pinned DESC, c.updated_at DESC LIMIT ?2")
                .map_err(db_err)?;
            let rows = stmt.query_map(params![user_id, limit as i64], row_to_conversation).map_err(db_err)?;
            for row in rows {
                results.push(row.map_err(db_err)?);
            }
        } else {
            let pattern = format!("%{}%", escape_like(cleaned));
            let mut stmt = conn
                .prepare(
                    "SELECT c.*, cc.active_leaf_id FROM conversations c \
                     LEFT JOIN chat_cursors cc ON cc.conversation_id = c.id \
                     WHERE c.user_id = ?1 AND ( \
                         c.title LIKE ?2 ESCAPE '\\' \
                         OR EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id = c.id AND m.content LIKE ?3 ESCAPE '\\') \
                     ) \
                     ORDER BY c.pinned DESC, c.updated_at DESC LIMIT ?4",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![user_id, pattern, pattern, limit as i64], row_to_conversation)
                .map_err(db_err)?;
            for row in rows {
                results.push(row.map_err(db_err)?);
            }
        }
        Ok(results)
    }

    pub fn update_for_user(&self, user_id: &str, conversation_id: &str, patch: &ConversationUpdate) -> Result<Option<ConversationRecord>, AppError> {
        let mut conn = self.db.open_connection().map_err(db_err)?;
        let tx = conn.transaction().map_err(db_err)?;

        let exists: Option<i64> = tx
            .query_row("SELECT 1 FROM conversations WHERE id = ?1 AND user_id = ?2", params![conversation_id, user_id], |r| r.get(0))
            .optional()
            .map_err(db_err)?;
        if exists.is_none() {
            return Ok(None);
        }

        let now = utc_now_iso();
        if let Some(ref title) = patch.title {
            tx.execute(
                "UPDATE conversations SET title = ?1, updated_at = ?2 WHERE id = ?3",
                params![title.trim(), now, conversation_id],
            )
            .map_err(db_err)?;
        }
        if let Some(pinned) = patch.pinned {
            tx.execute(
                "UPDATE conversations SET pinned = ?1, updated_at = ?2 WHERE id = ?3",
                params![if pinned { 1 } else { 0 }, now, conversation_id],
            )
            .map_err(db_err)?;
        }
        if let Some(ref model) = patch.model {
            tx.execute(
                "UPDATE conversations SET model = ?1, updated_at = ?2 WHERE id = ?3",
                params![model, now, conversation_id],
            )
            .map_err(db_err)?;
        }
        if let Some(ref sp) = patch.system_prompt {
            tx.execute(
                "UPDATE conversations SET system_prompt = ?1, updated_at = ?2 WHERE id = ?3",
                params![sp, now, conversation_id],
            )
            .map_err(db_err)?;
        }
        if let Some(ref leaf_id) = patch.active_leaf_id {
            let valid: Option<String> = tx
                .query_row(
                    "SELECT id FROM messages WHERE id = ?1 AND conversation_id = ?2",
                    params![leaf_id, conversation_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(db_err)?;
            if valid.is_none() {
                return Err(AppError::BadRequest {
                    code: "INVALID_CURSOR",
                    message: "Pesan cabang aktif tidak ditemukan pada obrolan ini.".into(),
                });
            }
            tx.execute(
                "INSERT INTO chat_cursors (conversation_id, active_leaf_id) VALUES (?1, ?2) \
                 ON CONFLICT(conversation_id) DO UPDATE SET active_leaf_id = excluded.active_leaf_id",
                params![conversation_id, leaf_id],
            )
            .map_err(db_err)?;
        }

        tx.commit().map_err(db_err)?;
        self.get_for_user(user_id, conversation_id)
    }

    pub fn delete_for_user(&self, user_id: &str, conversation_id: &str) -> Result<bool, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let rows = conn
            .execute("DELETE FROM conversations WHERE id = ?1 AND user_id = ?2", params![conversation_id, user_id])
            .map_err(db_err)?;
        Ok(rows > 0)
    }

    pub fn delete_all_for_user(&self, user_id: &str) -> Result<usize, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let rows = conn
            .execute("DELETE FROM conversations WHERE user_id = ?1", params![user_id])
            .map_err(db_err)?;
        Ok(rows)
    }
}

#[derive(Debug, Clone)]
pub struct MessageRepo {
    db: Database,
}

impl MessageRepo {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_message(
        &self,
        conversation_id: &str,
        parent_id: Option<&str>,
        role: &str,
        content: &str,
        model: Option<&str>,
        thinking: &str,
        thinking_duration_ms: i64,
        status: &str,
        attachments: &[ValidatedAttachment],
        update_cursor: bool,
    ) -> Result<MessageRecord, AppError> {
        let msg_id = Uuid::new_v4().simple().to_string();
        let now = utc_now_iso();

        let mut conn = self.db.open_connection().map_err(db_err)?;
        let tx = conn.transaction().map_err(db_err)?;

        if let Some(pid) = parent_id {
            let valid: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM messages WHERE id = ?1 AND conversation_id = ?2",
                    params![pid, conversation_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(db_err)?;
            if valid.is_none() {
                return Err(AppError::validation(
                    "Pesan induk (parent_id) tidak ditemukan pada obrolan ini.",
                ));
            }
        }

        tx.execute(
            "INSERT INTO messages (id, conversation_id, parent_id, role, content, thinking, thinking_duration_ms, tool_events_json, model, status, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '[]', ?8, ?9, ?10)",
            params![msg_id, conversation_id, parent_id, role, content, thinking, thinking_duration_ms, model, status, now],
        )
        .map_err(db_err)?;

        let saved_attachments = Self::insert_attachments(&tx, &msg_id, attachments, &now)?;

        if update_cursor {
            tx.execute(
                "INSERT INTO chat_cursors (conversation_id, active_leaf_id) VALUES (?1, ?2) \
                 ON CONFLICT(conversation_id) DO UPDATE SET active_leaf_id = excluded.active_leaf_id",
                params![conversation_id, msg_id],
            )
            .map_err(db_err)?;
        }
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;

        Ok(MessageRecord {
            id: msg_id,
            conversation_id: conversation_id.to_string(),
            parent_id: parent_id.map(str::to_string),
            role: role.to_string(),
            content: content.to_string(),
            thinking: thinking.to_string(),
            thinking_duration_ms,
            tool_events_json: "[]".into(),
            model: model.map(str::to_string),
            status: status.to_string(),
            error_message: None,
            prompt_tokens: None,
            eval_tokens: None,
            eval_duration_ms: None,
            created_at: now,
            attachments: saved_attachments,
        })
    }

    fn insert_attachments(
        tx: &Transaction<'_>,
        msg_id: &str,
        attachments: &[ValidatedAttachment],
        now: &str,
    ) -> Result<Vec<AttachmentRecord>, AppError> {
        let mut saved = Vec::with_capacity(attachments.len());
        for item in attachments {
            let att_id = Uuid::new_v4().simple().to_string();
            tx.execute(
                "INSERT INTO attachments (id, message_id, name, kind, mime_type, size_bytes, text_content, data_base64, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    att_id,
                    msg_id,
                    item.name,
                    item.kind,
                    item.mime_type,
                    item.size_bytes as i64,
                    item.text_content,
                    item.data_base64,
                    now
                ],
            )
            .map_err(db_err)?;
            saved.push(AttachmentRecord {
                id: att_id,
                message_id: msg_id.to_string(),
                name: item.name.clone(),
                kind: item.kind.clone(),
                mime_type: item.mime_type.clone(),
                size_bytes: item.size_bytes,
                text_content: item.text_content.clone(),
                data_base64: item.data_base64.clone(),
                created_at: now.to_string(),
            });
        }
        Ok(saved)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finalize_message(
        &self,
        message_id: &str,
        content: &str,
        thinking: &str,
        thinking_duration_ms: i64,
        tool_events_json: &str,
        status: &str,
        error_message: Option<&str>,
        prompt_tokens: Option<i64>,
        eval_tokens: Option<i64>,
        eval_duration_ms: Option<i64>,
    ) -> Result<Option<MessageRecord>, AppError> {
        let now = utc_now_iso();
        let mut conn = self.db.open_connection().map_err(db_err)?;
        let tx = conn.transaction().map_err(db_err)?;
        let updated = tx
            .execute(
                "UPDATE messages SET content = ?1, thinking = ?2, thinking_duration_ms = ?3, tool_events_json = ?4, \
                 status = ?5, error_message = ?6, prompt_tokens = ?7, eval_tokens = ?8, eval_duration_ms = ?9 WHERE id = ?10",
                params![
                    content,
                    thinking,
                    thinking_duration_ms.max(0),
                    tool_events_json,
                    status,
                    error_message,
                    prompt_tokens,
                    eval_tokens,
                    eval_duration_ms,
                    message_id
                ],
            )
            .map_err(db_err)?;
        if updated == 0 {
            return Ok(None);
        }
        let conv_id: Option<String> = tx
            .query_row("SELECT conversation_id FROM messages WHERE id = ?1", params![message_id], |r| r.get(0))
            .optional()
            .map_err(db_err)?;
        if let Some(cid) = conv_id {
            tx.execute("UPDATE conversations SET updated_at = ?1 WHERE id = ?2", params![now, cid])
                .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        self.get_message(message_id)
    }

    pub fn get_message(&self, message_id: &str) -> Result<Option<MessageRecord>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut att_map = Self::load_attachments_for_message(&conn, message_id)?;
        conn.query_row("SELECT * FROM messages WHERE id = ?1", params![message_id], |row| {
            row_to_message(row, &mut att_map)
        })
        .optional()
        .map_err(db_err)
    }

    pub fn get_attachment_for_user(&self, user_id: &str, attachment_id: &str) -> Result<Option<AttachmentRecord>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.query_row(
            "SELECT a.* FROM attachments a \
             JOIN messages m ON m.id = a.message_id \
             JOIN conversations c ON c.id = m.conversation_id \
             WHERE a.id = ?1 AND c.user_id = ?2",
            params![attachment_id, user_id],
            row_to_attachment,
        )
        .optional()
        .map_err(db_err)
    }

    pub fn get_conversation_tree(&self, conversation_id: &str) -> Result<Vec<MessageRecord>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut att_map = Self::load_attachments_for_conversation(&conn, conversation_id)?;
        let mut stmt = conn
            .prepare("SELECT * FROM messages WHERE conversation_id = ?1 ORDER BY created_at ASC")
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![conversation_id], |row| row_to_message(row, &mut att_map))
            .map_err(db_err)?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row.map_err(db_err)?);
        }
        Ok(messages)
    }

    pub fn get_linear_path(&self, conversation_id: &str, leaf_id: Option<&str>) -> Result<Vec<MessageRecord>, AppError> {
        let Some(leaf) = leaf_id.filter(|s| !s.is_empty()) else {
            return Ok(Vec::new());
        };
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut att_map = Self::load_attachments_for_conversation(&conn, conversation_id)?;
        let mut stmt = conn
            .prepare(
                "WITH RECURSIVE lineage(id, depth) AS ( \
                     SELECT id, 0 FROM messages WHERE id = ?1 AND conversation_id = ?2 \
                     UNION ALL \
                     SELECT m.parent_id, l.depth + 1 FROM messages m \
                     JOIN lineage l ON m.id = l.id \
                     WHERE m.parent_id IS NOT NULL AND m.conversation_id = ?3 AND l.depth < 500 \
                 ) \
                 SELECT m.* FROM lineage l JOIN messages m ON m.id = l.id \
                 WHERE m.conversation_id = ?4 ORDER BY l.depth DESC",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![leaf, conversation_id, conversation_id, conversation_id], |row| {
                row_to_message(row, &mut att_map)
            })
            .map_err(db_err)?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row.map_err(db_err)?);
        }
        Ok(messages)
    }

    fn load_attachments_for_message(
        conn: &Connection,
        message_id: &str,
    ) -> Result<HashMap<String, Vec<AttachmentRecord>>, AppError> {
        let mut stmt = conn
            .prepare("SELECT * FROM attachments WHERE message_id = ?1 ORDER BY created_at ASC")
            .map_err(db_err)?;
        let rows = stmt.query_map(params![message_id], row_to_attachment).map_err(db_err)?;
        let mut map: HashMap<String, Vec<AttachmentRecord>> = HashMap::new();
        for r in rows {
            let rec = r.map_err(db_err)?;
            map.entry(rec.message_id.clone()).or_default().push(rec);
        }
        Ok(map)
    }

    fn load_attachments_for_conversation(
        conn: &Connection,
        conversation_id: &str,
    ) -> Result<HashMap<String, Vec<AttachmentRecord>>, AppError> {
        let mut stmt = conn
            .prepare(
                "SELECT a.* FROM attachments a JOIN messages m ON m.id = a.message_id \
                 WHERE m.conversation_id = ?1 ORDER BY a.created_at ASC",
            )
            .map_err(db_err)?;
        let rows = stmt.query_map(params![conversation_id], row_to_attachment).map_err(db_err)?;
        let mut map: HashMap<String, Vec<AttachmentRecord>> = HashMap::new();
        for r in rows {
            let rec = r.map_err(db_err)?;
            map.entry(rec.message_id.clone()).or_default().push(rec);
        }
        Ok(map)
    }
}

#[derive(Debug, Clone)]
pub struct SettingsRepo {
    db: Database,
    defaults: SettingsRecord,
}

impl SettingsRepo {
    pub fn new(db: Database, default_model: &str) -> Self {
        Self {
            db,
            defaults: SettingsRecord {
                default_model: default_model.to_string(),
                system_prompt: DEFAULT_SYSTEM_PROMPT.to_string(),
                temperature: 0.7,
                top_p: 0.9,
                top_k: 40,
                num_ctx: 8192,
                num_predict: -1,
                repeat_penalty: 1.1,
                think_default: true,
            },
        }
    }

    pub fn get_settings(&self) -> Result<SettingsRecord, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut stmt = conn.prepare("SELECT key, value FROM settings").map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(db_err)?;

        let mut map: HashMap<String, serde_json::Value> = HashMap::new();
        for row in rows {
            let (k, raw_json) = row.map_err(db_err)?;
            if let Ok(val) = serde_json::from_str(&raw_json) {
                map.insert(k, val);
            }
        }
        let d = &self.defaults;
        Ok(SettingsRecord {
            default_model: map
                .get("default_model")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| d.default_model.clone()),
            system_prompt: map
                .get("system_prompt")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| d.system_prompt.clone()),
            temperature: map.get("temperature").and_then(|v| v.as_f64()).unwrap_or(d.temperature),
            top_p: map.get("top_p").and_then(|v| v.as_f64()).unwrap_or(d.top_p),
            top_k: map.get("top_k").and_then(|v| v.as_i64()).unwrap_or(d.top_k),
            num_ctx: map.get("num_ctx").and_then(|v| v.as_i64()).unwrap_or(d.num_ctx),
            num_predict: map.get("num_predict").and_then(|v| v.as_i64()).unwrap_or(d.num_predict),
            repeat_penalty: map.get("repeat_penalty").and_then(|v| v.as_f64()).unwrap_or(d.repeat_penalty),
            think_default: map.get("think_default").and_then(|v| v.as_bool()).unwrap_or(d.think_default),
        })
    }

    pub fn update_settings(&self, patch: &SettingsUpdate) -> Result<SettingsRecord, AppError> {
        let now = utc_now_iso();
        let mut conn = self.db.open_connection().map_err(db_err)?;
        let tx = conn.transaction().map_err(db_err)?;
        let upsert = |key: &str, val: serde_json::Value| -> Result<(), AppError> {
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![key, val.to_string(), now],
            )
            .map_err(db_err)?;
            Ok(())
        };

        if let Some(ref v) = patch.default_model {
            upsert("default_model", serde_json::json!(v))?;
        }
        if let Some(ref v) = patch.system_prompt {
            upsert("system_prompt", serde_json::json!(v))?;
        }
        if let Some(v) = patch.temperature {
            upsert("temperature", serde_json::json!(v))?;
        }
        if let Some(v) = patch.top_p {
            upsert("top_p", serde_json::json!(v))?;
        }
        if let Some(v) = patch.top_k {
            upsert("top_k", serde_json::json!(v))?;
        }
        if let Some(v) = patch.num_ctx {
            upsert("num_ctx", serde_json::json!(v))?;
        }
        if let Some(v) = patch.num_predict {
            upsert("num_predict", serde_json::json!(v))?;
        }
        if let Some(v) = patch.repeat_penalty {
            upsert("repeat_penalty", serde_json::json!(v))?;
        }
        if let Some(v) = patch.think_default {
            upsert("think_default", serde_json::json!(v))?;
        }

        tx.commit().map_err(db_err)?;
        self.get_settings()
    }

    pub fn reset_settings(&self) -> Result<SettingsRecord, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.execute("DELETE FROM settings", []).map_err(db_err)?;
        self.get_settings()
    }
}
