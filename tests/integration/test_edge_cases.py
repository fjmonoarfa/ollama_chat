"""Edge-case integration and service tests: rate limits, cancellation, errors, and 404s."""

from __future__ import annotations

import json
import threading
from pathlib import Path

from app import create_app
from app.services.ollama_client import OllamaChunk, OllamaClientError
from app.services.stream_registry import ActiveStreamRegistry
from tests.conftest import StubOllamaClient, fetch_csrf_token


def test_stream_registry_cancels_before_and_after_attach() -> None:
    reg = ActiveStreamRegistry()

    # Cancel after attach closes upstream immediately
    closed = []
    ev = reg.register("s1")
    reg.attach_closer("s1", lambda: closed.append("closed"))
    assert reg.is_cancelled("s1") is False
    assert reg.cancel("s1") is True
    assert ev.is_set() is True
    assert closed == ["closed"]
    assert reg.is_cancelled("s1") is True
    reg.unregister("s1")
    assert reg.cancel("s1") is False

    # Cancel before attach closes immediately once attached
    closed2 = []
    reg.register("s2")
    reg.cancel("s2")
    reg.attach_closer("s2", lambda: closed2.append("late-close"))
    assert closed2 == ["late-close"]
    reg.unregister("s2")


def test_conversations_crud_clear_all_and_error_paths(app_and_client) -> None:
    _, client, _ = app_and_client
    token = fetch_csrf_token(client)
    headers = {"X-CSRF-Token": token}

    # Explicit create
    c1 = client.post(
        "/api/conversations",
        json={"title": "Manual Chat", "system_prompt": "Halo"},
        headers=headers,
    )
    assert c1.status_code == 201
    conv_id = c1.get_json()["data"]["conversation"]["id"]

    # Invalid active_leaf_id cursor rejected
    bad_cursor = client.patch(
        f"/api/conversations/{conv_id}",
        json={"active_leaf_id": "nonexistent-msg"},
        headers=headers,
    )
    assert bad_cursor.status_code == 400

    # Invalid export format rejected
    bad_fmt = client.get(f"/api/conversations/{conv_id}/export?format=pdf")
    assert bad_fmt.status_code == 400

    # Nonexistent IDs return 404
    assert client.patch("/api/conversations/missing", json={"title": "X"}, headers=headers).status_code == 404
    assert client.delete("/api/conversations/missing", headers=headers).status_code == 404
    assert client.get("/api/conversations/missing/export?format=md").status_code == 404
    assert client.get("/api/nonexistent-endpoint").status_code == 404

    # Clear all
    cleared = client.delete("/api/conversations", headers=headers)
    assert cleared.status_code == 200
    assert cleared.get_json()["data"]["deleted"] == 1


def test_chat_error_paths_and_midstream_ollama_failure(tmp_path: Path) -> None:
    class FailingStub(StubOllamaClient):
        def stream_chat(self, **kwargs):
            yield OllamaChunk(thinking="Sedang proses...", content="", done=False)
            raise OllamaClientError("Koneksi Ollama terputus di tengah jalan.")

    app = create_app(
        config_override={
            "database_path": str(tmp_path / "err.db"),
            "secret_key": "error-test-secret-key-at-least-32-chars",
        },
        ollama_client=FailingStub(),  # type: ignore[arg-type]
    )
    client = app.test_client()
    token = fetch_csrf_token(client)
    headers = {"X-CSRF-Token": token}

    # 404 on unknown conversation_id or message_id
    r_missing = client.post(
        "/api/chat/stream",
        json={"conversation_id": "nope", "model": "qwen2.5:7b", "content": "Halo"},
        headers=headers,
    )
    assert r_missing.status_code == 404

    r_edit_missing = client.post(
        "/api/messages/nope/edit",
        json={"content": "Ubah"},
        headers=headers,
    )
    assert r_edit_missing.status_code == 404

    r_regen_missing = client.post(
        "/api/conversations/nope/regenerate",
        json={"message_id": "m1"},
        headers=headers,
    )
    assert r_regen_missing.status_code == 404

    # Invalid JSON body rejected cleanly
    r_bad_json = client.post(
        "/api/chat/stream",
        data="not-json",
        content_type="application/json",
        headers=headers,
    )
    assert r_bad_json.status_code == 400

    # Mid-stream failure emits SSE error event and persists error status in DB
    r_fail = client.post(
        "/api/chat/stream",
        json={"model": "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M", "content": "Uji error"},
        headers=headers,
    )
    assert r_fail.status_code == 200
    body = r_fail.get_data(as_text=True)
    assert "event: error" in body
    assert "Koneksi Ollama terputus" in body

    convs = client.get("/api/conversations").get_json()["data"]["conversations"]
    detail = client.get(f"/api/conversations/{convs[0]['id']}").get_json()["data"]
    assert detail["messages"][1]["status"] == "error"
    assert detail["messages"][1]["thinking"] == "Sedang proses..."


def test_rate_limit_enforced_with_429(tmp_path: Path) -> None:
    app = create_app(
        config_override={
            "database_path": str(tmp_path / "rl.db"),
            "secret_key": "ratelimit-test-secret-key-at-least-32-chars",
            "rate_limit_api_per_min": 2,
        },
        ollama_client=StubOllamaClient(),  # type: ignore[arg-type]
    )
    client = app.test_client()
    assert client.get("/api/health").status_code == 200
    assert client.get("/api/health").status_code == 200
    r3 = client.get("/api/health")
    assert r3.status_code == 429
    assert "Retry-After" in r3.headers


def test_stop_stream_saves_partial_output(tmp_path: Path) -> None:
    started = threading.Event()
    proceed = threading.Event()

    class SlowStub(StubOllamaClient):
        def stream_chat(self, *, on_open=None, **kwargs):
            if on_open:
                on_open(proceed.set)
            yield OllamaChunk(thinking="Langkah A", content="", done=False)
            yield OllamaChunk(thinking="", content="Sebagian jawaban", done=False)
            started.set()
            proceed.wait(timeout=2.0)
            yield OllamaChunk(thinking="", content=" tidak boleh muncul", done=True)

    app = create_app(
        config_override={
            "database_path": str(tmp_path / "stop.db"),
            "secret_key": "stop-test-secret-key-at-least-32-chars",
        },
        ollama_client=SlowStub(),  # type: ignore[arg-type]
    )
    service = app.extensions["chat_service"]
    from app.schemas.chat import ChatStreamRequest

    events: list[dict] = []
    gen = service.stream_new_turn(
        ChatStreamRequest(
            model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
            content="Tulis cerita panjang",
        )
    )
    meta = next(gen)
    events.append(meta)
    stream_id = meta["data"]["stream_id"]

    # Consume thinking and first content chunk, then stop
    events.append(next(gen))
    events.append(next(gen))
    assert service.stop_stream(stream_id) is True

    # Drain remaining events -> done with status='stopped'
    events.extend(list(gen))
    done_ev = [e for e in events if e["event"] == "done"][-1]
    assert done_ev["data"]["status"] == "stopped"

    saved = app.extensions["msg_repo"].get_message(stream_id)
    assert saved is not None
    assert saved.status == "stopped"
    assert saved.content == "Sebagian jawaban"
    assert saved.thinking == "Langkah A"
