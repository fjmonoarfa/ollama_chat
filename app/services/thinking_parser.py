"""Stateful incremental parser for Ollama structured thinking and inline <think>/<thought> tags."""

from __future__ import annotations

_TAG_PAIRS: dict[str, str] = {
    "<think>": "</think>",
    "<thought>": "</thought>",
}


def _longest_tag_prefix_suffix(text: str, candidates: tuple[str, ...]) -> int:
    """Return length of the longest suffix of text that is a prefix of any candidate tag."""
    max_len = min(len(text), max(len(tag) for tag in candidates) - 1)
    for length in range(max_len, 0, -1):
        suffix = text[-length:]
        if any(tag.startswith(suffix) for tag in candidates):
            return length
    return 0


class ThinkingStreamParser:
    """Splits streamed tokens into ('thinking', delta) and ('content', delta) tuples."""

    def __init__(self) -> None:
        self._structured_mode: bool = False
        self._in_think: bool = False
        self._active_close_tag: str = ""
        self._buffer: str = ""
        self._strip_leading_ws: bool = False

    def feed(
        self,
        *,
        content_delta: str = "",
        thinking_delta: str = "",
    ) -> list[tuple[str, str]]:
        """Process one streamed chunk and emit zero or more (channel, text) events."""
        events: list[tuple[str, str]] = []

        if thinking_delta:
            if not self._structured_mode and self._buffer:
                events.extend(self.flush())
            self._structured_mode = True
            events.append(("thinking", thinking_delta))

        if not content_delta:
            return events

        if self._structured_mode:
            events.append(("content", content_delta))
            return events

        self._buffer += content_delta
        self._drain_buffer(events)
        return events

    def flush(self) -> list[tuple[str, str]]:
        """Emit any remaining buffered characters at stream completion or cancellation."""
        if not self._buffer:
            return []
        remaining = self._buffer
        self._buffer = ""
        channel = "thinking" if self._in_think else "content"
        if channel == "content" and self._strip_leading_ws:
            remaining = remaining.lstrip("\r\n ")
            self._strip_leading_ws = False
        return [(channel, remaining)] if remaining else []

    def _drain_buffer(self, events: list[tuple[str, str]]) -> None:
        open_tags = tuple(_TAG_PAIRS.keys())
        while self._buffer:
            if not self._in_think:
                found_idx, matched_tag = self._find_earliest_tag(self._buffer, open_tags)
                if found_idx != -1:
                    before = self._buffer[:found_idx]
                    self._emit_content(events, before)
                    self._buffer = self._buffer[found_idx + len(matched_tag) :]
                    self._in_think = True
                    self._active_close_tag = _TAG_PAIRS[matched_tag]
                    continue

                hold = _longest_tag_prefix_suffix(self._buffer, open_tags)
                emit_len = len(self._buffer) - hold
                if emit_len > 0:
                    self._emit_content(events, self._buffer[:emit_len])
                    self._buffer = self._buffer[emit_len:]
                break

            close_idx = self._buffer.find(self._active_close_tag)
            if close_idx != -1:
                thought_part = self._buffer[:close_idx]
                if thought_part:
                    events.append(("thinking", thought_part))
                self._buffer = self._buffer[close_idx + len(self._active_close_tag) :]
                self._in_think = False
                self._active_close_tag = ""
                self._strip_leading_ws = True
                continue

            hold = _longest_tag_prefix_suffix(self._buffer, (self._active_close_tag,))
            emit_len = len(self._buffer) - hold
            if emit_len > 0:
                events.append(("thinking", self._buffer[:emit_len]))
                self._buffer = self._buffer[emit_len:]
            break

    def _emit_content(self, events: list[tuple[str, str]], text: str) -> None:
        if not text:
            return
        if self._strip_leading_ws:
            stripped = text.lstrip("\r\n ")
            if not stripped:
                return
            self._strip_leading_ws = False
            text = stripped
        events.append(("content", text))

    @staticmethod
    def _find_earliest_tag(text: str, tags: tuple[str, ...]) -> tuple[int, str]:
        best_idx = -1
        best_tag = ""
        for tag in tags:
            idx = text.find(tag)
            if idx != -1 and (best_idx == -1 or idx < best_idx):
                best_idx = idx
                best_tag = tag
        return best_idx, best_tag
