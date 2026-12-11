"""Endpoint serving persisted image attachments as binary (avoids embedding base64 in JSON)."""

from __future__ import annotations

import base64
import binascii
import re

from flask import Blueprint, Response, current_app

from app.routes import check_rate_limit, err

attachments_bp = Blueprint("attachments_api", __name__, url_prefix="/api/attachments")

_ID_RE = re.compile(r"^[a-f0-9]{32}$")
_ALLOWED_IMAGE_MIMES = frozenset({"image/png", "image/jpeg", "image/gif", "image/webp"})


@attachments_bp.get("/<attachment_id>")
def get_attachment(attachment_id: str):
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    if not _ID_RE.fullmatch(attachment_id):
        return err("Lampiran tidak ditemukan.", "NOT_FOUND", 404)

    record = current_app.extensions["msg_repo"].get_attachment(attachment_id)
    if record is None or record.kind != "image" or record.mime_type not in _ALLOWED_IMAGE_MIMES:
        return err("Lampiran tidak ditemukan.", "NOT_FOUND", 404)

    try:
        raw = base64.b64decode(record.data_base64, validate=True)
    except (binascii.Error, ValueError):
        return err("Data lampiran rusak.", "CORRUPT_ATTACHMENT", 500)

    return Response(
        raw,
        status=200,
        mimetype=record.mime_type,
        headers={
            "Cache-Control": "private, max-age=3600",
            "Content-Disposition": "inline",
        },
    )
