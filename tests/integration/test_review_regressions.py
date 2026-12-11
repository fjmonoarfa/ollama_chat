"""Regression tests for issues found during code & security review."""

from __future__ import annotations

import base64
from pathlib import Path

import httpx
import pytest

from app import create_app
from app.config import validate_ollama_base_url
from app.services.ollama_client import OllamaClient, OllamaClientError, sanitize_upstream_error
from app.services.thinking_parser import ThinkingStreamParser
from tests.conftest import StubOllamaClient, fetch_csrf_token

_HOP_BY_HOP = {"connection", "keep-alive", "proxy-authenticate", "proxy-authorization", "te", "trailers",
               "transfer-encoding", "upgrade"}
_TWIL = "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M"


def _make_app(tmp_path: Path, **overrides):
    cfg = {
        "database_path": str(tmp_path / "reg.db"),
        "secret_key": "regression-test-secret-key-at-least-32-chars",
        "rate_limit_chat_per_min": 100,
        "rate_limit_api_per_min": 500,
        "max_concurrent_streams": 2,
    }
    cfg.update(overrides)
    app = create_app(config_override=cfg, ollama_client=StubOllamaClient())  # type: ignore[arg-type]
    client = app.test_client()
    headers = {"X-CSRF-Token": fetch_csrf_token(client)}
    return app, client, headers


def _start_conversation(client, headers) -> dict:
    resp = client.post("/api/chat/stream", json={"model": _TWIL, "content": "Halo"}, headers=headers)
    body = resp.get_data(as_text=True)
    first_data = body.split("\n\n")[0].split("data: ", 1)[1]
    import json

    return json.loads(first_data)


def test_sse_response_has_no_hop_by_hop_headers(tmp_path: Path) -> None:
    _, client, headers = _make_app(tmp_path)
    resp = client.post("/api/chat/stream", json={"model": _TWIL, "content": "Halo"}, headers=headers)
    assert resp.status_code == 200
    assert not ({k.lower() for k in resp.headers.keys()} & _HOP_BY_HOP)


def test_invalid_and_cross_conversation_parent_rejected_without_slot_leak(tmp_path: Path) -> None:
    _, client, headers = _make_app(tmp_path)
    meta_a = _start_conversation(client, headers)
    meta_b = _start_conversation(client, headers)

    # More failures than max_concurrent_streams (2) must not leak slots
    for _ in range(4):
        bad = client.post(
            "/api/chat/stream",
            json={"conversation_id": meta_a["conversation_id"], "parent_id": "does-not-exist",
                  "model": _TWIL, "content": "x"},
            headers=headers,
        )
        assert bad.status_code == 400

    cross = client.post(
        "/api/chat/stream",
        json={"conversation_id": meta_a["conversation_id"], "parent_id": meta_b["assistant_message_id"],
              "model": _TWIL, "content": "x"},
        headers=headers,
    )
    assert cross.status_code == 400

    new_with_parent = client.post(
        "/api/chat/stream",
        json={"parent_id": meta_b["assistant_message_id"], "model": _TWIL, "content": "x"},
        headers=headers,
    )
    assert new_with_parent.status_code == 400

    ok_resp = client.post(
        "/api/chat/stream",
        json={"conversation_id": meta_a["conversation_id"], "model": _TWIL, "content": "Lanjut"},
        headers=headers,
    )
    assert ok_resp.status_code == 200


def test_too_many_concurrent_streams_returns_429(tmp_path: Path) -> None:
    app, client, headers = _make_app(tmp_path, max_concurrent_streams=1)
    limiter = app.extensions["rate_limiter"]
    assert limiter.acquire_stream("127.0.0.1", max_concurrent=1) is True
    resp = client.post("/api/chat/stream", json={"model": _TWIL, "content": "Halo"}, headers=headers)
    assert resp.status_code == 429
    assert resp.get_json()["code"] == "TOO_MANY_STREAMS"
    limiter.release_stream("127.0.0.1")


def test_cross_site_get_requests_blocked_and_no_store(tmp_path: Path) -> None:
    _, client, _ = _make_app(tmp_path)
    blocked = client.get("/api/models", headers={"Sec-Fetch-Site": "cross-site"})
    assert blocked.status_code == 403
    allowed = client.get("/api/models", headers={"Sec-Fetch-Site": "same-origin"})
    assert allowed.status_code == 200
    assert allowed.headers.get("Cache-Control") == "no-store"
    assert allowed.headers.get("Cross-Origin-Resource-Policy") == "same-origin"


