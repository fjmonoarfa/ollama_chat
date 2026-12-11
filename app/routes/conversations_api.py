"""API endpoints for conversation history CRUD, search, branching cursor, and export."""

from __future__ import annotations

import re

from flask import Blueprint, Response, current_app, request

from app.routes import check_rate_limit, err, ok, parse_json_body
from app.schemas.conversation import ConversationCreate, ConversationUpdate
from app.services.export_service import export_json, export_markdown

conversations_bp = Blueprint("conversations_api", __name__, url_prefix="/api/conversations")
_SAFE_EXPORT_NAME_RE = re.compile(r"[^A-Za-z0-9._-]+")


def _safe_download_filename(title: str, extension: str) -> str:
    slug = _SAFE_EXPORT_NAME_RE.sub("_", (title or "obrolan").strip()).strip("._")
    slug = (slug or "obrolan")[:60]
    return f"{slug}.{extension}"


@conversations_bp.get("")
def list_conversations():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    query = request.args.get("q", "").strip()[:200]
    repo = current_app.extensions["conv_repo"]
    items = repo.list_all(query=query or None)
    return ok({"conversations": [item.to_dict() for item in items]})


@conversations_bp.post("")
def create_conversation():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    parsed, error_resp = parse_json_body(ConversationCreate)
    if error_resp is not None or parsed is None:
        return error_resp

    cfg = current_app.extensions["config"]
    settings = current_app.extensions["settings_repo"].get_settings()
    repo = current_app.extensions["conv_repo"]
    created = repo.create(
        title=parsed.title,
        model=parsed.model or settings.default_model or cfg.default_model,
        system_prompt=parsed.system_prompt,
    )
    return ok({"conversation": created.to_dict()}, status=201)


@conversations_bp.delete("")
def clear_all_conversations():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    repo = current_app.extensions["conv_repo"]
    deleted_count = repo.delete_all()
    return ok({"deleted": deleted_count})


@conversations_bp.get("/<conversation_id>")
def get_conversation(conversation_id: str):
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    conv_repo = current_app.extensions["conv_repo"]
    msg_repo = current_app.extensions["msg_repo"]

    conversation = conv_repo.get(conversation_id)
    if conversation is None:
        return err("Obrolan tidak ditemukan.", "NOT_FOUND", 404)

    tree = msg_repo.get_conversation_tree(conversation_id)
    return ok(
        {
            "conversation": conversation.to_dict(),
            "messages": [msg.to_dict() for msg in tree],
        }
    )


@conversations_bp.patch("/<conversation_id>")
def update_conversation(conversation_id: str):
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    parsed, error_resp = parse_json_body(ConversationUpdate)
    if error_resp is not None or parsed is None:
        return error_resp

    repo = current_app.extensions["conv_repo"]
    try:
        updated = repo.update(
            conversation_id,
            title=parsed.title,
            pinned=parsed.pinned,
            model=parsed.model,
            system_prompt=parsed.system_prompt,
            active_leaf_id=parsed.active_leaf_id,
        )
    except ValueError as exc:
        return err(str(exc), "INVALID_CURSOR", 400)

    if updated is None:
        return err("Obrolan tidak ditemukan.", "NOT_FOUND", 404)

    return ok({"conversation": updated.to_dict()})


@conversations_bp.delete("/<conversation_id>")
def delete_conversation(conversation_id: str):
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    repo = current_app.extensions["conv_repo"]
    deleted = repo.delete(conversation_id)
    if not deleted:
        return err("Obrolan tidak ditemukan.", "NOT_FOUND", 404)
    return ok({"deleted": True, "id": conversation_id})


@conversations_bp.get("/<conversation_id>/export")
def export_conversation(conversation_id: str):
    limited = check_rate_limit("api")
    if limited is not None:
        return limited

    fmt = (request.args.get("format") or "md").strip().lower()
    if fmt not in ("md", "json"):
        return err("Format ekspor harus 'md' atau 'json'.", "INVALID_FORMAT", 400)

    conv_repo = current_app.extensions["conv_repo"]
    msg_repo = current_app.extensions["msg_repo"]
    conversation = conv_repo.get(conversation_id)
    if conversation is None:
        return err("Obrolan tidak ditemukan.", "NOT_FOUND", 404)

    active_path = (
        msg_repo.get_linear_path(conversation_id, conversation.active_leaf_id)
        if conversation.active_leaf_id
        else msg_repo.get_conversation_tree(conversation_id)
    )

    if fmt == "json":
        body = export_json(conversation, active_path)
        filename = _safe_download_filename(conversation.title, "json")
        mimetype = "application/json; charset=utf-8"
    else:
        body = export_markdown(conversation, active_path)
        filename = _safe_download_filename(conversation.title, "md")
        mimetype = "text/markdown; charset=utf-8"

    return Response(
        body,
        status=200,
        mimetype=mimetype,
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )
