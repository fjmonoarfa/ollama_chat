use std::net::SocketAddr;

use axum::{
    body::Bytes,
    extract::{ConnectInfo, State},
    http::HeaderMap,
    Json,
};
use serde_json::{json, Value};

use crate::{
    app::AppState,
    error::{ok_json, AppError},
    models::SettingsUpdate,
    routes::{auth_api::require_auth_user, check_rate_limit, client_ip, parse_json_body},
};

pub async fn get_settings(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let _user = require_auth_user(&state, &headers)?;
    let settings = state.settings_repo.get_settings()?;
    Ok(ok_json(json!({
        "settings": settings,
        "ollama_base_url": state.config.ollama_base_url,
    })))
}

pub async fn update_settings(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let _user = require_auth_user(&state, &headers)?;
    let mut parsed: SettingsUpdate = parse_json_body(&body)?;
    parsed.validate().map_err(AppError::validation)?;
    let updated = state.settings_repo.update_settings(&parsed)?;
    Ok(ok_json(json!({ "settings": updated })))
}

pub async fn reset_settings(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let _user = require_auth_user(&state, &headers)?;
    let reset = state.settings_repo.reset_settings()?;
    Ok(ok_json(json!({ "settings": reset })))
}
