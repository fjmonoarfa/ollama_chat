use std::{collections::HashMap, io::Write, sync::Arc};

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine};
use futures::stream;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;
use zip::{write::SimpleFileOptions, ZipWriter};

use ollama_chat_rust::{
    app::{build_router, AppState},
    config::{validate_ollama_base_url, AppConfig},
    models::{HealthStatus, ModelInfo, OllamaChunk},
    security::csrf::{decrypt_secret, encrypt_secret},
    services::{
        db_tool_exec::validate_sql_for_mode,
        ollama_client::{BoxFuture, ChunkStream, OllamaBackend},
        thinking_parser::{ThinkChannel, ThinkingStreamParser},
    },
};

struct StubOllama;

impl OllamaBackend for StubOllama {
    fn base_url(&self) -> &str {
        "http://127.0.0.1:11434"
    }

    fn health_check(&self) -> BoxFuture<'_, HealthStatus> {
        Box::pin(async {
            HealthStatus {
                connected: true,
                base_url: "http://127.0.0.1:11434".into(),
                version: Some("0.40.12".into()),
                latency_ms: Some(4),
                running_models: vec!["hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M".into()],
                error: None,
            }
        })
    }

    fn list_models(&self, _force_refresh: bool) -> BoxFuture<'_, Result<Vec<ModelInfo>, String>> {
        Box::pin(async {
            Ok(vec![ModelInfo {
                name: "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M".into(),
                display_name: "TwIL-LM3-Pro".into(),
                subtitle: "Granite 4.2 · 3.66B · Logika & Reasoning Cepat".into(),
                size_bytes: 2_244_012_566,
                size_label: "2.1 GB".into(),
                parameter_size: "3.66B".into(),
                quantization_level: "Q4_K_M".into(),
                family: "granite".into(),
                context_length: 131072,
                capabilities: vec!["tools".into(), "thinking".into(), "completion".into()],
                supports_thinking: true,
                supports_vision: false,
                supports_tools: true,
                is_loaded: true,
                featured: true,
            }])
        })
    }

    fn get_model_info(&self, _model_name: &str) -> BoxFuture<'_, Option<ModelInfo>> {
        Box::pin(async { self.list_models(false).await.ok()?.into_iter().next() })
    }

    fn stream_chat(
        &self,
        _model: String,
        messages: Vec<Value>,
        _options: Value,
        _think: Option<bool>,
        _supports_thinking: bool,
        tools: Option<Vec<Value>>,
    ) -> BoxFuture<'_, Result<ChunkStream, String>> {
        Box::pin(async move {
            let has_tool_result = messages.iter().any(|m| m.get("role") == Some(&json!("tool")));
            let has_notebook_tool = tools
                .as_ref()
                .is_some_and(|list| list.iter().any(|t| t["function"]["name"] == "notebook_search"));

            let chunks = if has_notebook_tool && !has_tool_result {
                vec![Ok(OllamaChunk {
                    content: String::new(),
                    thinking: "Cari di notebook dulu.".into(),
                    tool_calls: vec![json!({
                        "function": {
                            "name": "notebook_search",
                            "arguments": { "query": "BPS" }
                        }
                    })],
                    done: true,
                    prompt_tokens: Some(15),
                    eval_tokens: Some(6),
                    eval_duration_ms: Some(120),
                })]
            } else {
                vec![
                    Ok(OllamaChunk {
                        content: String::new(),
                        thinking: "Menyusun jawaban...".into(),
                        tool_calls: Vec::new(),
                        done: false,
                        prompt_tokens: None,
                        eval_tokens: None,
                        eval_duration_ms: None,
                    }),
                    Ok(OllamaChunk {
                        content: "Halo dari TwIL-LM3-Pro (Rust)!".into(),
                        thinking: String::new(),
                        tool_calls: Vec::new(),
                        done: true,
                        prompt_tokens: Some(20),
                        eval_tokens: Some(12),
                        eval_duration_ms: Some(300),
                    }),
                ]
            };
            let s: ChunkStream = Box::pin(stream::iter(chunks));
            Ok(s)
        })
    }
}

