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
    models::{DbConnectionCreate, DbConnectionUpdate},
    routes::{auth_api::require_auth_user, check_rate_limit, client_ip, parse_json_body},
    services::db_tool_exec::test_db_connection,
};

pub async fn list_connections(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let connections = state.conn_repo.list_for_user(&user.id)?;
    Ok(ok_json(json!({ "connections": connections })))
}

pub async fn create_connection(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>), AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let mut parsed: DbConnectionCreate = parse_json_body(&body)?;
    parsed.validate().map_err(AppError::validation)?;

    let created = state.conn_repo.create(&user.id, &parsed)?;
    Ok(ok_created(json!({ "connection": created })))
}

pub async fn update_connection(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(conn_id): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let parsed: DbConnectionUpdate = parse_json_body(&body)?;
    let updated = state
        .conn_repo
        .update(&user.id, &conn_id, &parsed)?
        .ok_or_else(|| AppError::not_found("Koneksi database tidak ditemukan."))?;
    Ok(ok_json(json!({ "connection": updated })))
}

pub async fn test_connection(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(conn_id): Path<String>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let secret = state
        .conn_repo
        .get_secret_by_id(&user.id, &conn_id)?
        .ok_or_else(|| AppError::not_found("Koneksi database tidak ditemukan."))?;

    match test_db_connection(&secret).await {
        Ok(message) => Ok(ok_json(json!({ "connected": true, "message": message }))),
        Err(err_msg) => Ok(ok_json(json!({ "connected": false, "message": err_msg }))),
    }
}

pub async fn delete_connection(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(conn_id): Path<String>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    let deleted = state.conn_repo.delete(&user.id, &conn_id)?;
    if !deleted {
        return Err(AppError::not_found("Koneksi database tidak ditemukan."));
    }
    Ok(ok_json(json!({ "deleted": true, "id": conn_id })))
}
