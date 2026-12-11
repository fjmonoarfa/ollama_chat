use std::net::SocketAddr;

use axum::{
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, HeaderValue},
    response::{Html, IntoResponse, Response},
};

use crate::{
    app::AppState,
    error::AppError,
    routes::{check_rate_limit, client_ip},
    security::csrf::{
        build_set_cookie_header, extract_session_from_headers, generate_token, SessionPayload,
    },
};

const INDEX_HTML_TEMPLATE: &str = include_str!("../../templates/index.html");

fn html_escape_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            other => out.push(other),
        }
    }
    out
}

pub async fn index(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let ip = client_ip(connect_info.as_ref());
    check_rate_limit(&state, &ip, "api")?;

    let settings = state.settings_repo.get_settings()?;
    let default_model = if settings.default_model.is_empty() {
        state.config.default_model.as_str()
    } else {
        settings.default_model.as_str()
    };

    let (token, set_cookie) = match extract_session_from_headers(&headers, &state.config.session_secret) {
        Some(existing) => (existing.csrf, None),
        None => {
            let fresh = SessionPayload {
                csrf: generate_token(),
                uid: None,
            };
            let cookie = build_set_cookie_header(
                &state.config.session_secret,
                &fresh,
                state.config.session_cookie_secure,
                state.config.oidc.enabled,
            );
            (fresh.csrf, Some(cookie))
        }
    };

    let rendered = INDEX_HTML_TEMPLATE
        .replace("{{ csrf_token }}", &html_escape_attr(&token))
        .replace("{{ ollama_base_url }}", &html_escape_attr(&state.config.ollama_base_url))
        .replace("{{ default_model }}", &html_escape_attr(default_model));

    let mut resp = Html(rendered).into_response();
    if let Some(cookie_val) = set_cookie {
        if let Ok(hv) = HeaderValue::from_str(&cookie_val) {
            resp.headers_mut().insert(header::SET_COOKIE, hv);
        }
    }
    Ok(resp)
}
