use std::{convert::Infallible, net::SocketAddr};

use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, HeaderValue},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    Json,
};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_stream::{wrappers::ReceiverStream, StreamExt};

use crate::{
    app::AppState,
    error::{ok_json, AppError},
    models::{ChatStreamRequest, EditMessageRequest, RegenerateRequest, StopStreamRequest},
    routes::{auth_api::require_auth_user, check_rate_limit, client_ip, parse_json_body},
    security::rate_limit::StreamSlotGuard,
    services::chat_service::SseFrame,
};

fn acquire_stream_slot(state: &AppState, ip: &str) -> Result<StreamSlotGuard, AppError> {
    state
        .rate_limiter
        .try_acquire_stream(ip, state.config.max_concurrent_streams)
        .ok_or_else(|| AppError::TooManyRequests {
            code: "TOO_MANY_STREAMS",
            message: "Batas obrolan streaming bersamaan tercapai. Hentikan atau tunggu respons lain selesai.".into(),
            retry_after: 5,
        })
}

fn sse_response(rx: mpsc::Receiver<SseFrame>) -> Response {
    let stream = ReceiverStream::new(rx).map(|frame| {
        let data = serde_json::to_string(&frame.data).unwrap_or_else(|_| "{}".into());
        Ok::<Event, Infallible>(Event::default().event(frame.event).data(data))
    });

    let mut resp = Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response();
    resp.headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    resp
}

pub async fn stream_chat(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let ip = client_ip(connect_info.as_ref());
    check_rate_limit(&state, &ip, "chat")?;
    let user = require_auth_user(&state, &headers)?;
    let mut parsed: ChatStreamRequest = parse_json_body(&body)?;
    parsed.validate().map_err(AppError::validation)?;

    let slot_guard = acquire_stream_slot(&state, &ip)?;
    let rx = state.chat_service.start_new_turn(&user.id, parsed, slot_guard).await?;
    Ok(sse_response(rx))
}

pub async fn stop_chat_stream(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    let ip = client_ip(connect_info.as_ref());
    check_rate_limit(&state, &ip, "api")?;
    let _user = require_auth_user(&state, &headers)?;
    let parsed: StopStreamRequest = parse_json_body(&body)?;
    let cancelled = state.chat_service.stop_stream(&parsed.stream_id);
    Ok(ok_json(json!({ "cancelled": cancelled, "stream_id": parsed.stream_id })))
}

pub async fn edit_message(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    body: Bytes,
) -> Result<Response, AppError> {
    let ip = client_ip(connect_info.as_ref());
    check_rate_limit(&state, &ip, "chat")?;
    let user = require_auth_user(&state, &headers)?;
    let mut parsed: EditMessageRequest = parse_json_body(&body)?;
    parsed.validate().map_err(AppError::validation)?;

    let slot_guard = acquire_stream_slot(&state, &ip)?;
    let rx = state
        .chat_service
        .start_edit_message(&user.id, &message_id, parsed, slot_guard)
        .await?;
    Ok(sse_response(rx))
}

pub async fn regenerate_message(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(conversation_id): Path<String>,
    body: Bytes,
) -> Result<Response, AppError> {
    let ip = client_ip(connect_info.as_ref());
    check_rate_limit(&state, &ip, "chat")?;
    let user = require_auth_user(&state, &headers)?;
    let mut parsed: RegenerateRequest = parse_json_body(&body)?;
    parsed.validate().map_err(AppError::validation)?;

    let slot_guard = acquire_stream_slot(&state, &ip)?;
    let rx = state
        .chat_service
        .start_regenerate(&user.id, &conversation_id, parsed, slot_guard)
        .await?;
    Ok(sse_response(rx))
}
