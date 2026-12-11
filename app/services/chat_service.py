"""Chat orchestration: history assembly, branching (edit/regenerate), and temporary mode."""

from __future__ import annotations

import re
import uuid
from typing import Any, Iterator, Sequence

from app.repositories.conversation_repo import ConversationRepository
from app.repositories.message_repo import MessageRepository
from app.repositories.models import AttachmentRecord, ConversationRecord, MessageRecord, SettingsRecord
from app.repositories.settings_repo import SettingsRepository
from app.schemas.chat import AttachmentInput, ChatStreamRequest, EditMessageRequest, RegenerateRequest
from app.security.validation import ValidatedAttachment, validate_attachment
from app.services.ollama_client import OllamaClient
from app.services.stream_registry import ActiveStreamRegistry
from app.services.stream_runner import StreamJob, StreamRunner

_WHITESPACE_RE = re.compile(r"\s+")
_BACKTICK_RUN_RE = re.compile(r"`+")


def generate_title(content: str, attachments: Sequence[ValidatedAttachment] = ()) -> str:
    """Create a concise chat title from the user's opening prompt."""
    cleaned = _WHITESPACE_RE.sub(" ", (content or "").strip())
    if not cleaned and attachments:
        cleaned = f"Lampiran: {attachments[0].name}"
    if not cleaned:
        return "Obrolan Baru"
    if len(cleaned) <= 56:
        return cleaned
    return cleaned[:55].rstrip() + "…"


def _code_fence_for(text: str) -> str:
    longest = max((len(m.group(0)) for m in _BACKTICK_RUN_RE.finditer(text)), default=0)
    return "`" * max(3, longest + 1)


def _format_user_turn_for_ollama(
    content: str,
    attachments: Sequence[AttachmentRecord | ValidatedAttachment],
) -> dict[str, Any]:
    text_blocks: list[str] = []
    images: list[str] = []
    for att in attachments:
        if att.kind == "text" and att.text_content:
            fence = _code_fence_for(att.text_content)
            text_blocks.append(f"--- Lampiran: {att.name} ---\n{fence}\n{att.text_content}\n{fence}")
        elif att.kind == "image" and att.data_base64:
            images.append(att.data_base64)

    combined = content.strip()
    if text_blocks:
        attachment_section = "\n\n".join(text_blocks)
        combined = f"{combined}\n\n{attachment_section}" if combined else attachment_section

    payload: dict[str, Any] = {"role": "user", "content": combined or "(Lampiran)"}
    if images:
        payload["images"] = images
    return payload


def build_ollama_messages(*, system_prompt: str, history: Sequence[MessageRecord]) -> list[dict[str, Any]]:
    """Build Ollama /api/chat messages array, excluding prior assistant thinking traces."""
    messages: list[dict[str, Any]] = []
    if system_prompt.strip():
        messages.append({"role": "system", "content": system_prompt.strip()})
    for msg in history:
        if msg.role == "user":
            messages.append(_format_user_turn_for_ollama(msg.content, msg.attachments))
        elif msg.role == "assistant" and msg.content.strip():
            messages.append({"role": "assistant", "content": msg.content})
    return messages


def build_ollama_options(settings: SettingsRecord) -> dict[str, Any]:
    options: dict[str, Any] = {
        "temperature": settings.temperature,
        "top_p": settings.top_p,
        "top_k": settings.top_k,
        "num_ctx": settings.num_ctx,
        "repeat_penalty": settings.repeat_penalty,
    }
    if settings.num_predict > 0:
        options["num_predict"] = settings.num_predict
    return options


def _validate_attachments(raw_items: Sequence[AttachmentInput]) -> tuple[ValidatedAttachment, ...]:
    return tuple(
        validate_attachment(
            name=item.name,
            mime_type=item.mime_type,
            kind=item.kind,
            text_content=item.text_content,
            data_base64=item.data_base64,
        )
        for item in raw_items
    )


