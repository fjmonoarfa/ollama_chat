"""Immutable application configuration and startup SSRF validation."""

from __future__ import annotations

import ipaddress
import logging
import os
import secrets
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Mapping
from urllib.parse import urlparse

from dotenv import load_dotenv

logger = logging.getLogger(__name__)

DEFAULT_OLLAMA_BASE_URL = "http://10.75.1.49:11434"
DEFAULT_OLLAMA_MODEL = "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M"

_BLOCKED_HOSTNAMES = frozenset(
    {
        "metadata.google.internal",
        "metadata.goog",
        "instance-data",
    }
)

_BLOCKED_NETWORKS = (
    ipaddress.ip_network("169.254.0.0/16"),     # AWS/GCP/Azure IMDS & IPv4 link-local
    ipaddress.ip_network("0.0.0.0/8"),          # IPv4 unspecified
    ipaddress.ip_network("224.0.0.0/4"),        # IPv4 multicast
    ipaddress.ip_network("::/128"),             # IPv6 unspecified
    ipaddress.ip_network("fe80::/10"),          # IPv6 link-local
    ipaddress.ip_network("ff00::/8"),           # IPv6 multicast
    ipaddress.ip_network("fd00:ec2::254/128"),  # AWS IPv6 IMDSv2
)


def validate_ollama_base_url(raw_url: str) -> str:
    """Validate and normalize the server-side Ollama base URL."""
    cleaned = (raw_url or "").strip().rstrip("/")
    if not cleaned:
        raise ValueError("OLLAMA_BASE_URL tidak boleh kosong.")

    parsed = urlparse(cleaned)
    if parsed.scheme not in ("http", "https"):
        raise ValueError("OLLAMA_BASE_URL harus menggunakan skema http atau https.")
    if not parsed.hostname:
        raise ValueError("OLLAMA_BASE_URL harus memiliki hostname yang valid.")
    if parsed.username or parsed.password:
        raise ValueError("OLLAMA_BASE_URL tidak boleh mengandung kredensial.")
    if parsed.path not in ("", "/") or parsed.params or parsed.query or parsed.fragment:
        raise ValueError("OLLAMA_BASE_URL tidak boleh mengandung path, parameter, query, atau fragment.")

    hostname = parsed.hostname.lower().rstrip(".")
    if hostname in _BLOCKED_HOSTNAMES:
        raise ValueError(f"Hostname pada OLLAMA_BASE_URL tidak diizinkan: {hostname}")

    _reject_blocked_ip_literal(hostname)
    port_suffix = f":{parsed.port}" if parsed.port is not None else ""
    host = f"[{parsed.hostname}]" if ":" in parsed.hostname else parsed.hostname
    return f"{parsed.scheme}://{host}{port_suffix}"


def _reject_blocked_ip_literal(hostname: str) -> None:
    try:
        ip_obj = ipaddress.ip_address(hostname)
    except ValueError:
        return

    candidates = [ip_obj]
    if isinstance(ip_obj, ipaddress.IPv6Address) and ip_obj.ipv4_mapped is not None:
        candidates.append(ip_obj.ipv4_mapped)

    for candidate in candidates:
        if (
            candidate.is_link_local
            or candidate.is_multicast
            or candidate.is_unspecified
            or any(candidate in net for net in _BLOCKED_NETWORKS)
        ):
            raise ValueError(f"Alamat IP pada OLLAMA_BASE_URL tidak diizinkan: {hostname}")


def _resolve_float(
    overrides: Mapping[str, Any],
    key: str,
    env_name: str,
    default: float,
    min_val: float,
    max_val: float,
) -> float:
    raw = overrides[key] if key in overrides else os.getenv(env_name)
    if raw is None or (isinstance(raw, str) and raw.strip() == ""):
        return default
    value = float(raw)
    if not (min_val <= value <= max_val):
        raise ValueError(f"Nilai konfigurasi {key} harus antara {min_val} dan {max_val}.")
    return value


