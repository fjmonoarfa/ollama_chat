use std::{
    collections::HashMap,
    env,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::PathBuf,
};

use rand::RngCore;
use tracing::warn;
use url::{Host, Url};

pub const DEFAULT_OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434";
pub const DEFAULT_OLLAMA_MODEL: &str = "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M";
pub const DEFAULT_OIDC_ISSUER: &str = "https://accounts.bps.go.id/realms/pegawai";

const BLOCKED_HOSTNAMES: &[&str] = &[
    "metadata.google.internal",
    "metadata.goog",
    "instance-data",
];

#[derive(Debug, Clone)]
pub struct OidcConfig {
    pub enabled: bool,
    pub issuer_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub ollama_base_url: String,
    pub default_model: String,
    pub ollama_connect_timeout_secs: u64,
    pub ollama_read_timeout_secs: u64,
    pub database_path: PathBuf,
    pub static_dir: PathBuf,
    pub session_secret: Vec<u8>,
    pub server_host: String,
    pub server_port: u16,
    pub rate_limit_chat_per_min: usize,
    pub rate_limit_api_per_min: usize,
    pub max_concurrent_streams: usize,
    pub session_cookie_secure: bool,
    pub initial_admin_user: String,
    pub initial_admin_password: Option<String>,
    pub oidc: OidcConfig,
}

pub fn validate_ollama_base_url(raw_url: &str) -> Result<String, String> {
    let cleaned = raw_url.trim().trim_end_matches('/');
    if cleaned.is_empty() {
        return Err("OLLAMA_BASE_URL tidak boleh kosong.".into());
    }
    let parsed = Url::parse(cleaned).map_err(|_| "OLLAMA_BASE_URL tidak valid.".to_string())?;

    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("OLLAMA_BASE_URL harus menggunakan skema http atau https.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("OLLAMA_BASE_URL tidak boleh mengandung kredensial.".into());
    }
    if (parsed.path() != "" && parsed.path() != "/")
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("OLLAMA_BASE_URL tidak boleh mengandung path, query, atau fragment.".into());
    }
    let host = parsed
        .host()
        .ok_or_else(|| "OLLAMA_BASE_URL harus memiliki hostname yang valid.".to_string())?;
    match host {
        Host::Domain(domain) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if BLOCKED_HOSTNAMES.contains(&lower.as_str()) {
                return Err(format!("Hostname pada OLLAMA_BASE_URL tidak diizinkan: {lower}"));
            }
            if let Ok(ip) = lower.parse::<IpAddr>() {
                check_blocked_ip(ip)?;
            }
        }
        Host::Ipv4(v4) => check_blocked_ip(IpAddr::V4(v4))?,
        Host::Ipv6(v6) => check_blocked_ip(IpAddr::V6(v6))?,
    }

    let host_str = parsed.host_str().unwrap_or_default();
    let formatted_host = if host_str.contains(':') && !host_str.starts_with('[') {
        format!("[{host_str}]")
    } else {
        host_str.to_string()
    };
    let port_suffix = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    Ok(format!("{}://{}{}", parsed.scheme(), formatted_host, port_suffix))
}

pub fn is_blocked_metadata_ip(ip: IpAddr) -> bool {
    check_blocked_ip(ip).is_err()
}

pub fn is_public_internet_ip(ip: IpAddr) -> bool {
    if is_blocked_metadata_ip(ip) {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast())
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_internet_ip(IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            let is_unique_local = (seg0 & 0xfe00) == 0xfc00;
            !(v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || is_unique_local || is_blocked_v6(v6))
        }
    }
}

fn check_blocked_ip(ip: IpAddr) -> Result<(), String> {
    match ip {
        IpAddr::V4(v4) => check_blocked_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                check_blocked_v4(mapped)?;
            }
            if is_blocked_v6(v6) {
                return Err(format!("Alamat IP pada URL tidak diizinkan: {v6}"));
            }
            Ok(())
        }
    }
}

fn check_blocked_v4(v4: Ipv4Addr) -> Result<(), String> {
    let oct = v4.octets();
    let blocked = v4.is_link_local() || v4.is_multicast() || oct[0] == 0;
    if blocked {
        return Err(format!("Alamat IP pada URL tidak diizinkan: {v4}"));
    }
    Ok(())
}

fn is_blocked_v6(v6: Ipv6Addr) -> bool {
    let segs = v6.segments();
    let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
    let is_aws_imds = v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254);
    v6.is_unspecified() || v6.is_multicast() || is_link_local || is_aws_imds
}

