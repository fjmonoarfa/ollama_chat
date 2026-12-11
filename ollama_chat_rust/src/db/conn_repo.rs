use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::{
    db::{utc_now_iso, Database},
    error::AppError,
    models::{DbConnectionCreate, DbConnectionSecret, DbConnectionUpdate, DbConnectionView},
    security::csrf::{decrypt_secret, encrypt_secret},
};

fn db_err(err: rusqlite::Error) -> AppError {
    AppError::internal(format!("Galat basis data koneksi eksternal: {err}"))
}

fn row_to_view(row: &Row<'_>) -> rusqlite::Result<DbConnectionView> {
    Ok(DbConnectionView {
        id: row.get("id")?,
        name: row.get("name")?,
        driver: row.get("driver")?,
        host: row.get("host")?,
        port: row.get::<_, i64>("port")? as u16,
        database_name: row.get("database_name")?,
        username: row.get("username")?,
        access_mode: row.get("access_mode")?,
        enabled: row.get::<_, i64>("enabled")? != 0,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

#[derive(Debug, Clone)]
pub struct DbConnectionRepo {
    db: Database,
    secret_key: Vec<u8>,
}

impl DbConnectionRepo {
    pub fn new(db: Database, secret_key: Vec<u8>) -> Self {
        Self { db, secret_key }
    }

    pub fn create(&self, user_id: &str, input: &DbConnectionCreate) -> Result<DbConnectionView, AppError> {
        if self.find_by_name(user_id, &input.name)?.is_some() {
            return Err(AppError::validation(format!(
                "Koneksi dengan nama '{}' sudah ada.",
                input.name
            )));
        }
        let id = Uuid::new_v4().simple().to_string();
        let now = utc_now_iso();
        let password_enc = encrypt_secret(&self.secret_key, &input.password);
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.execute(
            "INSERT INTO db_connections (id, user_id, name, driver, host, port, database_name, username, password_enc, access_mode, enabled, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, ?11, ?12)",
            params![
                id,
                user_id,
                input.name,
                input.driver,
                input.host,
                input.port as i64,
                input.database_name,
                input.username,
                password_enc,
                input.access_mode,
                now,
                now
            ],
        )
        .map_err(db_err)?;
        self.get_view(user_id, &id)?
            .ok_or_else(|| AppError::internal("Gagal memuat koneksi DB baru."))
    }

    pub fn list_for_user(&self, user_id: &str) -> Result<Vec<DbConnectionView>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut stmt = conn
            .prepare("SELECT * FROM db_connections WHERE user_id = ?1 ORDER BY created_at DESC")
            .map_err(db_err)?;
        let rows = stmt.query_map(params![user_id], row_to_view).map_err(db_err)?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r.map_err(db_err)?);
        }
        Ok(list)
    }

    pub fn get_view(&self, user_id: &str, conn_id: &str) -> Result<Option<DbConnectionView>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.query_row(
            "SELECT * FROM db_connections WHERE id = ?1 AND user_id = ?2",
            params![conn_id, user_id],
            row_to_view,
        )
        .optional()
        .map_err(db_err)
    }

    pub fn find_by_name(&self, user_id: &str, name: &str) -> Result<Option<DbConnectionSecret>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let row = conn
            .query_row(
                "SELECT * FROM db_connections WHERE user_id = ?1 AND name = ?2 COLLATE NOCASE",
                params![user_id, name.trim()],
                |r| Ok((row_to_view(r)?, r.get::<_, String>("password_enc")?)),
            )
            .optional()
            .map_err(db_err)?;
        Ok(row.and_then(|(view, enc)| {
            let password = decrypt_secret(&self.secret_key, &enc)?;
            Some(DbConnectionSecret { view, password })
        }))
    }

    pub fn get_secret_by_id(&self, user_id: &str, conn_id: &str) -> Result<Option<DbConnectionSecret>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let row = conn
            .query_row(
                "SELECT * FROM db_connections WHERE id = ?1 AND user_id = ?2",
                params![conn_id, user_id],
                |r| Ok((row_to_view(r)?, r.get::<_, String>("password_enc")?)),
            )
            .optional()
            .map_err(db_err)?;
        Ok(row.and_then(|(view, enc)| {
            let password = decrypt_secret(&self.secret_key, &enc)?;
            Some(DbConnectionSecret { view, password })
        }))
    }

    pub fn update(&self, user_id: &str, conn_id: &str, patch: &DbConnectionUpdate) -> Result<Option<DbConnectionView>, AppError> {
        if self.get_view(user_id, conn_id)?.is_none() {
            return Ok(None);
        }
        let now = utc_now_iso();
        let conn = self.db.open_connection().map_err(db_err)?;
        if let Some(ref mode) = patch.access_mode {
            if mode != "read_only" && mode != "read_write" {
                return Err(AppError::validation("access_mode harus 'read_only' atau 'read_write'."));
            }
            conn.execute(
                "UPDATE db_connections SET access_mode = ?1, updated_at = ?2 WHERE id = ?3 AND user_id = ?4",
                params![mode, now, conn_id, user_id],
            )
            .map_err(db_err)?;
        }
        if let Some(enabled) = patch.enabled {
            conn.execute(
                "UPDATE db_connections SET enabled = ?1, updated_at = ?2 WHERE id = ?3 AND user_id = ?4",
                params![if enabled { 1 } else { 0 }, now, conn_id, user_id],
            )
            .map_err(db_err)?;
        }
        self.get_view(user_id, conn_id)
    }

    pub fn delete(&self, user_id: &str, conn_id: &str) -> Result<bool, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let rows = conn
            .execute(
                "DELETE FROM db_connections WHERE id = ?1 AND user_id = ?2",
                params![conn_id, user_id],
            )
            .map_err(db_err)?;
        Ok(rows > 0)
    }
}
