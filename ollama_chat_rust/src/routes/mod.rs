pub mod attachments_api;
pub mod auth_api;
pub mod chat_api;
pub mod conversations_api;
pub mod db_connections_api;
pub mod models_api;
pub mod notebook_api;
pub mod pages;
pub mod settings_api;

use std::net::SocketAddr;

use axum::{body::Bytes, extract::ConnectInfo};
use serde::de::DeserializeOwned;

use crate::{app::AppState, error::AppError};

pub fn client_ip(connect_info: Option<&ConnectInfo<SocketAddr>>) -> String {
    connect_info
        .map(|ci| ci.0.ip().to_string())
        .unwrap_or_else(|| "127.0.0.1".into())
}

pub fn check_rate_limit(state: &AppState, ip: &str, bucket: &str) -> Result<(), AppError> {
    let limit = if bucket == "chat" {
        state.config.rate_limit_chat_per_min
    } else {
        state.config.rate_limit_api_per_min
    };
    state
        .rate_limiter
        .check(ip, bucket, limit, 60)
        .map_err(|retry_after| AppError::TooManyRequests {
            code: "RATE_LIMITED",
            message: "Terlalu banyak permintaan dalam waktu singkat. Coba lagi sebentar lagi.".into(),
            retry_after,
        })
}

pub fn parse_json_body<T: DeserializeOwned>(body: &Bytes) -> Result<T, AppError> {
    serde_json::from_slice::<T>(body).map_err(|err| AppError::BadRequest {
        code: "VALIDATION_ERROR",
        message: format!("Data permintaan JSON tidak valid: {err}"),
    })
}
