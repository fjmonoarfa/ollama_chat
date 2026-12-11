use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use rusqlite::{params, OptionalExtension, Row};
use tracing::warn;
use uuid::Uuid;

use crate::{
    db::{utc_now_iso, Database},
    error::AppError,
    models::UserRecord,
    security::csrf::generate_token,
};

fn db_err(err: rusqlite::Error) -> AppError {
    AppError::internal(format!("Galat basis data pengguna: {err}"))
}

fn row_to_user(row: &Row<'_>) -> rusqlite::Result<UserRecord> {
    Ok(UserRecord {
        id: row.get("id")?,
        username: row.get("username")?,
        display_name: row.get("display_name")?,
        email: row.get("email")?,
        password_hash: row.get("password_hash")?,
        auth_provider: row.get("auth_provider")?,
        role: row.get("role")?,
        is_active: row.get::<_, i64>("is_active")? != 0,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn hash_password(password: &str) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| AppError::internal("Gagal meng-hash password."))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    if hash.is_empty() {
        return false;
    }
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

#[derive(Debug, Clone)]
pub struct UserRepo {
    db: Database,
}

impl UserRepo {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    /// Seed the initial local admin account (e.g., `fitra`) only when `users` table is empty.
    pub fn ensure_initial_admin(&self, username: &str, configured_password: Option<&str>) -> Result<(), AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .map_err(db_err)?;
        if count > 0 {
            return Ok(());
        }

        let clean_user = username.trim().to_ascii_lowercase();
        let password = match configured_password {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => {
                let generated = generate_token()[..16].to_string();
                warn!(
                    "INITIAL_ADMIN_PASSWORD tidak disetel; membuat password sementara untuk user '{clean_user}': {generated}"
                );
                generated
            }
        };

        self.create_local_user(&clean_user, &clean_user, "", &password, "admin")?;
        Ok(())
    }

    pub fn create_local_user(
        &self,
        username: &str,
        display_name: &str,
        email: &str,
        password: &str,
        role: &str,
    ) -> Result<UserRecord, AppError> {
        let clean_user = username.trim().to_ascii_lowercase();
        if self.get_by_username(&clean_user)?.is_some() {
            return Err(AppError::validation(format!("Username '{clean_user}' sudah terdaftar.")));
        }
        let id = Uuid::new_v4().simple().to_string();
        let now = utc_now_iso();
        let pw_hash = hash_password(password)?;
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.execute(
            "INSERT INTO users (id, username, display_name, email, password_hash, auth_provider, role, is_active, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'local', ?6, 1, ?7, ?8)",
            params![id, clean_user, display_name.trim(), email.trim(), pw_hash, role, now, now],
        )
        .map_err(db_err)?;
        self.get_by_id(&id)?
            .ok_or_else(|| AppError::internal("Gagal memuat user baru."))
    }

    pub fn upsert_oidc_user(
        &self,
        username: &str,
        display_name: &str,
        email: &str,
    ) -> Result<UserRecord, AppError> {
        let clean_user = username.trim().to_ascii_lowercase();
        if let Some(existing) = self.get_by_username(&clean_user)? {
            if !existing.is_active {
                return Err(AppError::Forbidden {
                    code: "USER_DISABLED",
                    message: "Akun Anda dinonaktifkan oleh administrator.".into(),
                });
            }
            let now = utc_now_iso();
            let conn = self.db.open_connection().map_err(db_err)?;
            conn.execute(
                "UPDATE users SET display_name = ?1, email = ?2, updated_at = ?3 WHERE id = ?4",
                params![display_name.trim(), email.trim(), now, existing.id],
            )
            .map_err(db_err)?;
            return self
                .get_by_id(&existing.id)?
                .ok_or_else(|| AppError::internal("User tidak ditemukan."));
        }

        let id = Uuid::new_v4().simple().to_string();
        let now = utc_now_iso();
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.execute(
            "INSERT INTO users (id, username, display_name, email, password_hash, auth_provider, role, is_active, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, '', 'oidc', 'user', 1, ?5, ?6)",
            params![id, clean_user, display_name.trim(), email.trim(), now, now],
        )
        .map_err(db_err)?;
        self.get_by_id(&id)?
            .ok_or_else(|| AppError::internal("Gagal membuat akun SSO."))
    }

    pub fn get_by_id(&self, id: &str) -> Result<Option<UserRecord>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.query_row("SELECT * FROM users WHERE id = ?1", params![id], row_to_user)
            .optional()
            .map_err(db_err)
    }

    pub fn get_by_username(&self, username: &str) -> Result<Option<UserRecord>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.query_row(
            "SELECT * FROM users WHERE username = ?1 COLLATE NOCASE",
            params![username.trim()],
            row_to_user,
        )
        .optional()
        .map_err(db_err)
    }

    pub fn list_all(&self) -> Result<Vec<UserRecord>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut stmt = conn
            .prepare("SELECT * FROM users ORDER BY created_at ASC")
            .map_err(db_err)?;
        let rows = stmt.query_map([], row_to_user).map_err(db_err)?;
        let mut users = Vec::new();
        for row in rows {
            users.push(row.map_err(db_err)?);
        }
        Ok(users)
    }

    pub fn update_user(
        &self,
        user_id: &str,
        display_name: Option<&str>,
        role: Option<&str>,
        is_active: Option<bool>,
        new_password: Option<&str>,
    ) -> Result<Option<UserRecord>, AppError> {
        if self.get_by_id(user_id)?.is_none() {
            return Ok(None);
        }
        let now = utc_now_iso();
        let conn = self.db.open_connection().map_err(db_err)?;
        if let Some(dn) = display_name {
            conn.execute(
                "UPDATE users SET display_name = ?1, updated_at = ?2 WHERE id = ?3",
                params![dn.trim(), now, user_id],
            )
            .map_err(db_err)?;
        }
        if let Some(r) = role {
            conn.execute(
                "UPDATE users SET role = ?1, updated_at = ?2 WHERE id = ?3",
                params![r, now, user_id],
            )
            .map_err(db_err)?;
        }
        if let Some(active) = is_active {
            conn.execute(
                "UPDATE users SET is_active = ?1, updated_at = ?2 WHERE id = ?3",
                params![if active { 1 } else { 0 }, now, user_id],
            )
            .map_err(db_err)?;
        }
        if let Some(pw) = new_password {
            let hash = hash_password(pw)?;
            conn.execute(
                "UPDATE users SET password_hash = ?1, updated_at = ?2 WHERE id = ?3",
                params![hash, now, user_id],
            )
            .map_err(db_err)?;
        }
        self.get_by_id(user_id)
    }

    pub fn delete_user(&self, user_id: &str) -> Result<bool, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let rows = conn
            .execute("DELETE FROM users WHERE id = ?1", params![user_id])
            .map_err(db_err)?;
        Ok(rows > 0)
    }
}
