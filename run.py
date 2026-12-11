"""Entry point for running the Gemini-style Ollama Chat Flask application."""

from __future__ import annotations

import logging

from app import create_app

_LOOPBACK_HOSTS = frozenset({"127.0.0.1", "localhost", "::1"})


def main() -> None:
    app = create_app()
    cfg = app.extensions["config"]

    logging.basicConfig(
        level=logging.INFO,
        format="%(asctime)s [%(levelname)s] %(name)s: %(message)s",
    )
    logger = logging.getLogger("ollama_chat")
    logger.info(
        "Menjalankan Ollama Chat di http://%s:%s (Ollama host: %s, model default: %s)",
        cfg.flask_host,
        cfg.flask_port,
        cfg.ollama_base_url,
        cfg.default_model,
    )

    if cfg.debug and cfg.flask_host in _LOOPBACK_HOSTS:
        app.run(host=cfg.flask_host, port=cfg.flask_port, debug=True, threaded=True)
        return

    if cfg.debug:
        logger.warning("FLASK_DEBUG diabaikan karena FLASK_HOST bukan loopback (%s).", cfg.flask_host)

    try:
        from waitress import serve

        serve(
            app,
            host=cfg.flask_host,
            port=cfg.flask_port,
            threads=16,
            max_request_body_size=26 * 1024 * 1024,
            channel_timeout=60,
            ident=None,
        )
    except ImportError:
        app.run(host=cfg.flask_host, port=cfg.flask_port, debug=False, threaded=True)


if __name__ == "__main__":
    main()
