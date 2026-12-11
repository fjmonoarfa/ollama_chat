"""Session synchronizer CSRF token, Origin check, and Fetch Metadata guard."""

from __future__ import annotations

import hmac
import secrets
from urllib.parse import urlparse

from flask import Flask, jsonify, request, session

_CSRF_SESSION_KEY = "_csrf_token"
_SAFE_METHODS = frozenset({"GET", "HEAD", "OPTIONS"})
_ALLOWED_FETCH_SITES = frozenset({"same-origin", "none", ""})


def get_csrf_token() -> str:
    """Return the current session's CSRF token, creating one if absent."""
    token = session.get(_CSRF_SESSION_KEY)
    if not isinstance(token, str) or len(token) < 32:
        token = secrets.token_urlsafe(32)
        session[_CSRF_SESSION_KEY] = token
    return token


def _is_cross_site_fetch() -> bool:
    fetch_site = (request.headers.get("Sec-Fetch-Site") or "").strip().lower()
    return fetch_site not in _ALLOWED_FETCH_SITES


def _has_mismatched_origin() -> bool:
    origin = (request.headers.get("Origin") or "").strip()
    if not origin:
        return False
    parsed = urlparse(origin)
    expected_host = request.host.lower()
    return parsed.scheme not in ("http", "https") or parsed.netloc.lower() != expected_host


def init_csrf_protection(app: Flask) -> None:
    """Register before_request CSRF and Fetch Metadata validation."""

    @app.before_request
    def _enforce_csrf() -> object | None:
        # Block cross-site probing on all /api/* endpoints (including GET)
        if request.path.startswith("/api/") and _is_cross_site_fetch():
            return (
                jsonify(
                    {
                        "success": False,
                        "error": "Permintaan lintas situs ditolak demi keamanan.",
                        "code": "CSRF_CROSS_SITE",
                    }
                ),
                403,
            )

        if request.method in _SAFE_METHODS:
            return None

        if _is_cross_site_fetch() or _has_mismatched_origin():
            return (
                jsonify(
                    {
                        "success": False,
                        "error": "Permintaan lintas situs ditolak demi keamanan.",
                        "code": "CSRF_CROSS_SITE",
                    }
                ),
                403,
            )

        expected = session.get(_CSRF_SESSION_KEY)
        provided = (request.headers.get("X-CSRF-Token") or "").strip()
        if not isinstance(expected, str) or not provided:
            return (
                jsonify(
                    {
                        "success": False,
                        "error": "Token keamanan (CSRF) tidak ditemukan. Muat ulang halaman.",
                        "code": "CSRF_MISSING",
                    }
                ),
                403,
            )

        if not hmac.compare_digest(expected, provided):
            return (
                jsonify(
                    {
                        "success": False,
                        "error": "Token keamanan (CSRF) tidak valid. Muat ulang halaman.",
                        "code": "CSRF_INVALID",
                    }
                ),
                403,
            )

        return None
