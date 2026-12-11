use axum::{
    extract::Request,
    http::{header, HeaderValue},
    middleware::Next,
    response::Response,
};

const STRICT_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; frame-src 'none'; media-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

pub async fn security_headers_middleware(req: Request, next: Next) -> Response {
    let is_static = req.uri().path().starts_with("/static/");
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();

    headers.entry(header::CONTENT_SECURITY_POLICY).or_insert_with(|| HeaderValue::from_static(STRICT_CSP));
    headers.entry(header::X_CONTENT_TYPE_OPTIONS).or_insert_with(|| HeaderValue::from_static("nosniff"));
    headers.entry(header::X_FRAME_OPTIONS).or_insert_with(|| HeaderValue::from_static("DENY"));
    headers.entry(header::REFERRER_POLICY).or_insert_with(|| HeaderValue::from_static("no-referrer"));
    headers.entry("cross-origin-resource-policy").or_insert_with(|| HeaderValue::from_static("same-origin"));
    headers
        .entry("permissions-policy")
        .or_insert_with(|| HeaderValue::from_static("camera=(), microphone=(), geolocation=()"));

    if !is_static {
        headers.entry(header::CACHE_CONTROL).or_insert_with(|| HeaderValue::from_static("no-store"));
    }
    resp
}
