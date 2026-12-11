use std::time::{Duration, Instant};

use reqwest::{redirect::Policy, Client};
use serde_json::{json, Value};
use tokio::{
    net::{lookup_host, TcpStream},
    time::timeout,
};
use url::Url;

use crate::config::{is_blocked_metadata_ip, is_public_internet_ip};

const MAX_HTTP_TEXT_CHARS: usize = 12_000;
const MAX_HTTP_BYTES: usize = 256 * 1024;

fn build_http_client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Mozilla/5.0 (compatible; OllamaChatBot/1.0)")
        .build()
        .map_err(|e| format!("Gagal membuat HTTP client: {e}"))
}

fn validate_http_url(raw_url: &str) -> Result<(Url, String, u16), String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|_| "URL tidak valid.".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Hanya skema http:// atau https:// yang diizinkan.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL tidak boleh mengandung kredensial.".into());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL harus memiliki hostname.".to_string())?
        .to_string();
    let port = parsed.port_or_known_default().unwrap_or(80);
    Ok((parsed, host, port))
}

async fn read_capped_text(resp: reqwest::Response) -> Result<String, String> {
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    use futures::StreamExt;
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("Gagal membaca respons HTTP: {e}"))?;
        let remaining = MAX_HTTP_BYTES.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        buf.extend_from_slice(&bytes[..bytes.len().min(remaining)]);
    }
    Ok(String::from_utf8_lossy(&buf).to_string())
}

pub fn html_to_readable_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 3);
    let mut lower = html.to_ascii_lowercase();
    let mut cursor = 0usize;

    // Strip script and style blocks before tag removal
    while cursor < html.len() {
        let slice_lower = &lower[cursor..];
        let next_script = slice_lower.find("<script");
        let next_style = slice_lower.find("<style");
        let next_skip = match (next_script, next_style) {
            (Some(a), Some(b)) => Some((a.min(b), if a <= b { "</script>" } else { "</style>" })),
            (Some(a), None) => Some((a, "</script>")),
            (None, Some(b)) => Some((b, "</style>")),
            (None, None) => None,
        };
        if let Some((rel_idx, close_tag)) = next_skip {
            append_stripped_tags(&html[cursor..cursor + rel_idx], &mut out);
            let after = cursor + rel_idx;
            if let Some(end_rel) = lower[after..].find(close_tag) {
                cursor = after + end_rel + close_tag.len();
            } else {
                break;
            }
        } else {
            append_stripped_tags(&html[cursor..], &mut out);
            break;
        }
    }
    let _ = &mut lower;
    let normalized: String = out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    normalized.chars().take(MAX_HTTP_TEXT_CHARS).collect()
}

fn append_stripped_tags(segment: &str, out: &mut String) {
    let mut rest = segment;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(close) = after.find('>') {
            let tag_lower = after[..close].trim().to_ascii_lowercase();
            if matches!(
                tag_lower.split_whitespace().next().unwrap_or(""),
                "p" | "/p" | "br" | "br/" | "/div" | "/li" | "/tr" | "/h1" | "/h2" | "/h3" | "/h4"
            ) {
                out.push('\n');
            } else {
                out.push(' ');
            }
            rest = &after[close + 1..];
        } else {
            break;
        }
    }
    out.push_str(rest);
}

pub async fn run_web_search(query: &str) -> Result<Value, String> {
    let cleaned = query.trim();
    if cleaned.is_empty() {
        return Err("Query pencarian tidak boleh kosong.".into());
    }
    let client = build_http_client(10)?;
    let mut results = Vec::new();

    // Try DuckDuckGo Lite
    if let Ok(resp) = client
        .post("https://lite.duckduckgo.com/lite/")
        .form(&[("q", cleaned)])
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(body) = read_capped_text(resp).await {
                let text = html_to_readable_text(&body);
                if !text.is_empty() {
                    results.push(json!({
                        "source": "DuckDuckGo Lite",
                        "excerpt": text.chars().take(6000).collect::<String>(),
                    }));
                }
            }
        }
    }

    // Also query Wikipedia OpenSearch API for factual queries
    if let Ok(resp) = client
        .get("https://id.wikipedia.org/w/api.php")
        .query(&[
            ("action", "opensearch"),
            ("search", cleaned),
            ("limit", "5"),
            ("namespace", "0"),
            ("format", "json"),
        ])
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(arr) = val.as_array() {
                    if arr.len() >= 4 {
                        let titles = arr[1].as_array().cloned().unwrap_or_default();
                        let urls = arr[3].as_array().cloned().unwrap_or_default();
                        let wiki: Vec<Value> = titles
                            .into_iter()
                            .zip(urls)
                            .map(|(t, u)| json!({ "title": t, "url": u }))
                            .collect();
                        if !wiki.is_empty() {
                            results.push(json!({ "source": "Wikipedia ID", "items": wiki }));
                        }
                    }
                }
            }
        }
    }

    if results.is_empty() {
        return Err("Tidak memperoleh hasil pencarian dari internet (periksa koneksi keluar server).".into());
    }
    Ok(json!({ "query": cleaned, "results": results }))
}

