use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

#[derive(Debug)]
pub enum AppError {
    BadRequest { code: &'static str, message: String },
    Unauthorized { message: String },
    Forbidden { code: &'static str, message: String },
    NotFound { message: String },
    TooManyRequests { code: &'static str, message: String, retry_after: u64 },
    ServiceUnavailable { code: &'static str, message: String },
    Internal { message: String },
}

impl AppError {
    pub fn validation(message: impl Into<String>) -> Self {
        Self::BadRequest {
            code: "VALIDATION_ERROR",
            message: message.into(),
        }
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::Unauthorized {
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound {
            message: message.into(),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal {
            message: message.into(),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            Self::BadRequest { code, message } => (
                StatusCode::BAD_REQUEST,
                Json(json!({ "success": false, "error": message, "code": code })),
            )
                .into_response(),
            Self::Unauthorized { message } => (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "success": false, "error": message, "code": "UNAUTHORIZED" })),
            )
                .into_response(),
            Self::Forbidden { code, message } => (
                StatusCode::FORBIDDEN,
                Json(json!({ "success": false, "error": message, "code": code })),
            )
                .into_response(),
            Self::NotFound { message } => (
                StatusCode::NOT_FOUND,
                Json(json!({ "success": false, "error": message, "code": "NOT_FOUND" })),
            )
                .into_response(),
            Self::TooManyRequests {
                code,
                message,
                retry_after,
            } => {
                let mut resp = (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({ "success": false, "error": message, "code": code })),
                )
                    .into_response();
                if let Ok(val) = retry_after.to_string().parse() {
                    resp.headers_mut().insert("Retry-After", val);
                }
                resp
            }
            Self::ServiceUnavailable { code, message } => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "success": false, "error": message, "code": code })),
            )
                .into_response(),
            Self::Internal { message } => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "success": false, "error": message, "code": "INTERNAL_ERROR" })),
            )
                .into_response(),
        }
    }
}

pub fn ok_json<T: serde::Serialize>(data: T) -> Json<serde_json::Value> {
    Json(json!({ "success": true, "data": data }))
}

pub fn ok_created<T: serde::Serialize>(data: T) -> (StatusCode, Json<serde_json::Value>) {
    (StatusCode::CREATED, Json(json!({ "success": true, "data": data })))
}
