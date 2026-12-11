"""API endpoints for listing Ollama models and checking server health."""

from __future__ import annotations

from flask import Blueprint, current_app, request

from app.routes import check_rate_limit, err, ok
from app.services.ollama_client import OllamaClientError

models_bp = Blueprint("models_api", __name__, url_prefix="/api")


@models_bp.get("/health")
def get_health():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    client = current_app.extensions["ollama_client"]
    status = client.health_check()
    return ok(status.to_dict())


@models_bp.get("/models")
def list_models():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited

    force_refresh = request.args.get("refresh") in ("1", "true", "yes")
    client = current_app.extensions["ollama_client"]
    cfg = current_app.extensions["config"]
    settings = current_app.extensions["settings_repo"].get_settings()

    try:
        models = client.list_models(force_refresh=force_refresh)
    except OllamaClientError as exc:
        return err(str(exc), "OLLAMA_UNREACHABLE", 503)

    return ok(
        {
            "models": [m.to_dict() for m in models],
            "default_model": settings.default_model or cfg.default_model,
            "ollama_base_url": cfg.ollama_base_url,
        }
    )
