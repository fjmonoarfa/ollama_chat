"""Integration tests covering all REST and SSE endpoints, CSRF, branching, export, and settings."""

from __future__ import annotations

import json

from tests.conftest import fetch_csrf_token


def _parse_sse(raw_text: str) -> list[dict]:
    events: list[dict] = []
    for block in raw_text.strip().split("\n\n"):
        if not block.strip():
            continue
        ev_name = "message"
        data_lines: list[str] = []
        for line in block.splitlines():
            if line.startswith("event:"):
                ev_name = line[len("event:") :].strip()
            elif line.startswith("data:"):
                data_lines.append(line[len("data:") :].strip())
        if data_lines:
            events.append({"event": ev_name, "data": json.loads("\n".join(data_lines))})
    return events


def test_models_and_health_endpoints(app_and_client) -> None:
    _, client, _ = app_and_client

    health_resp = client.get("/api/health")
    assert health_resp.status_code == 200
    health_data = health_resp.get_json()["data"]
    assert health_data["connected"] is True
    assert health_data["base_url"] == "http://10.75.1.49:11434"

    models_resp = client.get("/api/models")
    assert models_resp.status_code == 200
    payload = models_resp.get_json()["data"]
    assert len(payload["models"]) == 2
    assert payload["models"][0]["display_name"] == "TwIL-LM3-Pro"
    assert payload["default_model"] == "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M"


def test_csrf_enforced_on_mutating_endpoints(app_and_client) -> None:
    _, client, _ = app_and_client
    client.get("/")

    resp = client.post("/api/conversations", json={"title": "Tanpa Token"})
    assert resp.status_code == 403


def test_full_chat_stream_branching_and_export_flow(app_and_client) -> None:
    _, client, _ = app_and_client
    token = fetch_csrf_token(client)
    headers = {"X-CSRF-Token": token}

    # 1. Start new chat via SSE stream
    stream_resp = client.post(
        "/api/chat/stream",
        json={
            "model": "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
            "content": "Halo, jelaskan singkat apa itu Flask.",
            "think": True,
        },
        headers=headers,
    )
    assert stream_resp.status_code == 200
    assert "text/event-stream" in stream_resp.content_type
    events = _parse_sse(stream_resp.get_data(as_text=True))
    assert [e["event"] for e in events] == ["meta", "thinking", "content", "content", "done"]

    meta = events[0]["data"]
    conv_id = meta["conversation_id"]
    user_id = meta["user_message_id"]
    asst_id = meta["assistant_message_id"]

    # 2. Verify conversation appears in history & detail includes messages
    list_resp = client.get("/api/conversations")
    assert list_resp.status_code == 200
    convs = list_resp.get_json()["data"]["conversations"]
    assert len(convs) == 1
    assert convs[0]["id"] == conv_id

    detail_resp = client.get(f"/api/conversations/{conv_id}")
    assert detail_resp.status_code == 200
    detail = detail_resp.get_json()["data"]
    assert len(detail["messages"]) == 2
    assert detail["messages"][1]["thinking"] == "Memeriksa pertanyaan... "
    assert detail["messages"][1]["content"] == "Halo dari TwIL-LM3-Pro!"

    # 3. Rename & pin conversation
    patch_resp = client.patch(
        f"/api/conversations/{conv_id}",
        json={"title": "Belajar Flask", "pinned": True},
        headers=headers,
    )
    assert patch_resp.status_code == 200
    assert patch_resp.get_json()["data"]["conversation"]["pinned"] is True

    # 4. Regenerate assistant response
    regen_resp = client.post(
        f"/api/conversations/{conv_id}/regenerate",
        json={"message_id": asst_id, "model": "hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced"},
        headers=headers,
    )
    assert regen_resp.status_code == 200
    regen_events = _parse_sse(regen_resp.get_data(as_text=True))
    assert regen_events[-1]["event"] == "done"

    # 5. Edit user message
    edit_resp = client.post(
        f"/api/messages/{user_id}/edit",
        json={"content": "Bandingkan Flask dan FastAPI."},
        headers=headers,
    )
    assert edit_resp.status_code == 200
    edit_events = _parse_sse(edit_resp.get_data(as_text=True))
    assert edit_events[-1]["event"] == "done"

    # 6. Export Markdown and JSON
    md_resp = client.get(f"/api/conversations/{conv_id}/export?format=md")
    assert md_resp.status_code == 200
    assert "# Belajar Flask" in md_resp.get_data(as_text=True)

    json_resp = client.get(f"/api/conversations/{conv_id}/export?format=json")
    assert json_resp.status_code == 200
    exported = json.loads(json_resp.get_data(as_text=True))
    assert exported["conversation"]["title"] == "Belajar Flask"

    # 7. Delete conversation
    del_resp = client.delete(f"/api/conversations/{conv_id}", headers=headers)
    assert del_resp.status_code == 200
    assert client.get(f"/api/conversations/{conv_id}").status_code == 404


def test_temporary_chat_does_not_persist_history(app_and_client) -> None:
    _, client, _ = app_and_client
    token = fetch_csrf_token(client)
    headers = {"X-CSRF-Token": token}

    resp = client.post(
        "/api/chat/stream",
        json={
            "model": "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
            "content": "Pesan incognito",
            "temporary": True,
        },
        headers=headers,
    )
    assert resp.status_code == 200
    events = _parse_sse(resp.get_data(as_text=True))
    assert events[0]["data"]["temporary"] is True
    assert client.get("/api/conversations").get_json()["data"]["conversations"] == []


def test_settings_get_patch_reset_and_stop_endpoint(app_and_client) -> None:
    _, client, _ = app_and_client
    token = fetch_csrf_token(client)
    headers = {"X-CSRF-Token": token}

    get_resp = client.get("/api/settings")
    assert get_resp.status_code == 200
    assert get_resp.get_json()["data"]["settings"]["temperature"] == 0.7

    upd_resp = client.patch(
        "/api/settings",
        json={"temperature": 0.4, "num_ctx": 16384},
        headers=headers,
    )
    assert upd_resp.status_code == 200
    assert upd_resp.get_json()["data"]["settings"]["temperature"] == 0.4
    assert upd_resp.get_json()["data"]["settings"]["num_ctx"] == 16384

    bad_resp = client.patch("/api/settings", json={"temperature": 9.9}, headers=headers)
    assert bad_resp.status_code == 400

    reset_resp = client.post("/api/settings/reset", json={}, headers=headers)
    assert reset_resp.status_code == 200
    assert reset_resp.get_json()["data"]["settings"]["temperature"] == 0.7

    stop_resp = client.post("/api/chat/stop", json={"stream_id": "nonexistent"}, headers=headers)
    assert stop_resp.status_code == 200
    assert stop_resp.get_json()["data"]["cancelled"] is False
