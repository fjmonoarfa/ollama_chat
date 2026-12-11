"""Flask application factory wiring config, SQLite repositories, services, security, and routes."""

from __future__ import annotations

import atexit
from typing import Any, Mapping

from flask import Flask

from app.config import AppConfig, load_config
from app.repositories.conversation_repo import ConversationRepository
from app.repositories.db import Database
from app.repositories.message_repo import MessageRepository
from app.repositories.settings_repo import SettingsRepository
from app.routes import register_routes
from app.security.csrf import init_csrf_protection
from app.security.headers import init_security_headers
from app.security.rate_limit import SlidingWindowLimiter
from app.services.chat_service import ChatService
from app.services.ollama_client import OllamaClient
from app.services.stream_registry import ActiveStreamRegistry


def create_app(
    config_override: Mapping[str, Any] | None = None,
    *,
    ollama_client: OllamaClient | None = None,
) -> Flask:
    """Create and configure the Flask application instance."""
    cfg: AppConfig = load_config(overrides=config_override)

    app = Flask(
        __name__,
        template_folder="templates",
        static_folder="static",
    )
    app.config["SECRET_KEY"] = cfg.secret_key
    app.config["MAX_CONTENT_LENGTH"] = 25 * 1024 * 1024  # 25 MB upload safety cap
    app.config["SESSION_COOKIE_HTTPONLY"] = True
    app.config["SESSION_COOKIE_SAMESITE"] = "Strict"
    app.config["SESSION_COOKIE_SECURE"] = cfg.session_cookie_secure

    db = Database(cfg.database_path)
    db.initialize()

    conv_repo = ConversationRepository(db)
    msg_repo = MessageRepository(db)
    settings_repo = SettingsRepository(db, default_model=cfg.default_model)
    stream_registry = ActiveStreamRegistry()
    limiter = SlidingWindowLimiter()

    client = ollama_client or OllamaClient(
        base_url=cfg.ollama_base_url,
        connect_timeout=cfg.ollama_connect_timeout,
        read_timeout=cfg.ollama_read_timeout,
    )
    if ollama_client is None:
        atexit.register(client.close)

    chat_service = ChatService(
        conv_repo=conv_repo,
        msg_repo=msg_repo,
        settings_repo=settings_repo,
        ollama_client=client,
        stream_registry=stream_registry,
    )

    app.extensions["config"] = cfg
    app.extensions["db"] = db
    app.extensions["conv_repo"] = conv_repo
    app.extensions["msg_repo"] = msg_repo
    app.extensions["settings_repo"] = settings_repo
    app.extensions["ollama_client"] = client
    app.extensions["chat_service"] = chat_service
    app.extensions["rate_limiter"] = limiter

    init_csrf_protection(app)
    init_security_headers(app)
    register_routes(app)

    return app
