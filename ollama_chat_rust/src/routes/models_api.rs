use std::net::SocketAddr;

use axum::{
    extract::{ConnectInfo, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    app::AppState,
    error::{ok_json, AppError},
    routes::{check_rate_limit, client_ip},
};

#[derive(Debug, Deserialize)]
pub struct RefreshQuery {
    #[serde(default)]
    pub refresh: Option<String>,
}

pub async fn get_health(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let status = state.ollama.health_check().await;
    Ok(ok_json(status))
}

pub async fn list_models(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    Query(query): Query<RefreshQuery>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let force_refresh = matches!(
        query.refresh.as_deref(),
        Some("1" | "true" | "yes")
    );
    let models = state
        .ollama
        .list_models(force_refresh)
        .await
        .map_err(|msg| AppError::ServiceUnavailable {
            code: "OLLAMA_UNREACHABLE",
            message: msg,
        })?;
    let settings = state.settings_repo.get_settings()?;
    let default_model = if settings.default_model.is_empty() {
        state.config.default_model.clone()
    } else {
        settings.default_model
    };
    Ok(ok_json(json!({
        "models": models,
        "default_model": default_model,
        "ollama_base_url": state.config.ollama_base_url,
    })))
}
