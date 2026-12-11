use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::{
    db::{utc_now_iso, Database},
    error::AppError,
    models::{NotebookChunkHit, NotebookSourceView},
};

fn db_err(err: rusqlite::Error) -> AppError {
    AppError::internal(format!("Galat basis data Notebook: {err}"))
}

fn row_to_source(row: &Row<'_>) -> rusqlite::Result<NotebookSourceView> {
    Ok(NotebookSourceView {
        id: row.get("id")?,
        title: row.get("title")?,
        filename: row.get("filename")?,
        mime_type: row.get("mime_type")?,
        size_bytes: row.get::<_, i64>("size_bytes")?.max(0) as usize,
        char_count: row.get::<_, i64>("char_count")?.max(0) as usize,
        chunk_count: row.get::<_, i64>("chunk_count")?.max(0) as usize,
        enabled: row.get::<_, i64>("enabled")? != 0,
        preview_text: row.get("preview_text")?,
        created_at: row.get("created_at")?,
    })
}

/// Sanitize user search query into safe FTS5 OR-tokens so punctuation never causes FTS syntax errors.
fn build_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric())
        .map(str::trim)
        .filter(|t| t.chars().count() >= 2)
        .take(12)
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" OR "))
    }
}

#[derive(Debug, Clone)]
pub struct NotebookRepo {
    db: Database,
}

impl NotebookRepo {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create_source(
        &self,
        user_id: &str,
        title: &str,
        filename: &str,
        mime_type: &str,
        size_bytes: usize,
        char_count: usize,
        preview_text: &str,
        chunks: &[String],
    ) -> Result<NotebookSourceView, AppError> {
        let source_id = Uuid::new_v4().simple().to_string();
        let now = utc_now_iso();
        let mut conn = self.db.open_connection().map_err(db_err)?;
        let tx = conn.transaction().map_err(db_err)?;

        tx.execute(
            "INSERT INTO notebook_sources (id, user_id, title, filename, mime_type, size_bytes, char_count, chunk_count, enabled, preview_text, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10)",
            params![
                source_id,
                user_id,
                title,
                filename,
                mime_type,
                size_bytes as i64,
                char_count as i64,
                chunks.len() as i64,
                preview_text,
                now
            ],
        )
        .map_err(db_err)?;

        for (idx, chunk) in chunks.iter().enumerate() {
            tx.execute(
                "INSERT INTO notebook_chunks (source_id, user_id, chunk_index, content) VALUES (?1, ?2, ?3, ?4)",
                params![source_id, user_id, idx as i64, chunk],
            )
            .map_err(db_err)?;
        }

        tx.commit().map_err(db_err)?;
        self.get_source(user_id, &source_id)?
            .ok_or_else(|| AppError::internal("Gagal memuat sumber Notebook baru."))
    }

    pub fn list_sources(&self, user_id: &str) -> Result<Vec<NotebookSourceView>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut stmt = conn
            .prepare("SELECT * FROM notebook_sources WHERE user_id = ?1 ORDER BY created_at DESC")
            .map_err(db_err)?;
        let rows = stmt.query_map(params![user_id], row_to_source).map_err(db_err)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(db_err)?);
        }
        Ok(out)
    }

    pub fn get_source(&self, user_id: &str, source_id: &str) -> Result<Option<NotebookSourceView>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        conn.query_row(
            "SELECT * FROM notebook_sources WHERE id = ?1 AND user_id = ?2",
            params![source_id, user_id],
            row_to_source,
        )
        .optional()
        .map_err(db_err)
    }

    pub fn get_source_chunks(&self, user_id: &str, source_id: &str) -> Result<Vec<String>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut stmt = conn
            .prepare("SELECT content FROM notebook_chunks WHERE source_id = ?1 AND user_id = ?2 ORDER BY chunk_index ASC")
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![source_id, user_id], |r| r.get::<_, String>(0))
            .map_err(db_err)?;
        let mut chunks = Vec::new();
        for r in rows {
            chunks.push(r.map_err(db_err)?);
        }
        Ok(chunks)
    }

    pub fn toggle_source(&self, user_id: &str, source_id: &str, enabled: bool) -> Result<Option<NotebookSourceView>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let rows = conn
            .execute(
                "UPDATE notebook_sources SET enabled = ?1 WHERE id = ?2 AND user_id = ?3",
                params![if enabled { 1 } else { 0 }, source_id, user_id],
            )
            .map_err(db_err)?;
        if rows == 0 {
            return Ok(None);
        }
        self.get_source(user_id, source_id)
    }

    pub fn delete_source(&self, user_id: &str, source_id: &str) -> Result<bool, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let rows = conn
            .execute(
                "DELETE FROM notebook_sources WHERE id = ?1 AND user_id = ?2",
                params![source_id, user_id],
            )
            .map_err(db_err)?;
        Ok(rows > 0)
    }

    /// Retrieve top-K chunks across enabled Notebook sources via FTS5 BM25 (with first-chunk fallback).
    pub fn search_relevant_chunks(
        &self,
        user_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<NotebookChunkHit>, AppError> {
        let conn = self.db.open_connection().map_err(db_err)?;
        let mut hits = Vec::new();

        if let Some(fts_query) = build_fts_query(query) {
            let mut stmt = conn
                .prepare(
                    "SELECT c.source_id, s.filename, c.chunk_index, c.content \
                     FROM notebook_chunks_fts f \
                     JOIN notebook_chunks c ON c.id = f.rowid \
                     JOIN notebook_sources s ON s.id = c.source_id \
                     WHERE notebook_chunks_fts MATCH ?1 \
                       AND c.user_id = ?2 \
                       AND s.enabled = 1 \
                     ORDER BY bm25(notebook_chunks_fts) \
                     LIMIT ?3",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![fts_query, user_id, limit as i64], |r| {
                    Ok(NotebookChunkHit {
                        source_id: r.get(0)?,
                        filename: r.get(1)?,
                        chunk_index: r.get(2)?,
                        content: r.get(3)?,
                    })
                })
                .map_err(db_err)?;
            for r in rows {
                hits.push(r.map_err(db_err)?);
            }
        }

        // If query matched nothing (e.g. "ringkas dokumen ini"), return leading chunks of enabled sources
        if hits.is_empty() {
            let mut stmt = conn
                .prepare(
                    "SELECT c.source_id, s.filename, c.chunk_index, c.content \
                     FROM notebook_chunks c \
                     JOIN notebook_sources s ON s.id = c.source_id \
                     WHERE c.user_id = ?1 AND s.enabled = 1 \
                     ORDER BY s.created_at DESC, c.chunk_index ASC \
                     LIMIT ?2",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![user_id, limit as i64], |r| {
                    Ok(NotebookChunkHit {
                        source_id: r.get(0)?,
                        filename: r.get(1)?,
                        chunk_index: r.get(2)?,
                        content: r.get(3)?,
                    })
                })
                .map_err(db_err)?;
            for r in rows {
                hits.push(r.map_err(db_err)?);
            }
        }

        Ok(hits)
    }
}
