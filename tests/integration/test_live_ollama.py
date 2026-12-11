"""Opt-in live smoke test verifying connectivity to http://10.75.1.49:11434."""

from __future__ import annotations

import pytest

from app.services.ollama_client import OllamaClient


@pytest.mark.live
def test_live_ollama_host_lists_twil_models() -> None:
    client = OllamaClient(base_url="http://10.75.1.49:11434")
    try:
        health = client.health_check()
        assert health.connected is True
        models = client.list_models(force_refresh=True)
        names = {m.name for m in models}
        assert "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M" in names
        assert "hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced" in names
    finally:
        client.close()
