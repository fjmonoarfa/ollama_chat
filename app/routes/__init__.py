"""Shared route helpers, error envelope handlers, and blueprint registration."""

from __future__ import annotations

from typing import Any, TypeVar

from flask import Flask, Response, current_app, jsonify, request
from pydantic import BaseModel, ValidationError
from werkzeug.exceptions import HTTPException

T = TypeVar("T", bound=BaseModel)


def ok(data: Any, status: int = 200) -> tuple[Response, int]:
    """Return standardized success JSON envelope."""
    return jsonify({"success": True, "data": data}), status


def err(message: str, code: str = "BAD_REQUEST", status: int = 400) -> tuple[Response, int]:
    """Return standardized sanitized error JSON envelope."""
    return jsonify({"success": False, "error": message, "code": code}), status


def parse_json_body(schema_cls: type[T]) -> tuple[T | None, tuple[Response, int] | None]:
    """Parse and validate a JSON request body against a Pydantic v2 schema."""
    payload = request.get_json(silent=True)
    if not isinstance(payload, dict):
        return None, err("Body permintaan harus berupa objek JSON yang valid.", "INVALID_JSON", 400)
    try:
        return schema_cls.model_validate(payload), None
    except ValidationError as exc:
        first = exc.errors()[0] if exc.errors() else {}
        loc = ".".join(str(p) for p in first.get("loc", ()))
        msg = first.get("msg", "Data permintaan tidak valid.")
        detail = f"{loc}: {msg}" if loc else msg
        return None, err(detail, "VALIDATION_ERROR", 400)


def check_rate_limit(bucket: str) -> tuple[Response, int] | None:
    """Enforce per-IP sliding-window rate limits for API or chat endpoints."""
    cfg = current_app.extensions["config"]
    limiter = current_app.extensions["rate_limiter"]
    client_ip = request.remote_addr or "127.0.0.1"
    limit = cfg.rate_limit_chat_per_min if bucket == "chat" else cfg.rate_limit_api_per_min
    allowed, retry_after = limiter.check(client_ip, bucket, max_requests=limit, window_seconds=60)
    if not allowed:
        resp, status = err(
            "Terlalu banyak permintaan dalam waktu singkat. Coba lagi sebentar lagi.",
            "RATE_LIMITED",
            429,
        )
        resp.headers["Retry-After"] = str(retry_after)
        return resp, status
    return None


def register_routes(app: Flask) -> None:
    """Register all page and API blueprints plus JSON error handlers."""
    from app.routes.attachments_api import attachments_bp
    from app.routes.chat_api import chat_bp
    from app.routes.conversations_api import conversations_bp
    from app.routes.models_api import models_bp
    from app.routes.pages import pages_bp
    from app.routes.settings_api import settings_bp

    app.register_blueprint(pages_bp)
    app.register_blueprint(models_bp)
    app.register_blueprint(conversations_bp)
    app.register_blueprint(chat_bp)
    app.register_blueprint(settings_bp)
    app.register_blueprint(attachments_bp)

    @app.errorhandler(413)
    def _handle_too_large(_exc: HTTPException):
        return err("Ukuran permintaan melebihi batas maksimum (25 MB).", "PAYLOAD_TOO_LARGE", 413)

    @app.errorhandler(404)
    def _handle_not_found(exc: HTTPException):
        if request.path.startswith("/api/"):
            return err("Endpoint tidak ditemukan.", "NOT_FOUND", 404)
        return exc

    @app.errorhandler(405)
    def _handle_method_not_allowed(exc: HTTPException):
        if request.path.startswith("/api/"):
            return err("Metode HTTP tidak diizinkan.", "METHOD_NOT_ALLOWED", 405)
        return exc

    @app.errorhandler(Exception)
    def _handle_unexpected(exc: Exception):
        if isinstance(exc, HTTPException):
            return exc
        current_app.logger.exception("Unhandled application error")
        return err("Terjadi galat internal pada server.", "INTERNAL_ERROR", 500)
