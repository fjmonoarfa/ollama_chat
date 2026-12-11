"""API endpoints for reading, updating, and resetting generation settings."""

from __future__ import annotations

from flask import Blueprint, current_app

from app.routes import check_rate_limit, ok, parse_json_body
from app.schemas.settings import SettingsUpdate

settings_bp = Blueprint("settings_api", __name__, url_prefix="/api/settings")


@settings_bp.get("")
def get_settings():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    repo = current_app.extensions["settings_repo"]
    cfg = current_app.extensions["config"]
    return ok(
        {
            "settings": repo.get_settings().to_dict(),
            "ollama_base_url": cfg.ollama_base_url,
        }
    )


@settings_bp.route("", methods=["PATCH", "PUT"])
def update_settings():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    parsed, error_resp = parse_json_body(SettingsUpdate)
    if error_resp is not None or parsed is None:
        return error_resp

    repo = current_app.extensions["settings_repo"]
    updated = repo.update_settings(parsed.model_dump(exclude_none=True))
    return ok({"settings": updated.to_dict()})


@settings_bp.post("/reset")
def reset_settings():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    repo = current_app.extensions["settings_repo"]
    reset = repo.reset_settings()
    return ok({"settings": reset.to_dict()})
