"""Thread-safe in-memory sliding-window rate limiter and stream concurrency cap."""

from __future__ import annotations

import math
import threading
import time
from collections import OrderedDict, deque
from typing import Callable

_MAX_TRACKED_KEYS = 2048


class SlidingWindowLimiter:
    """In-memory rate limiter with bounded LRU map for multi-threaded Flask deployments."""

    def __init__(self, clock: Callable[[], float] | None = None) -> None:
        self._clock = clock or time.monotonic
        self._lock = threading.Lock()
        self._hits: OrderedDict[tuple[str, str], deque[float]] = OrderedDict()
        self._active_streams: dict[str, int] = {}

    def check(
        self,
        client_key: str,
        bucket: str,
        max_requests: int,
        window_seconds: int = 60,
    ) -> tuple[bool, int]:
        """Record a request if under limit; returns (allowed, retry_after_seconds)."""
        if max_requests <= 0:
            return False, max(1, window_seconds)

        now = self._clock()
        cutoff = now - window_seconds
        composite = (client_key, bucket)

        with self._lock:
            self._prune_if_needed(cutoff)
            timestamps = self._hits.get(composite)
            if timestamps is None:
                timestamps = deque()
                self._hits[composite] = timestamps
            else:
                self._hits.move_to_end(composite)

            while timestamps and timestamps[0] <= cutoff:
                timestamps.popleft()

            if len(timestamps) >= max_requests:
                retry_after = max(1, math.ceil(window_seconds - (now - timestamps[0])))
                return False, retry_after

            timestamps.append(now)
            return True, 0

    def acquire_stream(self, client_key: str, max_concurrent: int) -> bool:
        """Reserve an active streaming slot for a client."""
        if max_concurrent <= 0:
            return False
        with self._lock:
            current = self._active_streams.get(client_key, 0)
            if current >= max_concurrent:
                return False
            self._active_streams[client_key] = current + 1
            return True

    def release_stream(self, client_key: str) -> None:
        """Release a previously acquired streaming slot."""
        with self._lock:
            current = self._active_streams.get(client_key, 0)
            if current <= 1:
                self._active_streams.pop(client_key, None)
            else:
                self._active_streams[client_key] = current - 1

    def _prune_if_needed(self, cutoff: float) -> None:
        if len(self._hits) < _MAX_TRACKED_KEYS:
            return
        stale = [key for key, q in self._hits.items() if not q or q[-1] <= cutoff]
        for key in stale:
            self._hits.pop(key, None)
        while len(self._hits) >= _MAX_TRACKED_KEYS:
            self._hits.popitem(last=False)
