use std::path::Path;

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine};

use crate::models::AttachmentInput;

pub const MAX_TEXT_ATTACHMENT_BYTES: usize = 512 * 1024;
pub const MAX_IMAGE_ATTACHMENT_BYTES: usize = 5 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ValidatedAttachment {
    pub name: String,
    pub kind: String,
    pub mime_type: String,
    pub size_bytes: usize,
    pub text_content: String,
    pub data_base64: String,
}

pub fn sanitize_filename(raw_name: &str) -> String {
    let stripped: String = raw_name
        .trim()
        .chars()
        .filter(|&c| !c.is_control())
        .collect();

    // Handle both Windows and POSIX separators regardless of host OS
    let last_segment = stripped
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&stripped);
    let base = Path::new(last_segment)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(last_segment);

    let safe: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = safe.trim_matches(|c| c == ' ' || c == '.');
    if trimmed.is_empty() {
        "lampiran.txt".into()
    } else {
        trimmed.chars().take(120).collect()
    }
}

fn sanitize_text_mime(raw: &str) -> String {
    let base = raw.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let valid = !base.is_empty()
        && base.len() <= 80
        && base.split('/').count() == 2
        && base.split('/').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '+' | '-'))
        });
    if valid {
        base
    } else {
        "text/plain".into()
    }
}

fn detect_image_mime(raw: &[u8]) -> Option<&'static str> {
    if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if raw.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if raw.len() >= 12 && &raw[0..4] == b"RIFF" && &raw[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

pub fn validate_attachment(input: &AttachmentInput) -> Result<ValidatedAttachment, String> {
    let safe_name = sanitize_filename(&input.name);
    match input.kind.as_str() {
        "text" => {
            let content = input.text_content.as_deref().unwrap_or("");
            let size = content.len();
            if size > MAX_TEXT_ATTACHMENT_BYTES {
                return Err(format!("Ukuran file teks '{safe_name}' melebihi batas 512 KB."));
            }
            Ok(ValidatedAttachment {
                name: safe_name,
                kind: "text".into(),
                mime_type: sanitize_text_mime(&input.mime_type),
                size_bytes: size,
                text_content: content.to_string(),
                data_base64: String::new(),
            })
        }
        "image" => {
            let mut raw_b64 = input.data_base64.as_deref().unwrap_or("").trim();
            if raw_b64.starts_with("data:") {
                if let Some((_, tail)) = raw_b64.split_once(',') {
                    raw_b64 = tail.trim();
                }
            }
            if raw_b64.is_empty() {
                return Err(format!("Lampiran gambar '{safe_name}' kosong."));
            }
            let decoded = BASE64_STANDARD
                .decode(raw_b64)
                .map_err(|_| format!("Data base64 gambar '{safe_name}' tidak valid."))?;
            if decoded.len() > MAX_IMAGE_ATTACHMENT_BYTES {
                return Err(format!("Ukuran gambar '{safe_name}' melebihi batas 5 MB."));
            }
            let detected_mime = detect_image_mime(&decoded).ok_or_else(|| {
                format!(
                    "Lampiran '{safe_name}' tidak memiliki format gambar yang didukung (PNG/JPEG/GIF/WEBP)."
                )
            })?;
            Ok(ValidatedAttachment {
                name: safe_name,
                kind: "image".into(),
                mime_type: detected_mime.into(),
                size_bytes: decoded.len(),
                text_content: String::new(),
                data_base64: BASE64_STANDARD.encode(&decoded),
            })
        }
        other => Err(format!("Tipe lampiran tidak didukung: {other}")),
    }
}