fn build_test_app() -> (TempDir, axum::Router) {
    let dir = TempDir::new().unwrap();
    let mut vars = HashMap::new();
    vars.insert("OLLAMA_BASE_URL".into(), "http://127.0.0.1:11434".into());
    vars.insert("DATABASE_PATH".into(), dir.path().join("test.db").to_string_lossy().into());
    vars.insert("SESSION_SECRET".into(), "rust-integration-test-secret-key-32-chars".into());
    vars.insert("INITIAL_ADMIN_USER".into(), "fitra".into());
    vars.insert("INITIAL_ADMIN_PASSWORD".into(), "TestAdminPass123!".into());

    let config = AppConfig::from_map(&vars).unwrap();
    let state = AppState::build(config, Some(Arc::new(StubOllama))).unwrap();
    (dir, build_router(state))
}

async fn get_csrf_and_cookie(app: &axum::Router) -> (String, String) {
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let set_cookie = resp
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(bytes.to_vec()).unwrap();
    let marker = "<meta name=\"csrf-token\" content=\"";
    let start = html.find(marker).unwrap() + marker.len();
    let end = html[start..].find('"').unwrap() + start;
    (html[start..end].to_string(), set_cookie)
}

async fn login_as(app: &axum::Router, csrf: &str, cookie: &str, username: &str, password: &str) -> String {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::COOKIE, cookie)
                .header("x-csrf-token", csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "username": username, "password": password }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    resp.headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

fn build_minimal_docx(paragraph_text: &str) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        zip.start_file("word/document.xml", SimpleFileOptions::default()).unwrap();
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:document><w:body><w:p><w:r><w:t>{paragraph_text}</w:t></w:r></w:p></w:body></w:document>"
        );
        zip.write_all(xml.as_bytes()).unwrap();
        zip.finish().unwrap();
    }
    cursor.into_inner()
}

#[test]
fn test_ssrf_url_validation() {
    assert_eq!(validate_ollama_base_url("http://10.75.1.49:11434/").unwrap(), "http://10.75.1.49:11434");
    for bad in [
        "ftp://10.75.1.49:11434",
        "http://user:pass@10.75.1.49:11434",
        "http://169.254.169.254",
        "http://[::ffff:169.254.169.254]:11434",
        "http://metadata.google.internal",
    ] {
        assert!(validate_ollama_base_url(bad).is_err(), "expected error for {bad}");
    }
}

#[test]
fn test_thinking_parser_dual_mode_and_split_tags() {
    let mut parser = ThinkingStreamParser::new();
    let mut thinking = String::new();
    let mut content = String::new();
    for (c, t) in [("<thi", ""), ("nk>analisis</th", ""), ("ink>\n\njawab", "")] {
        for (ch, s) in parser.feed(c, t) {
            match ch {
                ThinkChannel::Thinking => thinking.push_str(&s),
                ThinkChannel::Content => content.push_str(&s),
            }
        }
    }
    for (ch, s) in parser.flush() {
        match ch {
            ThinkChannel::Thinking => thinking.push_str(&s),
            ThinkChannel::Content => content.push_str(&s),
        }
    }
    assert_eq!(thinking, "analisis");
    assert_eq!(content, "jawab");

    let mut p2 = ThinkingStreamParser::new();
    let mut evs = p2.feed("a <", "");
    evs.extend(p2.feed("", "pikir"));
    evs.extend(p2.feed("jawab", ""));
    evs.extend(p2.flush());
    let joined: String = evs
        .into_iter()
        .filter(|(c, _)| *c == ThinkChannel::Content)
        .map(|(_, s)| s)
        .collect();
    assert_eq!(joined, "a <jawab");
}

#[test]
fn test_sql_policy_option_a_and_option_b() {
    assert!(validate_sql_for_mode("SELECT * FROM penduduk LIMIT 10;", "read_only").is_ok());
    assert!(validate_sql_for_mode("SHOW TABLES", "read_only").is_ok());
    assert!(validate_sql_for_mode("DELETE FROM penduduk WHERE id = 1", "read_only").is_err());
    assert!(validate_sql_for_mode("WITH x AS (DELETE FROM t RETURNING *) SELECT * FROM x", "read_only").is_err());
    assert!(validate_sql_for_mode("SELECT 1; DROP TABLE users", "read_write").is_err());
    assert!(validate_sql_for_mode("INSERT INTO logs (msg) VALUES ('ok')", "read_write").is_ok());
    assert!(validate_sql_for_mode("DROP TABLE users", "read_write").is_err());
}