def _resolve_int(
    overrides: Mapping[str, Any],
    key: str,
    env_name: str,
    default: int,
    min_val: int,
    max_val: int,
) -> int:
    raw = overrides[key] if key in overrides else os.getenv(env_name)
    if raw is None or (isinstance(raw, str) and raw.strip() == ""):
        return default
    value = int(raw)
    if not (min_val <= value <= max_val):
        raise ValueError(f"Nilai konfigurasi {key} harus antara {min_val} dan {max_val}.")
    return value


def _resolve_bool(overrides: Mapping[str, Any], key: str, env_name: str, default: bool) -> bool:
    if key in overrides:
        return bool(overrides[key])
    raw = os.getenv(env_name)
    if raw is None or raw.strip() == "":
        return default
    return raw.strip().lower() in ("1", "true", "yes", "on")


@dataclass(frozen=True)
class AppConfig:
    """Immutable application configuration."""

    ollama_base_url: str
    default_model: str
    ollama_connect_timeout: float
    ollama_read_timeout: float
    database_path: Path
    secret_key: str
    flask_host: str
    flask_port: int
    debug: bool
    rate_limit_chat_per_min: int
    rate_limit_api_per_min: int
    max_concurrent_streams: int
    session_cookie_secure: bool


def load_config(
    env_file: str | Path | None = ".env",
    overrides: Mapping[str, Any] | None = None,
) -> AppConfig:
    """Load immutable configuration from environment variables and optional overrides."""
    if env_file is not None and Path(env_file).is_file():
        load_dotenv(env_file, override=False)

    ov = dict(overrides or {})
    raw_url = str(ov.get("ollama_base_url", os.getenv("OLLAMA_BASE_URL", DEFAULT_OLLAMA_BASE_URL)))
    ollama_base_url = validate_ollama_base_url(raw_url)

    secret = str(ov.get("secret_key", os.getenv("FLASK_SECRET_KEY", ""))).strip()
    if len(secret) < 16:
        if secret:
            logger.warning("FLASK_SECRET_KEY terlalu pendek (<16 karakter); membuat kunci acak sementara.")
        secret = secrets.token_hex(32)

    db_path = Path(str(ov.get("database_path", os.getenv("DATABASE_PATH", "data/ollama_chat.db"))))

    return AppConfig(
        ollama_base_url=ollama_base_url,
        default_model=str(ov.get("default_model", os.getenv("OLLAMA_DEFAULT_MODEL", DEFAULT_OLLAMA_MODEL))).strip()
        or DEFAULT_OLLAMA_MODEL,
        ollama_connect_timeout=_resolve_float(ov, "ollama_connect_timeout", "OLLAMA_CONNECT_TIMEOUT", 5.0, 1.0, 60.0),
        ollama_read_timeout=_resolve_float(ov, "ollama_read_timeout", "OLLAMA_READ_TIMEOUT", 300.0, 5.0, 1800.0),
        database_path=db_path,
        secret_key=secret,
        flask_host=str(ov.get("flask_host", os.getenv("FLASK_HOST", "127.0.0.1"))),
        flask_port=_resolve_int(ov, "flask_port", "FLASK_PORT", 5000, 1, 65535),
        debug=_resolve_bool(ov, "debug", "FLASK_DEBUG", False),
        rate_limit_chat_per_min=_resolve_int(ov, "rate_limit_chat_per_min", "RATE_LIMIT_CHAT_PER_MIN", 30, 1, 1000),
        rate_limit_api_per_min=_resolve_int(ov, "rate_limit_api_per_min", "RATE_LIMIT_API_PER_MIN", 180, 1, 5000),
        max_concurrent_streams=_resolve_int(ov, "max_concurrent_streams", "MAX_CONCURRENT_STREAMS", 3, 1, 50),
        session_cookie_secure=_resolve_bool(ov, "session_cookie_secure", "SESSION_COOKIE_SECURE", False),
    )