def test_mismatched_origin_rejected_on_mutation(tmp_path: Path) -> None:
    _, client, headers = _make_app(tmp_path)
    resp = client.post(
        "/api/settings/reset",
        json={},
        headers={**headers, "Origin": "http://evil.example"},
    )
    assert resp.status_code == 403


def test_image_attachment_served_via_endpoint_not_inline_base64(tmp_path: Path) -> None:
    _, client, headers = _make_app(tmp_path)
    png = base64.b64encode(b"\x89PNG\r\n\x1a\n" + b"\x00" * 32).decode("ascii")
    resp = client.post(
        "/api/chat/stream",
        json={"model": _TWIL, "content": "Lihat gambar",
              "attachments": [{"name": "a.png", "kind": "image", "mime_type": "image/png", "data_base64": png}]},
        headers=headers,
    )
    assert resp.status_code == 200
    conv_id = client.get("/api/conversations").get_json()["data"]["conversations"][0]["id"]
    detail = client.get(f"/api/conversations/{conv_id}").get_json()["data"]
    att = detail["messages"][0]["attachments"][0]
    assert "data_base64" not in att
    assert "preview_data_url" not in att
    img = client.get(att["preview_url"])
    assert img.status_code == 200
    assert img.mimetype == "image/png"
    assert img.data.startswith(b"\x89PNG")
    assert client.get("/api/attachments/not-a-valid-id").status_code == 404


@pytest.mark.parametrize(
    "bad_url",
    ["http://[::ffff:169.254.169.254]:11434", "http://[::]:11434", "http://metadata.google.internal"],
)
def test_ssrf_validator_blocks_mapped_and_metadata_hosts(bad_url: str) -> None:
    with pytest.raises(ValueError):
        validate_ollama_base_url(bad_url)


def test_ollama_client_handles_malformed_and_redirect_responses() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        if request.url.path == "/api/tags":
            return httpx.Response(200, content=b"<html>proxy error</html>")
        if request.url.path == "/api/version":
            return httpx.Response(302, headers={"Location": "http://169.254.169.254/"})
        return httpx.Response(200, json=["not", "a", "dict"])

    client = OllamaClient(
        base_url="http://10.75.1.49:11434",
        http_client=httpx.Client(transport=httpx.MockTransport(handler), base_url="http://10.75.1.49:11434"),
    )
    assert client.health_check().connected is False
    with pytest.raises(OllamaClientError):
        client.list_models(force_refresh=True)
    assert client.get_model_info("x") is None


def test_ollama_client_fetches_missing_capabilities_via_show() -> None:
    calls: list[str] = []

    def handler(request: httpx.Request) -> httpx.Response:
        calls.append(request.url.path)
        if request.url.path == "/api/tags":
            return httpx.Response(200, json={"models": [{"name": "qwen2.5:3b", "digest": "abc", "size": "bad",
                                                         "details": {"context_length": "x"}}]})
        if request.url.path == "/api/show":
            return httpx.Response(200, json={"capabilities": ["completion", "vision"]})
        return httpx.Response(200, json={"models": []})

    client = OllamaClient(
        base_url="http://10.75.1.49:11434",
        http_client=httpx.Client(transport=httpx.MockTransport(handler), base_url="http://10.75.1.49:11434"),
    )
    models = client.list_models(force_refresh=True)
    assert models[0].supports_vision is True
    assert models[0].size_bytes == 0
    assert models[0].context_length == 8192
    client.list_models(force_refresh=True)
    assert calls.count("/api/show") == 1  # cached by (name, digest)


def test_upstream_error_messages_are_sanitized() -> None:
    assert "tidak ditemukan" in sanitize_upstream_error('model "foo" not found, try pulling it first')
    assert "Memori" in sanitize_upstream_error("CUDA error: out of memory")
    assert len(sanitize_upstream_error("x" * 5000)) < 300


def test_parser_flushes_buffer_before_switching_to_structured_mode() -> None:
    parser = ThinkingStreamParser()
    events = parser.feed(content_delta="a <", thinking_delta="")
    events += parser.feed(content_delta="", thinking_delta="pikir")
    events += parser.feed(content_delta="jawab", thinking_delta="")
    events += parser.flush()
    content = "".join(t for c, t in events if c == "content")
    assert content == "a <jawab"
