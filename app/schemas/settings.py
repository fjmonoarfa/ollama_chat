"""Pydantic v2 schema for user generation settings."""

from __future__ import annotations

from pydantic import BaseModel, ConfigDict, Field, field_validator

from app.schemas.chat import validate_model_name


class SettingsUpdate(BaseModel):
    """Partial update payload for persisted chat generation preferences."""

    model_config = ConfigDict(extra="forbid")

    default_model: str | None = Field(default=None, max_length=180)
    system_prompt: str | None = Field(default=None, max_length=12_000)
    temperature: float | None = Field(default=None, ge=0.0, le=2.0)
    top_p: float | None = Field(default=None, ge=0.05, le=1.0)
    top_k: int | None = Field(default=None, ge=1, le=200)
    num_ctx: int | None = Field(default=None, ge=512, le=131072)
    num_predict: int | None = Field(default=None, ge=-1, le=32768)
    repeat_penalty: float | None = Field(default=None, ge=0.5, le=2.0)
    think_default: bool | None = Field(default=None)

    @field_validator("default_model")
    @classmethod
    def _check_model(cls, value: str | None) -> str | None:
        return validate_model_name(value) if value is not None else None
