CREATE TABLE IF NOT EXISTS users (
    id            TEXT PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name  TEXT NOT NULL,
    email         TEXT NOT NULL DEFAULT '',
    password_hash TEXT NOT NULL DEFAULT '',
    auth_provider TEXT NOT NULL DEFAULT 'local' CHECK (auth_provider IN ('local', 'oidc')),
    role          TEXT NOT NULL DEFAULT 'user' CHECK (role IN ('admin', 'user')),
    is_active     INTEGER NOT NULL DEFAULT 1,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS conversations (
    id            TEXT PRIMARY KEY,
    user_id       TEXT REFERENCES users(id) ON DELETE CASCADE,
    title         TEXT NOT NULL DEFAULT 'Obrolan Baru',
    model         TEXT NOT NULL,
    system_prompt TEXT NOT NULL DEFAULT '',
    pinned        INTEGER NOT NULL DEFAULT 0,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS messages (
    id                   TEXT PRIMARY KEY,
    conversation_id      TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    parent_id            TEXT REFERENCES messages(id) ON DELETE CASCADE,
    role                 TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    content              TEXT NOT NULL DEFAULT '',
    thinking             TEXT NOT NULL DEFAULT '',
    thinking_duration_ms INTEGER NOT NULL DEFAULT 0,
    tool_events_json     TEXT NOT NULL DEFAULT '[]',
    model                TEXT,
    status               TEXT NOT NULL DEFAULT 'completed'
                         CHECK (status IN ('streaming', 'completed', 'stopped', 'error')),
    error_message        TEXT,
    prompt_tokens        INTEGER,
    eval_tokens          INTEGER,
    eval_duration_ms     INTEGER,
    created_at           TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS attachments (
    id           TEXT PRIMARY KEY,
    message_id   TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('text', 'image')),
    mime_type    TEXT NOT NULL,
    size_bytes   INTEGER NOT NULL DEFAULT 0,
    text_content TEXT NOT NULL DEFAULT '',
    data_base64  TEXT NOT NULL DEFAULT '',
    created_at   TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_cursors (
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    active_leaf_id  TEXT REFERENCES messages(id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

-- NotebookLM-style Knowledge Sources & FTS5 chunks
CREATE TABLE IF NOT EXISTS notebook_sources (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title         TEXT NOT NULL,
    filename      TEXT NOT NULL,
    mime_type     TEXT NOT NULL,
    size_bytes    INTEGER NOT NULL DEFAULT 0,
    char_count    INTEGER NOT NULL DEFAULT 0,
    chunk_count   INTEGER NOT NULL DEFAULT 0,
    enabled       INTEGER NOT NULL DEFAULT 1,
    preview_text  TEXT NOT NULL DEFAULT '',
    created_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notebook_chunks (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id   TEXT NOT NULL REFERENCES notebook_sources(id) ON DELETE CASCADE,
    user_id     TEXT NOT NULL,
    chunk_index INTEGER NOT NULL,
    content     TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS notebook_chunks_fts USING fts5(
    content,
    content='notebook_chunks',
    content_rowid='id',
    tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS trg_notebook_chunks_ai AFTER INSERT ON notebook_chunks BEGIN
    INSERT INTO notebook_chunks_fts(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER IF NOT EXISTS trg_notebook_chunks_ad AFTER DELETE ON notebook_chunks BEGIN
    INSERT INTO notebook_chunks_fts(notebook_chunks_fts, rowid, content) VALUES ('delete', old.id, old.content);
END;

-- External Database Connectors (MySQL / PostgreSQL) with Option A (read_only) & Option B (read_write)
CREATE TABLE IF NOT EXISTS db_connections (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    driver        TEXT NOT NULL CHECK (driver IN ('mysql', 'postgres')),
    host          TEXT NOT NULL,
    port          INTEGER NOT NULL,
    database_name TEXT NOT NULL,
    username      TEXT NOT NULL,
    password_enc  TEXT NOT NULL,
    access_mode   TEXT NOT NULL DEFAULT 'read_only' CHECK (access_mode IN ('read_only', 'read_write')),
    enabled       INTEGER NOT NULL DEFAULT 1,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_conversations_sidebar
    ON conversations(user_id, pinned DESC, updated_at DESC);

CREATE INDEX IF NOT EXISTS idx_messages_tree
    ON messages(conversation_id, parent_id, created_at);

CREATE INDEX IF NOT EXISTS idx_attachments_message
    ON attachments(message_id);

CREATE INDEX IF NOT EXISTS idx_notebook_sources_user
    ON notebook_sources(user_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_notebook_chunks_source
    ON notebook_chunks(source_id, chunk_index);

CREATE INDEX IF NOT EXISTS idx_db_connections_user
    ON db_connections(user_id, created_at DESC);
