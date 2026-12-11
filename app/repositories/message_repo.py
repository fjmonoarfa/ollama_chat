"""Repository for tree-structured messages, attachments, and Recursive CTE path assembly."""

from __future__ import annotations

import sqlite3
import uuid

from app.repositories.db import Database, utc_now_iso
from app.repositories.models import AttachmentRecord, MessageRecord
from app.security.validation import ValidatedAttachment


def _row_to_attachment(row: sqlite3.Row) -> AttachmentRecord:
    return AttachmentRecord(
        id=row["id"],
        message_id=row["message_id"],
        name=row["name"],
        kind=row["kind"],
        mime_type=row["mime_type"],
        size_bytes=int(row["size_bytes"]),
        text_content=row["text_content"],
        data_base64=row["data_base64"],
        created_at=row["created_at"],
    )


def _row_to_message(
    row: sqlite3.Row,
    attachments_map: dict[str, list[AttachmentRecord]],
) -> MessageRecord:
    msg_id = row["id"]
    return MessageRecord(
        id=msg_id,
        conversation_id=row["conversation_id"],
        parent_id=row["parent_id"],
        role=row["role"],
        content=row["content"],
        thinking=row["thinking"],
        thinking_duration_ms=int(row["thinking_duration_ms"] or 0),
        model=row["model"],
        status=row["status"],
        error_message=row["error_message"],
        prompt_tokens=row["prompt_tokens"],
        eval_tokens=row["eval_tokens"],
        eval_duration_ms=row["eval_duration_ms"],
        created_at=row["created_at"],
        attachments=tuple(attachments_map.get(msg_id, ())),
    )


def _insert_attachments(
    conn: sqlite3.Connection,
    msg_id: str,
    attachments: tuple[ValidatedAttachment, ...],
    now: str,
) -> tuple[AttachmentRecord, ...]:
    saved: list[AttachmentRecord] = []
    for item in attachments:
        att_id = uuid.uuid4().hex
        conn.execute(
            """
            INSERT INTO attachments (
                id, message_id, name, kind, mime_type,
                size_bytes, text_content, data_base64, created_at
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            """,
            (
                att_id,
                msg_id,
                item.name,
                item.kind,
                item.mime_type,
                item.size_bytes,
                item.text_content,
                item.data_base64,
                now,
            ),
        )
        saved.append(
            AttachmentRecord(
                id=att_id,
                message_id=msg_id,
                name=item.name,
                kind=item.kind,
                mime_type=item.mime_type,
                size_bytes=item.size_bytes,
                text_content=item.text_content,
                data_base64=item.data_base64,
                created_at=now,
            )
        )
    return tuple(saved)


