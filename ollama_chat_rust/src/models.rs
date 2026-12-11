use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn validate_model_name(raw: &str) -> Result<String, String> {
    let cleaned = raw.trim();
    if cleaned.is_empty() || cleaned.len() > 180 {
        return Err("Nama model Ollama tidak valid.".into());
    }
    let ok = cleaned
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '-'));
    if !ok {
        return Err("Nama model Ollama tidak valid.".into());
    }
    Ok(cleaned.to_string())
}

pub fn validate_username(raw: &str) -> Result<String, String> {
    let cleaned = raw.trim().to_ascii_lowercase();
    if cleaned.len() < 2 || cleaned.len() > 64 {
        return Err("Username harus 2 hingga 64 karakter.".into());
    }
    let ok = cleaned
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if !ok {
        return Err("Username hanya boleh huruf kecil, angka, titik, garis bawah, atau tanda hubung.".into());
    }
    Ok(cleaned)
}

#[derive(Debug, Clone, Serialize)]
pub struct UserView {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub auth_provider: String,
    pub role: String,
    pub is_active: bool,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct UserRecord {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub password_hash: String,
    pub auth_provider: String,
    pub role: String,
    pub is_active: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl UserRecord {
    pub fn to_view(&self) -> UserView {
        UserView {
            id: self.id.clone(),
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            email: self.email.clone(),
            auth_provider: self.auth_provider.clone(),
            role: self.role.clone(),
            is_active: self.is_active,
            created_at: self.created_at.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AttachmentView {
    pub id: String,
    pub message_id: String,
    pub name: String,
    pub kind: String,
    pub mime_type: String,
    pub size_bytes: usize,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AttachmentRecord {
    pub id: String,
    pub message_id: String,
    pub name: String,
    pub kind: String,
    pub mime_type: String,
    pub size_bytes: usize,
    pub text_content: String,
    pub data_base64: String,
    pub created_at: String,
}

impl AttachmentRecord {
    pub fn to_view(&self) -> AttachmentView {
        AttachmentView {
            id: self.id.clone(),
            message_id: self.message_id.clone(),
            name: self.name.clone(),
            kind: self.kind.clone(),
            mime_type: self.mime_type.clone(),
            size_bytes: self.size_bytes,
            created_at: self.created_at.clone(),
            preview_url: if self.kind == "image" && !self.data_base64.is_empty() {
                Some(format!("/api/attachments/{}", self.id))
            } else {
                None
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationRecord {
    pub id: String,
    pub user_id: Option<String>,
    pub title: String,
    pub model: String,
    pub system_prompt: String,
    pub pinned: bool,
    pub active_leaf_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct MessageRecord {
    pub id: String,
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub role: String,
    pub content: String,
    pub thinking: String,
    pub thinking_duration_ms: i64,
    pub tool_events_json: String,
    pub model: Option<String>,
    pub status: String,
    pub error_message: Option<String>,
    pub prompt_tokens: Option<i64>,
    pub eval_tokens: Option<i64>,
    pub eval_duration_ms: Option<i64>,
    pub created_at: String,
    pub attachments: Vec<AttachmentRecord>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageView {
    pub id: String,
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub role: String,
    pub content: String,
    pub thinking: String,
    pub thinking_duration_ms: i64,
    pub tool_events: Vec<Value>,
    pub model: Option<String>,
    pub status: String,
    pub error_message: Option<String>,
    pub prompt_tokens: Option<i64>,
    pub eval_tokens: Option<i64>,
    pub eval_duration_ms: Option<i64>,
    pub tokens_per_sec: Option<f64>,
    pub created_at: String,
    pub attachments: Vec<AttachmentView>,
}

impl MessageRecord {
    pub fn to_view(&self) -> MessageView {
        let tokens_per_sec = match (self.eval_tokens, self.eval_duration_ms) {
            (Some(t), Some(ms)) if t > 0 && ms > 0 => {
                Some(((t as f64 / (ms as f64 / 1000.0)) * 100.0).round() / 100.0)
            }
            _ => None,
        };
        let tool_events: Vec<Value> = serde_json::from_str(&self.tool_events_json).unwrap_or_default();
        MessageView {
            id: self.id.clone(),
            conversation_id: self.conversation_id.clone(),
            parent_id: self.parent_id.clone(),
            role: self.role.clone(),
            content: self.content.clone(),
            thinking: self.thinking.clone(),
            thinking_duration_ms: self.thinking_duration_ms,
            tool_events,
            model: self.model.clone(),
            status: self.status.clone(),
            error_message: self.error_message.clone(),
            prompt_tokens: self.prompt_tokens,
            eval_tokens: self.eval_tokens,
            eval_duration_ms: self.eval_duration_ms,
            tokens_per_sec,
            created_at: self.created_at.clone(),
            attachments: self.attachments.iter().map(AttachmentRecord::to_view).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsRecord {
    pub default_model: String,
    pub system_prompt: String,
    pub temperature: f64,
    pub top_p: f64,
    pub top_k: i64,
    pub num_ctx: i64,
    pub num_predict: i64,
    pub repeat_penalty: f64,
    pub think_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub name: String,
    pub display_name: String,
    pub subtitle: String,
    pub size_bytes: u64,
    pub size_label: String,
    pub parameter_size: String,
    pub quantization_level: String,
    pub family: String,
    pub context_length: u64,
    pub capabilities: Vec<String>,
    pub supports_thinking: bool,
    pub supports_vision: bool,
    pub supports_tools: bool,
    pub is_loaded: bool,
    pub featured: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthStatus {
    pub connected: bool,
    pub base_url: String,
    pub version: Option<String>,
    pub latency_ms: Option<u64>,
    pub running_models: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OllamaChunk {
    pub content: String,
    pub thinking: String,
    pub tool_calls: Vec<Value>,
    pub done: bool,
    pub prompt_tokens: Option<i64>,
    pub eval_tokens: Option<i64>,
    pub eval_duration_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotebookSourceView {
    pub id: String,
    pub title: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: usize,
    pub char_count: usize,
    pub chunk_count: usize,
    pub enabled: bool,
    pub preview_text: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotebookChunkHit {
    pub source_id: String,
    pub filename: String,
    pub chunk_index: i64,
    pub content: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DbConnectionView {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub host: String,
    pub port: u16,
    pub database_name: String,
    pub username: String,
    pub access_mode: String,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct DbConnectionSecret {
    pub view: DbConnectionView,
    pub password: String,
}

// --- Request DTOs ---

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateUserRequest {
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub email: String,
    pub password: String,
    #[serde(default = "default_user_role")]
    pub role: String,
}

fn default_user_role() -> String {
    "user".into()
}

impl CreateUserRequest {
    pub fn validate(&mut self) -> Result<(), String> {
        self.username = validate_username(&self.username)?;
        self.display_name = self.display_name.trim().to_string();
        if self.display_name.is_empty() || self.display_name.len() > 100 {
            return Err("Nama tampilan harus 1 hingga 100 karakter.".into());
        }
        if self.password.len() < 6 || self.password.len() > 200 {
            return Err("Password minimal 6 karakter.".into());
        }
        if self.role != "admin" && self.role != "user" {
            return Err("Role harus 'admin' atau 'user'.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateUserRequest {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub is_active: Option<bool>,
    #[serde(default)]
    pub password: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentInput {
    pub name: String,
    pub kind: String,
    #[serde(default = "default_text_mime")]
    pub mime_type: String,
    #[serde(default)]
    pub text_content: Option<String>,
    #[serde(default)]
    pub data_base64: Option<String>,
}

fn default_text_mime() -> String {
    "text/plain".into()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EphemeralHistoryTurn {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolOptionsInput {
    #[serde(default)]
    pub notebook: bool,
    #[serde(default)]
    pub database: bool,
    #[serde(default)]
    pub internet: bool,
    #[serde(default)]
    pub lan: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatStreamRequest {
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub model: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub think: Option<bool>,
    #[serde(default)]
    pub temporary: bool,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentInput>,
    #[serde(default)]
    pub ephemeral_history: Vec<EphemeralHistoryTurn>,
    #[serde(default)]
    pub tools: ToolOptionsInput,
}

impl ChatStreamRequest {
    pub fn validate(&mut self) -> Result<(), String> {
        self.model = validate_model_name(&self.model)?;
        if self.content.len() > 60_000 {
            return Err("Pesan melebihi batas 60.000 karakter.".into());
        }
        if self.content.trim().is_empty() && self.attachments.is_empty() {
            return Err("Pesan tidak boleh kosong tanpa lampiran.".into());
        }
        if self.attachments.len() > 5 {
            return Err("Maksimal 5 lampiran per pesan.".into());
        }
        if self.ephemeral_history.len() > 60 {
            return Err("Riwayat sementara melebihi batas 60 pesan.".into());
        }
        for turn in &self.ephemeral_history {
            if turn.role != "user" && turn.role != "assistant" {
                return Err("Peran riwayat sementara tidak valid.".into());
            }
            if turn.content.trim().is_empty() || turn.content.len() > 60_000 {
                return Err("Isi riwayat sementara tidak valid.".into());
            }
        }
        if let Some(ref sp) = self.system_prompt {
            if sp.len() > 12_000 {
                return Err("System prompt melebihi batas 12.000 karakter.".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditMessageRequest {
    pub content: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub think: Option<bool>,
    #[serde(default)]
    pub tools: ToolOptionsInput,
}

impl EditMessageRequest {
    pub fn validate(&mut self) -> Result<(), String> {
        let cleaned = self.content.trim().to_string();
        if cleaned.is_empty() || cleaned.len() > 60_000 {
            return Err("Isi pesan harus 1 hingga 60.000 karakter.".into());
        }
        self.content = cleaned;
        if let Some(ref m) = self.model {
            self.model = Some(validate_model_name(m)?);
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegenerateRequest {
    pub message_id: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub think: Option<bool>,
    #[serde(default)]
    pub tools: ToolOptionsInput,
}

impl RegenerateRequest {
    pub fn validate(&mut self) -> Result<(), String> {
        if self.message_id.trim().is_empty() || self.message_id.len() > 64 {
            return Err("ID pesan tidak valid.".into());
        }
        if let Some(ref m) = self.model {
            self.model = Some(validate_model_name(m)?);
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopStreamRequest {
    pub stream_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversationCreate {
    #[serde(default = "default_title")]
    pub title: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub system_prompt: String,
}

fn default_title() -> String {
    "Obrolan Baru".into()
}

impl ConversationCreate {
    pub fn validate(&mut self) -> Result<(), String> {
        let cleaned: String = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if cleaned.is_empty() || cleaned.len() > 160 {
            return Err("Judul obrolan harus 1 hingga 160 karakter.".into());
        }
        self.title = cleaned;
        if let Some(ref m) = self.model {
            self.model = Some(validate_model_name(m)?);
        }
        if self.system_prompt.len() > 12_000 {
            return Err("System prompt melebihi batas.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversationUpdate {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub active_leaf_id: Option<String>,
}

impl ConversationUpdate {
    pub fn validate(&mut self) -> Result<(), String> {
        if let Some(ref raw) = self.title {
            let cleaned: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            if cleaned.is_empty() || cleaned.len() > 160 {
                return Err("Judul obrolan tidak boleh kosong atau lebih dari 160 karakter.".into());
            }
            self.title = Some(cleaned);
        }
        if let Some(ref m) = self.model {
            self.model = Some(validate_model_name(m)?);
        }
        if let Some(ref sp) = self.system_prompt {
            if sp.len() > 12_000 {
                return Err("System prompt melebihi batas.".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsUpdate {
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub top_p: Option<f64>,
    #[serde(default)]
    pub top_k: Option<i64>,
    #[serde(default)]
    pub num_ctx: Option<i64>,
    #[serde(default)]
    pub num_predict: Option<i64>,
    #[serde(default)]
    pub repeat_penalty: Option<f64>,
    #[serde(default)]
    pub think_default: Option<bool>,
}

impl SettingsUpdate {
    pub fn validate(&mut self) -> Result<(), String> {
        if let Some(ref m) = self.default_model {
            self.default_model = Some(validate_model_name(m)?);
        }
        if let Some(ref sp) = self.system_prompt {
            if sp.len() > 12_000 {
                return Err("System prompt melebihi batas 12.000 karakter.".into());
            }
        }
        if let Some(v) = self.temperature {
            if !(0.0..=2.0).contains(&v) {
                return Err("Temperature harus antara 0.0 dan 2.0.".into());
            }
        }
        if let Some(v) = self.top_p {
            if !(0.05..=1.0).contains(&v) {
                return Err("Top-P harus antara 0.05 dan 1.0.".into());
            }
        }
        if let Some(v) = self.top_k {
            if !(1..=200).contains(&v) {
                return Err("Top-K harus antara 1 dan 200.".into());
            }
        }
        if let Some(v) = self.num_ctx {
            if !(512..=131072).contains(&v) {
                return Err("num_ctx harus antara 512 dan 131072.".into());
            }
        }
        if let Some(v) = self.num_predict {
            if !(-1..=32768).contains(&v) {
                return Err("num_predict harus antara -1 dan 32768.".into());
            }
        }
        if let Some(v) = self.repeat_penalty {
            if !(0.5..=2.0).contains(&v) {
                return Err("Repeat penalty harus antara 0.5 dan 2.0.".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotebookUploadRequest {
    pub filename: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default = "default_text_mime")]
    pub mime_type: String,
    #[serde(default)]
    pub text_content: Option<String>,
    #[serde(default)]
    pub data_base64: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotebookToggleRequest {
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DbConnectionCreate {
    pub name: String,
    pub driver: String,
    pub host: String,
    pub port: u16,
    pub database_name: String,
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_access_mode")]
    pub access_mode: String,
}

fn default_access_mode() -> String {
    "read_only".into()
}

impl DbConnectionCreate {
    pub fn validate(&mut self) -> Result<(), String> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() || self.name.len() > 80 {
            return Err("Nama koneksi database harus 1 hingga 80 karakter.".into());
        }
        self.driver = self.driver.trim().to_ascii_lowercase();
        if self.driver != "mysql" && self.driver != "postgres" {
            return Err("Driver database harus 'mysql' atau 'postgres'.".into());
        }
        self.host = self.host.trim().to_string();
        if self.host.is_empty() || self.host.len() > 255 || self.host.contains(char::is_whitespace) {
            return Err("Host database tidak valid.".into());
        }
        if self.port == 0 {
            return Err("Port database tidak valid.".into());
        }
        self.database_name = self.database_name.trim().to_string();
        if self.database_name.is_empty() || self.database_name.len() > 120 {
            return Err("Nama database tidak valid.".into());
        }
        self.username = self.username.trim().to_string();
        if self.username.is_empty() || self.username.len() > 120 {
            return Err("Username database tidak valid.".into());
        }
        if self.access_mode != "read_only" && self.access_mode != "read_write" {
            return Err("Mode akses database harus 'read_only' atau 'read_write'.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DbConnectionUpdate {
    #[serde(default)]
    pub access_mode: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}
