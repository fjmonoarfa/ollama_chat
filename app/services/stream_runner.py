"""Executes one Ollama streaming turn: cancellation, thinking split, SSE events, safe persistence."""

from __future__ import annotations

import logging
import sqlite3
import threading
import time
from dataclasses import dataclass, field
from typing import Any, Iterable, Iterator

from app.repositories.message_repo import MessageRepository
from app.services.ollama_client import OllamaChunk, OllamaClient, OllamaClientError
from app.services.stream_registry import ActiveStreamRegistry
from app.services.thinking_parser import ThinkingStreamParser

logger = logging.getLogger(__name__)

MAX_OUTPUT_CHARS = 1_000_000


@dataclass
class _StreamState:
    """Local accumulator owned by a single stream generator (never shared)."""

    thinking_parts: list[str] = field(default_factory=list)
    content_parts: list[str] = field(default_factory=list)
    total_chars: int = 0
    thinking_started_at: float | None = None
    thinking_ended_at: float | None = None
    prompt_tokens: int | None = None
    eval_tokens: int | None = None
    eval_duration_ms: int | None = None
    status: str = "completed"
    error_code: str | None = None
    error_message: str | None = None

    def thinking_ms(self) -> int:
        if self.thinking_started_at is None:
            return 0
        end_ts = self.thinking_ended_at if self.thinking_ended_at is not None else time.monotonic()
        return max(0, int((end_ts - self.thinking_started_at) * 1000))

    def tokens_per_sec(self) -> float | None:
        if self.eval_tokens and self.eval_duration_ms and self.eval_duration_ms > 0:
            return round(self.eval_tokens / (self.eval_duration_ms / 1000.0), 2)
        return None


@dataclass(frozen=True)
class StreamJob:
    """Immutable description of one streaming turn."""

    stream_id: str
    assistant_message_id: str | None
    model: str
    think: bool
    ollama_messages: list[dict[str, Any]]
    options: dict[str, Any]
    meta: dict[str, Any]


class StreamRunner:
    """Runs a StreamJob as an SSE event generator with guaranteed cleanup."""

    def __init__(
        self,
        *,
        ollama_client: OllamaClient,
        msg_repo: MessageRepository,
        registry: ActiveStreamRegistry,
    ) -> None:
        self._ollama = ollama_client
        self._msg_repo = msg_repo
        self._registry = registry

    def run(self, job: StreamJob) -> Iterator[dict[str, Any]]:
        # Register BEFORE yielding meta so Stop works immediately after the client sees stream_id
        cancel_event = self._registry.register(job.stream_id)
        state = _StreamState()
        try:
            yield {"event": "meta", "data": job.meta}
            if cancel_event.is_set():
                state.status = "stopped"
            else:
                yield from self._consume(job, state, cancel_event)
            yield self._final_event(job, state)
        except GeneratorExit:
            if state.status != "error":
                state.status = "stopped"
            raise
        finally:
            self._registry.unregister(job.stream_id)
            self._persist(job, state)

    def _consume(
        self,
        job: StreamJob,
        state: _StreamState,
        cancel_event: threading.Event,
    ) -> Iterator[dict[str, Any]]:
        parser = ThinkingStreamParser()
        chunk_iter = self._ollama.stream_chat(
            model=job.model,
            messages=job.ollama_messages,
            options=job.options,
            think=job.think,
            supports_thinking=self._supports_thinking(job.model),
            on_open=lambda close_fn: self._registry.attach_closer(job.stream_id, close_fn),
        )
        try:
            for chunk in chunk_iter:
                if cancel_event.is_set():
                    state.status = "stopped"
                    break
                yield from self._route(state, parser.feed(content_delta=chunk.content, thinking_delta=chunk.thinking))
                self._record_metrics(state, chunk)
                if state.total_chars > MAX_OUTPUT_CHARS:
                    state.status = "stopped"
                    break
        except OllamaClientError as exc:
            if not cancel_event.is_set():
                state.status, state.error_code, state.error_message = "error", "OLLAMA_ERROR", str(exc)
        except Exception:  # noqa: BLE001 - cross-thread close may raise non-httpx errors
            if not cancel_event.is_set():
                logger.exception("Unexpected error while streaming from Ollama")
                state.status = "error"
                state.error_code = "INTERNAL_ERROR"
                state.error_message = "Terjadi galat internal saat memproses respons model."
        finally:
            close = getattr(chunk_iter, "close", None)
            if callable(close):
                close()

        yield from self._route(state, parser.flush())
        if cancel_event.is_set() and state.status != "error":
            state.status = "stopped"

    @staticmethod
    def _route(state: _StreamState, emitted: Iterable[tuple[str, str]]) -> Iterator[dict[str, Any]]:
        for channel, text in emitted:
            state.total_chars += len(text)
            if channel == "thinking":
                if state.thinking_started_at is None:
                    state.thinking_started_at = time.monotonic()
                state.thinking_parts.append(text)
                yield {"event": "thinking", "data": {"delta": text}}
            else:
                if state.thinking_started_at is not None and state.thinking_ended_at is None:
                    state.thinking_ended_at = time.monotonic()
                state.content_parts.append(text)
                yield {"event": "content", "data": {"delta": text}}

    @staticmethod
    def _record_metrics(state: _StreamState, chunk: OllamaChunk) -> None:
        if chunk.done:
            state.prompt_tokens = chunk.prompt_tokens
            state.eval_tokens = chunk.eval_tokens
            state.eval_duration_ms = chunk.eval_duration_ms

    @staticmethod
    def _final_event(job: StreamJob, state: _StreamState) -> dict[str, Any]:
        message_id = job.assistant_message_id or job.stream_id
        if state.status == "error":
            return {
                "event": "error",
                "data": {
                    "stream_id": job.stream_id,
                    "message_id": message_id,
                    "code": state.error_code or "OLLAMA_ERROR",
                    "message": state.error_message or "Gagal menerima respons model.",
                },
            }
        return {
            "event": "done",
            "data": {
                "stream_id": job.stream_id,
                "message_id": message_id,
                "status": state.status,
                "thinking_duration_ms": state.thinking_ms(),
                "metrics": {
                    "prompt_tokens": state.prompt_tokens,
                    "eval_tokens": state.eval_tokens,
                    "eval_duration_ms": state.eval_duration_ms,
                    "tokens_per_sec": state.tokens_per_sec(),
                },
            },
        }

    def _supports_thinking(self, model: str) -> bool:
        info = self._ollama.get_model_info(model)
        return info.supports_thinking if info is not None else ("twil" in model.lower())

    def _persist(self, job: StreamJob, state: _StreamState) -> None:
        if job.assistant_message_id is None:
            return
        try:
            self._msg_repo.finalize_message(
                job.assistant_message_id,
                content="".join(state.content_parts),
                thinking="".join(state.thinking_parts),
                thinking_duration_ms=state.thinking_ms(),
                status=state.status,
                error_message=state.error_message,
                prompt_tokens=state.prompt_tokens,
                eval_tokens=state.eval_tokens,
                eval_duration_ms=state.eval_duration_ms,
            )
        except sqlite3.Error:
            logger.exception("Failed to persist assistant message %s", job.assistant_message_id)
