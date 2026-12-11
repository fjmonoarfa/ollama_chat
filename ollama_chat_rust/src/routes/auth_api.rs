use std::net::SocketAddr;

use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path, Query, State},
    http::{header, HeaderMap, HeaderValue},
    response::{IntoResponse, Redirect, Response},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use reqwest::{redirect::Policy, Client};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{
    app::AppState,
    db::user_repo::verify_password,
    error::{ok_created, ok_json, AppError},
    models::{
        ChangePasswordRequest, CreateUserRequest, LoginRequest, UpdateUserRequest, UserRecord,
        UserView,
    },
    routes::{check_rate_limit, client_ip, parse_json_body},
    security::csrf::{
        build_set_cookie_header, extract_session_from_headers, generate_token, SessionPayload,
    },
};

const OIDC_COOKIE_NAME: &str = "oc_oidc";

#[derive(Debug, Serialize, Deserialize)]
struct OidcPendingState {
    state: String,
    verifier: String,
}

#[derive(Debug, Deserialize)]
pub struct OidcCallbackQuery {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

pub fn require_auth_user(state: &AppState, headers: &HeaderMap) -> Result<UserRecord, AppError> {
    let session = extract_session_from_headers(headers, &state.config.session_secret)
        .ok_or_else(|| AppError::unauthorized("Silakan login terlebih dahulu."))?;
    let uid = session
        .uid
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::unauthorized("Sesi Anda telah berakhir. Silakan login kembali."))?;

    let user = state
        .user_repo
        .get_by_id(uid)?
        .ok_or_else(|| AppError::unauthorized("Akun tidak ditemukan. Silakan login kembali."))?;

    if !user.is_active {
        return Err(AppError::Forbidden {
            code: "USER_DISABLED",
            message: "Akun Anda dinonaktifkan oleh administrator.".into(),
        });
    }
    Ok(user)
}

pub fn require_admin_user(state: &AppState, headers: &HeaderMap) -> Result<UserRecord, AppError> {
    let user = require_auth_user(state, headers)?;
    if user.role != "admin" {
        return Err(AppError::Forbidden {
            code: "ADMIN_REQUIRED",
            message: "Hanya administrator yang dapat mengelola daftar pengguna.".into(),
        });
    }
    Ok(user)
}

pub async fn get_me(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers).ok();
    Ok(ok_json(json!({
        "authenticated": user.is_some(),
        "user": user.as_ref().map(UserRecord::to_view),
        "oidc": {
            "enabled": state.config.oidc.enabled,
            "issuer_url": state.config.oidc.issuer_url,
            "label": "SSO BPS (accounts.bps.go.id)",
        }
    })))
}

pub async fn login_local(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let ip = client_ip(connect_info.as_ref());
    state
        .rate_limiter
        .check(&ip, "auth", 12, 60)
        .map_err(|retry_after| AppError::TooManyRequests {
            code: "RATE_LIMITED",
            message: "Terlalu banyak percobaan login. Tunggu sebentar sebelum mencoba lagi.".into(),
            retry_after,
        })?;

    let parsed: LoginRequest = parse_json_body(&body)?;
    let username = parsed.username.trim();
    if username.is_empty() || parsed.password.is_empty() {
        return Err(AppError::validation("Username dan password wajib diisi."));
    }

    let user = state.user_repo.get_by_username(username)?;
    let valid = user
        .as_ref()
        .is_some_and(|u| u.auth_provider == "local" && verify_password(&parsed.password, &u.password_hash));

    let Some(user) = user.filter(|_| valid) else {
        return Err(AppError::unauthorized("Username atau password salah."));
    };

    if !user.is_active {
        return Err(AppError::Forbidden {
            code: "USER_DISABLED",
            message: "Akun Anda sedang dinonaktifkan.".into(),
        });
    }

    let csrf = extract_session_from_headers(&headers, &state.config.session_secret)
        .map(|s| s.csrf)
        .unwrap_or_else(generate_token);
    let session = SessionPayload {
        csrf,
        uid: Some(user.id.clone()),
    };
    let cookie = build_set_cookie_header(
        &state.config.session_secret,
        &session,
        state.config.session_cookie_secure,
        state.config.oidc.enabled,
    );

    let mut resp = ok_json(json!({ "user": user.to_view() })).into_response();
    if let Ok(hv) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, hv);
    }
    Ok(resp)
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let _ = headers;
    let fresh_session = SessionPayload {
        csrf: generate_token(),
        uid: None,
    };
    let cookie = build_set_cookie_header(
        &state.config.session_secret,
        &fresh_session,
        state.config.session_cookie_secure,
        state.config.oidc.enabled,
    );
    let mut resp = ok_json(json!({ "logged_out": true, "csrf_token": fresh_session.csrf })).into_response();
    if let Ok(hv) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, hv);
    }
    Ok(resp)
}