def _copy_attachments(records: Sequence[AttachmentRecord]) -> tuple[ValidatedAttachment, ...]:
    return tuple(
        ValidatedAttachment(
            name=att.name,
            kind=att.kind,
            mime_type=att.mime_type,
            size_bytes=att.size_bytes,
            text_content=att.text_content,
            data_base64=att.data_base64,
        )
        for att in records
    )


class ChatService:
    """Coordinates conversation persistence, branching, and streaming from Ollama."""

    def __init__(
        self,
        *,
        conv_repo: ConversationRepository,
        msg_repo: MessageRepository,
        settings_repo: SettingsRepository,
        ollama_client: OllamaClient,
        stream_registry: ActiveStreamRegistry,
    ) -> None:
        self._conv_repo = conv_repo
        self._msg_repo = msg_repo
        self._settings_repo = settings_repo
        self._registry = stream_registry
        self._runner = StreamRunner(ollama_client=ollama_client, msg_repo=msg_repo, registry=stream_registry)

    def stop_stream(self, stream_id: str) -> bool:
        """Request immediate cancellation of an active SSE stream."""
        return self._registry.cancel(stream_id)

    def stream_new_turn(self, req: ChatStreamRequest) -> Iterator[dict[str, Any]]:
        """Stream a user prompt and assistant response in persistent or temporary mode."""
        attachments = _validate_attachments(req.attachments)
        settings = self._settings_repo.get_settings()
        if req.temporary:
            return self._temporary_turn(req, attachments, settings)

        conversation, is_new, parent_id = self._resolve_target(req)
        if is_new:
            conversation = self._conv_repo.create(
                title=generate_title(req.content, attachments),
                model=req.model,
                system_prompt=req.system_prompt or "",
            )
        else:
            conversation = self._sync_model(conversation, req.model)

        user_msg = self._msg_repo.create_message(
            conversation_id=conversation.id,
            parent_id=parent_id,
            role="user",
            content=req.content.strip(),
            model=req.model,
            attachments=attachments,
        )
        system_prompt = req.system_prompt if req.system_prompt is not None else conversation.system_prompt
        return self._persisted_turn(
            conversation=conversation,
            is_new=is_new,
            user_msg=user_msg,
            model=req.model,
            think=req.think,
            system_prompt=system_prompt,
            settings=settings,
        )

    def stream_edit_message(self, message_id: str, req: EditMessageRequest) -> Iterator[dict[str, Any]]:
        """Create a sibling user branch with edited content and stream a fresh reply."""
        original = self._msg_repo.get_message(message_id)
        if original is None or original.role != "user":
            raise LookupError("Pesan pengguna yang akan diedit tidak ditemukan.")
        conversation = self._conv_repo.get(original.conversation_id)
        if conversation is None:
            raise LookupError("Obrolan tidak ditemukan.")

        settings = self._settings_repo.get_settings()
        model = req.model or conversation.model or settings.default_model
        conversation = self._sync_model(conversation, model)
        edited_user = self._msg_repo.create_message(
            conversation_id=conversation.id,
            parent_id=original.parent_id,
            role="user",
            content=req.content,
            model=model,
            attachments=_copy_attachments(original.attachments),
        )
        return self._persisted_turn(
            conversation=conversation,
            is_new=False,
            user_msg=edited_user,
            model=model,
            think=req.think,
            system_prompt=conversation.system_prompt,
            settings=settings,
        )

    def stream_regenerate(self, conversation_id: str, req: RegenerateRequest) -> Iterator[dict[str, Any]]:
        """Create a sibling assistant branch under the preceding user message."""
        conversation = self._conv_repo.get(conversation_id)
        if conversation is None:
            raise LookupError("Obrolan tidak ditemukan.")
        target = self._msg_repo.get_message(req.message_id)
        if target is None or target.conversation_id != conversation_id:
            raise LookupError("Pesan yang akan dibuat ulang tidak ditemukan.")

        user_parent = (
            self._msg_repo.get_message(target.parent_id)
            if target.role == "assistant" and target.parent_id
            else target
        )
        if user_parent is None or user_parent.role != "user":
            raise ValueError("Tidak dapat membuat ulang pesan tanpa pesan pengguna sebelumnya.")

        settings = self._settings_repo.get_settings()
        model = req.model or conversation.model or settings.default_model
        conversation = self._sync_model(conversation, model)
        return self._persisted_turn(
            conversation=conversation,
            is_new=False,
            user_msg=user_parent,
            model=model,
            think=req.think,
            system_prompt=conversation.system_prompt,
            settings=settings,
        )

    def _resolve_target(self, req: ChatStreamRequest) -> tuple[ConversationRecord | None, bool, str | None]:
        """Validate conversation_id/parent_id ownership before any write occurs."""
        if req.conversation_id is None:
            if req.parent_id is not None:
                raise ValueError("parent_id tidak valid untuk obrolan baru.")
            return None, True, None

        conversation = self._conv_repo.get(req.conversation_id)
        if conversation is None:
            raise LookupError("Obrolan tidak ditemukan.")

        parent_id = req.parent_id if req.parent_id is not None else conversation.active_leaf_id
        if parent_id is not None:
            parent = self._msg_repo.get_message(parent_id)
            if parent is None or parent.conversation_id != conversation.id:
                raise ValueError("Pesan induk (parent_id) tidak ditemukan pada obrolan ini.")
        return conversation, False, parent_id

    def _sync_model(self, conversation: ConversationRecord, model: str) -> ConversationRecord:
        if conversation.model == model:
            return conversation
        updated = self._conv_repo.update(conversation.id, model=model)
        return updated if updated is not None else conversation

    def _persisted_turn(
        self,
        *,
        conversation: ConversationRecord,
        is_new: bool,
        user_msg: MessageRecord,
        model: str,
        think: bool | None,
        system_prompt: str,
        settings: SettingsRecord,
    ) -> Iterator[dict[str, Any]]:
        history = self._msg_repo.get_linear_path(conversation.id, user_msg.id)
        assistant_msg = self._msg_repo.create_message(
            conversation_id=conversation.id,
            parent_id=user_msg.id,
            role="assistant",
            content="",
            model=model,
            status="streaming",
        )
        job = StreamJob(
            stream_id=assistant_msg.id,
            assistant_message_id=assistant_msg.id,
            model=model,
            think=think if think is not None else settings.think_default,
            ollama_messages=build_ollama_messages(
                system_prompt=system_prompt or settings.system_prompt,
                history=history,
            ),
            options=build_ollama_options(settings),
            meta={
                "stream_id": assistant_msg.id,
                "temporary": False,
                "conversation_id": conversation.id,
                "conversation_title": conversation.title,
                "is_new_conversation": is_new,
                "user_message_id": user_msg.id,
                "user_parent_id": user_msg.parent_id,
                "assistant_message_id": assistant_msg.id,
                "model": model,
            },
        )
        return self._runner.run(job)

    def _temporary_turn(
        self,
        req: ChatStreamRequest,
        attachments: tuple[ValidatedAttachment, ...],
        settings: SettingsRecord,
    ) -> Iterator[dict[str, Any]]:
        stream_id = f"tmp-{uuid.uuid4().hex}"
        system_prompt = (req.system_prompt or settings.system_prompt).strip()
        messages: list[dict[str, Any]] = [{"role": "system", "content": system_prompt}] if system_prompt else []
        messages.extend({"role": t.role, "content": t.content} for t in req.ephemeral_history)
        messages.append(_format_user_turn_for_ollama(req.content, attachments))

        job = StreamJob(
            stream_id=stream_id,
            assistant_message_id=None,
            model=req.model,
            think=req.think if req.think is not None else settings.think_default,
            ollama_messages=messages,
            options=build_ollama_options(settings),
            meta={
                "stream_id": stream_id,
                "temporary": True,
                "conversation_id": None,
                "user_message_id": f"tmp-u-{uuid.uuid4().hex[:12]}",
                "assistant_message_id": stream_id,
                "model": req.model,
            },
        )
        return self._runner.run(job)
