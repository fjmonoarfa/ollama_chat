use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, Method},
    middleware::Next,
    response::Response,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use url::Url;

use crate::{app::AppState, error::AppError};

type HmacSha256 = Hmac<Sha256>;

pub const SESSION_COOKIE_NAME: &str = "oc_session";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionPayload {
    pub csrf: String,
    #[serde(default)]
    pub uid: Option<String>,
}

pub fn generate_token() -> String {
    let mut buf = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn sign_session_payload(secret: &[u8], payload: &SessionPayload) -> String {
    let json = serde_json::to_vec(payload).expect("SessionPayload serializes cleanly");
    let encoded = URL_SAFE_NO_PAD.encode(json);
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(encoded.as_bytes());
    let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    format!("{encoded}.{sig}")
}

pub fn verify_session_cookie(secret: &[u8], cookie_val: &str) -> Option<SessionPayload> {
    let (encoded, provided_sig) = cookie_val.split_once('.')?;
    if encoded.is_empty() || provided_sig.is_empty() {
        return None;
    }
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(encoded.as_bytes());
    let expected_sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    if !bool::from(expected_sig.as_bytes().ct_eq(provided_sig.as_bytes())) {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    let payload: SessionPayload = serde_json::from_slice(&decoded).ok()?;
    if payload.csrf.len() < 32 {
        return None;
    }
    Some(payload)
}

pub fn extract_session_from_headers(headers: &HeaderMap, secret: &[u8]) -> Option<SessionPayload> {
    let cookie_header = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((name, value)) = trimmed.split_once('=') {
            if name.trim() == SESSION_COOKIE_NAME {
                return verify_session_cookie(secret, value.trim());
            }
        }
    }
    None
}

pub fn build_set_cookie_header(secret: &[u8], payload: &SessionPayload, secure: bool, oidc_enabled: bool) -> String {
    let signed = sign_session_payload(secret, payload);
    let secure_attr = if secure { "; Secure" } else { "" };
    let same_site = if oidc_enabled { "Lax" } else { "Strict" };
    format!("{SESSION_COOKIE_NAME}={signed}; Path=/; HttpOnly; SameSite={same_site}{secure_attr}")
}

fn xor_keystream(key_material: &[u8], nonce: &[u8], input: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(input.len());
    for (block_idx, chunk) in input.chunks(32).enumerate() {
        let mut h = Sha256::new();
        h.update(key_material);
        h.update(nonce);
        h.update((block_idx as u64).to_le_bytes());
        let block = h.finalize();
        for (i, &b) in chunk.iter().enumerate() {
            output.push(b ^ block[i]);
        }
    }
    output
}

/// Authenticated XOR+HMAC-SHA256 encryption for stored DB connector credentials.
pub fn encrypt_secret(key_material: &[u8], plaintext: &str) -> String {
    let mut nonce = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut nonce);
    let cipher = xor_keystream(key_material, &nonce, plaintext.as_bytes());

    let mut mac = HmacSha256::new_from_slice(key_material).expect("HMAC key");
    mac.update(&nonce);
    mac.update(&cipher);
    let tag = mac.finalize().into_bytes();

    format!(
        "{}.{}.{}",
        URL_SAFE_NO_PAD.encode(nonce),
        URL_SAFE_NO_PAD.encode(cipher),
        URL_SAFE_NO_PAD.encode(tag)
    )
}

pub fn decrypt_secret(key_material: &[u8], encoded: &str) -> Option<String> {
    let mut parts = encoded.split('.');
    let nonce = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
    let cipher = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
    let tag = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
    if parts.next().is_some() || nonce.len() != 16 {
        return None;
    }

    let mut mac = HmacSha256::new_from_slice(key_material).expect("HMAC key");
    mac.update(&nonce);
    mac.update(&cipher);
    let expected = mac.finalize().into_bytes();
    if !bool::from(expected.as_slice().ct_eq(&tag)) {
        return None;
    }

    let plain = xor_keystream(key_material, &nonce, &cipher);
    String::from_utf8(plain).ok()
}

fn is_cross_site_fetch(headers: &HeaderMap) -> bool {
    let fetch_site = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    !matches!(fetch_site.as_str(), "" | "same-origin" | "none")
}

fn has_mismatched_origin(headers: &HeaderMap) -> bool {
    let Some(origin_raw) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let origin_trimmed = origin_raw.trim();
    if origin_trimmed.is_empty() {
        return false;
    }
    let Ok(parsed) = Url::parse(origin_trimmed) else {
        return true;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return true;
    }
    let Some(host_hdr) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let origin_host = match (parsed.host_str(), parsed.port()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (Some(h), None) => h.to_string(),
        _ => return true,
    };
    !origin_host.eq_ignore_ascii_case(host_hdr.trim())
}

pub async fn csrf_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, AppError> {
    let path = req.uri().path();
    let method = req.method();
    let headers = req.headers();

    // OIDC callback arrives as cross-site GET redirect from accounts.bps.go.id
    let is_oidc_callback = path == "/api/auth/oidc/callback" && *method == Method::GET;

    if !is_oidc_callback && path.starts_with("/api/") && is_cross_site_fetch(headers) {
        return Err(AppError::Forbidden {
            code: "CSRF_CROSS_SITE",
            message: "Permintaan lintas situs ditolak demi keamanan.".into(),
        });
    }

    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return Ok(next.run(req).await);
    }

    if is_cross_site_fetch(headers) || has_mismatched_origin(headers) {
        return Err(AppError::Forbidden {
            code: "CSRF_CROSS_SITE",
            message: "Permintaan lintas situs ditolak demi keamanan.".into(),
        });
    }

    let session = extract_session_from_headers(headers, &state.config.session_secret).ok_or_else(|| {
        AppError::Forbidden {
            code: "CSRF_MISSING",
            message: "Token keamanan (CSRF) tidak ditemukan. Muat ulang halaman.".into(),
        }
    })?;

    let header_token = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Forbidden {
            code: "CSRF_MISSING",
            message: "Token keamanan (CSRF) tidak ditemukan. Muat ulang halaman.".into(),
        })?;

    if !bool::from(session.csrf.as_bytes().ct_eq(header_token.as_bytes())) {
        return Err(AppError::Forbidden {
            code: "CSRF_INVALID",
            message: "Token keamanan (CSRF) tidak valid. Muat ulang halaman.".into(),
        });
    }

    Ok(next.run(req).await)
}