pub async fn change_own_password(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let user = require_auth_user(&state, &headers)?;
    if user.auth_provider != "local" {
        return Err(AppError::validation("Pengguna SSO mengubah password melalui portal SSO BPS."));
    }
    let parsed: ChangePasswordRequest = parse_json_body(&body)?;
    if !verify_password(&parsed.current_password, &user.password_hash) {
        return Err(AppError::unauthorized("Password saat ini tidak sesuai."));
    }
    if parsed.new_password.len() < 6 || parsed.new_password.len() > 200 {
        return Err(AppError::validation("Password baru minimal 6 karakter."));
    }
    state
        .user_repo
        .update_user(&user.id, None, None, None, Some(&parsed.new_password))?;
    Ok(ok_json(json!({ "changed": true })))
}

// --- OIDC Authorization Code + PKCE for SSO BPS (accounts.bps.go.id) ---

pub async fn oidc_login(State(state): State<AppState>) -> Result<Response, AppError> {
    let oidc = &state.config.oidc;
    if !oidc.enabled {
        return Err(AppError::BadRequest {
            code: "OIDC_DISABLED",
            message: "SSO BPS OIDC belum dikonfigurasi pada server (atur OIDC_ENABLED=true & OIDC_CLIENT_ID di .env).".into(),
        });
    }

    let state_token = generate_token();
    let verifier = format!("{}{}", generate_token(), generate_token());
    let challenge_digest = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(challenge_digest);

    let pending = OidcPendingState {
        state: state_token.clone(),
        verifier,
    };
    let pending_json = serde_json::to_vec(&pending).map_err(|_| AppError::internal("Gagal menyusun OIDC state."))?;
    let encoded = URL_SAFE_NO_PAD.encode(pending_json);
    let mut mac = <Hmac<Sha256>>::new_from_slice(&state.config.session_secret).expect("HMAC key");
    mac.update(encoded.as_bytes());
    let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    let cookie_val = format!(
        "{OIDC_COOKIE_NAME}={encoded}.{sig}; Path=/api/auth/oidc; HttpOnly; SameSite=Lax; Max-Age=600"
    );

    let auth_url = format!(
        "{}/protocol/openid-connect/auth?client_id={}&redirect_uri={}&response_type=code&scope=openid%20profile%20email&state={}&code_challenge={}&code_challenge_method=S256",
        oidc.issuer_url,
        urlencoding_encode(&oidc.client_id),
        urlencoding_encode(&oidc.redirect_uri),
        urlencoding_encode(&state_token),
        urlencoding_encode(&challenge),
    );

    let mut resp = Redirect::temporary(&auth_url).into_response();
    if let Ok(hv) = HeaderValue::from_str(&cookie_val) {
        resp.headers_mut().insert(header::SET_COOKIE, hv);
    }
    Ok(resp)
}

pub async fn oidc_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<OidcCallbackQuery>,
) -> Result<Response, AppError> {
    let oidc = &state.config.oidc;
    if !oidc.enabled {
        return Err(AppError::validation("SSO BPS OIDC belum diaktifkan."));
    }
    if let Some(ref err) = query.error {
        return Err(AppError::unauthorized(format!("Login SSO BPS dibatalkan atau gagal: {err}")));
    }
    let code = query.code.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| {
        AppError::validation("Parameter 'code' dari SSO BPS tidak ditemukan.")
    })?;
    let returned_state = query.state.as_deref().unwrap_or("");
    let pending = extract_oidc_pending(&headers, &state.config.session_secret)
        .ok_or_else(|| AppError::unauthorized("Sesi login SSO tidak ditemukan atau kedaluwarsa."))?;

    if !bool::from(pending.state.as_bytes().ct_eq(returned_state.as_bytes())) {
        return Err(AppError::Forbidden {
            code: "OIDC_STATE_MISMATCH",
            message: "Validasi state SSO gagal.".into(),
        });
    }

    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| AppError::internal("Gagal inisialisasi klien OIDC."))?;

    let token_url = format!("{}/protocol/openid-connect/token", oidc.issuer_url);
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("client_id", oidc.client_id.as_str()),
        ("redirect_uri", oidc.redirect_uri.as_str()),
        ("code", code),
        ("code_verifier", pending.verifier.as_str()),
    ];
    if !oidc.client_secret.is_empty() {
        form.push(("client_secret", oidc.client_secret.as_str()));
    }

    let token_resp = client
        .post(&token_url)
        .form(&form)
        .send()
        .await
        .map_err(|_| AppError::ServiceUnavailable {
            code: "OIDC_UNREACHABLE",
            message: "Gagal menghubungi endpoint token SSO BPS.".into(),
        })?;
    if !token_resp.status().is_success() {
        return Err(AppError::unauthorized("Penukaran kode OIDC SSO BPS ditolak."));
    }
    let token_json: Value = token_resp
        .json()
        .await
        .map_err(|_| AppError::internal("Respons token OIDC tidak valid."))?;
    let access_token = token_json
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::unauthorized("Access token SSO tidak ditemukan."))?;

    let userinfo_url = format!("{}/protocol/openid-connect/userinfo", oidc.issuer_url);
    let ui_resp = client
        .get(&userinfo_url)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|_| AppError::ServiceUnavailable {
            code: "OIDC_UNREACHABLE",
            message: "Gagal mengambil profil pengguna dari SSO BPS.".into(),
        })?;
    if !ui_resp.status().is_success() {
        return Err(AppError::unauthorized("Gagal memverifikasi profil pengguna SSO BPS."));
    }
    let profile: Value = ui_resp
        .json()
        .await
        .map_err(|_| AppError::internal("Respons profil OIDC tidak valid."))?;

    let username = profile
        .get("preferred_username")
        .or_else(|| profile.get("sub"))
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::unauthorized("Username SSO BPS tidak ditemukan di profil."))?;
    let display_name = profile
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(username);
    let email = profile.get("email").and_then(Value::as_str).unwrap_or("");

    let user = state.user_repo.upsert_oidc_user(username, display_name, email)?;
    let csrf = extract_session_from_headers(&headers, &state.config.session_secret)
        .map(|s| s.csrf)
        .unwrap_or_else(generate_token);
    let session = SessionPayload {
        csrf,
        uid: Some(user.id),
    };
    let cookie = build_set_cookie_header(
        &state.config.session_secret,
        &session,
        state.config.session_cookie_secure,
        true,
    );

    let mut resp = Redirect::temporary("/").into_response();
    if let Ok(hv) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().append(header::SET_COOKIE, hv);
    }
    if let Ok(clear_oidc) = HeaderValue::from_str(&format!("{OIDC_COOKIE_NAME}=; Path=/api/auth/oidc; Max-Age=0")) {
        resp.headers_mut().append(header::SET_COOKIE, clear_oidc);
    }
    Ok(resp)
}

