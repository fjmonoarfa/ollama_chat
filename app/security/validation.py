"""Attachment validation: filename sanitization, text bounds, and image magic bytes."""

from __future__ import annotations

import base64
import binascii
import re
from dataclasses import dataclass
from pathlib import PurePosixPath, PureWindowsPath

MAX_TEXT_ATTACHMENT_BYTES = 512 * 1024  # 512 KB per text/code file
MAX_IMAGE_ATTACHMENT_BYTES = 5 * 1024 * 1024  # 5 MB per image
MAX_ATTACHMENTS_PER_MESSAGE = 5

_CONTROL_CHARS_RE = re.compile(r"[\x00-\x1f\x7f]")
_SAFE_FILENAME_CHARS_RE = re.compile(r"[^A-Za-z0-9._\- ()]+")
_MIME_TYPE_RE = re.compile(r"^[a-z0-9.+-]+/[a-z0-9.+-]+$")

_IMAGE_SIGNATURES: tuple[tuple[str, bytes, int], ...] = (
    ("image/png", b"\x89PNG\r\n\x1a\n", 0),
    ("image/jpeg", b"\xff\xd8\xff", 0),
    ("image/gif", b"GIF87a", 0),
    ("image/gif", b"GIF89a", 0),
)


@dataclass(frozen=True)
class ValidatedAttachment:
    """Immutable validated attachment ready for prompt assembly and storage."""

    name: str
    kind: str  # "text" or "image"
    mime_type: str
    size_bytes: int
    text_content: str = ""
    data_base64: str = ""


def sanitize_filename(raw_name: str) -> str:
    """Strip directory traversal segments and control characters from a filename."""
    cleaned = _CONTROL_CHARS_RE.sub("", (raw_name or "").strip())
    # Handle both Windows and POSIX path separators regardless of host OS
    cleaned = PureWindowsPath(cleaned).name
    cleaned = PurePosixPath(cleaned).name
    cleaned = _SAFE_FILENAME_CHARS_RE.sub("_", cleaned).strip(" .")
    if not cleaned:
        return "lampiran.txt"
    return cleaned[:120]


def _detect_image_mime(raw: bytes) -> str | None:
    for mime, sig, offset in _IMAGE_SIGNATURES:
        if raw[offset : offset + len(sig)] == sig:
            return mime
    if len(raw) >= 12 and raw[:4] == b"RIFF" and raw[8:12] == b"WEBP":
        return "image/webp"
    return None


def validate_attachment(
    *,
    name: str,
    mime_type: str,
    kind: str,
    text_content: str | None,
    data_base64: str | None,
) -> ValidatedAttachment:
    """Validate either a text/code attachment or a base64 image attachment."""
    safe_name = sanitize_filename(name)

    if kind == "text":
        content = text_content or ""
        encoded = content.encode("utf-8")
        if len(encoded) > MAX_TEXT_ATTACHMENT_BYTES:
            raise ValueError(f"Ukuran file teks '{safe_name}' melebihi batas 512 KB.")
        raw_mime = (mime_type or "text/plain").split(";")[0].strip().lower()[:80]
        safe_mime = raw_mime if _MIME_TYPE_RE.fullmatch(raw_mime) else "text/plain"
        return ValidatedAttachment(
            name=safe_name,
            kind="text",
            mime_type=safe_mime,
            size_bytes=len(encoded),
            text_content=content,
        )

    if kind == "image":
        raw_b64 = (data_base64 or "").strip()
        if "," in raw_b64 and raw_b64.startswith("data:"):
            raw_b64 = raw_b64.split(",", 1)[1].strip()
        if not raw_b64:
            raise ValueError(f"Lampiran gambar '{safe_name}' kosong.")
        try:
            decoded = base64.b64decode(raw_b64, validate=True)
        except (binascii.Error, ValueError) as exc:
            raise ValueError(f"Data base64 gambar '{safe_name}' tidak valid.") from exc

        if len(decoded) > MAX_IMAGE_ATTACHMENT_BYTES:
            raise ValueError(f"Ukuran gambar '{safe_name}' melebihi batas 5 MB.")

        detected_mime = _detect_image_mime(decoded)
        if detected_mime is None:
            raise ValueError(
                f"Lampiran '{safe_name}' tidak memiliki format gambar yang didukung (PNG/JPEG/GIF/WEBP)."
            )

        normalized_b64 = base64.b64encode(decoded).decode("ascii")
        return ValidatedAttachment(
            name=safe_name,
            kind="image",
            mime_type=detected_mime,
            size_bytes=len(decoded),
            data_base64=normalized_b64,
        )

    raise ValueError(f"Tipe lampiran tidak didukung: {kind}")