class MessageRepository:
    """Parameterized SQLite queries for tree-branching messages and attachments."""

    def __init__(self, db: Database) -> None:
        self._db = db

    def create_message(
        self,
        *,
        conversation_id: str,
        parent_id: str | None,
        role: str,
        content: str,
        model: str | None,
        thinking: str = "",
        thinking_duration_ms: int = 0,
        status: str = "completed",
        attachments: tuple[ValidatedAttachment, ...] = (),
        update_cursor: bool = True,
    ) -> MessageRecord:
        msg_id = uuid.uuid4().hex
        now = utc_now_iso()

        with self._db.transaction() as conn:
            if parent_id is not None:
                valid_parent = conn.execute(
                    "SELECT 1 FROM messages WHERE id = ? AND conversation_id = ?",
                    (parent_id, conversation_id),
                ).fetchone()
                if valid_parent is None:
                    raise ValueError("Pesan induk (parent_id) tidak ditemukan pada obrolan ini.")

            conn.execute(
                """
                INSERT INTO messages (
                    id, conversation_id, parent_id, role, content, thinking,
                    thinking_duration_ms, model, status, created_at
                )
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                """,
                (
                    msg_id,
                    conversation_id,
                    parent_id,
                    role,
                    content,
                    thinking,
                    thinking_duration_ms,
                    model,
                    status,
                    now,
                ),
            )

            saved_attachments = _insert_attachments(conn, msg_id, attachments, now)

            if update_cursor:
                conn.execute(
                    """
                    INSERT INTO chat_cursors (conversation_id, active_leaf_id)
                    VALUES (?, ?)
                    ON CONFLICT(conversation_id) DO UPDATE SET active_leaf_id = excluded.active_leaf_id
                    """,
                    (conversation_id, msg_id),
                )
            conn.execute(
                "UPDATE conversations SET updated_at = ? WHERE id = ?",
                (now, conversation_id),
            )

        return MessageRecord(
            id=msg_id,
            conversation_id=conversation_id,
            parent_id=parent_id,
            role=role,
            content=content,
            thinking=thinking,
            thinking_duration_ms=thinking_duration_ms,
            model=model,
            status=status,
            error_message=None,
            prompt_tokens=None,
            eval_tokens=None,
            eval_duration_ms=None,
            created_at=now,
            attachments=saved_attachments,
        )

    def finalize_message(
        self,
        message_id: str,
        *,
        content: str,
        thinking: str,
        thinking_duration_ms: int,
        status: str,
        error_message: str | None = None,
        prompt_tokens: int | None = None,
        eval_tokens: int | None = None,
        eval_duration_ms: int | None = None,
    ) -> MessageRecord | None:
        now = utc_now_iso()
        with self._db.transaction() as conn:
            cursor = conn.execute(
                """
                UPDATE messages
                SET content = ?,
                    thinking = ?,
                    thinking_duration_ms = ?,
                    status = ?,
                    error_message = ?,
                    prompt_tokens = ?,
                    eval_tokens = ?,
                    eval_duration_ms = ?
                WHERE id = ?
                """,
                (
                    content,
                    thinking,
                    max(0, int(thinking_duration_ms)),
                    status,
                    error_message,
                    prompt_tokens,
                    eval_tokens,
                    eval_duration_ms,
                    message_id,
                ),
            )
            if cursor.rowcount == 0:
                return None
            row = conn.execute(
                "SELECT conversation_id FROM messages WHERE id = ?",
                (message_id,),
            ).fetchone()
            if row is not None:
                conn.execute(
                    "UPDATE conversations SET updated_at = ? WHERE id = ?",
                    (now, row["conversation_id"]),
                )
        return self.get_message(message_id)

    def get_message(self, message_id: str) -> MessageRecord | None:
        with self._db.connect() as conn:
            row = conn.execute("SELECT * FROM messages WHERE id = ?", (message_id,)).fetchone()
            if row is None:
                return None
            att_rows = conn.execute(
                "SELECT * FROM attachments WHERE message_id = ? ORDER BY created_at ASC",
                (message_id,),
            ).fetchall()
        att_map = {message_id: [_row_to_attachment(r) for r in att_rows]}
        return _row_to_message(row, att_map)

    def get_attachment(self, attachment_id: str) -> AttachmentRecord | None:
        with self._db.connect() as conn:
            row = conn.execute("SELECT * FROM attachments WHERE id = ?", (attachment_id,)).fetchone()
        return _row_to_attachment(row) if row is not None else None

    def get_conversation_tree(self, conversation_id: str) -> tuple[MessageRecord, ...]:
        with self._db.connect() as conn:
            msg_rows = conn.execute(
                """
                SELECT * FROM messages
                WHERE conversation_id = ?
                ORDER BY created_at ASC
                """,
                (conversation_id,),
            ).fetchall()
            att_rows = conn.execute(
                """
                SELECT a.* FROM attachments a
                JOIN messages m ON m.id = a.message_id
                WHERE m.conversation_id = ?
                ORDER BY a.created_at ASC
                """,
                (conversation_id,),
            ).fetchall()

        att_map: dict[str, list[AttachmentRecord]] = {}
        for att in att_rows:
            rec = _row_to_attachment(att)
            att_map.setdefault(rec.message_id, []).append(rec)

        return tuple(_row_to_message(row, att_map) for row in msg_rows)

    def get_linear_path(self, conversation_id: str, leaf_id: str | None) -> tuple[MessageRecord, ...]:
        """Return ordered root-to-leaf messages bounded strictly within conversation_id."""
        if not leaf_id:
            return ()

        with self._db.connect() as conn:
            rows = conn.execute(
                """
                WITH RECURSIVE lineage(id, depth) AS (
                    SELECT id, 0 FROM messages WHERE id = ? AND conversation_id = ?
                    UNION ALL
                    SELECT m.parent_id, l.depth + 1
                    FROM messages m
                    JOIN lineage l ON m.id = l.id
                    WHERE m.parent_id IS NOT NULL
                      AND m.conversation_id = ?
                      AND l.depth < 500
                )
                SELECT m.*
                FROM lineage l
                JOIN messages m ON m.id = l.id
                WHERE m.conversation_id = ?
                ORDER BY l.depth DESC
                """,
                (leaf_id, conversation_id, conversation_id, conversation_id),
            ).fetchall()
            if not rows:
                return ()
            msg_ids = [r["id"] for r in rows]
            placeholders = ",".join("?" for _ in msg_ids)
            att_rows = conn.execute(
                f"SELECT * FROM attachments WHERE message_id IN ({placeholders}) ORDER BY created_at ASC",
                tuple(msg_ids),
            ).fetchall()

        att_map: dict[str, list[AttachmentRecord]] = {}
        for att in att_rows:
            rec = _row_to_attachment(att)
            att_map.setdefault(rec.message_id, []).append(rec)

        return tuple(_row_to_message(row, att_map) for row in rows)