pub async fn run_web_fetch(raw_url: &str) -> Result<Value, String> {
    let (parsed, host, port) = validate_http_url(raw_url)?;
    let addrs: Vec<_> = lookup_host((host.as_str(), port))
        .await
        .map_err(|e| format!("Gagal menyelesaikan DNS '{host}': {e}"))?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| !is_public_internet_ip(a.ip())) {
        return Err("web_fetch hanya mengizinkan alamat IP publik internet (untuk akses LAN gunakan lan_http_get).".into());
    }

    let client = build_http_client(10)?;
    let resp = client
        .get(parsed.as_str())
        .send()
        .await
        .map_err(|e| format!("Gagal mengakses URL internet: {e}"))?;
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = read_capped_text(resp).await?;
    let readable = if content_type.contains("html") || body.trim_start().starts_with('<') {
        html_to_readable_text(&body)
    } else {
        body.chars().take(MAX_HTTP_TEXT_CHARS).collect()
    };

    Ok(json!({
        "url": parsed.as_str(),
        "status": status,
        "content_type": content_type,
        "content": readable,
    }))
}

pub async fn run_lan_dns_lookup(hostname: &str) -> Result<Value, String> {
    let clean = hostname.trim();
    if clean.is_empty() || clean.len() > 255 {
        return Err("Hostname tidak valid.".into());
    }
    let addrs: Vec<String> = lookup_host((clean, 0))
        .await
        .map_err(|e| format!("DNS lookup gagal untuk '{clean}': {e}"))?
        .map(|a| a.ip().to_string())
        .collect();
    Ok(json!({ "hostname": clean, "ips": addrs }))
}

pub async fn run_lan_tcp_check(host: &str, port: u16) -> Result<Value, String> {
    let clean = host.trim();
    if clean.is_empty() || port == 0 {
        return Err("Host atau port TCP tidak valid.".into());
    }
    let addrs: Vec<_> = lookup_host((clean, port))
        .await
        .map_err(|e| format!("DNS lookup gagal untuk '{clean}': {e}"))?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| is_blocked_metadata_ip(a.ip())) {
        return Err("Alamat tujuan tidak diizinkan (link-local/metadata diblokir).".into());
    }

    let started = Instant::now();
    match timeout(Duration::from_secs(3), TcpStream::connect(addrs[0])).await {
        Ok(Ok(_stream)) => Ok(json!({
            "host": clean,
            "port": port,
            "resolved_ip": addrs[0].ip().to_string(),
            "reachable": true,
            "latency_ms": started.elapsed().as_millis() as u64,
        })),
        Ok(Err(err)) => Ok(json!({
            "host": clean,
            "port": port,
            "resolved_ip": addrs[0].ip().to_string(),
            "reachable": false,
            "error": err.to_string(),
        })),
        Err(_) => Ok(json!({
            "host": clean,
            "port": port,
            "resolved_ip": addrs[0].ip().to_string(),
            "reachable": false,
            "error": "Timeout koneksi TCP (3 detik).",
        })),
    }
}

pub async fn run_lan_http_get(raw_url: &str) -> Result<Value, String> {
    let (parsed, host, port) = validate_http_url(raw_url)?;
    let addrs: Vec<_> = lookup_host((host.as_str(), port))
        .await
        .map_err(|e| format!("Gagal menyelesaikan host '{host}': {e}"))?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| is_blocked_metadata_ip(a.ip())) {
        return Err("Alamat tujuan tidak diizinkan (metadata/link-local diblokir).".into());
    }

    let client = build_http_client(8)?;
    let resp = client
        .get(parsed.as_str())
        .send()
        .await
        .map_err(|e| format!("Gagal mengakses endpoint jaringan lokal: {e}"))?;
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = read_capped_text(resp).await?;
    let content = if content_type.contains("html") {
        html_to_readable_text(&body)
    } else {
        body.chars().take(MAX_HTTP_TEXT_CHARS).collect()
    };
    Ok(json!({
        "url": parsed.as_str(),
        "status": status,
        "content_type": content_type,
        "content": content,
    }))
}
