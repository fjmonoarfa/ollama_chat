use std::net::SocketAddr;

use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};

use crate::{
    app::AppState,
    error::{ok_created, ok_json, AppError},
    models::{NotebookToggleRequest, NotebookUploadRequest},
    routes::{auth_api::require_auth_user, check_rate_limit, client_ip, parse_json_body},
    services::notebook_service::ingest_notebook_upload,
};

pub async fn list_sources(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let sources = state.notebook_repo.list_sources(&user.id)?;
    Ok(ok_json(json!({ "sources": sources })))
}

pub async fn upload_source(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>), AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let parsed: NotebookUploadRequest = parse_json_body(&body)?;
    let repo = state.notebook_repo.clone();
    let uid = user.id.clone();

    // PDF/DOCX extraction can be CPU-bound; run on blocking pool
    let created = tokio::task::spawn_blocking(move || ingest_notebook_upload(&repo, &uid, &parsed))
        .await
        .map_err(|_| AppError::internal("Gagal memproses dokumen Notebook."))??;

    Ok(ok_created(json!({ "source": created })))
}

pub async fn get_source_detail(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(source_id): Path<String>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let source = state
        .notebook_repo
        .get_source(&user.id, &source_id)?
        .ok_or_else(|| AppError::not_found("Sumber dokumen tidak ditemukan."))?;
    let chunks = state.notebook_repo.get_source_chunks(&user.id, &source_id)?;
    Ok(ok_json(json!({ "source": source, "chunks": chunks })))
}

pub async fn toggle_source(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(source_id): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let parsed: NotebookToggleRequest = parse_json_body(&body)?;
    let updated = state
        .notebook_repo
        .toggle_source(&user.id, &source_id, parsed.enabled)?
        .ok_or_else(|| AppError::not_found("Sumber dokumen tidak ditemukan."))?;
    Ok(ok_json(json!({ "source": updated })))
}

pub async fn delete_source(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(source_id): Path<String>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let deleted = state.notebook_repo.delete_source(&user.id, &source_id)?;
    if !deleted {
        return Err(AppError::not_found("Sumber dokumen tidak ditemukan."));
    }
    Ok(ok_json(json!({ "deleted": true, "id": source_id })))
}
