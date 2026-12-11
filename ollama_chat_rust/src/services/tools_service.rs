use serde_json::{json, Value};

use crate::{
    db::{conn_repo::DbConnectionRepo, notebook_repo::NotebookRepo},
    models::ToolOptionsInput,
    services::{
        db_tool_exec::{describe_db_table, execute_db_query, list_db_tables},
        net_tool_exec::{
            run_lan_dns_lookup, run_lan_http_get, run_lan_tcp_check, run_web_fetch, run_web_search,
        },
    },
};

fn tool_schema(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {
                "type": "object",
                "properties": properties,
                "required": required,
            }
        }
    })
}

pub fn build_ollama_tools(opts: &ToolOptionsInput) -> Vec<Value> {
    let mut tools = Vec::new();
    if opts.notebook {
        tools.push(tool_schema(
            "notebook_search",
            "Cari kutipan relevan dari dokumen sumber Notebook yang diunggah pengguna.",
            json!({ "query": { "type": "string", "description": "Kata kunci atau topik pencarian" } }),
            &["query"],
        ));
    }
    if opts.database {
        tools.push(tool_schema(
            "db_list_connections",
            "Lihat daftar koneksi database MySQL & PostgreSQL yang aktif beserta mode aksesnya (read_only atau read_write).",
            json!({}),
            &[],
        ));
        tools.push(tool_schema(
            "db_list_tables",
            "Lihat daftar tabel pada koneksi database MySQL/PostgreSQL tertentu.",
            json!({ "connection_name": { "type": "string", "description": "Nama koneksi database" } }),
            &["connection_name"],
        ));
        tools.push(tool_schema(
            "db_describe_table",
            "Lihat struktur kolom dan tipe data dari sebuah tabel.",
            json!({
                "connection_name": { "type": "string", "description": "Nama koneksi database" },
                "table_name": { "type": "string", "description": "Nama tabel" }
            }),
            &["connection_name", "table_name"],
        ));
        tools.push(tool_schema(
            "db_query",
            "Jalankan query SQL pada koneksi MySQL atau PostgreSQL. Mematuhi mode read_only (hanya SELECT/SHOW/EXPLAIN) atau read_write.",
            json!({
                "connection_name": { "type": "string", "description": "Nama koneksi database" },
                "sql": { "type": "string", "description": "Satu perintah SQL tunggal" }
            }),
            &["connection_name", "sql"],
        ));
    }
    if opts.internet {
        tools.push(tool_schema(
            "web_search",
            "Cari informasi terbaru di internet publik.",
            json!({ "query": { "type": "string", "description": "Kata kunci pencarian web" } }),
            &["query"],
        ));
        tools.push(tool_schema(
            "web_fetch",
            "Ambil isi teks dari halaman URL internet publik (http/https).",
            json!({ "url": { "type": "string", "description": "URL lengkap http/https publik" } }),
            &["url"],
        ));
    }
    if opts.lan {
        tools.push(tool_schema(
            "lan_dns_lookup",
            "Resolusi nama host di jaringan lokal atau DNS internal menjadi alamat IP.",
            json!({ "hostname": { "type": "string", "description": "Nama host atau domain" } }),
            &["hostname"],
        ));
        tools.push(tool_schema(
            "lan_tcp_check",
            "Uji keterjangkauan dan latensi port TCP pada host jaringan lokal.",
            json!({
                "host": { "type": "string", "description": "IP atau hostname tujuan" },
                "port": { "type": "integer", "description": "Nomor port TCP (1-65535)" }
            }),
            &["host", "port"],
        ));
        tools.push(tool_schema(
            "lan_http_get",
            "Lakukan HTTP GET ke layanan/API di jaringan lokal atau internal.",
            json!({ "url": { "type": "string", "description": "URL http/https di jaringan lokal" } }),
            &["url"],
        ));
    }
    tools
}

