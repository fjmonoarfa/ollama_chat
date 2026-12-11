"""Pydantic v2 schemas for conversation management."""

from __future__ import annotations

from pydantic import BaseModel, ConfigDict, Field, field_validator

from app.schemas.chat import validate_model_name


class ConversationCreate(BaseModel):
    """Payload to create a new conversation explicitly."""

    model_config = ConfigDict(extra="forbid")

    title: str = Field(default="Obrolan Baru", min_length=1, max_length=160)
    model: str | None = Field(default=None, max_length=180)
    system_prompt: str = Field(default="", max_length=12_000)

    @field_validator("title")
    @classmethod
    def _clean_title(cls, value: str) -> str:
        cleaned = " ".join(value.split())
        if not cleaned:
            raise ValueError("Judul obrolan tidak boleh kosong.")
        return cleaned

    @field_validator("model")
    @classmethod
    def _check_model(cls, value: str | None) -> str | None:
        return validate_model_name(value) if value is not None else None


class ConversationUpdate(BaseModel):
    """Payload to rename, pin/unpin, switch model, or update active branch cursor."""

    model_config = ConfigDict(extra="forbid")

    title: str | None = Field(default=None, min_length=1, max_length=160)
    pinned: bool | None = Field(default=None)
    model: str | None = Field(default=None, max_length=180)
    system_prompt: str | None = Field(default=None, max_length=12_000)
    active_leaf_id: str | None = Field(default=None, max_length=64)

    @field_validator("title")
    @classmethod
    def _clean_title(cls, value: str | None) -> str | None:
        if value is None:
            return None
        cleaned = " ".join(value.split())
        if not cleaned:
            raise ValueError("Judul obrolan tidak boleh kosong.")
        return cleaned

    @field_validator("model")
    @classmethod
    def _check_model(cls, value: str | None) -> str | None:
        return validate_model_name(value) if value is not None else None
