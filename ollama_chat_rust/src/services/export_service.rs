use serde_json::json;

use crate::models::{ConversationRecord, MessageRecord};

pub fn export_markdown(conversation: &ConversationRecord, messages: &[MessageRecord]) -> String {
    let mut lines = vec![
        format!("# {}", conversation.title),
        String::new(),
        format!("- **Model:** `{}`", conversation.model),
        format!("- **Dibuat:** {}", conversation.created_at),
        format!("- **Diperbarui:** {}", conversation.updated_at),
        String::new(),
        "---".to_string(),
        String::new(),
    ];

    for msg in messages {
        let header = if msg.role == "user" {
            "### Anda".to_string()
        } else {
            let model = msg.model.as_deref().unwrap_or(&conversation.model);
            format!("### Asisten (`{model}`)")
        };
        lines.push(header);
        lines.push(String::new());

        if !msg.attachments.is_empty() {
            let names: Vec<String> = msg.attachments.iter().map(|a| format!("`{}`", a.name)).collect();
            lines.push(format!("_Lampiran: {}_", names.join(", ")));
            lines.push(String::new());
        }

        if !msg.thinking.trim().is_empty() {
            let dur = if msg.thinking_duration_ms > 0 {
                format!(" ({:.1} dtk)", msg.thinking_duration_ms as f64 / 1000.0)
            } else {
                String::new()
            };
            let safe_thinking = msg.thinking.trim().replace("</details>", "&lt;/details&gt;");
            lines.push("<details>".into());
            lines.push(format!("<summary>Proses Berpikir{dur}</summary>"));
            lines.push(String::new());
            lines.push(safe_thinking);
            lines.push(String::new());
            lines.push("</details>".into());
            lines.push(String::new());
        }

        let content = msg.content.trim();
        lines.push(if content.is_empty() { "_(kosong)_" } else { content }.to_string());
        lines.push(String::new());

        if msg.status == "stopped" {
            lines.push("> _Generasi dihentikan oleh pengguna._".into());
            lines.push(String::new());
        } else if msg.status == "error" {
            if let Some(ref err_msg) = msg.error_message {
                lines.push(format!("> _Terjadi galat: {err_msg}_"));
                lines.push(String::new());
            }
        }
    }

    format!("{}\n", lines.join("\n").trim_end())
}

pub fn export_json(conversation: &ConversationRecord, messages: &[MessageRecord]) -> String {
    let views: Vec<_> = messages.iter().map(MessageRecord::to_view).collect();
    let payload = json!({
        "conversation": conversation,
        "messages": views,
    });
    let mut formatted = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into());
    formatted.push('\n');
    formatted
}
