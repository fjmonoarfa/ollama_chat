"""Unit tests for security modules: CSRF, headers, rate limiter, attachment validation."""

from __future__ import annotations

import base64

import pytest
from flask import Flask, jsonify

from app.security.csrf import get_csrf_token, init_csrf_protection
from app.security.headers import init_security_headers
from app.security.rate_limit import SlidingWindowLimiter
from app.security.validation import sanitize_filename, validate_attachment


def _build_minimal_app() -> Flask:
    app = Flask(__name__)
    app.config["SECRET_KEY"] = "test-secret-key-at-least-32-chars-long"
    app.config["TESTING"] = True
    init_csrf_protection(app)
    init_security_headers(app)

    @app.get("/token")
    def token_route():
        return jsonify({"csrf": get_csrf_token()})

    @app.post("/api/mutate")
    def mutate_route():
        return jsonify({"ok": True})

    return app


class TestCsrfProtection:
    """Verify synchronizer token and Fetch Metadata CSRF defense."""

    def test_rejects_post_without_csrf_header(self) -> None:
        client = _build_minimal_app().test_client()
        client.get("/token")
        resp = client.post("/api/mutate", json={"x": 1})
        assert resp.status_code == 403

    def test_rejects_post_with_wrong_csrf_token(self) -> None:
        client = _build_minimal_app().test_client()
        client.get("/token")
        resp = client.post("/api/mutate", json={"x": 1}, headers={"X-CSRF-Token": "wrong"})
        assert resp.status_code == 403

    def test_accepts_post_with_valid_csrf_token(self) -> None:
        client = _build_minimal_app().test_client()
        token = client.get("/token").get_json()["csrf"]
        resp = client.post("/api/mutate", json={"x": 1}, headers={"X-CSRF-Token": token})
        assert resp.status_code == 200
        assert resp.get_json() == {"ok": True}

    def test_rejects_cross_site_sec_fetch_site(self) -> None:
        client = _build_minimal_app().test_client()
        token = client.get("/token").get_json()["csrf"]
        resp = client.post(
            "/api/mutate",
            json={"x": 1},
            headers={"X-CSRF-Token": token, "Sec-Fetch-Site": "cross-site"},
        )
        assert resp.status_code == 403


class TestSecurityHeaders:
    """Verify strict CSP and protective HTTP response headers."""

    def test_sets_strict_csp_and_headers(self) -> None:
        client = _build_minimal_app().test_client()
        resp = client.get("/token")
        csp = resp.headers.get("Content-Security-Policy", "")
        assert "default-src 'self'" in csp
        assert "script-src 'self'" in csp
        assert "'unsafe-inline'" not in csp
        assert "object-src 'none'" in csp
        assert "frame-ancestors 'none'" in csp
        assert resp.headers.get("X-Content-Type-Options") == "nosniff"
        assert resp.headers.get("X-Frame-Options") == "DENY"
        assert resp.headers.get("Referrer-Policy") == "no-referrer"


class TestRateLimiter:
    """Verify sliding-window request limit and concurrent stream cap."""

    def test_allows_up_to_limit_then_blocks(self) -> None:
        now = [1000.0]
        limiter = SlidingWindowLimiter(clock=lambda: now[0])

        ok1, _ = limiter.check("127.0.0.1", "chat", max_requests=2, window_seconds=60)
        ok2, _ = limiter.check("127.0.0.1", "chat", max_requests=2, window_seconds=60)
        ok3, retry = limiter.check("127.0.0.1", "chat", max_requests=2, window_seconds=60)

        assert ok1 is True
        assert ok2 is True
        assert ok3 is False
        assert retry >= 1

        now[0] += 61.0
        ok4, _ = limiter.check("127.0.0.1", "chat", max_requests=2, window_seconds=60)
        assert ok4 is True

    def test_concurrency_cap_acquires_and_releases(self) -> None:
        limiter = SlidingWindowLimiter()
        assert limiter.acquire_stream("127.0.0.1", max_concurrent=2) is True
        assert limiter.acquire_stream("127.0.0.1", max_concurrent=2) is True
        assert limiter.acquire_stream("127.0.0.1", max_concurrent=2) is False
        limiter.release_stream("127.0.0.1")
        assert limiter.acquire_stream("127.0.0.1", max_concurrent=2) is True


class TestAttachmentValidation:
    """Verify filename sanitization, text attachment decoding, and image magic-bytes."""

    def test_sanitize_filename_removes_traversal_and_control_chars(self) -> None:
        assert sanitize_filename("../../etc/passwd") == "passwd"
        assert sanitize_filename("hello\x00world.py") == "helloworld.py"
        assert sanitize_filename("   ") == "lampiran.txt"

    def test_accepts_valid_text_attachment(self) -> None:
        raw = b"print('halo dunia')\n"
        result = validate_attachment(
            name="demo.py",
            mime_type="text/x-python",
            kind="text",
            text_content=raw.decode("utf-8"),
            data_base64=None,
        )
        assert result.name == "demo.py"
        assert result.kind == "text"
        assert "halo dunia" in result.text_content

    def test_accepts_valid_png_magic_bytes(self) -> None:
        # Minimal valid PNG header signature
        png_bytes = b"\x89PNG\r\n\x1a\n" + b"\x00" * 24
        b64 = base64.b64encode(png_bytes).decode("ascii")
        result = validate_attachment(
            name="chart.png",
            mime_type="image/png",
            kind="image",
            text_content=None,
            data_base64=b64,
        )
        assert result.kind == "image"
        assert result.mime_type == "image/png"
        assert result.data_base64 == b64

    def test_rejects_spoofed_image_magic_bytes(self) -> None:
        spoofed = base64.b64encode(b"<script>alert(1)</script>").decode("ascii")
        with pytest.raises(ValueError, match="format gambar"):
            validate_attachment(
                name="evil.png",
                mime_type="image/png",
                kind="image",
                text_content=None,
                data_base64=spoofed,
            )

    def test_rejects_oversized_text_attachment(self) -> None:
        huge = "a" * (512 * 1024 + 1)
        with pytest.raises(ValueError, match="melebihi batas"):
            validate_attachment(
                name="big.txt",
                mime_type="text/plain",
                kind="text",
                text_content=huge,
                data_base64=None,
            )
