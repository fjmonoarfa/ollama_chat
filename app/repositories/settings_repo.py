"""Repository for persisted generation settings with immutable defaults."""

from __future__ import annotations

import json
from typing import Any, Callable, Mapping, TypeVar

from app.repositories.db import Database, utc_now_iso
from app.repositories.models import SettingsRecord

T = TypeVar("T")

DEFAULT_SYSTEM_PROMPT = (
    "Anda adalah asisten AI yang cerdas, akurat, dan ramah. "
    "Jawab pertanyaan dengan jelas, terstruktur, dan gunakan Markdown bila membantu."
)


def _safe_coerce(value: Any, caster: Callable[[Any], T], fallback: T) -> T:
    if value is None:
        return fallback
    try:
        return caster(value)
    except (ValueError, TypeError):
        return fallback


class SettingsRepository:
    """Key-value settings repository backed by SQLite."""

    def __init__(self, db: Database, *, default_model: str) -> None:
        self._db = db
        self._defaults = SettingsRecord(
            default_model=default_model,
            system_prompt=DEFAULT_SYSTEM_PROMPT,
            temperature=0.7,
            top_p=0.9,
            top_k=40,
            num_ctx=8192,
            num_predict=-1,
            repeat_penalty=1.1,
            think_default=True,
        )

    @property
    def defaults(self) -> SettingsRecord:
        return self._defaults

    def get_settings(self) -> SettingsRecord:
        with self._db.connect() as conn:
            rows = conn.execute("SELECT key, value FROM settings").fetchall()

        merged: dict[str, Any] = self._defaults.to_dict()
        for row in rows:
            key = row["key"]
            if key not in merged:
                continue
            try:
                merged[key] = json.loads(row["value"])
            except json.JSONDecodeError:
                continue

        d = self._defaults
        return SettingsRecord(
            default_model=_safe_coerce(merged.get("default_model"), str, d.default_model) or d.default_model,
            system_prompt=_safe_coerce(merged.get("system_prompt"), str, d.system_prompt),
            temperature=_safe_coerce(merged.get("temperature"), float, d.temperature),
            top_p=_safe_coerce(merged.get("top_p"), float, d.top_p),
            top_k=_safe_coerce(merged.get("top_k"), int, d.top_k),
            num_ctx=_safe_coerce(merged.get("num_ctx"), int, d.num_ctx),
            num_predict=_safe_coerce(merged.get("num_predict"), int, d.num_predict),
            repeat_penalty=_safe_coerce(merged.get("repeat_penalty"), float, d.repeat_penalty),
            think_default=bool(merged.get("think_default")) if merged.get("think_default") is not None else d.think_default,
        )

    def update_settings(self, updates: Mapping[str, Any]) -> SettingsRecord:
        allowed_keys = set(self._defaults.to_dict().keys())
        now = utc_now_iso()
        with self._db.transaction() as conn:
            for key, value in updates.items():
                if key not in allowed_keys or value is None:
                    continue
                conn.execute(
                    """
                    INSERT INTO settings (key, value, updated_at)
                    VALUES (?, ?, ?)
                    ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at
                    """,
                    (key, json.dumps(value), now),
                )
        return self.get_settings()

    def reset_settings(self) -> SettingsRecord:
        with self._db.transaction() as conn:
            conn.execute("DELETE FROM settings")
        return self.get_settings()