fn extract_oidc_pending(headers: &HeaderMap, secret: &[u8]) -> Option<OidcPendingState> {
    let cookie_hdr = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_hdr.split(';') {
        let trimmed = part.trim();
        if let Some((name, value)) = trimmed.split_once('=') {
            if name.trim() == OIDC_COOKIE_NAME {
                let (encoded, sig) = value.trim().split_once('.')?;
                let mut mac = <Hmac<Sha256>>::new_from_slice(secret).ok()?;
                mac.update(encoded.as_bytes());
                let expected = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
                if !bool::from(expected.as_bytes().ct_eq(sig.as_bytes())) {
                    return None;
                }
                let raw = URL_SAFE_NO_PAD.decode(encoded).ok()?;
                return serde_json::from_slice(&raw).ok();
            }
        }
    }
    None
}

fn urlencoding_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

// --- Admin Local User Management ---

pub async fn admin_list_users(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let _admin = require_admin_user(&state, &headers)?;
    let users: Vec<UserView> = state
        .user_repo
        .list_all()?
        .iter()
        .map(UserRecord::to_view)
        .collect();
    Ok(ok_json(json!({ "users": users })))
}

pub async fn admin_create_user(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(axum::http::StatusCode, Json<Value>), AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let _admin = require_admin_user(&state, &headers)?;
    let mut parsed: CreateUserRequest = parse_json_body(&body)?;
    parsed.validate().map_err(AppError::validation)?;

    let created = state.user_repo.create_local_user(
        &parsed.username,
        &parsed.display_name,
        &parsed.email,
        &parsed.password,
        &parsed.role,
    )?;
    Ok(ok_created(json!({ "user": created.to_view() })))
}

pub async fn admin_update_user(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let admin = require_admin_user(&state, &headers)?;
    let parsed: UpdateUserRequest = parse_json_body(&body)?;

    if admin.id == user_id && parsed.is_active == Some(false) {
        return Err(AppError::validation("Anda tidak dapat menonaktifkan akun Anda sendiri."));
    }
    if let Some(ref role) = parsed.role {
        if role != "admin" && role != "user" {
            return Err(AppError::validation("Role harus 'admin' atau 'user'."));
        }
    }
    if let Some(ref pw) = parsed.password {
        if pw.len() < 6 || pw.len() > 200 {
            return Err(AppError::validation("Password baru minimal 6 karakter."));
        }
    }

    let updated = state
        .user_repo
        .update_user(
            &user_id,
            parsed.display_name.as_deref(),
            parsed.role.as_deref(),
            parsed.is_active,
            parsed.password.as_deref(),
        )?
        .ok_or_else(|| AppError::not_found("Pengguna tidak ditemukan."))?;
    Ok(ok_json(json!({ "user": updated.to_view() })))
}

pub async fn admin_delete_user(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
) -> Result<Json<Value>, AppError> {
    check_rate_limit(&state, &client_ip(connect_info.as_ref()), "api")?;
    let admin = require_admin_user(&state, &headers)?;
    if admin.id == user_id {
        return Err(AppError::validation("Anda tidak dapat menghapus akun Anda sendiri."));
    }
    let deleted = state.user_repo.delete_user(&user_id)?;
    if !deleted {
        return Err(AppError::not_found("Pengguna tidak ditemukan."));
    }
    Ok(ok_json(json!({ "deleted": true, "id": user_id })))
}
