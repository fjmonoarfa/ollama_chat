"""Immutable Ollama data models and pure display/formatting helpers."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any


def safe_int(value: Any, default: int) -> int:
    """Convert to int, falling back to default for None or malformed input."""
    try:
        return int(value) if value is not None else default
    except (ValueError, TypeError):
        return default


@dataclass(frozen=True)
class ModelInfo:
    """Immutable metadata for an installed Ollama model."""

    name: str
    display_name: str
    subtitle: str
    size_bytes: int
    size_label: str
    parameter_size: str
    quantization_level: str
    family: str
    context_length: int
    capabilities: tuple[str, ...]
    supports_thinking: bool
    supports_vision: bool
    supports_tools: bool
    is_loaded: bool
    featured: bool

    def to_dict(self) -> dict[str, Any]:
        return {
            "name": self.name,
            "display_name": self.display_name,
            "subtitle": self.subtitle,
            "size_bytes": self.size_bytes,
            "size_label": self.size_label,
            "parameter_size": self.parameter_size,
            "quantization_level": self.quantization_level,
            "family": self.family,
            "context_length": self.context_length,
            "capabilities": list(self.capabilities),
            "supports_thinking": self.supports_thinking,
            "supports_vision": self.supports_vision,
            "supports_tools": self.supports_tools,
            "is_loaded": self.is_loaded,
            "featured": self.featured,
        }


@dataclass(frozen=True)
class HealthStatus:
    """Connection health snapshot for the Ollama server."""

    connected: bool
    base_url: str
    version: str | None
    latency_ms: int | None
    running_models: tuple[str, ...]
    error: str | None = None

    def to_dict(self) -> dict[str, Any]:
        return {
            "connected": self.connected,
            "base_url": self.base_url,
            "version": self.version,
            "latency_ms": self.latency_ms,
            "running_models": list(self.running_models),
            "error": self.error,
        }


@dataclass(frozen=True)
class OllamaChunk:
    """Normalized streaming delta emitted by Ollama /api/chat."""

    content: str = ""
    thinking: str = ""
    done: bool = False
    prompt_tokens: int | None = None
    eval_tokens: int | None = None
    eval_duration_ms: int | None = None


_CURATED_PROFILES: dict[str, tuple[str, str, int]] = {
    "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M": (
        "TwIL-LM3-Pro",
        "Granite 4.2 · 3.66B · Logika & Reasoning Cepat",
        0,
    ),
    "hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced": (
        "TwIL-8B Balanced",
        "Granite 4.2 · 8.79B · Matematika, Coding & Reasoning",
        1,
    ),
}


def format_size(size_bytes: int) -> str:
    if size_bytes <= 0:
        return "—"
    gb = size_bytes / (1024**3)
    if gb >= 1.0:
        return f"{gb:.1f} GB"
    return f"{size_bytes / (1024**2):.0f} MB"


def build_display_profile(
    name: str,
    family: str,
    parameter_size: str,
    supports_thinking: bool,
) -> tuple[str, str, bool, int]:
    """Return (display_name, subtitle, featured, sort_rank) for a model."""
    curated = _CURATED_PROFILES.get(name)
    if curated is not None:
        return curated[0], curated[1], True, curated[2]

    lower = name.lower()
    if "twil-lm3-pro" in lower:
        return "TwIL-LM3-Pro", "Granite 4.2 · Logika & Reasoning Cepat", True, 0
    if "twil-8b" in lower:
        return "TwIL-8B Balanced", "Granite 4.2 · Matematika, Coding & Reasoning", True, 1

    base = name.split("/")[-1]
    if ":" in base:
        model_part, tag_part = base.split(":", 1)
        display = f"{model_part} ({tag_part})" if tag_part != "latest" else model_part
    else:
        display = base

    parts = [p for p in (family.capitalize() if family else "", parameter_size) if p]
    if supports_thinking:
        parts.append("Reasoning")
    subtitle = " · ".join(parts) if parts else "Model Ollama Lokal"
    return display, subtitle, False, 10
