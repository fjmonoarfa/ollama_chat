"""HTTP client for communicating with the configured Ollama server."""

from __future__ import annotations

import json
import logging
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from typing import Any, Callable, Iterator

import httpx

from app.services.ollama_models import (
    HealthStatus,
    ModelInfo,
    OllamaChunk,
    build_display_profile,
    format_size,
    safe_int,
)

logger = logging.getLogger(__name__)

__all__ = [
    "HealthStatus",
    "ModelInfo",
    "OllamaChunk",
    "OllamaClient",
    "OllamaClientError",
]

_MAX_ERROR_BODY_BYTES = 4096
_MAX_ERROR_MESSAGE_CHARS = 240


class OllamaClientError(RuntimeError):
    """Sanitized upstream Ollama failure suitable for user-facing messages."""


def sanitize_upstream_error(raw: str) -> str:
    """Map raw Ollama errors to safe, localized user-facing messages."""
    lowered = (raw or "").lower()
    if "not found" in lowered and "model" in lowered:
        return "Model tidak ditemukan di server Ollama. Segarkan daftar model."
    if "out of memory" in lowered or "cuda" in lowered or "insufficient" in lowered:
        return "Memori GPU/RAM server Ollama tidak cukup untuk model ini. Coba model yang lebih kecil atau kurangi num_ctx."
    if "context" in lowered and "length" in lowered:
        return "Percakapan melebihi batas context window model."
    trimmed = " ".join((raw or "").split())[:_MAX_ERROR_MESSAGE_CHARS]
    return f"Server Ollama melaporkan galat: {trimmed}" if trimmed else "Server Ollama melaporkan galat."


def _json_dict(resp: httpx.Response) -> dict[str, Any]:
    if resp.status_code != 200:
        raise OllamaClientError(f"Server Ollama mengembalikan status HTTP {resp.status_code}.")
    payload = resp.json()
    if not isinstance(payload, dict):
        raise OllamaClientError("Respons server Ollama tidak valid.")
    return payload


