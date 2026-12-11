"""Unit tests for dual-mode ThinkingStreamParser (structured + split inline tags)."""

from __future__ import annotations

from app.services.thinking_parser import ThinkingStreamParser


def _collect(parser: ThinkingStreamParser, chunks: list[tuple[str, str]]) -> tuple[str, str]:
    thinking_parts: list[str] = []
    content_parts: list[str] = []
    for content_delta, thinking_delta in chunks:
        for channel, text in parser.feed(content_delta=content_delta, thinking_delta=thinking_delta):
            if channel == "thinking":
                thinking_parts.append(text)
            else:
                content_parts.append(text)
    for channel, text in parser.flush():
        if channel == "thinking":
            thinking_parts.append(text)
        else:
            content_parts.append(text)
    return "".join(thinking_parts), "".join(content_parts)


def test_structured_ollama_thinking_field() -> None:
    parser = ThinkingStreamParser()
    thinking, content = _collect(
        parser,
        [
            ("", "Langkah 1: cek fakta. "),
            ("", "Langkah 2: susun jawaban."),
            ("Halo! ", ""),
            ("Ini jawaban akhirnya.", ""),
        ],
    )
    assert thinking == "Langkah 1: cek fakta. Langkah 2: susun jawaban."
    assert content == "Halo! Ini jawaban akhirnya."


def test_structured_mode_ignores_literal_think_tag_in_markdown_answer() -> None:
    parser = ThinkingStreamParser()
    thinking, content = _collect(
        parser,
        [
            ("", "Menyiapkan contoh HTML."),
            ("Contoh tag: `<think>demo</think>`", ""),
        ],
    )
    assert thinking == "Menyiapkan contoh HTML."
    assert content == "Contoh tag: `<think>demo</think>`"


def test_inline_think_tags_split_across_arbitrary_chunks() -> None:
    parser = ThinkingStreamParser()
    thinking, content = _collect(
        parser,
        [
            ("<thi", ""),
            ("nk>\nAnalisis ", ""),
            ("mendalam</th", ""),
            ("ink>\n\nJawaban ", ""),
            ("final.", ""),
        ],
    )
    assert thinking == "\nAnalisis mendalam"
    assert content == "Jawaban final."


def test_inline_thought_tags_for_granite_variants() -> None:
    parser = ThinkingStreamParser()
    thinking, content = _collect(
        parser,
        [
            ("<tho", ""),
            ("ught>Hitung 2+2=4</thou", ""),
            ("ght>\nHasilnya 4.", ""),
        ],
    )
    assert thinking == "Hitung 2+2=4"
    assert content == "Hasilnya 4."


def test_partial_angle_bracket_flushed_without_data_loss() -> None:
    parser = ThinkingStreamParser()
    thinking, content = _collect(
        parser,
        [
            ("a < b dan c <t", ""),
        ],
    )
    assert thinking == ""
    assert content == "a < b dan c <t"
