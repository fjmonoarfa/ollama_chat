"""Unit tests for ChatService streaming, temporary mode, cancellation, edit, and regenerate."""

from __future__ import annotations

from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

from app.repositories.conversation_repo import ConversationRepository
from app.repositories.db import Database
from app.repositories.message_repo import MessageRepository
from app.repositories.settings_repo import SettingsRepository
from app.schemas.chat import AttachmentInput, ChatStreamRequest, EditMessageRequest, RegenerateRequest
from app.services.chat_service import ChatService, generate_title
from app.services.ollama_client import ModelInfo, OllamaChunk
from app.services.stream_registry import ActiveStreamRegistry


class FakeOllamaClient:
    """Deterministic stub for testing ChatService without network I/O."""

    def __init__(self, chunks: list[OllamaChunk] | None = None) -> None:
        self.chunks = chunks or [
            OllamaChunk(thinking="Langkah 1. ", content="", done=False),
            OllamaChunk(thinking="", content="Jawaban ", done=False),
            OllamaChunk(
                thinking="",
                content="selesai.",
                done=True,
                prompt_tokens=12,
                eval_tokens=8,
                eval_duration_ms=400,
            ),
        ]
        self.calls: list[dict[str, Any]] = []

    def get_model_info(self, name: str) -> ModelInfo | None:
        return ModelInfo(
            name=name,
            display_name="TwIL-LM3-Pro",
            subtitle="Reasoning",
            size_bytes=2_000_000_000,
            size_label="2.0 GB",
            parameter_size="3.66B",
            quantization_level="Q4_K_M",
            family="granite",
            context_length=131072,
            capabilities=("thinking", "completion"),
            supports_thinking="TwIL" in name,
            supports_vision=False,
            supports_tools=True,
            is_loaded=True,
            featured=True,
        )

    def stream_chat(
        self,
        *,
        model: str,
        messages: list[dict[str, Any]],
        options: dict[str, Any],
        think: bool | None,
        supports_thinking: bool,
        on_open: Callable[[Callable[[], None]], None] | None = None,
    ) -> Iterator[OllamaChunk]:
        self.calls.append({"model": model, "messages": messages, "think": think})
        if on_open is not None:
            on_open(lambda: None)
        yield from self.chunks


@pytest.fixture()
def chat_stack(tmp_path: Path):
    db = Database(tmp_path / "service.db")
    db.initialize()
    conv_repo = ConversationRepository(db)
    msg_repo = MessageRepository(db)
    settings_repo = SettingsRepository(db, default_model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M")
    ollama = FakeOllamaClient()
    registry = ActiveStreamRegistry()
    service = ChatService(
        conv_repo=conv_repo,
        msg_repo=msg_repo,
        settings_repo=settings_repo,
        ollama_client=ollama,  # type: ignore[arg-type]
        stream_registry=registry,
    )
    return service, conv_repo, msg_repo, ollama, registry


def test_generate_title_trims_and_cleans_whitespace() -> None:
    assert generate_title("  Halo\nBaris kedua  ") == "Halo Baris kedua"
    assert len(generate_title("a" * 120)) <= 60


def test_stream_new_turn_persists_conversation_and_thinking(chat_stack) -> None:
    service, conv_repo, msg_repo, _, _ = chat_stack
    req = ChatStreamRequest(
        model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
        content="Jelaskan konsep rekursi.",
        think=True,
        attachments=[
            AttachmentInput(
                name="demo.py",
                kind="text",
                mime_type="text/x-python",
                text_content="def f(n): return 1 if n <= 1 else n * f(n - 1)",
            )
        ],
    )

    events = list(service.stream_new_turn(req))
    event_names = [ev["event"] for ev in events]
    assert event_names == ["meta", "thinking", "content", "content", "done"]

    meta = events[0]["data"]
    conv = conv_repo.get(meta["conversation_id"])
    assert conv is not None
    tree = msg_repo.get_conversation_tree(conv.id)
    assert len(tree) == 2
    assert tree[1].thinking == "Langkah 1. "
    assert tree[1].content == "Jawaban selesai."
    assert tree[1].status == "completed"


def test_temporary_mode_writes_zero_database_rows(chat_stack) -> None:
    service, conv_repo, _, _, _ = chat_stack
    req = ChatStreamRequest(
        model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
        content="Obrolan rahasia sementara",
        temporary=True,
    )
    events = list(service.stream_new_turn(req))
    assert events[0]["data"]["temporary"] is True
    assert events[-1]["event"] == "done"
    assert conv_repo.list_all() == ()


def test_edit_and_regenerate_create_sibling_branches(chat_stack) -> None:
    service, _, msg_repo, _, _ = chat_stack
    first_events = list(
        service.stream_new_turn(
            ChatStreamRequest(
                model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
                content="Pertanyaan awal",
            )
        )
    )
    meta = first_events[0]["data"]
    conv_id = meta["conversation_id"]
    user_id = meta["user_message_id"]
    asst_id = meta["assistant_message_id"]

    # Regenerate assistant message -> creates sibling assistant under same user_id
    regen_events = list(
        service.stream_regenerate(
            conv_id,
            RegenerateRequest(message_id=asst_id),
        )
    )
    regen_asst_id = regen_events[0]["data"]["assistant_message_id"]
    assert regen_asst_id != asst_id
    assert msg_repo.get_message(regen_asst_id).parent_id == user_id  # type: ignore[union-attr]

    # Edit user message -> creates sibling user under root (parent_id=None) + new assistant
    edit_events = list(
        service.stream_edit_message(
            user_id,
            EditMessageRequest(content="Pertanyaan revisi"),
        )
    )
    edited_user_id = edit_events[0]["data"]["user_message_id"]
    assert edited_user_id != user_id
    assert msg_repo.get_message(edited_user_id).parent_id is None  # type: ignore[union-attr]
    assert len(msg_repo.get_conversation_tree(conv_id)) == 5
