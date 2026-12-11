"""Pure exporters for Markdown and structured JSON conversation downloads."""

from __future__ import annotations

import json
from typing import Sequence

from app.repositories.models import ConversationRecord, MessageRecord


def export_markdown(
    conversation: ConversationRecord,
    messages: Sequence[MessageRecord],
) -> str:
    """Format a conversation and its active message path into clean Markdown."""
    lines: list[str] = [
        f"# {conversation.title}",
        "",
        f"- **Model:** `{conversation.model}`",
        f"- **Dibuat:** {conversation.created_at}",
        f"- **Diperbarui:** {conversation.updated_at}",
        "",
        "---",
        "",
    ]

    for msg in messages:
        header = "### Anda" if msg.role == "user" else f"### Asisten (`{msg.model or conversation.model}`)"
        lines.append(header)
        lines.append("")

        if msg.attachments:
            att_names = ", ".join(f"`{att.name}`" for att in msg.attachments)
            lines.append(f"_Lampiran: {att_names}_")
            lines.append("")

        if msg.thinking.strip():
            dur_s = f" ({msg.thinking_duration_ms / 1000:.1f} dtk)" if msg.thinking_duration_ms else ""
            safe_thinking = msg.thinking.strip().replace("</details>", "&lt;/details&gt;")
            lines.append("<details>")
            lines.append(f"<summary>Proses Berpikir{dur_s}</summary>")
            lines.append("")
            lines.append(safe_thinking)
            lines.append("")
            lines.append("</details>")
            lines.append("")

        lines.append(msg.content.strip() if msg.content.strip() else "_(kosong)_")
        lines.append("")

        if msg.status == "stopped":
            lines.append("> _Generasi dihentikan oleh pengguna._")
            lines.append("")
        elif msg.status == "error" and msg.error_message:
            lines.append(f"> _Terjadi galat: {msg.error_message}_")
            lines.append("")

    return "\n".join(lines).rstrip() + "\n"


def export_json(
    conversation: ConversationRecord,
    messages: Sequence[MessageRecord],
) -> str:
    """Serialize a conversation and its active message path as formatted JSON."""
    payload = {
        "conversation": conversation.to_dict(),
        "messages": [msg.to_dict(include_attachment_payload=False) for msg in messages],
    }
    return json.dumps(payload, ensure_ascii=False, indent=2) + "\n"
