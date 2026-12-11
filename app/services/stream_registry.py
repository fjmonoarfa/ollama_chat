"""Thread-safe registry for cancelling active Ollama streaming requests."""

from __future__ import annotations

import threading
from dataclasses import dataclass, field
from typing import Callable


@dataclass
class _StreamEntry:
    cancel_event: threading.Event = field(default_factory=threading.Event)
    close_callback: Callable[[], None] | None = None


class ActiveStreamRegistry:
    """Tracks in-flight SSE streams so Stop immediately aborts upstream Ollama I/O."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._entries: dict[str, _StreamEntry] = {}

    def register(self, stream_id: str) -> threading.Event:
        """Create and register a cancellation event for stream_id."""
        entry = _StreamEntry()
        with self._lock:
            self._entries[stream_id] = entry
        return entry.cancel_event

    def attach_closer(self, stream_id: str, close_fn: Callable[[], None]) -> None:
        """Attach an upstream HTTP response closer; triggers immediately if already cancelled."""
        should_close = False
        with self._lock:
            entry = self._entries.get(stream_id)
            if entry is not None:
                entry.close_callback = close_fn
                should_close = entry.cancel_event.is_set()
        if should_close:
            self._safe_close(close_fn)

    def cancel(self, stream_id: str) -> bool:
        """Mark stream cancelled and close upstream socket immediately."""
        close_fn: Callable[[], None] | None = None
        with self._lock:
            entry = self._entries.get(stream_id)
            if entry is None:
                return False
            entry.cancel_event.set()
            close_fn = entry.close_callback
        if close_fn is not None:
            self._safe_close(close_fn)
        return True

    def is_cancelled(self, stream_id: str) -> bool:
        with self._lock:
            entry = self._entries.get(stream_id)
            return bool(entry and entry.cancel_event.is_set())

    def unregister(self, stream_id: str) -> None:
        with self._lock:
            self._entries.pop(stream_id, None)

    @staticmethod
    def _safe_close(close_fn: Callable[[], None]) -> None:
        try:
            close_fn()
        except Exception:
            pass
