"""Shared pytest fixtures for integration tests."""

from __future__ import annotations

import re
from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

from app import create_app
from app.services.ollama_client import HealthStatus, ModelInfo, OllamaChunk


class StubOllamaClient:
    """In-memory Ollama stub supporting model catalog, health, and SSE chunks."""

    def __init__(self) -> None:
        self.base_url = "http://10.75.1.49:11434"
        self.chunks: list[OllamaChunk] = [
            OllamaChunk(thinking="Memeriksa pertanyaan... ", content="", done=False),
            OllamaChunk(thinking="", content="Halo dari ", done=False),
            OllamaChunk(
                thinking="",
                content="TwIL-LM3-Pro!",
                done=True,
                prompt_tokens=16,
                eval_tokens=10,
                eval_duration_ms=420,
            ),
        ]

    def close(self) -> None:
        return None

    def health_check(self) -> HealthStatus:
        return HealthStatus(
            connected=True,
            base_url=self.base_url,
            version="0.40.12",
            latency_ms=8,
            running_models=("hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",),
        )

    def list_models(self, *, force_refresh: bool = False) -> tuple[ModelInfo, ...]:
        return (
            ModelInfo(
                name="hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M",
                display_name="TwIL-LM3-Pro",
                subtitle="Granite 4.2 · 3.66B · Logika & Reasoning Cepat",
                size_bytes=2_244_012_566,
                size_label="2.1 GB",
                parameter_size="3.66B",
                quantization_level="Q4_K_M",
                family="granite",
                context_length=131072,
                capabilities=("tools", "thinking", "completion"),
                supports_thinking=True,
                supports_vision=False,
                supports_tools=True,
                is_loaded=True,
                featured=True,
            ),
            ModelInfo(
                name="hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced",
                display_name="TwIL-8B Balanced",
                subtitle="Granite 4.2 · 8.79B · Matematika, Coding & Reasoning",
                size_bytes=5_347_918_390,
                size_label="5.0 GB",
                parameter_size="8.79B",
                quantization_level="Q4_K_M",
                family="granite",
                context_length=131072,
                capabilities=("tools", "thinking", "completion"),
                supports_thinking=True,
                supports_vision=False,
                supports_tools=True,
                is_loaded=False,
                featured=True,
            ),
        )

    def get_model_info(self, model_name: str) -> ModelInfo | None:
        for item in self.list_models():
            if item.name == model_name:
                return item
        return None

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
        if on_open is not None:
            on_open(lambda: None)
        yield from self.chunks


@pytest.fixture()
def app_and_client(tmp_path: Path):
    stub = StubOllamaClient()
    app = create_app(
        config_override={
            "database_path": str(tmp_path / "integration.db"),
            "secret_key": "integration-test-secret-key-at-least-32-chars",
            "rate_limit_chat_per_min": 50,
            "rate_limit_api_per_min": 300,
        },
        ollama_client=stub,  # type: ignore[arg-type]
    )
    app.config["TESTING"] = True
    client = app.test_client()
    return app, client, stub


def fetch_csrf_token(client) -> str:
    resp = client.get("/")
    assert resp.status_code == 200
    html = resp.get_data(as_text=True)
    match = re.search(r'<meta\s+name="csrf-token"\s+content="([^"]+)"', html)
    assert match is not None, "CSRF meta tag missing from index.html"
    return match.group(1)