#[test]
fn test_secret_encryption_roundtrip_over_64_bytes() {
    let key = b"test-key-material-32-bytes-minimum";
    let secret = "super-long-database-password-that-spans-more-than-one-sha256-block-for-sure!";
    let enc = encrypt_secret(key, secret);
    assert_ne!(enc, secret);
    assert_eq!(decrypt_secret(key, &enc).as_deref(), Some(secret));
    assert!(decrypt_secret(b"wrong-key-material-32-bytes-min!", &enc).is_none());
}

#[tokio::test]
async fn test_auth_isolation_notebook_db_connectors_and_tool_streaming() {
    let (_dir, app) = build_test_app();
    let (csrf, init_cookie) = get_csrf_and_cookie(&app).await;

    // 1. Unauthenticated API call returns 401
    let unauth = app
        .clone()
        .oneshot(Request::builder().uri("/api/conversations").header(header::COOKIE, &init_cookie).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Login as seeded admin 'fitra'
    let fitra_cookie = login_as(&app, &csrf, &init_cookie, "fitra", "TestAdminPass123!").await;

    // 3. Admin creates another local user 'budi'
    let create_user = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/users")
                .header(header::COOKIE, &fitra_cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::from(
                    json!({
                        "username": "budi",
                        "display_name": "Budi Santoso",
                        "password": "BudiPassword123",
                        "role": "user"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_user.status(), StatusCode::CREATED);

    // 4. Upload a DOCX into fitra's NotebookLM sources
    let docx_b64 = BASE64_STANDARD.encode(build_minimal_docx("Data sensus penduduk BPS tahun 2026 tercatat rapi."));
    let upload_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/notebook/sources")
                .header(header::COOKIE, &fitra_cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::from(
                    json!({
                        "filename": "laporan_bps.docx",
                        "data_base64": docx_b64,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(upload_resp.status(), StatusCode::CREATED);

    // 5. Create MySQL/Postgres connector (Option A read_only -> update to Option B read_write)
    let conn_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/db-connections")
                .header(header::COOKIE, &fitra_cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::from(
                    json!({
                        "name": "db_bps_pg",
                        "driver": "postgres",
                        "host": "127.0.0.1",
                        "port": 5432,
                        "database_name": "statistik",
                        "username": "readonly_user",
                        "password": "secret",
                        "access_mode": "read_only"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conn_resp.status(), StatusCode::CREATED);
    let conn_bytes = conn_resp.into_body().collect().await.unwrap().to_bytes();
    let conn_json: Value = serde_json::from_slice(&conn_bytes).unwrap();
    let conn_id = conn_json["data"]["connection"]["id"].as_str().unwrap().to_string();

    let patch_conn = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/db-connections/{conn_id}"))
                .header(header::COOKIE, &fitra_cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::from(json!({ "access_mode": "read_write" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(patch_conn.status(), StatusCode::OK);

    // 6. Stream chat with Notebook tool enabled -> verifies tool_call + tool_result + content + done
    let stream_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/chat/stream")
                .header(header::COOKIE, &fitra_cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::from(
                    json!({
                        "model": "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
                        "content": "Cari informasi BPS dari notebook",
                        "think": true,
                        "tools": { "notebook": true }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stream_resp.status(), StatusCode::OK);
    let sse_bytes = stream_resp.into_body().collect().await.unwrap().to_bytes();
    let sse_text = String::from_utf8(sse_bytes.to_vec()).unwrap();
    assert!(sse_text.contains("event: meta"));
    assert!(sse_text.contains("event: tool_call"));
    assert!(sse_text.contains("event: tool_result"));
    assert!(sse_text.contains("Data sensus penduduk BPS"));
    assert!(sse_text.contains("Halo dari TwIL-LM3-Pro (Rust)!"));
    assert!(sse_text.contains("event: done"));

    // 7. Budi logs in and has completely isolated history & sources
    let budi_cookie = login_as(&app, &csrf, &init_cookie, "budi", "BudiPassword123").await;
    let budi_convs = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/conversations")
                .header(header::COOKIE, &budi_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let budi_body: Value = serde_json::from_slice(&budi_convs.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(budi_body["data"]["conversations"].as_array().unwrap().len(), 0);
}
