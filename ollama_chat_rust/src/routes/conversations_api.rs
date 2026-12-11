use std::net::SocketAddr;

use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    app::AppState,
    error::{ok_created, ok_json, AppError},
    models::{ConversationCreate, ConversationUpdate, MessageRecord},
    routes::{auth_api::require_auth_user, check_rate_limit, client_ip, parse_json_body},
    services::export_service::{export_json, export_markdown},
};

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: String,
}

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    #[serde(default)]
    pub format: Option<String>,
}

fn safe_download_filename(title: &str, ext: &str) -> String {
    let replaced: String = title
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = replaced.trim_matches(|c| c == '.' || c == '_');
    let slug: String = if trimmed.is_empty() {
        "obrolan".into()
    } else {
        trimmed.chars().take(60).collect()
    };
    format!("{slug}.{ext}")
}

pub async fn list_conversations(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let trimmed: String = query.q.trim().chars().take(200).collect();
    let q_opt = if trimmed.is_empty() { None } else { Some(trimmed.as_str()) };
    let items = state.conv_repo.list_for_user(&user.id, q_opt, 200)?;
    Ok(ok_json(json!({ "conversations": items })))
}

pub async fn create_conversation(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>), AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let mut parsed: ConversationCreate = parse_json_body(&body)?;
    parsed.validate().map_err(AppError::validation)?;

    let settings = state.settings_repo.get_settings()?;
    let model = parsed
        .model
        .as_deref()
        .filter(|m| !m.is_empty())
        .unwrap_or(if settings.default_model.is_empty() {
            &state.config.default_model
        } else {
            &settings.default_model
        });
    let created = state
        .conv_repo
        .create(&user.id, &parsed.title, model, &parsed.system_prompt)?;
    Ok(ok_created(json!({ "conversation": created })))
}

pub async fn clear_all_conversations(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let deleted = state.conv_repo.delete_all_for_user(&user.id)?;
    Ok(ok_json(json!({ "deleted": deleted })))
}

pub async fn get_conversation(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let conversation = state
        .conv_repo
        .get_for_user(&user.id, &conversation_id)?
        .ok_or_else(|| AppError::not_found("Obrolan tidak ditemukan."))?;
    let tree = state.msg_repo.get_conversation_tree(&conversation_id)?;
    let views: Vec<_> = tree.iter().map(MessageRecord::to_view).collect();
    Ok(ok_json(json!({
        "conversation": conversation,
        "messages": views,
    })))
}

pub async fn update_conversation(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let mut parsed: ConversationUpdate = parse_json_body(&body)?;
    parsed.validate().map_err(AppError::validation)?;

    let updated = state
        .conv_repo
        .update_for_user(&user.id, &conversation_id, &parsed)?
        .ok_or_else(|| AppError::not_found("Obrolan tidak ditemukan."))?;
    Ok(ok_json(json!({ "conversation": updated })))
}

pub async fn delete_conversation(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let deleted = state.conv_repo.delete_for_user(&user.id, &conversation_id)?;
    if !deleted {
        return Err(AppError::not_found("Obrolan tidak ditemukan."));
    }
    Ok(ok_json(json!({ "deleted": true, "id": conversation_id })))
}

pub async fn export_conversation(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
    Query(query): Query<ExportQuery>,
) -> Result<Response, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let fmt = query
        .format
        .as_deref()
        .unwrap_or("md")
        .trim()
        .to_ascii_lowercase();
    if fmt != "md" && fmt != "json" {
        return Err(AppError::BadRequest {
            code: "INVALID_FORMAT",
            message: "Format ekspor harus 'md' atau 'json'.".into(),
        });
    }

    let conversation = state
        .conv_repo
        .get_for_user(&user.id, &conversation_id)?
        .ok_or_else(|| AppError::not_found("Obrolan tidak ditemukan."))?;
    let path = match conversation.active_leaf_id.as_deref() {
        Some(leaf) => state.msg_repo.get_linear_path(&conversation_id, Some(leaf))?,
        None => state.msg_repo.get_conversation_tree(&conversation_id)?,
    };

    let (body, filename, content_type) = if fmt == "json" {
        (
            export_json(&conversation, &path),
            safe_download_filename(&conversation.title, "json"),
            "application/json; charset=utf-8",
        )
    } else {
        (
            export_markdown(&conversation, &path),
            safe_download_filename(&conversation.title, "md"),
            "text/markdown; charset=utf-8",
        )
    };

    let mut resp = (StatusCode::OK, body).into_response();
    if let Ok(ct) = HeaderValue::from_str(content_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, cd);
    }
    Ok(resp)
}
