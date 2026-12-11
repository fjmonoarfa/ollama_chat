"""Unit tests for Markdown and JSON conversation exporters."""

from __future__ import annotations

import json

from app.repositories.models import ConversationRecord, MessageRecord
from app.services.export_service import export_json, export_markdown


def _sample_data() -> tuple[ConversationRecord, tuple[MessageRecord, ...]]:
    conv = ConversationRecord(
        id="conv-1",
        title="Belajar Algoritma",
        model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
        system_prompt="Jawab ringkas.",
        pinned=False,
        active_leaf_id="m2",
        created_at="2026-12-11T10:00:00Z",
        updated_at="2026-12-11T10:01:00Z",
    )
    messages = (
        MessageRecord(
            id="m1",
            conversation_id="conv-1",
            parent_id=None,
            role="user",
            content="Apa itu BFS?",
            thinking="",
            thinking_duration_ms=0,
            model=conv.model,
            status="completed",
            error_message=None,
            prompt_tokens=None,
            eval_tokens=None,
            eval_duration_ms=None,
            created_at="2026-12-11T10:00:00Z",
        ),
        MessageRecord(
            id="m2",
            conversation_id="conv-1",
            parent_id="m1",
            role="assistant",
            content="BFS adalah Breadth-First Search.",
            thinking="BFS menelusuri graf per level menggunakan antrean.",
            thinking_duration_ms=520,
            model=conv.model,
            status="completed",
            error_message=None,
            prompt_tokens=12,
            eval_tokens=20,
            eval_duration_ms=800,
            created_at="2026-12-11T10:01:00Z",
        ),
    )
    return conv, messages


def test_export_markdown_includes_thinking_details_and_turns() -> None:
    conv, msgs = _sample_data()
    md = export_markdown(conv, msgs)
    assert "# Belajar Algoritma" in md
    assert "Apa itu BFS?" in md
    assert "<details>" in md
    assert "BFS menelusuri graf" in md
    assert "BFS adalah Breadth-First Search." in md


def test_export_json_is_valid_structured_document() -> None:
    conv, msgs = _sample_data()
    payload = json.loads(export_json(conv, msgs))
    assert payload["conversation"]["id"] == "conv-1"
    assert len(payload["messages"]) == 2
    assert payload["messages"][1]["thinking"].startswith("BFS menelusuri")
