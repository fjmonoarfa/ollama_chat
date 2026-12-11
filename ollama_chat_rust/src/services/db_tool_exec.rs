use std::time::Duration;

use mysql_async::{prelude::Queryable, OptsBuilder, Pool, Value as MySqlValue};
use serde_json::{json, Map, Value};
use tokio::time::timeout;
use tokio_postgres::{types::Type as PgType, Config as PgConfig, NoTls, Row as PgRow};

use crate::models::DbConnectionSecret;

const MAX_ROWS: usize = 80;
const DB_TIMEOUT: Duration = Duration::from_secs(10);

fn strip_sql_comments_and_strings(sql: &str) -> (String, bool) {
    // Strips comments and checks if there is a semicolon outside string literals (after removing trailing ;)
    let trimmed = sql.trim().trim_end_matches(';').trim();
    let chars: Vec<char> = trimmed.chars().collect();
    let mut cleaned = String::with_capacity(chars.len());
    let mut i = 0usize;
    let mut has_semicolon = false;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '-' && i + 1 < chars.len() && chars[i + 1] == '-' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            cleaned.push(' ');
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            cleaned.push(' ');
            continue;
        }
        if ch == '\'' || ch == '"' || ch == '`' {
            let quote = ch;
            cleaned.push(' ');
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    if i + 1 < chars.len() && chars[i + 1] == quote {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if ch == ';' {
            has_semicolon = true;
        }
        cleaned.push(ch);
        i += 1;
    }

    (cleaned, has_semicolon)
}

pub fn validate_sql_for_mode(raw_sql: &str, access_mode: &str) -> Result<String, String> {
    let trimmed = raw_sql.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return Err("Query SQL tidak boleh kosong.".into());
    }
    let (cleaned, has_semicolon) = strip_sql_comments_and_strings(trimmed);
    if has_semicolon {
        return Err("Multi-statement SQL (tanda ';' di tengah query) tidak diizinkan demi keamanan.".into());
    }

    let upper = cleaned.to_ascii_uppercase();
    let tokens: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .collect();
    let first_kw = tokens.first().copied().unwrap_or("");
    if upper.contains("INTO OUTFILE") || upper.contains("INTO DUMPFILE") || tokens.contains(&"LOAD_FILE") {
        return Err("Operasi file sistem melalui SQL tidak diizinkan.".into());
    }

    if access_mode == "read_only" {
        let allowed = matches!(first_kw, "SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "WITH");
        if !allowed {
            return Err(format!(
                "Koneksi ini dalam mode Read-Only (Opsi A). Perintah '{first_kw}' ditolak; hanya SELECT/SHOW/DESCRIBE/EXPLAIN yang diizinkan."
            ));
        }
        if first_kw == "WITH"
            && ["INSERT", "UPDATE", "DELETE", "MERGE", "DROP", "ALTER", "CREATE", "TRUNCATE"]
                .iter()
                .any(|kw| tokens.contains(kw))
        {
            return Err("CTE (WITH) dengan modifikasi data ditolak pada mode Read-Only.".into());
        }
    } else if access_mode == "read_write" {
        let allowed = matches!(
            first_kw,
            "SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "WITH" | "INSERT" | "UPDATE" | "DELETE"
        );
        if !allowed {
            return Err(format!(
                "Perintah DDL/administrasi '{first_kw}' tidak diizinkan melalui tool AI (hanya SELECT/INSERT/UPDATE/DELETE)."
            ));
        }
        if ["DROP", "TRUNCATE", "ALTER", "GRANT", "REVOKE"]
            .iter()
            .any(|kw| tokens.contains(kw))
        {
            return Err("Perintah DDL/hak akses (DROP/TRUNCATE/ALTER/GRANT) ditolak.".into());
        }
    } else {
        return Err("Mode akses koneksi database tidak dikenal.".into());
    }

    Ok(trimmed.to_string())
}

pub async fn test_db_connection(secret: &DbConnectionSecret) -> Result<String, String> {
    let v = &secret.view;
    let res = execute_db_query(secret, "SELECT 1 AS ok").await?;
    Ok(format!(
        "Koneksi '{}' ({} {}:{}/{}) berhasil terhubung! Mode: {}.",
        v.name, v.driver, v.host, v.port, v.database_name, v.access_mode
    ))
    .map(|msg| {
        let _ = res;
        msg
    })
}

pub async fn list_db_tables(secret: &DbConnectionSecret) -> Result<Value, String> {
    let sql = if secret.view.driver == "postgres" {
        "SELECT table_schema, table_name, table_type FROM information_schema.tables \
         WHERE table_schema NOT IN ('pg_catalog', 'information_schema') \
         ORDER BY table_schema, table_name LIMIT 100"
    } else {
        "SELECT table_schema, table_name, table_type FROM information_schema.tables \
         WHERE table_schema = DATABASE() ORDER BY table_name LIMIT 100"
    };
    execute_db_query(secret, sql).await
}

