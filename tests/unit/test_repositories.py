"""Unit tests for SQLite repositories: conversations, tree messages, attachments, settings."""

from __future__ import annotations

from pathlib import Path

import pytest

from app.repositories.conversation_repo import ConversationRepository
from app.repositories.db import Database
from app.repositories.message_repo import MessageRepository
from app.repositories.settings_repo import SettingsRepository
from app.security.validation import ValidatedAttachment


@pytest.fixture()
def db(tmp_path: Path) -> Database:
    database = Database(tmp_path / "chat.db")
    database.initialize()
    return database


class TestConversationRepository:
    """Verify CRUD, pin ordering, escaped LIKE search, and cascade deletion."""

    def test_create_list_pin_rename_and_delete(self, db: Database) -> None:
        repo = ConversationRepository(db)
        c1 = repo.create(title="Diskusi Pertama", model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M")
        c2 = repo.create(title="Diskusi Kedua", model="qwen2.5:7b")

        listed = repo.list_all()
        assert [c.id for c in listed] == [c2.id, c1.id]

        pinned = repo.update(c1.id, title="Judul Baru", pinned=True)
        assert pinned is not None
        assert pinned.title == "Judul Baru"
        assert pinned.pinned is True

        listed_after_pin = repo.list_all()
        assert listed_after_pin[0].id == c1.id

        assert repo.delete(c1.id) is True
        assert repo.get(c1.id) is None
        assert repo.delete(c1.id) is False

    def test_search_escapes_like_wildcards_and_matches_messages(self, db: Database) -> None:
        conv_repo = ConversationRepository(db)
        msg_repo = MessageRepository(db)

        c1 = conv_repo.create(title="Diskon 100% Promo", model="qwen2.5:7b")
        c2 = conv_repo.create(title="Catatan Python", model="qwen2.5:7b")
        msg_repo.create_message(
            conversation_id=c2.id,
            parent_id=None,
            role="user",
            content="Bagaimana cara kerja generator asyncio?",
            model="qwen2.5:7b",
        )

        # Literal % must only match title containing literal %, not wildcard everything
        pct_matches = conv_repo.list_all(query="100%")
        assert [c.id for c in pct_matches] == [c1.id]

        # Message content search finds c2
        msg_matches = conv_repo.list_all(query="asyncio")
        assert [c.id for c in msg_matches] == [c2.id]


class TestMessageTreeRepository:
    """Verify tree branching, Recursive CTE linear path, attachments, and cascade delete."""

    def test_linear_path_and_branching(self, db: Database) -> None:
        conv_repo = ConversationRepository(db)
        msg_repo = MessageRepository(db)

        conv = conv_repo.create(title="Branch Test", model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M")
        u1 = msg_repo.create_message(
            conversation_id=conv.id,
            parent_id=None,
            role="user",
            content="Halo 1",
            model=conv.model,
            attachments=(
                ValidatedAttachment(
                    name="snippet.py",
                    kind="text",
                    mime_type="text/x-python",
                    size_bytes=12,
                    text_content="print('hi')\n",
                ),
            ),
        )
        a1 = msg_repo.create_message(
            conversation_id=conv.id,
            parent_id=u1.id,
            role="assistant",
            content="",
            model=conv.model,
            status="streaming",
        )
        finalized = msg_repo.finalize_message(
            a1.id,
            content="Jawaban 1",
            thinking="Analisis langkah 1",
            thinking_duration_ms=420,
            status="completed",
            prompt_tokens=15,
            eval_tokens=22,
            eval_duration_ms=980,
        )
        assert finalized is not None
        assert finalized.thinking == "Analisis langkah 1"
        assert finalized.eval_tokens == 22

        # Regenerate: create sibling assistant response under u1
        a2 = msg_repo.create_message(
            conversation_id=conv.id,
            parent_id=u1.id,
            role="assistant",
            content="Jawaban 2 lebih baik",
            thinking="Analisis ulang",
            model="hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced",
            status="completed",
        )

        path_a1 = msg_repo.get_linear_path(conv.id, a1.id)
        assert [m.id for m in path_a1] == [u1.id, a1.id]
        assert path_a1[0].attachments[0].name == "snippet.py"

        path_a2 = msg_repo.get_linear_path(conv.id, a2.id)
        assert [m.id for m in path_a2] == [u1.id, a2.id]

        tree = msg_repo.get_conversation_tree(conv.id)
        assert len(tree) == 3

        # Cascade delete removes messages and attachments cleanly
        assert conv_repo.delete(conv.id) is True
        assert msg_repo.get_conversation_tree(conv.id) == ()


class TestSettingsRepository:
    """Verify persistent defaults, partial updates, and reset."""

    def test_defaults_update_and_reset(self, db: Database) -> None:
        repo = SettingsRepository(db, default_model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M")
        initial = repo.get_settings()
        assert initial.default_model == "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M"
        assert initial.think_default is True

        updated = repo.update_settings({"temperature": 0.35, "system_prompt": "Ringkas saja."})
        assert updated.temperature == 0.35
        assert updated.system_prompt == "Ringkas saja."
        assert updated.top_p == initial.top_p

        reset = repo.reset_settings()
        assert reset.temperature == initial.temperature
        assert reset.system_prompt == initial.system_prompt
