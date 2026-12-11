use std::io::{Cursor, Read};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine};
use zip::ZipArchive;

use crate::{
    db::notebook_repo::NotebookRepo,
    error::AppError,
    models::{NotebookSourceView, NotebookUploadRequest},
    security::validation::sanitize_filename,
};

const MAX_SOURCE_UPLOAD_BYTES: usize = 10 * 1024 * 1024;
const CHUNK_TARGET_CHARS: usize = 1200;
const CHUNK_OVERLAP_CHARS: usize = 150;
const MAX_CHUNKS_PER_DOC: usize = 300;

pub fn extract_text_from_upload(req: &NotebookUploadRequest) -> Result<(String, String, usize, String), AppError> {
    let safe_name = sanitize_filename(&req.filename);
    let lower = safe_name.to_ascii_lowercase();

    if let Some(ref raw_text) = req.text_content {
        let size = raw_text.len();
        if size > MAX_SOURCE_UPLOAD_BYTES {
            return Err(AppError::validation("Ukuran dokumen melebihi batas 10 MB."));
        }
        let cleaned = normalize_whitespace(raw_text);
        if cleaned.is_empty() {
            return Err(AppError::validation("Dokumen teks kosong."));
        }
        return Ok((safe_name, sanitize_mime(&req.mime_type), size, cleaned));
    }

    let raw_b64 = req
        .data_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::validation("Isi dokumen kosong."))?;

    let payload_b64 = if raw_b64.starts_with("data:") {
        raw_b64.split_once(',').map(|(_, t)| t.trim()).unwrap_or(raw_b64)
    } else {
        raw_b64
    };

    let bytes = BASE64_STANDARD
        .decode(payload_b64)
        .map_err(|_| AppError::validation("Data base64 dokumen tidak valid."))?;
    if bytes.len() > MAX_SOURCE_UPLOAD_BYTES {
        return Err(AppError::validation("Ukuran file dokumen melebihi batas 10 MB."));
    }

    let (mime, extracted) = if lower.ends_with(".pdf") || bytes.starts_with(b"%PDF") {
        let text = extract_pdf_text(&bytes)?;
        ("application/pdf".to_string(), text)
    } else if lower.ends_with(".docx") {
        let text = extract_docx_text(&bytes)?;
        (
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document".to_string(),
            text,
        )
    } else {
        let text = String::from_utf8(bytes.clone())
            .map_err(|_| AppError::validation("Format file tidak didukung atau bukan teks UTF-8/PDF/DOCX."))?;
        (sanitize_mime(&req.mime_type), text)
    };

    let cleaned = normalize_whitespace(&extracted);
    if cleaned.is_empty() {
        return Err(AppError::validation(
            "Tidak ada teks yang dapat diekstrak dari dokumen ini (pastikan PDF bukan scan gambar tanpa OCR).",
        ));
    }

    Ok((safe_name, mime, bytes.len(), cleaned))
}

fn sanitize_mime(raw: &str) -> String {
    let base = raw.split(';').next().unwrap_or("text/plain").trim().to_ascii_lowercase();
    if base.is_empty() || base.len() > 100 {
        "text/plain".into()
    } else {
        base
    }
}

fn extract_pdf_text(bytes: &[u8]) -> Result<String, AppError> {
    let owned = bytes.to_vec();
    let res = std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&owned));
    match res {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(err)) => Err(AppError::validation(format!("Gagal membaca PDF: {err}"))),
        Err(_) => Err(AppError::validation("Gagal memproses struktur PDF.")),
    }
}

fn extract_docx_text(bytes: &[u8]) -> Result<String, AppError> {
    let reader = Cursor::new(bytes);
    let mut archive =
        ZipArchive::new(reader).map_err(|_| AppError::validation("File DOCX tidak valid."))?;
    let mut doc_xml = archive
        .by_name("word/document.xml")
        .map_err(|_| AppError::validation("Struktur DOCX tidak lengkap (word/document.xml hilang)."))?;
    let mut xml = String::new();
    doc_xml
        .read_to_string(&mut xml)
        .map_err(|_| AppError::validation("Gagal membaca XML dalam DOCX."))?;
    Ok(strip_docx_xml(&xml))
}

