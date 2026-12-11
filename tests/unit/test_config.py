"""Unit tests for immutable application configuration and SSRF URL validation."""

from __future__ import annotations

from dataclasses import FrozenInstanceError
from pathlib import Path

import pytest

from app.config import AppConfig, load_config, validate_ollama_base_url


class TestOllamaUrlValidation:
    """Ensure OLLAMA_BASE_URL prevents SSRF/injection mistakes."""

    def test_accepts_default_lan_ollama_host(self) -> None:
        assert validate_ollama_base_url("http://10.75.1.49:11434") == "http://10.75.1.49:11434"

    def test_strips_trailing_slash(self) -> None:
        assert validate_ollama_base_url("http://10.75.1.49:11434/") == "http://10.75.1.49:11434"

    def test_accepts_https_url(self) -> None:
        assert validate_ollama_base_url("https://ollama.internal:11434") == "https://ollama.internal:11434"

    @pytest.mark.parametrize(
        "bad_url",
        [
            "",
            "   ",
            "ftp://10.75.1.49:11434",
            "file:///etc/passwd",
            "http://user:pass@10.75.1.49:11434",
            "http://10.75.1.49:11434/api/chat",
            "http://10.75.1.49:11434?foo=bar",
            "http://10.75.1.49:11434#frag",
            "http://169.254.169.254",
            "http://0.0.0.0:11434",
            "not-a-url",
        ],
    )
    def test_rejects_unsafe_or_malformed_urls(self, bad_url: str) -> None:
        with pytest.raises(ValueError):
            validate_ollama_base_url(bad_url)


class TestLoadConfig:
    """Verify frozen config defaults and environment overrides."""

    def test_defaults_point_to_target_ollama_host_and_twil_model(
        self, monkeypatch: pytest.MonkeyPatch, tmp_path: Path
    ) -> None:
        for var in (
            "OLLAMA_BASE_URL",
            "OLLAMA_DEFAULT_MODEL",
            "DATABASE_PATH",
            "FLASK_SECRET_KEY",
            "OLLAMA_CONNECT_TIMEOUT",
            "OLLAMA_READ_TIMEOUT",
        ):
            monkeypatch.delenv(var, raising=False)

        cfg = load_config(env_file=None, overrides={"database_path": str(tmp_path / "test.db")})

        assert isinstance(cfg, AppConfig)
        assert cfg.ollama_base_url == "http://10.75.1.49:11434"
        assert cfg.default_model == "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M"
        assert cfg.ollama_connect_timeout == 5.0
        assert cfg.ollama_read_timeout == 300.0
        assert len(cfg.secret_key) >= 32

    def test_config_is_immutable(self, tmp_path: Path) -> None:
        cfg = load_config(env_file=None, overrides={"database_path": str(tmp_path / "test.db")})
        with pytest.raises(FrozenInstanceError):
            cfg.ollama_base_url = "http://evil.example"  # type: ignore[misc]

    def test_env_overrides_are_respected(self, monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
        monkeypatch.setenv("OLLAMA_BASE_URL", "http://10.75.1.49:11434/")
        monkeypatch.setenv("OLLAMA_DEFAULT_MODEL", "hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced")
        monkeypatch.setenv("RATE_LIMIT_CHAT_PER_MIN", "15")
        monkeypatch.setenv("MAX_CONCURRENT_STREAMS", "2")

        cfg = load_config(env_file=None, overrides={"database_path": str(tmp_path / "env.db")})

        assert cfg.ollama_base_url == "http://10.75.1.49:11434"
        assert cfg.default_model == "hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced"
        assert cfg.rate_limit_chat_per_min == 15
        assert cfg.max_concurrent_streams == 2
