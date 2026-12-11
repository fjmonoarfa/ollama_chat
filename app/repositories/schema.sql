CREATE TABLE IF NOT EXISTS conversations (
    id            TEXT PRIMARY KEY,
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

CREATE INDEX IF NOT EXISTS idx_conversations_sidebar
    ON conversations(pinned DESC, updated_at DESC);

CREATE INDEX IF NOT EXISTS idx_messages_tree
    ON messages(conversation_id, parent_id, created_at);

CREATE INDEX IF NOT EXISTS idx_attachments_message
    ON attachments(message_id);
