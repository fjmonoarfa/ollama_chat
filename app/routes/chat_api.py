"""SSE streaming endpoints for chat turns, stop cancellation, editing, and regeneration."""

from __future__ import annotations

import json
import threading
from typing import Any, Callable, Iterator

from flask import Blueprint, Response, current_app, request, stream_with_context

from app.routes import check_rate_limit, err, ok, parse_json_body
from app.schemas.chat import ChatStreamRequest, EditMessageRequest, RegenerateRequest, StopStreamRequest

chat_bp = Blueprint("chat_api", __name__, url_prefix="/api")

# NOTE: Never add hop-by-hop headers (e.g. "Connection") here; PEP 3333 forbids them and Waitress asserts.
_SSE_HEADERS = {
    "Cache-Control": "no-cache, no-transform",
    "X-Accel-Buffering": "no",
}


def _format_sse_event(event_name: str, data: dict[str, Any]) -> str:
    return f"event: {event_name}\ndata: {json.dumps(data, ensure_ascii=False)}\n\n"


def _close_quietly(iterator: Iterator[Any]) -> None:
    close = getattr(iterator, "close", None)
    if callable(close):
        try:
            close()
        except Exception:  # noqa: BLE001 - best-effort cleanup
            current_app.logger.exception("Error while closing stream iterator")


def _make_release_once(client_ip: str) -> Callable[[], None]:
    limiter = current_app.extensions["rate_limiter"]
    lock = threading.Lock()
    released = {"done": False}

    def _release() -> None:
        with lock:
            if not released["done"]:
                released["done"] = True
                limiter.release_stream(client_ip)

    return _release


def _start_sse_stream(factory: Callable[[], Iterator[dict[str, Any]]]) -> Any:
    """Rate-limit, acquire a stream slot, prime the first event, and return an SSE Response."""
    cfg = current_app.extensions["config"]
    limiter = current_app.extensions["rate_limiter"]
    client_ip = request.remote_addr or "127.0.0.1"
    if not limiter.acquire_stream(client_ip, max_concurrent=cfg.max_concurrent_streams):
        return err(
            "Batas obrolan streaming bersamaan tercapai. Hentikan atau tunggu respons lain selesai.",
            "TOO_MANY_STREAMS",
            429,
        )

    release = _make_release_once(client_ip)
    event_iter: Iterator[dict[str, Any]] | None = None
    try:
        event_iter = factory()
        first_event = next(event_iter)
    except LookupError as exc:
        return _abort_start(event_iter, release, err(str(exc), "NOT_FOUND", 404))
    except ValueError as exc:
        return _abort_start(event_iter, release, err(str(exc), "VALIDATION_ERROR", 400))
    except StopIteration:
        return _abort_start(event_iter, release, err("Respons kosong dari layanan obrolan.", "EMPTY_STREAM", 500))
    except Exception:
        _abort_start(event_iter, release, None)
        raise

    active_iter = event_iter

    @stream_with_context
    def _generate() -> Iterator[str]:
        try:
            yield _format_sse_event(first_event["event"], first_event["data"])
            for item in active_iter:
                yield _format_sse_event(item["event"], item["data"])
        finally:
            _close_quietly(active_iter)
            release()

    response = Response(_generate(), status=200, mimetype="text/event-stream", headers=_SSE_HEADERS)
    response.call_on_close(release)
    return response


def _abort_start(event_iter: Iterator[Any] | None, release: Callable[[], None], response: Any) -> Any:
    if event_iter is not None:
        _close_quietly(event_iter)
    release()
    return response


@chat_bp.post("/chat/stream")
def stream_chat():
    limited = check_rate_limit("chat")
    if limited is not None:
        return limited
    parsed, error_resp = parse_json_body(ChatStreamRequest)
    if error_resp is not None or parsed is None:
        return error_resp
    service = current_app.extensions["chat_service"]
    return _start_sse_stream(lambda: service.stream_new_turn(parsed))


@chat_bp.post("/chat/stop")
def stop_chat_stream():
    limited = check_rate_limit("api")
    if limited is not None:
        return limited
    parsed, error_resp = parse_json_body(StopStreamRequest)
    if error_resp is not None or parsed is None:
        return error_resp
    cancelled = current_app.extensions["chat_service"].stop_stream(parsed.stream_id)
    return ok({"cancelled": cancelled, "stream_id": parsed.stream_id})


@chat_bp.post("/messages/<message_id>/edit")
def edit_message(message_id: str):
    limited = check_rate_limit("chat")
    if limited is not None:
        return limited
    parsed, error_resp = parse_json_body(EditMessageRequest)
    if error_resp is not None or parsed is None:
        return error_resp
    service = current_app.extensions["chat_service"]
    return _start_sse_stream(lambda: service.stream_edit_message(message_id, parsed))


@chat_bp.post("/conversations/<conversation_id>/regenerate")
def regenerate_message(conversation_id: str):
    limited = check_rate_limit("chat")
    if limited is not None:
        return limited
    parsed, error_resp = parse_json_body(RegenerateRequest)
    if error_resp is not None or parsed is None:
        return error_resp
    service = current_app.extensions["chat_service"]
    return _start_sse_stream(lambda: service.stream_regenerate(conversation_id, parsed))
