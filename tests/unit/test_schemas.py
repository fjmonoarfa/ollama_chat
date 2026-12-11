"""Unit tests for Pydantic v2 input validation schemas."""

from __future__ import annotations

import pytest
from pydantic import ValidationError

from app.schemas.chat import ChatStreamRequest, EditMessageRequest, RegenerateRequest
from app.schemas.conversation import ConversationCreate, ConversationUpdate
from app.schemas.settings import SettingsUpdate


class TestChatSchemas:
    """Validate chat streaming, editing, and regeneration payloads."""

    def test_valid_chat_stream_request(self) -> None:
        req = ChatStreamRequest(
            conversation_id=None,
            model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
            content="Jelaskan teori graf secara ringkas.",
            think=True,
            temporary=False,
        )
        assert req.model == "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M"
        assert req.think is True

    def test_rejects_empty_prompt_without_attachments(self) -> None:
        with pytest.raises(ValidationError):
            ChatStreamRequest(
                model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
                content="   ",
            )

    def test_rejects_unknown_extra_fields(self) -> None:
        with pytest.raises(ValidationError):
            ChatStreamRequest(
                model="qwen2.5:7b",
                content="Halo",
                ollama_url="http://169.254.169.254",  # type: ignore[call-arg]
            )

    def test_rejects_invalid_model_name_characters(self) -> None:
        with pytest.raises(ValidationError):
            ChatStreamRequest(model="model; rm -rf /", content="Halo")

    def test_edit_message_request_requires_non_empty_content(self) -> None:
        req = EditMessageRequest(content="Pertanyaan diperbarui", model="qwen2.5:7b")
        assert req.content == "Pertanyaan diperbarui"
        with pytest.raises(ValidationError):
            EditMessageRequest(content="  ")

    def test_regenerate_request_allows_optional_model_override(self) -> None:
        req = RegenerateRequest(
            message_id="msg-123",
            model="hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced",
            think=True,
        )
        assert req.message_id == "msg-123"


class TestConversationAndSettingsSchemas:
    """Validate conversation updates and generation parameter bounds."""

    def test_conversation_create_and_update(self) -> None:
        created = ConversationCreate(
            title="Diskusi Python",
            model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
        )
        assert created.title == "Diskusi Python"

        upd = ConversationUpdate(title="Judul Baru", pinned=True)
        assert upd.pinned is True

        with pytest.raises(ValidationError):
            ConversationUpdate(title="   ")

    def test_settings_update_enforces_numeric_bounds(self) -> None:
        valid = SettingsUpdate(
            default_model="hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced",
            system_prompt="Jawab dalam Bahasa Indonesia.",
            temperature=0.7,
            top_p=0.9,
            top_k=40,
            num_ctx=8192,
            repeat_penalty=1.1,
            think_default=True,
        )
        assert valid.temperature == 0.7

        with pytest.raises(ValidationError):
            SettingsUpdate(temperature=3.5)

        with pytest.raises(ValidationError):
            SettingsUpdate(num_ctx=100)

        with pytest.raises(ValidationError):
            SettingsUpdate(top_p=1.5)
