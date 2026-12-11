"""Pydantic v2 schemas for chat streaming, editing, and regeneration."""

from __future__ import annotations

import re
from typing import Literal

from pydantic import BaseModel, ConfigDict, Field, field_validator, model_validator

from app.security.validation import MAX_ATTACHMENTS_PER_MESSAGE

MODEL_NAME_RE = re.compile(r"^[A-Za-z0-9._:/-]{1,180}$")


def validate_model_name(value: str) -> str:
    """Ensure model identifier only contains safe Ollama tag characters."""
    cleaned = value.strip()
    if not MODEL_NAME_RE.fullmatch(cleaned):
        raise ValueError("Nama model Ollama tidak valid.")
    return cleaned


class AttachmentInput(BaseModel):
    """Single attachment uploaded alongside a chat prompt."""

    model_config = ConfigDict(extra="forbid")

    name: str = Field(min_length=1, max_length=255)
    kind: Literal["text", "image"]
    mime_type: str = Field(default="text/plain", max_length=100)
    text_content: str | None = Field(default=None, max_length=600_000)
    data_base64: str | None = Field(default=None, max_length=7_500_000)


class EphemeralHistoryTurn(BaseModel):
    """Single prior message passed by client when temporary chat mode is active."""

    model_config = ConfigDict(extra="forbid")

    role: Literal["user", "assistant"]
    content: str = Field(min_length=1, max_length=60_000)


class ChatStreamRequest(BaseModel):
    """Request payload for starting a streaming chat completion."""

    model_config = ConfigDict(extra="forbid")

    conversation_id: str | None = Field(default=None, max_length=64)
    parent_id: str | None = Field(default=None, max_length=64)
    model: str = Field(min_length=1, max_length=180)
    content: str = Field(default="", max_length=60_000)
    think: bool | None = Field(default=None)
    temporary: bool = Field(default=False)
    system_prompt: str | None = Field(default=None, max_length=12_000)
    attachments: list[AttachmentInput] = Field(default_factory=list, max_length=MAX_ATTACHMENTS_PER_MESSAGE)
    ephemeral_history: list[EphemeralHistoryTurn] = Field(default_factory=list, max_length=60)

    @field_validator("model")
    @classmethod
    def _check_model(cls, value: str) -> str:
        return validate_model_name(value)

    @model_validator(mode="after")
    def _require_content_or_attachment(self) -> "ChatStreamRequest":
        if not self.content.strip() and not self.attachments:
            raise ValueError("Pesan tidak boleh kosong tanpa lampiran.")
        return self


class EditMessageRequest(BaseModel):
    """Request payload for editing a user message (creates a new conversation branch)."""

    model_config = ConfigDict(extra="forbid")

    content: str = Field(min_length=1, max_length=60_000)
    model: str | None = Field(default=None, max_length=180)
    think: bool | None = Field(default=None)

    @field_validator("content")
    @classmethod
    def _strip_content(cls, value: str) -> str:
        cleaned = value.strip()
        if not cleaned:
            raise ValueError("Isi pesan tidak boleh kosong.")
        return cleaned

    @field_validator("model")
    @classmethod
    def _check_model(cls, value: str | None) -> str | None:
        return validate_model_name(value) if value is not None else None


class RegenerateRequest(BaseModel):
    """Request payload for regenerating an assistant response as a sibling branch."""

    model_config = ConfigDict(extra="forbid")

    message_id: str = Field(min_length=1, max_length=64)
    model: str | None = Field(default=None, max_length=180)
    think: bool | None = Field(default=None)

    @field_validator("model")
    @classmethod
    def _check_model(cls, value: str | None) -> str | None:
        return validate_model_name(value) if value is not None else None


class StopStreamRequest(BaseModel):
    """Request payload for cancelling an active streaming response."""

    model_config = ConfigDict(extra="forbid")

    stream_id: str = Field(min_length=1, max_length=64)
