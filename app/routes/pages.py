"""HTML page blueprint serving the single-page Gemini-style interface."""

from __future__ import annotations

from flask import Blueprint, current_app, render_template

from app.routes import check_rate_limit
from app.security.csrf import get_csrf_token

pages_bp = Blueprint("pages", __name__)


@pages_bp.get("/")
def index():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    cfg = current_app.extensions["config"]
    settings = current_app.extensions["settings_repo"].get_settings()
    return render_template(
        "index.html",
        csrf_token=get_csrf_token(),
        ollama_base_url=cfg.ollama_base_url,
        default_model=settings.default_model or cfg.default_model,
    )