class OllamaClient:
    """Thread-safe Ollama REST & NDJSON streaming client."""

    def __init__(
        self,
        *,
        base_url: str,
        connect_timeout: float = 5.0,
        read_timeout: float = 300.0,
        cache_ttl_seconds: float = 45.0,
        http_client: httpx.Client | None = None,
    ) -> None:
        self._base_url = base_url.rstrip("/")
        self._cache_ttl = cache_ttl_seconds
        self._owns_client = http_client is None
        self._client = http_client or httpx.Client(
            base_url=self._base_url,
            timeout=httpx.Timeout(connect=connect_timeout, read=read_timeout, write=15.0, pool=5.0),
            limits=httpx.Limits(max_connections=20, max_keepalive_connections=10),
            follow_redirects=False,
            trust_env=False,
        )
        self._cache_lock = threading.Lock()
        self._refresh_lock = threading.Lock()
        self._cached_models: tuple[ModelInfo, ...] = ()
        self._cache_expires_at: float = 0.0
        self._capability_cache: dict[tuple[str, str], tuple[str, ...]] = {}

    @property
    def base_url(self) -> str:
        return self._base_url

    def close(self) -> None:
        if self._owns_client:
            self._client.close()

    def health_check(self) -> HealthStatus:
        """Probe /api/version and /api/ps for reachability and latency."""
        started = time.perf_counter()
        try:
            payload = _json_dict(self._client.get("/api/version", timeout=4.0))
            latency_ms = int((time.perf_counter() - started) * 1000)
            version = str(payload.get("version") or "")
            return HealthStatus(
                connected=True,
                base_url=self._base_url,
                version=version or None,
                latency_ms=latency_ms,
                running_models=self._fetch_running_models(),
            )
        except (httpx.HTTPError, ValueError, TypeError, OllamaClientError):
            return HealthStatus(
                connected=False,
                base_url=self._base_url,
                version=None,
                latency_ms=None,
                running_models=(),
                error="Tidak dapat terhubung ke server Ollama.",
            )

    def list_models(self, *, force_refresh: bool = False) -> tuple[ModelInfo, ...]:
        """Return installed models sorted with featured TwIL reasoning models first."""
        if not force_refresh:
            cached = self._get_cached()
            if cached:
                return cached

        # Single-flight: coalesce concurrent refreshes into one upstream fetch
        with self._refresh_lock:
            if not force_refresh:
                cached = self._get_cached()
                if cached:
                    return cached
            result = self._fetch_models()
            with self._cache_lock:
                self._cached_models = result
                self._cache_expires_at = time.monotonic() + self._cache_ttl
            return result

    def get_model_info(self, model_name: str) -> ModelInfo | None:
        """Look up metadata for a single model from cache or Ollama."""
        try:
            models = self.list_models(force_refresh=False)
        except OllamaClientError:
            return None
        return next((m for m in models if m.name == model_name), None)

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
        """Stream NDJSON chunks from POST /api/chat."""
        body: dict[str, Any] = {"model": model, "messages": messages, "stream": True, "options": options}
        if supports_thinking and think is not None:
            body["think"] = bool(think)

        try:
            with self._client.stream("POST", "/api/chat", json=body) as response:
                if on_open is not None:
                    on_open(response.close)
                if response.status_code != 200:
                    raise OllamaClientError(self._extract_error_message(response))
                for raw_line in response.iter_lines():
                    chunk = self._parse_chunk(raw_line)
                    if chunk is not None:
                        yield chunk
        except httpx.TimeoutException as exc:
            raise OllamaClientError(
                "Waktu tunggu respons dari server Ollama habis. Coba lagi atau pilih model yang lebih ringan."
            ) from exc
        except httpx.HTTPError as exc:
            raise OllamaClientError("Koneksi ke server Ollama terputus.") from exc

    @staticmethod
    def _parse_chunk(raw_line: str) -> OllamaChunk | None:
        if not raw_line:
            return None
        try:
            frame = json.loads(raw_line)
        except json.JSONDecodeError:
            return None
        if not isinstance(frame, dict):
            return None
        if frame.get("error"):
            logger.warning("Ollama stream error: %s", frame["error"])
            raise OllamaClientError(sanitize_upstream_error(str(frame["error"])))

        msg = frame.get("message") if isinstance(frame.get("message"), dict) else {}
        eval_dur_ns = frame.get("eval_duration")
        eval_dur_ms = int(eval_dur_ns // 1_000_000) if isinstance(eval_dur_ns, int) else None
        return OllamaChunk(
            content=str(msg.get("content") or ""),
            thinking=str(msg.get("thinking") or ""),
            done=bool(frame.get("done", False)),
            prompt_tokens=frame.get("prompt_eval_count") if isinstance(frame.get("prompt_eval_count"), int) else None,
            eval_tokens=frame.get("eval_count") if isinstance(frame.get("eval_count"), int) else None,
            eval_duration_ms=eval_dur_ms,
        )

    def _get_cached(self) -> tuple[ModelInfo, ...]:
        with self._cache_lock:
            if self._cached_models and time.monotonic() < self._cache_expires_at:
                return self._cached_models
        return ()

    def _fetch_models(self) -> tuple[ModelInfo, ...]:
        try:
            payload = _json_dict(self._client.get("/api/tags", timeout=8.0))
        except (httpx.HTTPError, ValueError, TypeError, OllamaClientError) as exc:
            raise OllamaClientError("Gagal mengambil daftar model dari server Ollama.") from exc

        raw_models = [m for m in (payload.get("models") or []) if isinstance(m, dict)]
        running_set = set(self._fetch_running_models())
        capabilities_map = self._resolve_capabilities(raw_models)

        enriched: list[tuple[int, str, ModelInfo]] = []
        for item in raw_models:
            name = str(item.get("name") or item.get("model") or "").strip()
            if not name:
                continue
            info, rank = self._build_model_info(item, name, capabilities_map.get(name, ()), running_set)
            enriched.append((rank, info.display_name.lower(), info))

        enriched.sort(key=lambda entry: (entry[0], entry[1]))
        return tuple(entry[2] for entry in enriched)

    @staticmethod
    def _build_model_info(
        item: dict[str, Any],
        name: str,
        capabilities: tuple[str, ...],
        running_set: set[str],
    ) -> tuple[ModelInfo, int]:
        details = item.get("details") if isinstance(item.get("details"), dict) else {}
        family = str(details.get("family") or "")
        parameter_size = str(details.get("parameter_size") or "")
        quant = str(details.get("quantization_level") or "")
        size_bytes = safe_int(item.get("size"), 0)
        supports_thinking = "thinking" in capabilities or "twil" in name.lower()

        display, subtitle, featured, rank = build_display_profile(name, family, parameter_size, supports_thinking)
        info = ModelInfo(
            name=name,
            display_name=display,
            subtitle=subtitle,
            size_bytes=size_bytes,
            size_label=format_size(size_bytes),
            parameter_size=parameter_size or "—",
            quantization_level=quant or "—",
            family=family or "unknown",
            context_length=safe_int(details.get("context_length"), 8192),
            capabilities=capabilities,
            supports_thinking=supports_thinking,
            supports_vision="vision" in capabilities,
            supports_tools="tools" in capabilities,
            is_loaded=name in running_set,
            featured=featured,
        )
        return info, rank

    def _resolve_capabilities(self, raw_models: list[dict[str, Any]]) -> dict[str, tuple[str, ...]]:
        """Use inline capabilities when present; otherwise fetch /api/show in parallel and cache by digest."""
        result: dict[str, tuple[str, ...]] = {}
        missing: list[tuple[str, str]] = []
        for item in raw_models:
            name = str(item.get("name") or item.get("model") or "").strip()
            if not name:
                continue
            inline = item.get("capabilities")
            if isinstance(inline, list):
                result[name] = tuple(str(c) for c in inline)
                continue
            key = (name, str(item.get("digest") or ""))
            cached = self._capability_cache.get(key)
            if cached is not None:
                result[name] = cached
            else:
                missing.append(key)

        if missing:
            with ThreadPoolExecutor(max_workers=4) as pool:
                fetched = list(pool.map(lambda k: self._fetch_model_capabilities(k[0]), missing))
            for key, caps in zip(missing, fetched):
                self._capability_cache[key] = caps
                result[key[0]] = caps
        return result

    def _fetch_running_models(self) -> tuple[str, ...]:
        try:
            payload = _json_dict(self._client.get("/api/ps", timeout=3.0))
            models = payload.get("models") or []
            return tuple(str(m.get("name")) for m in models if isinstance(m, dict) and m.get("name"))
        except (httpx.HTTPError, ValueError, TypeError, OllamaClientError):
            return ()

    def _fetch_model_capabilities(self, model_name: str) -> tuple[str, ...]:
        try:
            payload = _json_dict(self._client.post("/api/show", json={"name": model_name}, timeout=4.0))
            caps = payload.get("capabilities") or []
            return tuple(str(c) for c in caps) if isinstance(caps, list) else ()
        except (httpx.HTTPError, ValueError, TypeError, OllamaClientError):
            return ()

    @staticmethod
    def _extract_error_message(response: httpx.Response) -> str:
        try:
            raw_bytes = b""
            for chunk in response.iter_bytes(chunk_size=1024):
                raw_bytes += chunk
                if len(raw_bytes) >= _MAX_ERROR_BODY_BYTES:
                    break
            parsed = json.loads(raw_bytes[:_MAX_ERROR_BODY_BYTES].decode("utf-8", errors="replace"))
            if isinstance(parsed, dict) and parsed.get("error"):
                logger.warning("Ollama HTTP %s: %s", response.status_code, parsed["error"])
                return sanitize_upstream_error(str(parsed["error"]))
        except Exception:  # noqa: BLE001 - best-effort error body parsing
            pass
        return f"Server Ollama mengembalikan status HTTP {response.status_code}."