pub async fn describe_db_table(secret: &DbConnectionSecret, table_name: &str) -> Result<Value, String> {
    let clean_table = table_name.trim();
    if clean_table.is_empty()
        || !clean_table
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
    {
        return Err("Nama tabel tidak valid.".into());
    }
    let just_table = clean_table.rsplit('.').next().unwrap_or(clean_table);
    let sql = if secret.view.driver == "postgres" {
        format!(
            "SELECT column_name, data_type, is_nullable, column_default \
             FROM information_schema.columns WHERE table_name = '{just_table}' \
             ORDER BY ordinal_position LIMIT 100"
        )
    } else {
        format!(
            "SELECT column_name, column_type, is_nullable, column_key, column_default \
             FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = '{just_table}' \
             ORDER BY ordinal_position LIMIT 100"
        )
    };
    execute_db_query(secret, &sql).await
}

pub async fn execute_db_query(secret: &DbConnectionSecret, raw_sql: &str) -> Result<Value, String> {
    let sql = validate_sql_for_mode(raw_sql, &secret.view.access_mode)?;
    match secret.view.driver.as_str() {
        "postgres" => execute_postgres(secret, &sql).await,
        "mysql" => execute_mysql(secret, &sql).await,
        other => Err(format!("Driver database tidak didukung: {other}")),
    }
}

async fn execute_postgres(secret: &DbConnectionSecret, sql: &str) -> Result<Value, String> {
    let v = &secret.view;
    let mut cfg = PgConfig::new();
    cfg.host(&v.host)
        .port(v.port)
        .dbname(&v.database_name)
        .user(&v.username)
        .password(&secret.password)
        .connect_timeout(Duration::from_secs(6));

    let (client, connection) = timeout(DB_TIMEOUT, cfg.connect(NoTls))
        .await
        .map_err(|_| "Waktu koneksi PostgreSQL habis.".to_string())?
        .map_err(|e| format!("Gagal terhubung ke PostgreSQL: {e}"))?;

    let conn_task = tokio::spawn(async move {
        let _ = connection.await;
    });

    let read_only = v.access_mode == "read_only";
    if read_only {
        client
            .batch_execute("BEGIN READ ONLY")
            .await
            .map_err(|e| format!("Gagal memulai transaksi READ ONLY: {e}"))?;
    }

    let first_kw = sql.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
    let result = if matches!(first_kw.as_str(), "SELECT" | "SHOW" | "EXPLAIN" | "WITH") {
        let rows = timeout(DB_TIMEOUT, client.query(sql, &[]))
            .await
            .map_err(|_| "Waktu eksekusi query PostgreSQL habis.".to_string())?
            .map_err(|e| format!("Galat query PostgreSQL: {e}"))?;
        let total = rows.len();
        let json_rows: Vec<Value> = rows.iter().take(MAX_ROWS).map(pg_row_to_json).collect();
        Ok(json!({
            "connection": v.name,
            "driver": "postgres",
            "access_mode": v.access_mode,
            "row_count": total,
            "truncated": total > MAX_ROWS,
            "rows": json_rows,
        }))
    } else {
        let affected = timeout(DB_TIMEOUT, client.execute(sql, &[]))
            .await
            .map_err(|_| "Waktu eksekusi perintah PostgreSQL habis.".to_string())?
            .map_err(|e| format!("Galat eksekusi PostgreSQL: {e}"))?;
        Ok(json!({
            "connection": v.name,
            "driver": "postgres",
            "access_mode": v.access_mode,
            "affected_rows": affected,
        }))
    };

    if read_only {
        let _ = client.batch_execute("COMMIT").await;
    }
    drop(client);
    conn_task.abort();
    result
}

fn pg_row_to_json(row: &PgRow) -> Value {
    let mut map = Map::new();
    for (idx, col) in row.columns().iter().enumerate() {
        let val = pg_col_to_value(row, idx, col.type_());
        map.insert(col.name().to_string(), val);
    }
    Value::Object(map)
}

