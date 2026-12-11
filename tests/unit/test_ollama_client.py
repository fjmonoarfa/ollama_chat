"""Unit tests for OllamaClient with mocked httpx transport."""

from __future__ import annotations

import json

import httpx
import pytest

from app.services.ollama_client import OllamaClient, OllamaClientError


def _mock_client(handler) -> OllamaClient:
    transport = httpx.MockTransport(handler)
    http_client = httpx.Client(transport=transport, base_url="http://10.75.1.49:11434")
    return OllamaClient(
        base_url="http://10.75.1.49:11434",
        http_client=http_client,
    )


def test_list_models_enriches_twil_models_and_loaded_state() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        if request.url.path == "/api/tags":
            return httpx.Response(
                200,
                json={
                    "models": [
                        {
                            "name": "qwen2.5:7b",
                            "size": 4_683_087_332,
                            "details": {
                                "family": "qwen2",
                                "parameter_size": "7.6B",
                                "quantization_level": "Q4_K_M",
                                "context_length": 32768,
                            },
                            "capabilities": ["completion", "tools"],
                        },
                        {
                            "name": "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
                            "size": 2_244_012_566,
                            "details": {
                                "family": "granite",
                                "parameter_size": "3.66B",
                                "quantization_level": "Q4_K_M",
                                "context_length": 131072,
                            },
                            "capabilities": ["tools", "thinking", "completion"],
                        },
                        {
                            "name": "hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced",
                            "size": 5_347_918_390,
                            "details": {
                                "family": "granite",
                                "parameter_size": "8.79B",
                                "quantization_level": "Q4_K_M",
                                "context_length": 131072,
                            },
                            "capabilities": ["tools", "thinking", "completion"],
                        },
                    ]
                },
            )
        if request.url.path == "/api/ps":
            return httpx.Response(
                200,
                json={"models": [{"name": "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M"}]},
            )
        return httpx.Response(404)

    client = _mock_client(handler)
    models = client.list_models()

    # TwIL-LM3-Pro should be prioritized first, then TwIL-8B, then qwen2.5
    assert [m.name for m in models] == [
        "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
        "hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced",
        "qwen2.5:7b",
    ]
    assert models[0].display_name == "TwIL-LM3-Pro"
    assert models[0].supports_thinking is True
    assert models[0].is_loaded is True
    assert models[1].display_name == "TwIL-8B Balanced"
    assert models[2].supports_thinking is False


def test_stream_chat_sends_think_only_for_thinking_models() -> None:
    captured_payloads: list[dict] = []

    def handler(request: httpx.Request) -> httpx.Response:
        if request.url.path == "/api/chat":
            captured_payloads.append(json.loads(request.content.decode("utf-8")))
            ndjson = "\n".join(
                [
                    json.dumps({"message": {"role": "assistant", "thinking": "Berpikir..."}, "done": False}),
                    json.dumps({"message": {"role": "assistant", "content": "Halo!"}, "done": False}),
                    json.dumps(
                        {
                            "message": {"role": "assistant", "content": ""},
                            "done": True,
                            "prompt_eval_count": 10,
                            "eval_count": 5,
                            "eval_duration": 250_000_000,
                        }
                    ),
                ]
            )
            return httpx.Response(200, content=ndjson.encode("utf-8"))
        return httpx.Response(404)

    client = _mock_client(handler)
    chunks = list(
        client.stream_chat(
            model="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
            messages=[{"role": "user", "content": "Halo"}],
            options={"temperature": 0.7},
            think=True,
            supports_thinking=True,
        )
    )
    assert captured_payloads[0]["think"] is True
    assert chunks[0].thinking == "Berpikir..."
    assert chunks[1].content == "Halo!"
    assert chunks[2].done is True
    assert chunks[2].eval_tokens == 5
    assert chunks[2].eval_duration_ms == 250

    list(
        client.stream_chat(
            model="qwen2.5:7b",
            messages=[{"role": "user", "content": "Halo"}],
            options={"temperature": 0.7},
            think=True,
            supports_thinking=False,
        )
    )
    assert "think" not in captured_payloads[1]


def test_health_check_handles_connection_errors_gracefully() -> None:
    def failing_handler(request: httpx.Request) -> httpx.Response:
        raise httpx.ConnectError("Connection refused", request=request)

    client = _mock_client(failing_handler)
    status = client.health_check()
    assert status.connected is False
    assert status.base_url == "http://10.75.1.49:11434"

    with pytest.raises(OllamaClientError):
        client.list_models(force_refresh=True)
