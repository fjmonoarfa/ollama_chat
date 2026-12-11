"""Immutable domain dataclasses returned by repository methods."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class AttachmentRecord:
    """Persisted message attachment."""

    id: str
    message_id: str
    name: str
    kind: str
    mime_type: str
    size_bytes: int
    text_content: str = ""
    data_base64: str = ""
    created_at: str = ""

    def to_dict(self, *, include_payload: bool = False) -> dict[str, Any]:
        data: dict[str, Any] = {
            "id": self.id,
            "message_id": self.message_id,
            "name": self.name,
            "kind": self.kind,
            "mime_type": self.mime_type,
            "size_bytes": self.size_bytes,
            "created_at": self.created_at,
        }
        if include_payload:
            data["text_content"] = self.text_content
            data["data_base64"] = self.data_base64
        elif self.kind == "image" and self.data_base64:
            data["preview_url"] = f"/api/attachments/{self.id}"
        return data


@dataclass(frozen=True)
class ConversationRecord:
    """Persisted chat conversation summary."""

    id: str
    title: str
    model: str
    system_prompt: str
    pinned: bool
    active_leaf_id: str | None
    created_at: str
    updated_at: str

    def to_dict(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "title": self.title,
            "model": self.model,
            "system_prompt": self.system_prompt,
            "pinned": self.pinned,
            "active_leaf_id": self.active_leaf_id,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        }


@dataclass(frozen=True)
class MessageRecord:
    """Persisted user or assistant message node within a conversation tree."""

    id: str
    conversation_id: str
    parent_id: str | None
    role: str
    content: str
    thinking: str
    thinking_duration_ms: int
    model: str | None
    status: str
    error_message: str | None
    prompt_tokens: int | None
    eval_tokens: int | None
    eval_duration_ms: int | None
    created_at: str
    attachments: tuple[AttachmentRecord, ...] = ()

    def to_dict(self, *, include_attachment_payload: bool = False) -> dict[str, Any]:
        tokens_per_sec: float | None = None
        if self.eval_tokens and self.eval_duration_ms and self.eval_duration_ms > 0:
            tokens_per_sec = round(self.eval_tokens / (self.eval_duration_ms / 1000.0), 2)

        return {
            "id": self.id,
            "conversation_id": self.conversation_id,
            "parent_id": self.parent_id,
            "role": self.role,
            "content": self.content,
            "thinking": self.thinking,
            "thinking_duration_ms": self.thinking_duration_ms,
            "model": self.model,
            "status": self.status,
            "error_message": self.error_message,
            "prompt_tokens": self.prompt_tokens,
            "eval_tokens": self.eval_tokens,
            "eval_duration_ms": self.eval_duration_ms,
            "tokens_per_sec": tokens_per_sec,
            "created_at": self.created_at,
            "attachments": [
                att.to_dict(include_payload=include_attachment_payload)
                for att in self.attachments
            ],
        }


@dataclass(frozen=True)
class SettingsRecord:
    """User-configurable generation settings."""

    default_model: str
    system_prompt: str
    temperature: float
    top_p: float
    top_k: int
    num_ctx: int
    num_predict: int
    repeat_penalty: float
    think_default: bool

    def to_dict(self) -> dict[str, Any]:
        return {
            "default_model": self.default_model,
            "system_prompt": self.system_prompt,
            "temperature": self.temperature,
            "top_p": self.top_p,
            "top_k": self.top_k,
            "num_ctx": self.num_ctx,
            "num_predict": self.num_predict,
            "repeat_penalty": self.repeat_penalty,
            "think_default": self.think_default,
        }