fn pg_col_to_value(row: &PgRow, idx: usize, ty: &PgType) -> Value {
    match *ty {
        PgType::BOOL => row.try_get::<_, Option<bool>>(idx).ok().flatten().map(Value::Bool).unwrap_or(Value::Null),
        PgType::INT2 => row.try_get::<_, Option<i16>>(idx).ok().flatten().map(|n| json!(n)).unwrap_or(Value::Null),
        PgType::INT4 => row.try_get::<_, Option<i32>>(idx).ok().flatten().map(|n| json!(n)).unwrap_or(Value::Null),
        PgType::INT8 => row.try_get::<_, Option<i64>>(idx).ok().flatten().map(|n| json!(n)).unwrap_or(Value::Null),
        PgType::FLOAT4 => row.try_get::<_, Option<f32>>(idx).ok().flatten().map(|n| json!(n)).unwrap_or(Value::Null),
        PgType::FLOAT8 => row.try_get::<_, Option<f64>>(idx).ok().flatten().map(|n| json!(n)).unwrap_or(Value::Null),
        PgType::JSON | PgType::JSONB => row
            .try_get::<_, Option<Value>>(idx)
            .ok()
            .flatten()
            .unwrap_or(Value::Null),
        _ => row
            .try_get::<_, Option<String>>(idx)
            .ok()
            .flatten()
            .map(Value::String)
            .unwrap_or(Value::Null),
    }
}

async fn execute_mysql(secret: &DbConnectionSecret, sql: &str) -> Result<Value, String> {
    let v = &secret.view;
    let opts = OptsBuilder::default()
        .ip_or_hostname(&v.host)
        .tcp_port(v.port)
        .db_name(Some(&v.database_name))
        .user(Some(&v.username))
        .pass(Some(&secret.password));

    let pool = Pool::new(opts);
    let exec_res = timeout(DB_TIMEOUT, async {
        let mut conn = pool
            .get_conn()
            .await
            .map_err(|e| format!("Gagal terhubung ke MySQL: {e}"))?;
        if v.access_mode == "read_only" {
            conn.query_drop("SET SESSION TRANSACTION READ ONLY")
                .await
                .map_err(|e| format!("Gagal menyetel sesi READ ONLY MySQL: {e}"))?;
        }

        let first_kw = sql.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
        if matches!(first_kw.as_str(), "SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "WITH") {
            let mut result_set = conn
                .query_iter(sql)
                .await
                .map_err(|e| format!("Galat query MySQL: {e}"))?;
            let cols: Vec<String> = result_set
                .columns_ref()
                .iter()
                .map(|c| c.name_str().to_string())
                .collect();
            let raw_rows: Vec<mysql_async::Row> = result_set
                .collect()
                .await
                .map_err(|e| format!("Gagal membaca baris MySQL: {e}"))?;
            let total = raw_rows.len();
            let json_rows: Vec<Value> = raw_rows
                .into_iter()
                .take(MAX_ROWS)
                .map(|row| mysql_row_to_json(row, &cols))
                .collect();
            Ok(json!({
                "connection": v.name,
                "driver": "mysql",
                "access_mode": v.access_mode,
                "row_count": total,
                "truncated": total > MAX_ROWS,
                "rows": json_rows,
            }))
        } else {
            conn.query_drop(sql)
                .await
                .map_err(|e| format!("Galat eksekusi MySQL: {e}"))?;
            let affected = conn.affected_rows();
            Ok(json!({
                "connection": v.name,
                "driver": "mysql",
                "access_mode": v.access_mode,
                "affected_rows": affected,
            }))
        }
    })
    .await;

    let _ = pool.disconnect().await;
    match exec_res {
        Ok(inner) => inner,
        Err(_) => Err("Waktu eksekusi query MySQL habis.".into()),
    }
}

fn mysql_row_to_json(mut row: mysql_async::Row, cols: &[String]) -> Value {
    let mut map = Map::new();
    for (idx, name) in cols.iter().enumerate() {
        let val = row.take_opt::<MySqlValue, _>(idx).and_then(Result::ok);
        let json_val = match val {
            None | Some(MySqlValue::NULL) => Value::Null,
            Some(MySqlValue::Bytes(b)) => Value::String(String::from_utf8_lossy(&b).to_string()),
            Some(MySqlValue::Int(n)) => json!(n),
            Some(MySqlValue::UInt(n)) => json!(n),
            Some(MySqlValue::Float(f)) => json!(f),
            Some(MySqlValue::Double(d)) => json!(d),
            Some(MySqlValue::Date(y, m, d, h, min, s, _)) => {
                if h == 0 && min == 0 && s == 0 {
                    Value::String(format!("{y:04}-{m:02}-{d:02}"))
                } else {
                    Value::String(format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}"))
                }
            }
            Some(MySqlValue::Time(neg, d, h, m, s, _)) => {
                let sign = if neg { "-" } else { "" };
                let total_h = d * 24 + u32::from(h);
                Value::String(format!("{sign}{total_h:02}:{m:02}:{s:02}"))
            }
        };
        map.insert(name.clone(), json_val);
    }
    Value::Object(map)
}
