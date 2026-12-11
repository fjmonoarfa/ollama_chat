use std::net::SocketAddr;

use axum::{
    extract::{ConnectInfo, Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine};

use crate::{
    app::AppState,
    error::AppError,
    routes::{auth_api::require_auth_user, check_rate_limit, client_ip},
};

fn is_valid_hex_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_allowed_image_mime(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp")
}

pub async fn get_attachment(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(attachment_id): Path<String>,
) -> Result<Response, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    if !is_valid_hex_id(&attachment_id) {
        return Err(AppError::not_found("Lampiran tidak ditemukan."));
    }

    let record = state
        .msg_repo
        .get_attachment_for_user(&user.id, &attachment_id)?
        .filter(|r| r.kind == "image" && is_allowed_image_mime(&r.mime_type))
        .ok_or_else(|| AppError::not_found("Lampiran tidak ditemukan."))?;

    let raw = BASE64_STANDARD
        .decode(&record.data_base64)
        .map_err(|_| AppError::internal("Data lampiran rusak."))?;

    let mut resp = (StatusCode::OK, raw).into_response();
    if let Ok(ct) = HeaderValue::from_str(&record.mime_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    resp.headers_mut()
        .insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("inline"));
    Ok(resp)
}