fn parse_u64_bounded(val: Option<&str>, name: &str, default: u64, min: u64, max: u64) -> Result<u64, String> {
    let Some(raw) = val.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(default);
    };
    let parsed: u64 = raw
        .parse()
        .map_err(|_| format!("Konfigurasi {name} harus berupa angka valid."))?;
    if !(min..=max).contains(&parsed) {
        return Err(format!("Konfigurasi {name} harus antara {min} dan {max}."));
    }
    Ok(parsed)
}

fn parse_bool(val: Option<&str>, default: bool) -> bool {
    match val.map(|s| s.trim().to_ascii_lowercase()) {
        Some(ref s) if !s.is_empty() => matches!(s.as_str(), "1" | "true" | "yes" | "on"),
        _ => default,
    }
}

impl AppConfig {
    pub fn load() -> Result<Self, String> {
        let _ = dotenvy::dotenv();
        let env_map: HashMap<String, String> = env::vars().collect();
        Self::from_map(&env_map)
    }

    pub fn from_map(vars: &HashMap<String, String>) -> Result<Self, String> {
        let get = |k: &str| vars.get(k).map(String::as_str);
        let raw_url = get("OLLAMA_BASE_URL").unwrap_or(DEFAULT_OLLAMA_BASE_URL);
        let ollama_base_url = validate_ollama_base_url(raw_url)?;

        let default_model = get("OLLAMA_DEFAULT_MODEL")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_OLLAMA_MODEL)
            .to_string();

        let raw_secret = get("SESSION_SECRET").map(str::trim).unwrap_or("");
        let session_secret = if raw_secret.len() >= 16 {
            raw_secret.as_bytes().to_vec()
        } else {
            if !raw_secret.is_empty() {
                warn!("SESSION_SECRET terlalu pendek (<16 karakter); membuat kunci acak sementara.");
            }
            let mut buf = vec![0u8; 32];
            rand::thread_rng().fill_bytes(&mut buf);
            buf
        };

        let server_port = parse_u64_bounded(get("SERVER_PORT"), "SERVER_PORT", 54321, 1, 65535)? as u16;
        let database_path = PathBuf::from(
            get("DATABASE_PATH")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("data/ollama_chat.db"),
        );
        let static_dir = PathBuf::from(
            get("STATIC_DIR")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("static"),
        );

        let initial_admin_user = get("INITIAL_ADMIN_USER")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("fitra")
            .to_string();
        let initial_admin_password = get("INITIAL_ADMIN_PASSWORD")
            .map(str::to_string)
            .filter(|s| !s.is_empty());

        let oidc_client_id = get("OIDC_CLIENT_ID").map(str::trim).unwrap_or("").to_string();
        let oidc_enabled = parse_bool(get("OIDC_ENABLED"), false) && !oidc_client_id.is_empty();
        let oidc = OidcConfig {
            enabled: oidc_enabled,
            issuer_url: get("OIDC_ISSUER_URL")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_OIDC_ISSUER)
                .trim_end_matches('/')
                .to_string(),
            client_id: oidc_client_id,
            client_secret: get("OIDC_CLIENT_SECRET").map(str::trim).unwrap_or("").to_string(),
            redirect_uri: get("OIDC_REDIRECT_URI")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("http://10.75.1.49:54321/api/auth/oidc/callback")
                .to_string(),
        };

        Ok(Self {
            ollama_base_url,
            default_model,
            ollama_connect_timeout_secs: parse_u64_bounded(
                get("OLLAMA_CONNECT_TIMEOUT"),
                "OLLAMA_CONNECT_TIMEOUT",
                5,
                1,
                60,
            )?,
            ollama_read_timeout_secs: parse_u64_bounded(
                get("OLLAMA_READ_TIMEOUT"),
                "OLLAMA_READ_TIMEOUT",
                300,
                5,
                1800,
            )?,
            database_path,
            static_dir,
            session_secret,
            server_host: get("SERVER_HOST")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("0.0.0.0")
                .to_string(),
            server_port,
            rate_limit_chat_per_min: parse_u64_bounded(
                get("RATE_LIMIT_CHAT_PER_MIN"),
                "RATE_LIMIT_CHAT_PER_MIN",
                30,
                1,
                1000,
            )? as usize,
            rate_limit_api_per_min: parse_u64_bounded(
                get("RATE_LIMIT_API_PER_MIN"),
                "RATE_LIMIT_API_PER_MIN",
                180,
                1,
                5000,
            )? as usize,
            max_concurrent_streams: parse_u64_bounded(
                get("MAX_CONCURRENT_STREAMS"),
                "MAX_CONCURRENT_STREAMS",
                3,
                1,
                50,
            )? as usize,
            session_cookie_secure: parse_bool(get("SESSION_COOKIE_SECURE"), false),
            initial_admin_user,
            initial_admin_password,
            oidc,
        })
    }
}