fn strip_docx_xml(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 3);
    let mut rest = xml;
    while let Some(open_idx) = rest.find('<') {
        let text_part = &rest[..open_idx];
        if !text_part.is_empty() {
            out.push_str(&decode_xml_entities(text_part));
        }
        let after_open = &rest[open_idx + 1..];
        let Some(close_idx) = after_open.find('>') else {
            break;
        };
        let tag = &after_open[..close_idx];
        if tag.starts_with("/w:p") || tag.starts_with("w:br") || tag.starts_with("/w:tr") {
            out.push('\n');
        } else if tag.starts_with("w:tab") || tag.starts_with("/w:tc") {
            out.push(' ');
        }
        rest = &after_open[close_idx + 1..];
    }
    if !rest.is_empty() {
        out.push_str(&decode_xml_entities(rest));
    }
    out
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn normalize_whitespace(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let mut lines = Vec::new();
    for raw_line in normalized.lines() {
        let trimmed = raw_line.trim();
        if !trimmed.is_empty() {
            lines.push(trimmed);
        } else if lines.last().is_some_and(|l: &&str| !l.is_empty()) {
            lines.push("");
        }
    }
    lines.join("\n").trim().to_string()
}

pub fn chunk_text(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < chars.len() && chunks.len() < MAX_CHUNKS_PER_DOC {
        let hard_end = (start + CHUNK_TARGET_CHARS).min(chars.len());
        let mut split_at = hard_end;
        if hard_end < chars.len() {
            // Prefer splitting on newline or sentence boundary near the end of the window
            let search_floor = (start + CHUNK_TARGET_CHARS / 2).min(hard_end);
            for i in (search_floor..hard_end).rev() {
                if chars[i] == '\n' || chars[i] == '.' {
                    split_at = i + 1;
                    break;
                }
            }
        }
        let slice: String = chars[start..split_at].iter().collect();
        let trimmed = slice.trim().to_string();
        if !trimmed.is_empty() {
            chunks.push(trimmed);
        }
        if split_at >= chars.len() {
            break;
        }
        start = split_at.saturating_sub(CHUNK_OVERLAP_CHARS);
        if start >= split_at {
            start = split_at;
        }
    }
    chunks
}

pub fn ingest_notebook_upload(
    repo: &NotebookRepo,
    user_id: &str,
    req: &NotebookUploadRequest,
) -> Result<NotebookSourceView, AppError> {
    let (filename, mime_type, size_bytes, extracted) = extract_text_from_upload(req)?;
    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&filename)
        .chars()
        .take(140)
        .collect::<String>();

    let char_count = extracted.chars().count();
    let preview_text: String = extracted.chars().take(360).collect();
    let chunks = chunk_text(&extracted);
    if chunks.is_empty() {
        return Err(AppError::validation("Dokumen tidak menghasilkan potongan teks yang dapat diindeks."));
    }

    repo.create_source(
        user_id,
        &title,
        &filename,
        &mime_type,
        size_bytes,
        char_count,
        &preview_text,
        &chunks,
    )
}

pub fn build_notebook_grounding_prompt(
    repo: &NotebookRepo,
    user_id: &str,
    user_prompt: &str,
) -> Result<Option<String>, AppError> {
    let hits = repo.search_relevant_chunks(user_id, user_prompt, 6)?;
    if hits.is_empty() {
        return Ok(None);
    }
    let mut out = String::from(
        "MODE NOTEBOOK RUJUKAN AKTIF:\n\
         Gunakan kutipan sumber dokumen di bawah ini sebagai rujukan utama jawaban Anda. \
         Sertakan sitasi seperti [Sumber 1], [Sumber 2] saat merujuk informasi dari dokumen. \
         Jika informasi tidak ditemukan di kutipan ini, gunakan tool `notebook_search` untuk mencari bagian lain atau katakan terus terang.\n\n",
    );
    for (idx, hit) in hits.iter().enumerate() {
        out.push_str(&format!(
            "[Sumber {}: {} (Bagian {})]\n{}\n\n",
            idx + 1,
            hit.filename,
            hit.chunk_index + 1,
            hit.content
        ));
    }
    Ok(Some(out))
}