pub async fn execute_tool_call(
    user_id: &str,
    opts: &ToolOptionsInput,
    notebook_repo: &NotebookRepo,
    conn_repo: &DbConnectionRepo,
    name: &str,
    args: &Value,
) -> (bool, Value) {
    let result: Result<Value, String> = match name {
        "notebook_search" if opts.notebook => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            match notebook_repo.search_relevant_chunks(user_id, q, 6) {
                Ok(hits) => Ok(json!({ "hits": hits })),
                Err(e) => Err(format!("Gagal mencari Notebook: {e:?}")),
            }
        }
        "db_list_connections" if opts.database => match conn_repo.list_for_user(user_id) {
            Ok(list) => {
                let enabled: Vec<_> = list
                    .into_iter()
                    .filter(|c| c.enabled)
                    .map(|c| {
                        json!({
                            "name": c.name,
                            "driver": c.driver,
                            "host": c.host,
                            "port": c.port,
                            "database_name": c.database_name,
                            "access_mode": c.access_mode,
                        })
                    })
                    .collect();
                Ok(json!({ "connections": enabled }))
            }
            Err(_) => Err("Gagal memuat daftar koneksi database.".into()),
        },
        "db_list_tables" if opts.database => {
            let conn_name = args.get("connection_name").and_then(Value::as_str).unwrap_or("");
            match load_enabled_conn(conn_repo, user_id, conn_name) {
                Ok(secret) => list_db_tables(&secret).await,
                Err(e) => Err(e),
            }
        }
        "db_describe_table" if opts.database => {
            let conn_name = args.get("connection_name").and_then(Value::as_str).unwrap_or("");
            let table_name = args.get("table_name").and_then(Value::as_str).unwrap_or("");
            match load_enabled_conn(conn_repo, user_id, conn_name) {
                Ok(secret) => describe_db_table(&secret, table_name).await,
                Err(e) => Err(e),
            }
        }
        "db_query" if opts.database => {
            let conn_name = args.get("connection_name").and_then(Value::as_str).unwrap_or("");
            let sql = args.get("sql").and_then(Value::as_str).unwrap_or("");
            match load_enabled_conn(conn_repo, user_id, conn_name) {
                Ok(secret) => execute_db_query(&secret, sql).await,
                Err(e) => Err(e),
            }
        }
        "web_search" if opts.internet => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            run_web_search(q).await
        }
        "web_fetch" if opts.internet => {
            let url = args.get("url").and_then(Value::as_str).unwrap_or("");
            run_web_fetch(url).await
        }
        "lan_dns_lookup" if opts.lan => {
            let host = args.get("hostname").and_then(Value::as_str).unwrap_or("");
            run_lan_dns_lookup(host).await
        }
        "lan_tcp_check" if opts.lan => {
            let host = args.get("host").and_then(Value::as_str).unwrap_or("");
            let port = args.get("port").and_then(Value::as_u64).unwrap_or(0) as u16;
            run_lan_tcp_check(host, port).await
        }
        "lan_http_get" if opts.lan => {
            let url = args.get("url").and_then(Value::as_str).unwrap_or("");
            run_lan_http_get(url).await
        }
        _ => Err(format!("Tool '{name}' tidak aktif atau tidak dikenal.")),
    };

    match result {
        Ok(val) => (true, val),
        Err(msg) => (false, json!({ "error": msg })),
    }
}

fn load_enabled_conn(
    conn_repo: &DbConnectionRepo,
    user_id: &str,
    conn_name: &str,
) -> Result<crate::models::DbConnectionSecret, String> {
    let secret = conn_repo
        .find_by_name(user_id, conn_name)
        .map_err(|_| "Gagal membaca konfigurasi koneksi database.".to_string())?
        .ok_or_else(|| format!("Koneksi database '{conn_name}' tidak ditemukan."))?;
    if !secret.view.enabled {
        return Err(format!("Koneksi database '{conn_name}' sedang dinonaktifkan."));
    }
    Ok(secret)
}
