"""Repository for conversation CRUD, pinning, cursor updates, and safe search."""

from __future__ import annotations

import sqlite3
import uuid
from typing import Any

from app.repositories.db import Database, utc_now_iso
from app.repositories.models import ConversationRecord


def _escape_like(term: str) -> str:
    return term.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")


def _row_to_conversation(row: sqlite3.Row) -> ConversationRecord:
    return ConversationRecord(
        id=row["id"],
        title=row["title"],
        model=row["model"],
        system_prompt=row["system_prompt"],
        pinned=bool(row["pinned"]),
        active_leaf_id=row["active_leaf_id"],
        created_at=row["created_at"],
        updated_at=row["updated_at"],
    )


class ConversationRepository:
    """Parameterized SQLite queries for conversations."""

    def __init__(self, db: Database) -> None:
        self._db = db

    def create(
        self,
        *,
        title: str,
        model: str,
        system_prompt: str = "",
    ) -> ConversationRecord:
        conv_id = uuid.uuid4().hex
        now = utc_now_iso()
        clean_title = title.strip() or "Obrolan Baru"
        with self._db.transaction() as conn:
            conn.execute(
                """
                INSERT INTO conversations (id, title, model, system_prompt, pinned, created_at, updated_at)
                VALUES (?, ?, ?, ?, 0, ?, ?)
                """,
                (conv_id, clean_title, model, system_prompt, now, now),
            )
            conn.execute(
                "INSERT INTO chat_cursors (conversation_id, active_leaf_id) VALUES (?, NULL)",
                (conv_id,),
            )
        return ConversationRecord(
            id=conv_id,
            title=clean_title,
            model=model,
            system_prompt=system_prompt,
            pinned=False,
            active_leaf_id=None,
            created_at=now,
            updated_at=now,
        )

    def get(self, conversation_id: str) -> ConversationRecord | None:
        with self._db.connect() as conn:
            row = conn.execute(
                """
                SELECT c.*, cc.active_leaf_id
                FROM conversations c
                LEFT JOIN chat_cursors cc ON cc.conversation_id = c.id
                WHERE c.id = ?
                """,
                (conversation_id,),
            ).fetchone()
        return _row_to_conversation(row) if row is not None else None

    def list_all(self, query: str | None = None, limit: int = 200) -> tuple[ConversationRecord, ...]:
        cleaned = (query or "").strip()
        with self._db.connect() as conn:
            if not cleaned:
                rows = conn.execute(
                    """
                    SELECT c.*, cc.active_leaf_id
                    FROM conversations c
                    LEFT JOIN chat_cursors cc ON cc.conversation_id = c.id
                    ORDER BY c.pinned DESC, c.updated_at DESC
                    LIMIT ?
                    """,
                    (limit,),
                ).fetchall()
            else:
                pattern = f"%{_escape_like(cleaned)}%"
                rows = conn.execute(
                    """
                    SELECT c.*, cc.active_leaf_id
                    FROM conversations c
                    LEFT JOIN chat_cursors cc ON cc.conversation_id = c.id
                    WHERE c.title LIKE ? ESCAPE '\\'
                       OR EXISTS (
                           SELECT 1 FROM messages m
                           WHERE m.conversation_id = c.id
                             AND m.content LIKE ? ESCAPE '\\'
                       )
                    ORDER BY c.pinned DESC, c.updated_at DESC
                    LIMIT ?
                    """,
                    (pattern, pattern, limit),
                ).fetchall()
        return tuple(_row_to_conversation(row) for row in rows)

    def update(
        self,
        conversation_id: str,
        *,
        title: str | None = None,
        pinned: bool | None = None,
        model: str | None = None,
        system_prompt: str | None = None,
        active_leaf_id: str | None = None,
    ) -> ConversationRecord | None:
        fields: list[str] = []
        params: list[Any] = []
        if title is not None:
            fields.append("title = ?")
            params.append(title.strip())
        if pinned is not None:
            fields.append("pinned = ?")
            params.append(1 if pinned else 0)
        if model is not None:
            fields.append("model = ?")
            params.append(model)
        if system_prompt is not None:
            fields.append("system_prompt = ?")
            params.append(system_prompt)

        with self._db.transaction() as conn:
            exists = conn.execute(
                "SELECT 1 FROM conversations WHERE id = ?",
                (conversation_id,),
            ).fetchone()
            if exists is None:
                return None

            if fields:
                fields.append("updated_at = ?")
                params.append(utc_now_iso())
                params.append(conversation_id)
                conn.execute(
                    f"UPDATE conversations SET {', '.join(fields)} WHERE id = ?",
                    tuple(params),
                )
            if active_leaf_id is not None:
                valid_leaf = conn.execute(
                    "SELECT id FROM messages WHERE id = ? AND conversation_id = ?",
                    (active_leaf_id, conversation_id),
                ).fetchone()
                if valid_leaf is None:
                    raise ValueError("Pesan cabang aktif tidak ditemukan pada obrolan ini.")
                conn.execute(
                    """
                    INSERT INTO chat_cursors (conversation_id, active_leaf_id)
                    VALUES (?, ?)
                    ON CONFLICT(conversation_id) DO UPDATE SET active_leaf_id = excluded.active_leaf_id
                    """,
                    (conversation_id, active_leaf_id),
                )

        return self.get(conversation_id)

    def delete(self, conversation_id: str) -> bool:
        with self._db.transaction() as conn:
            cursor = conn.execute("DELETE FROM conversations WHERE id = ?", (conversation_id,))
            return cursor.rowcount > 0

    def delete_all(self) -> int:
        with self._db.transaction() as conn:
            cursor = conn.execute("DELETE FROM conversations")
            return cursor.rowcount
