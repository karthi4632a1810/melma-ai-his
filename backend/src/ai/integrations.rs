use std::io::{Cursor, Read};

use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{ai::knowledge::extract_text_from_upload, AppState};

fn env_opt(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
}

// ─── Base64 helpers (pure Rust, no extra crate) ─────────────────────────────

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((n >> 18) & 63) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { B64_TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64_TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

pub fn b64_decode(input: &str) -> Result<Vec<u8>, String> {
    let s = if let Some(idx) = input.find(";base64,") {
        &input[idx + 8..]
    } else {
        input
    };
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for b in s.bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("Invalid base64 content.".into()),
        };
        acc = (acc << 6) | val as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= if bits == 0 { 0 } else { (1 << bits) - 1 };
        }
    }
    if out.is_empty() && !s.trim().is_empty() {
        return Err("Could not decode base64 content.".into());
    }
    Ok(out)
}

// ─── Attachment / file loading ───────────────────────────────────────────────

pub fn guess_mime(filename: &str) -> &'static str {
    let ext = filename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xlsm" => "application/vnd.ms-excel.sheet.macroEnabled.12",
        "xls" => "application/vnd.ms-excel",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ppt" => "application/vnd.ms-powerpoint",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "doc" => "application/msword",
        "odt" => "application/vnd.oasis.opendocument.text",
        "rtf" => "application/rtf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "webm" => "audio/webm",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mkv" => "video/x-matroska",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "xml" => "application/xml",
        "yaml" | "yml" => "application/x-yaml",
        "md" | "markdown" => "text/markdown",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "txt" | "log" | "sql" | "ini" | "cfg" | "conf" | "toml" | "py" | "ts" | "tsx" | "jsx" | "rs" | "java" | "c" | "cpp" | "h" | "go" => "text/plain",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "7z" => "application/x-7z-compressed",
        "dcm" | "dicom" => "application/dicom",
        _ => "application/octet-stream",
    }
}

/// Loads a file argument from an uploaded attachment_id (staff or AI conversation) or inline base64.
pub async fn load_file_arg(
    state: &AppState,
    pool: &PgPool,
    conversation_id: Uuid,
    args: &Value,
) -> Result<(String, String, Vec<u8>), String> {
    if let Some(att_id) = args.get("attachment_id").and_then(|v| v.as_str()) {
        let id = Uuid::parse_str(att_id.trim()).map_err(|_| "Invalid attachment_id (expected UUID).".to_string())?;
        let row: Option<(String, String, String)> = sqlx::query_as(
            "SELECT object_key, original_name, mime_type FROM message_attachments WHERE id = $1 AND conversation_id = $2",
        )
        .bind(id)
        .bind(conversation_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("Attachment lookup failed: {e}"))?;
        let row = match row {
            Some(r) => Some(r),
            None => sqlx::query_as(
                "SELECT object_key, original_name, mime_type FROM ai_attachments WHERE id = $1 AND conversation_id = $2",
            )
            .bind(id)
            .bind(conversation_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Attachment lookup failed: {e}"))?,
        };
        let (object_key, original_name, mime_type) = row.ok_or_else(|| "Attachment not found in this conversation.".to_string())?;
        let bytes = state.storage.get_object(&object_key).await.map_err(|e| e.to_string())?;
        return Ok((original_name, mime_type, bytes));
    }

    let b64 = ["content_base64", "file_base64", "data_base64", "audio_base64", "video_base64", "image_base64", "pdf_base64"]
        .iter()
        .find_map(|k| args.get(*k).and_then(|v| v.as_str()))
        .ok_or_else(|| "Provide 'attachment_id' or base64 file content in 'content_base64' (or file_base64/audio_base64/image_base64/video_base64/pdf_base64).".to_string())?;
    let bytes = b64_decode(b64)?;
    if bytes.is_empty() {
        return Err("Decoded file content is empty.".to_string());
    }
    if bytes.len() > 15 * 1024 * 1024 {
        return Err("File content exceeds the 15 MB tool limit.".to_string());
    }
    let filename = args
        .get("filename")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("upload.bin")
        .to_string();
    let mime = args
        .get("mime_type")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| guess_mime(&filename).to_string());
    Ok((filename, mime, bytes))
}

// ─── XLSX / PPTX / PDF parsing (pure Rust via zip + quick-xml) ───────────────

fn read_zip_entry(archive: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut f = archive.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

fn local_name(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|b| *b == b':') {
        Some(i) => &name[i + 1..],
        None => name,
    }
}

fn xml_unescape(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn parse_shared_strings(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut cur = String::new();
    let mut in_t = false;
    let mut in_si = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = local_name(e.name().as_ref()).to_vec();
                if n == b"si" {
                    in_si = true;
                    cur.clear();
                } else if n == b"t" && in_si {
                    in_t = true;
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = local_name(e.name().as_ref()).to_vec();
                if n == b"t" {
                    in_t = false;
                } else if n == b"si" {
                    in_si = false;
                    out.push(std::mem::take(&mut cur));
                }
            }
            Ok(quick_xml::events::Event::Text(e)) if in_t => {
                if let Ok(t) = e.unescape() {
                    cur.push_str(&t);
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn col_from_ref(cell_ref: &str) -> usize {
    let mut col = 0usize;
    for ch in cell_ref.chars() {
        if ch.is_ascii_alphabetic() {
            col = col * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
        } else {
            break;
        }
    }
    col.saturating_sub(1)
}

fn parse_sheet_rows(xml: &str, shared: &[String], max_rows: usize, max_cols: usize) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut cell_val = String::new();
    let mut cell_type = String::new();
    let mut cell_col: Option<usize> = None;
    let mut in_value = false;
    let mut in_cell = false;
    let mut seq_col = 0usize;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) | Ok(quick_xml::events::Event::Empty(e)) => {
                let n = local_name(e.name().as_ref()).to_vec();
                if n == b"row" {
                    row.clear();
                    seq_col = 0;
                } else if n == b"c" {
                    in_cell = true;
                    cell_val.clear();
                    cell_type.clear();
                    cell_col = None;
                    for attr in e.attributes().flatten() {
                        let k = local_name(attr.key.as_ref());
                        let v = String::from_utf8_lossy(&attr.value).to_string();
                        if k == b"r" {
                            cell_col = Some(col_from_ref(&v));
                        } else if k == b"t" {
                            cell_type = v;
                        }
                    }
                } else if n == b"v" || n == b"t" {
                    if in_cell {
                        in_value = true;
                    }
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = local_name(e.name().as_ref()).to_vec();
                if n == b"v" || n == b"t" {
                    in_value = false;
                } else if n == b"c" {
                    in_cell = false;
                    let idx = cell_col.unwrap_or(seq_col);
                    seq_col = idx + 1;
                    if idx < max_cols {
                        if row.len() <= idx {
                            row.resize(idx + 1, String::new());
                        }
                        let val = if cell_type == "s" {
                            cell_val
                                .trim()
                                .parse::<usize>()
                                .ok()
                                .and_then(|i| shared.get(i).cloned())
                                .unwrap_or_default()
                        } else {
                            cell_val.trim().to_string()
                        };
                        row[idx] = val;
                    }
                } else if n == b"row" {
                    while row.last().map(|s| s.is_empty()).unwrap_or(false) {
                        row.pop();
                    }
                    if !row.is_empty() {
                        rows.push(std::mem::take(&mut row));
                    }
                    if rows.len() >= max_rows {
                        break;
                    }
                }
            }
            Ok(quick_xml::events::Event::Text(e)) if in_value => {
                if let Ok(t) = e.unescape() {
                    cell_val.push_str(&t);
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    rows
}

pub fn extract_xlsx(bytes: &[u8]) -> Result<Value, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "Invalid XLSX workbook (not a valid ZIP archive).".to_string())?;
    let shared = read_zip_entry(&mut archive, "xl/sharedStrings.xml")
        .map(|x| parse_shared_strings(&x))
        .unwrap_or_default();

    // Map rId -> sheet path from workbook rels.
    let mut rels: Vec<(String, String)> = Vec::new();
    if let Some(rels_xml) = read_zip_entry(&mut archive, "xl/_rels/workbook.xml.rels") {
        let mut reader = quick_xml::Reader::from_str(&rels_xml);
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(quick_xml::events::Event::Start(e)) | Ok(quick_xml::events::Event::Empty(e)) => {
                    if local_name(e.name().as_ref()) == b"Relationship" {
                        let mut id = String::new();
                        let mut target = String::new();
                        for attr in e.attributes().flatten() {
                            let k = local_name(attr.key.as_ref());
                            let v = String::from_utf8_lossy(&attr.value).to_string();
                            if k == b"Id" {
                                id = v;
                            } else if k == b"Target" {
                                target = v;
                            }
                        }
                        if !id.is_empty() && !target.is_empty() {
                            rels.push((id, target));
                        }
                    }
                }
                Ok(quick_xml::events::Event::Eof) => break,
                Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
    }

    // Sheet list from workbook.xml.
    let mut sheets_meta: Vec<(String, String)> = Vec::new();
    if let Some(wb_xml) = read_zip_entry(&mut archive, "xl/workbook.xml") {
        let mut reader = quick_xml::Reader::from_str(&wb_xml);
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(quick_xml::events::Event::Start(e)) | Ok(quick_xml::events::Event::Empty(e)) => {
                    if local_name(e.name().as_ref()) == b"sheet" {
                        let mut name = String::new();
                        let mut rid = String::new();
                        for attr in e.attributes().flatten() {
                            let k = local_name(attr.key.as_ref());
                            let v = String::from_utf8_lossy(&attr.value).to_string();
                            if k == b"name" {
                                name = xml_unescape(v.as_bytes());
                            } else if k == b"id" {
                                rid = v;
                            }
                        }
                        if !name.is_empty() {
                            sheets_meta.push((name, rid));
                        }
                    }
                }
                Ok(quick_xml::events::Event::Eof) => break,
                Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
    }

    let mut sheets = Vec::new();
    for (idx, (name, rid)) in sheets_meta.iter().enumerate() {
        if sheets.len() >= 10 {
            break;
        }
        let target = rels
            .iter()
            .find(|(r, _)| r == rid)
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| format!("worksheets/sheet{}.xml", idx + 1));
        let clean = target.trim_start_matches('/');
        let path = if clean.starts_with("xl/") {
            clean.to_string()
        } else {
            format!("xl/{clean}")
        };
        let Some(sheet_xml) = read_zip_entry(&mut archive, &path) else {
            continue;
        };
        let rows = parse_sheet_rows(&sheet_xml, &shared, 200, 50);
        sheets.push(json!({
            "name": name,
            "row_count": rows.len(),
            "rows": rows
        }));
    }
    if sheets.is_empty() {
        return Err("No readable worksheets found in XLSX workbook.".into());
    }
    let total_rows: usize = sheets.iter().filter_map(|s| s.get("row_count").and_then(|v| v.as_u64())).map(|n| n as usize).sum();
    Ok(json!({
        "format": "xlsx",
        "sheet_count": sheets.len(),
        "total_rows": total_rows,
        "max_rows_per_sheet": 200,
        "max_columns": 50,
        "sheets": sheets
    }))
}

fn slide_number(name: &str) -> Option<usize> {
    let base = name.rsplit('/').next()?;
    let digits: String = base.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok()
}

fn parse_pptx_slide(xml: &str) -> String {
    let mut out = String::new();
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut in_text = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                if local_name(e.name().as_ref()) == b"t" {
                    in_text = true;
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = local_name(e.name().as_ref()).to_vec();
                if n == b"t" {
                    in_text = false;
                } else if n == b"p" {
                    out.push('\n');
                }
            }
            Ok(quick_xml::events::Event::Text(e)) if in_text => {
                if let Ok(t) = e.unescape() {
                    out.push_str(&t);
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

pub fn extract_pptx(bytes: &[u8]) -> Result<Value, String> {
    let archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "Invalid PPTX deck (not a valid ZIP archive).".to_string())?;
    let mut slide_paths: Vec<String> = archive
        .file_names()
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .map(String::from)
        .collect();
    slide_paths.sort_by_key(|n| slide_number(n).unwrap_or(usize::MAX));
    drop(archive);

    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut slides = Vec::new();
    for path in slide_paths.into_iter().take(60) {
        let Some(xml) = read_zip_entry(&mut archive, &path) else {
            continue;
        };
        let text = parse_pptx_slide(&xml);
        if text.chars().count() > 6000 {
            let cut: String = text.chars().take(6000).collect();
            slides.push(json!({ "slide": slide_number(&path), "text": format!("{cut}...(truncated)") }));
        } else {
            slides.push(json!({ "slide": slide_number(&path), "text": text }));
        }
    }
    if slides.is_empty() {
        return Err("No slides found in PPTX deck.".into());
    }
    let slide_count = slides.len();
    let notes_count = slides.iter().filter(|s| s.get("text").and_then(|v| v.as_str()).map(|t| !t.trim().is_empty()).unwrap_or(false)).count();
    Ok(json!({
        "format": "pptx",
        "slide_count": slide_count,
        "slides_with_text": notes_count,
        "slides": slides
    }))
}

/// Detects raw PDF dictionary/stream junk (e.g. `<</Filter /FlateDecode`, `:hhhhhhh`)
/// so corrupted fallback text never masquerades as real extracted document content.
pub fn looks_like_pdf_junk(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.chars().count() < 20 {
        return true;
    }
    let markers = [
        "/FlateDecode",
        "<</Filter",
        "<</Title",
        "<</Type",
        "<</Length",
        "endobj",
        "endstream",
        "startxref",
        "/FontDescriptor",
        "/MediaBox",
        "/XObject",
        "/Resources",
        "DCTDecode",
    ];
    let marker_hits = markers.iter().filter(|m| trimmed.contains(*m)).count();
    if marker_hits >= 1 {
        return true;
    }
    // Catch long runs of the same character (typical raw binary/font glyph artifacts).
    let mut prev = '\0';
    let mut run = 0usize;
    let mut alpha_spaces = 0usize;
    let mut total = 0usize;
    for ch in trimmed.chars().take(4000) {
        total += 1;
        if ch.is_ascii_alphabetic() || ch.is_whitespace() || ch.is_ascii_digit() || matches!(ch, '.' | ',' | ':' | '-' | '/' | '(' | ')') {
            alpha_spaces += 1;
        }
        if ch == prev && !ch.is_whitespace() && !matches!(ch, '-' | '_' | '=' | '.') {
            run += 1;
            if run >= 14 {
                return true;
            }
        } else {
            prev = ch;
            run = 1;
        }
    }
    if total > 0 && (alpha_spaces * 100 / total) < 60 {
        return true;
    }
    false
}

/// Extracts real UTF-8 text from digital PDFs using `pdftotext` (poppler-utils) when available,
/// falling back to a junk-guarded ASCII check only if `pdftotext` is not installed.
pub fn extract_pdf_text(bytes: &[u8]) -> Result<String, String> {
    if let Ok(mut child) = std::process::Command::new("pdftotext")
        .args(["-enc", "UTF-8", "-layout", "-", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        use std::io::Write;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(bytes);
        }
        if let Ok(output) = child.wait_with_output() {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if text.chars().count() >= 40 && !looks_like_pdf_junk(&text) {
                    return Ok(text);
                }
                return Err("PDF has no extractable text layer (likely scanned/image-only).".into());
            }
        }
    }

    match extract_text_from_upload("upload.pdf", bytes) {
        Ok((_, text)) if !looks_like_pdf_junk(&text) => Ok(text),
        _ => Err("PDF text extraction requires poppler-utils (pdftotext) or vision OCR.".into()),
    }
}

/// Renders the first few pages of a PDF to PNG bytes using `pdftoppm` for reliable vision OCR
/// across all multimodal LLM providers (not just providers that accept OpenAI `type: "file"`).
fn render_pdf_pages_as_png(bytes: &[u8], max_pages: usize) -> Vec<Vec<u8>> {
    let tmp_dir = std::env::temp_dir().join(format!("aph_pdf_{}", Uuid::new_v4().simple()));
    if std::fs::create_dir_all(&tmp_dir).is_err() {
        return Vec::new();
    }
    let pdf_path = tmp_dir.join("input.pdf");
    let prefix = tmp_dir.join("page");
    let mut pages = Vec::new();
    if std::fs::write(&pdf_path, bytes).is_ok() {
        let status = std::process::Command::new("pdftoppm")
            .args([
                "-png",
                "-r",
                "140",
                "-f",
                "1",
                "-l",
                &max_pages.max(1).to_string(),
                pdf_path.to_str().unwrap_or(""),
                prefix.to_str().unwrap_or(""),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if status.map(|s| s.success()).unwrap_or(false) {
            if let Ok(entries) = std::fs::read_dir(&tmp_dir) {
                let mut paths: Vec<_> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("png"))
                    .collect();
                paths.sort();
                for p in paths.into_iter().take(max_pages) {
                    if let Ok(b) = std::fs::read(&p) {
                        if !b.is_empty() {
                            pages.push(b);
                        }
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    pages
}

#[derive(Debug, Default, Clone)]
pub struct ExtractedAttachmentIds {
    pub ip_nos: Vec<String>,
    pub uhids: Vec<String>,
    pub patient_names: Vec<String>,
}

impl ExtractedAttachmentIds {
    pub fn is_empty(&self) -> bool {
        self.ip_nos.is_empty() && self.uhids.is_empty() && self.patient_names.is_empty()
    }
}

/// Extracts explicit hospital patient identifiers (IP number, UHID, patient name) from an
/// attached file's filename and extracted text so the agent never mistakes a newly uploaded
/// patient's file for the previous conversation's patient context.
pub fn extract_patient_identifiers_from_attachment(
    filename: &str,
    text: Option<&str>,
) -> ExtractedAttachmentIds {
    let mut ids = ExtractedAttachmentIds::default();
    let combined = format!("{filename}\n{}", text.unwrap_or(""));

    if let Ok(re_ip) = regex::Regex::new(r"(?i)\b(IP\d{5,12})\b") {
        for cap in re_ip.captures_iter(&combined) {
            let v = cap[1].to_ascii_uppercase();
            if !ids.ip_nos.contains(&v) && ids.ip_nos.len() < 5 {
                ids.ip_nos.push(v);
            }
        }
    }

    if let Some(txt) = text {
        // Matches both inline (`UHID: 6265955`) and stacked header layouts (`UHID\n6265955`).
        if let Ok(re_uhid) = regex::Regex::new(
            r"(?i)\b(?:UHID|U\.H\.I\.D\.?|MRN|REG(?:\.?|\s+)NO\.?)[\s:#\-]{0,20}(\d{5,10})\b",
        ) {
            for cap in re_uhid.captures_iter(txt) {
                let v = cap[1].to_string();
                if !ids.uhids.contains(&v) && ids.uhids.len() < 5 {
                    ids.uhids.push(v);
                }
            }
        }
        // Matches patient name headers (`Mr.GNANASEKARAN.P`, `Mrs.ARUNA W/O ...`).
        if let Ok(re_name) = regex::Regex::new(
            r"(?i)\b((?:MR|MRS|MS|MASTER|BABY)\.?\s*[A-Z][A-Z .]{2,45})",
        ) {
            for cap in re_name.captures_iter(txt) {
                let raw = cap[1].trim();
                // Trim trailing relation/age markers if captured.
                let cleaned = [" W/O", " S/O", " D/O", " C/O", " H/O"]
                    .iter()
                    .fold(raw, |acc, sep| {
                        acc.to_ascii_uppercase()
                            .find(sep)
                            .map(|i| acc[..i].trim())
                            .unwrap_or(acc)
                    })
                    .trim_end_matches(['.', ' '])
                    .to_string();
                if cleaned.len() >= 5 && !ids.patient_names.iter().any(|x| x.eq_ignore_ascii_case(&cleaned)) && ids.patient_names.len() < 4 {
                    ids.patient_names.push(cleaned);
                }
            }
        }
    }

    ids
}

/// Returns true if an attached file explicitly references a different IP number or UHID
/// than the conversation's previously locked patient context.
pub fn attachment_differs_from_active_patient(
    ids: &ExtractedAttachmentIds,
    active_uhid: Option<&str>,
    active_ip: Option<&str>,
) -> bool {
    let norm = |s: &str| s.trim().to_ascii_uppercase();
    if let Some(cur_ip) = active_ip.filter(|s| !s.trim().is_empty()) {
        if !ids.ip_nos.is_empty() && !ids.ip_nos.iter().any(|ip| norm(ip) == norm(cur_ip)) {
            return true;
        }
    }
    if let Some(cur_uhid) = active_uhid.filter(|s| !s.trim().is_empty()) {
        if !ids.uhids.is_empty() && !ids.uhids.iter().any(|u| norm(u) == norm(cur_uhid)) {
            return true;
        }
    }
    false
}

pub fn extract_docx_text(bytes: &[u8]) -> Result<String, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "Invalid DOCX archive.".to_string())?;
    let xml = read_zip_entry(&mut archive, "word/document.xml")
        .ok_or_else(|| "DOCX missing word/document.xml.".to_string())?;
    let mut reader = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut out = String::new();
    let mut in_table_cell = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let qn = e.name();
                let n = local_name(qn.as_ref());
                if n == b"tc" {
                    in_table_cell = true;
                } else if n == b"tab" {
                    out.push('\t');
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                let qn = e.name();
                let n = local_name(qn.as_ref());
                if n == b"tab" {
                    out.push('\t');
                } else if n == b"br" {
                    out.push('\n');
                }
            }
            Ok(quick_xml::events::Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    out.push_str(&t);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let qn = e.name();
                let n = local_name(qn.as_ref());
                if n == b"tc" {
                    in_table_cell = false;
                    while out.ends_with(' ') {
                        out.pop();
                    }
                    out.push('\t');
                } else if n == b"tr" {
                    while out.ends_with([' ', '\t']) {
                        out.pop();
                    }
                    out.push('\n');
                } else if n == b"p" && !in_table_cell {
                    out.push('\n');
                } else if n == b"p" && in_table_cell {
                    out.push(' ');
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    let cleaned = out
        .lines()
        .map(|l| l.trim_end())
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if cleaned.is_empty() {
        return Err("No readable text found inside DOCX.".into());
    }
    Ok(cleaned)
}

pub fn extract_odf_text(bytes: &[u8]) -> Result<String, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "Invalid OpenDocument archive.".to_string())?;
    let xml = read_zip_entry(&mut archive, "content.xml")
        .ok_or_else(|| "Document missing content.xml.".to_string())?;
    let mut reader = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut out = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    out.push_str(&t);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let qn = e.name();
                let n = local_name(qn.as_ref());
                if n == b"p" || n == b"h" || n == b"table-row" {
                    out.push('\n');
                } else if n == b"table-cell" {
                    out.push('\t');
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    let cleaned = out
        .lines()
        .map(|l| l.trim_end())
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if cleaned.is_empty() {
        return Err("No readable text found inside OpenDocument file.".into());
    }
    Ok(cleaned)
}

fn truncate_chars(s: String, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s;
    }
    let cut: String = s.chars().take(max_chars).collect();
    format!("{cut}\n... [truncated to {max_chars} chars]")
}

fn format_workbook_as_text(wb: &Value) -> String {
    let mut out = String::new();
    if let Some(sheets) = wb.get("sheets").and_then(|v| v.as_array()) {
        for sheet in sheets {
            let name = sheet.get("name").and_then(|v| v.as_str()).unwrap_or("Sheet");
            let rc = sheet.get("row_count").and_then(|v| v.as_u64()).unwrap_or(0);
            out.push_str(&format!("### Sheet: {name} ({rc} rows)\n"));
            if let Some(rows) = sheet.get("rows").and_then(|v| v.as_array()) {
                for row in rows {
                    if let Some(cells) = row.as_array() {
                        let line = cells
                            .iter()
                            .map(|c| c.as_str().unwrap_or("").replace('\n', " "))
                            .collect::<Vec<_>>()
                            .join("\t");
                        out.push_str(&line);
                        out.push('\n');
                    }
                }
            }
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn format_pptx_as_text(deck: &Value) -> String {
    let mut out = String::new();
    if let Some(slides) = deck.get("slides").and_then(|v| v.as_array()) {
        for s in slides {
            let num = s.get("slide").and_then(|v| v.as_u64()).unwrap_or(0);
            let txt = s.get("text").and_then(|v| v.as_str()).unwrap_or("");
            if !txt.trim().is_empty() {
                out.push_str(&format!("### Slide {num}\n{txt}\n\n"));
            }
        }
    }
    out.trim().to_string()
}

/// Lightweight RFC-4180-style CSV/TSV parser for structured table previews.
fn parse_delimited_rows(text: &str, delim: char, max_rows: usize, max_cols: usize) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.trim_start_matches('\u{FEFF}').chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            in_quotes = true;
        } else if ch == delim {
            if row.len() < max_cols {
                row.push(std::mem::take(&mut field));
            } else {
                field.clear();
            }
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if row.len() < max_cols {
                row.push(std::mem::take(&mut field));
            } else {
                field.clear();
            }
            if row.iter().any(|c| !c.trim().is_empty()) {
                rows.push(std::mem::take(&mut row));
                if rows.len() >= max_rows {
                    break;
                }
            } else {
                row.clear();
            }
        } else {
            field.push(ch);
        }
    }
    if (!field.is_empty() || !row.is_empty()) && rows.len() < max_rows {
        if row.len() < max_cols {
            row.push(field);
        }
        if row.iter().any(|c| !c.trim().is_empty()) {
            rows.push(row);
        }
    }
    rows
}

/// Builds a structured JSON payload powering the full-screen preview modal for ALL file types.
pub fn build_attachment_preview_json(
    filename: &str,
    mime: &str,
    size_bytes: i64,
    sha256: Option<&str>,
    bytes: &[u8],
) -> Value {
    const MAX_PREVIEW_CHARS: usize = 100_000;
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let mime_low = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let base = |kind: &str| {
        json!({
            "kind": kind,
            "filename": filename,
            "mime_type": mime_low,
            "size_bytes": size_bytes,
            "sha256": sha256,
        })
    };

    if matches!(mime_low.as_str(), "image/png" | "image/jpeg" | "image/webp" | "image/gif")
        || matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif")
    {
        return base("image");
    }
    if ext == "svg" || mime_low == "image/svg+xml" {
        if !bytes.contains(&0u8) {
            if let Ok(s) = std::str::from_utf8(bytes) {
                let mut v = base("text");
                v["language"] = json!("xml");
                v["text"] = json!(truncate_chars(s.to_string(), MAX_PREVIEW_CHARS));
                v["note"] = json!("SVG shown as source text for security.");
                return v;
            }
        }
    }
    if mime_low.starts_with("image/") || matches!(ext.as_str(), "bmp" | "tif" | "tiff" | "heic" | "heif" | "avif") {
        let mut v = base("unsupported");
        v["message"] = json!("This image format cannot be rendered directly in the browser. Download to view it locally.");
        return v;
    }
    if ext == "pdf" || mime_low == "application/pdf" {
        return base("pdf");
    }
    if matches!(mime_low.as_str(), "audio/mpeg" | "audio/wav" | "audio/x-wav" | "audio/ogg" | "audio/mp4" | "audio/x-m4a" | "audio/webm")
        || matches!(ext.as_str(), "mp3" | "wav" | "m4a" | "ogg")
    {
        return base("audio");
    }
    if matches!(mime_low.as_str(), "video/mp4" | "video/webm") || matches!(ext.as_str(), "mp4" | "webm") {
        return base("video");
    }

    match ext.as_str() {
        "xlsx" | "xlsm" => match extract_xlsx(bytes) {
            Ok(wb) => {
                let mut v = base("sheets");
                v["sheets"] = wb["sheets"].clone();
                v["sheet_count"] = wb["sheet_count"].clone();
                v["total_rows"] = wb["total_rows"].clone();
                v
            }
            Err(e) => {
                let mut v = base("unsupported");
                v["message"] = json!(format!("Could not parse Excel workbook: {e}"));
                v
            }
        },
        "csv" | "tsv" => {
            let delim = if ext == "tsv" { '\t' } else { ',' };
            let txt = String::from_utf8_lossy(bytes);
            let rows = parse_delimited_rows(&txt, delim, 250, 50);
            let rc = rows.len();
            let mut v = base("sheets");
            v["sheet_count"] = json!(1);
            v["total_rows"] = json!(rc);
            v["sheets"] = json!([{ "name": filename, "row_count": rc, "rows": rows }]);
            v
        }
        "docx" => match extract_docx_text(bytes) {
            Ok(t) => {
                let mut v = base("document");
                v["text"] = json!(truncate_chars(t, MAX_PREVIEW_CHARS));
                v
            }
            Err(e) => {
                let mut v = base("unsupported");
                v["message"] = json!(format!("Could not read DOCX content: {e}"));
                v
            }
        },
        "odt" | "ods" | "odp" => match extract_odf_text(bytes) {
            Ok(t) => {
                let mut v = base("document");
                v["text"] = json!(truncate_chars(t, MAX_PREVIEW_CHARS));
                v
            }
            Err(e) => {
                let mut v = base("unsupported");
                v["message"] = json!(format!("Could not read OpenDocument file: {e}"));
                v
            }
        },
        "pptx" => match extract_pptx(bytes) {
            Ok(d) => {
                let mut v = base("slides");
                v["slides"] = d["slides"].clone();
                v["slide_count"] = d["slide_count"].clone();
                v
            }
            Err(e) => {
                let mut v = base("unsupported");
                v["message"] = json!(format!("Could not parse PPTX presentation: {e}"));
                v
            }
        },
        "json" => {
            if let Ok(parsed) = serde_json::from_slice::<Value>(bytes) {
                let pretty = serde_json::to_string_pretty(&parsed).unwrap_or_default();
                let mut v = base("text");
                v["language"] = json!("json");
                v["text"] = json!(truncate_chars(pretty, MAX_PREVIEW_CHARS));
                return v;
            }
            let mut v = base("text");
            v["language"] = json!("json");
            v["text"] = json!(truncate_chars(String::from_utf8_lossy(bytes).to_string(), MAX_PREVIEW_CHARS));
            v
        }
        "xls" | "doc" | "ppt" => {
            let mut v = base("unsupported");
            v["message"] = json!("Legacy binary Office format (.xls/.doc/.ppt). Save as .xlsx/.docx/.pptx for full inline preview, or download the file directly.");
            v
        }
        "txt" | "md" | "markdown" | "xml" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf"
        | "log" | "sql" | "py" | "ts" | "tsx" | "jsx" | "rs" | "java" | "c" | "cpp" | "h" | "go"
        | "css" | "html" | "htm" | "rtf" | "tex" => {
            if !bytes.contains(&0u8) {
                let mut v = base("text");
                v["language"] = json!(ext);
                v["text"] = json!(truncate_chars(String::from_utf8_lossy(bytes).to_string(), MAX_PREVIEW_CHARS));
                return v;
            }
            let mut v = base("unsupported");
            v["message"] = json!("Binary content cannot be previewed as text. Download the file to open it.");
            v
        }
        _ => {
            if mime_low.starts_with("text/") && !bytes.contains(&0u8) {
                let mut v = base("text");
                v["language"] = json!("text");
                v["text"] = json!(truncate_chars(String::from_utf8_lossy(bytes).to_string(), MAX_PREVIEW_CHARS));
                return v;
            }
            let mut v = base("unsupported");
            v["message"] = json!("Inline preview is not available for this binary format. You can download the original file below.");
            v
        }
    }
}

/// Fast synchronous content extraction for uploaded AI chat attachments.
/// Returns `(kind, optional_extracted_text)`. Images/audio/video/scanned PDFs are tagged so the
/// agent can run vision OCR or transcription on demand without slowing down upload requests.
pub fn extract_attachment_content(filename: &str, mime: &str, bytes: &[u8]) -> (String, Option<String>) {
    const MAX_CHARS: usize = 30_000;
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let mime_low = mime.to_ascii_lowercase();

    if mime_low.starts_with("image/") || matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "avif") {
        return ("image".to_string(), None);
    }
    if mime_low.starts_with("audio/") || matches!(ext.as_str(), "mp3" | "wav" | "m4a" | "ogg" | "flac" | "aac") {
        return ("audio".to_string(), None);
    }
    if mime_low.starts_with("video/") || matches!(ext.as_str(), "mp4" | "mov" | "avi" | "mkv" | "webm") {
        return ("video".to_string(), None);
    }

    match ext.as_str() {
        "xlsx" | "xlsm" => match extract_xlsx(bytes) {
            Ok(wb) => ("spreadsheet".to_string(), Some(truncate_chars(format_workbook_as_text(&wb), MAX_CHARS))),
            Err(_) => ("spreadsheet".to_string(), None),
        },
        "docx" => match extract_docx_text(bytes) {
            Ok(t) => ("docx".to_string(), Some(truncate_chars(t, MAX_CHARS))),
            Err(_) => ("docx".to_string(), None),
        },
        "pptx" => match extract_pptx(bytes) {
            Ok(d) => ("pptx".to_string(), Some(truncate_chars(format_pptx_as_text(&d), MAX_CHARS))),
            Err(_) => ("pptx".to_string(), None),
        },
        "odt" | "ods" | "odp" => match extract_odf_text(bytes) {
            Ok(t) => ("document".to_string(), Some(truncate_chars(t, MAX_CHARS))),
            Err(_) => ("document".to_string(), None),
        },
        "pdf" => match extract_pdf_text(bytes) {
            Ok(t) if t.trim().chars().count() >= 40 => ("pdf".to_string(), Some(truncate_chars(t, MAX_CHARS))),
            _ => ("pdf".to_string(), None),
        },
        "xls" | "doc" | "ppt" => ("legacy_office".to_string(), None),
        "csv" | "tsv" => match std::str::from_utf8(bytes) {
            Ok(s) => ("spreadsheet".to_string(), Some(truncate_chars(s.to_string(), MAX_CHARS))),
            Err(_) => ("spreadsheet".to_string(), Some(truncate_chars(String::from_utf8_lossy(bytes).to_string(), MAX_CHARS))),
        },
        "txt" | "md" | "markdown" | "json" | "xml" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf"
        | "log" | "sql" | "py" | "ts" | "tsx" | "jsx" | "rs" | "java" | "c" | "cpp" | "h" | "go"
        | "css" | "html" | "htm" | "rtf" | "tex" | "svg" => {
            if !bytes.contains(&0u8) {
                if let Ok(s) = std::str::from_utf8(bytes) {
                    return ("text".to_string(), Some(truncate_chars(s.to_string(), MAX_CHARS)));
                }
            }
            ("text".to_string(), None)
        }
        _ => {
            if mime_low.starts_with("text/") && !bytes.contains(&0u8) {
                if let Ok(s) = std::str::from_utf8(bytes) {
                    return ("text".to_string(), Some(truncate_chars(s.to_string(), MAX_CHARS)));
                }
            }
            ("file".to_string(), None)
        }
    }
}

// ─── Vision OCR (uses configured AI providers) ───────────────────────────────

fn provider_list_for_vision(state: &AppState) -> Vec<(String, String, String)> {
    let mut providers: Vec<_> = state
        .config
        .ai_providers
        .iter()
        .filter(|p| !p.api_key.is_empty() && !p.base_url.is_empty())
        .collect();
    // Prefer native multimodal providers (Gemini / OpenAI) before text-focused providers.
    providers.sort_by_key(|p| match p.id.as_str() {
        "gemini" => 0,
        "openai" => 1,
        "local" => 2,
        "groq" => 3,
        _ => 4,
    });
    providers
        .into_iter()
        .map(|p| (p.base_url.clone(), p.api_key.clone(), p.model.clone()))
        .collect()
}

fn extract_message_content(resp: &Value) -> Option<String> {
    let msg = resp.get("choices")?.get(0)?.get("message")?;
    if let Some(s) = msg.get("content").and_then(|v| v.as_str()) {
        if !s.trim().is_empty() {
            return Some(s.trim().to_string());
        }
    }
    if let Some(parts) = msg.get("content").and_then(|v| v.as_array()) {
        let joined = parts
            .iter()
            .filter_map(|p| p.get("text").and_then(|v| v.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
        if !joined.trim().is_empty() {
            return Some(joined.trim().to_string());
        }
    }
    None
}

pub async fn ocr_document_via_vision(
    state: &AppState,
    bytes: &[u8],
    mime: &str,
    filename: &str,
) -> Result<String, String> {
    let providers = provider_list_for_vision(state);
    if providers.is_empty() {
        return Err("No vision-capable AI provider is configured for OCR.".into());
    }
    let is_pdf = mime.contains("pdf") || filename.to_ascii_lowercase().ends_with(".pdf");
    // For PDFs, render pages to PNGs via `pdftoppm` when available so every multimodal LLM
    // accepts them reliably via `image_url`.
    let rendered_pages: Vec<Vec<u8>> = if is_pdf {
        render_pdf_pages_as_png(bytes, 3)
    } else {
        Vec::new()
    };
    let data_url = format!("data:{mime};base64,{}", b64_encode(bytes));
    let prompt = "Extract ALL readable text from this document exactly as printed. Preserve line breaks, tables (as plain rows), numbers, dates and units. Return only the extracted text without commentary.";
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(50))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let mut last_err = String::from("Vision provider call failed.");
    for (base_url, api_key, model) in providers {
        let content = if !rendered_pages.is_empty() {
            let mut parts = vec![json!({ "type": "text", "text": prompt })];
            for page_png in &rendered_pages {
                parts.push(json!({
                    "type": "image_url",
                    "image_url": { "url": format!("data:image/png;base64,{}", b64_encode(page_png)) }
                }));
            }
            Value::Array(parts)
        } else if is_pdf {
            json!([
                { "type": "text", "text": prompt },
                { "type": "file", "file": { "filename": filename, "file_data": data_url } }
            ])
        } else {
            json!([
                { "type": "text", "text": prompt },
                { "type": "image_url", "image_url": { "url": data_url } }
            ])
        };
        let body = json!({
            "model": model,
            "messages": [{ "role": "user", "content": content }],
            "temperature": 0,
            "max_tokens": 2048
        });
        let resp = client
            .post(format!("{}/chat/completions", base_url.trim_end_matches('/')))
            .bearer_auth(&api_key)
            .json(&body)
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                if let Ok(val) = r.json::<Value>().await {
                    if let Some(text) = extract_message_content(&val) {
                        return Ok(text);
                    }
                }
                last_err = "Vision provider returned an empty response.".into();
            }
            Ok(r) => {
                let status = r.status();
                let text = r.text().await.unwrap_or_default();
                last_err = format!("Vision provider HTTP {status}: {}", text.chars().take(300).collect::<String>());
            }
            Err(e) => {
                last_err = format!("Vision provider request failed: {e}");
            }
        }
    }
    Err(last_err)
}

// ─── Speech (Whisper via configured provider or Sarvam) ──────────────────────

fn multipart_body(
    boundary: &str,
    fields: &[(&str, String)],
    file: Option<(&str, &str, &str, &[u8])>,
) -> Vec<u8> {
    let mut out = Vec::new();
    for (k, v) in fields {
        out.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes(),
        );
    }
    if let Some((name, filename, mime, bytes)) = file {
        out.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes(),
        );
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

fn clean_filename(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect::<String>()
        .chars()
        .take(80)
        .collect::<String>()
        .split('/')
        .last()
        .unwrap_or("audio.wav")
        .to_string()
}

pub async fn transcribe_audio(
    state: &AppState,
    bytes: &[u8],
    filename: &str,
    mime: &str,
    language: Option<&str>,
    model_opt: Option<&str>,
) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let safe_name = clean_filename(filename);
    let boundary = format!("----aph{}", Uuid::new_v4().simple());
    let file_mime = if mime.is_empty() { "application/octet-stream" } else { mime };

    // Preferred #1: local offline tinyasr WASM microservice (Tamil/Telugu/Kannada/Malayalam + inline English).
    if let Some(tiny_base) = env_opt("TINYASR_URL") {
        let mut fields = Vec::new();
        let default_lang = env_opt("TINYASR_DEFAULT_LANG").unwrap_or_else(|| "ta".to_string());
        let chosen_lang = language.unwrap_or(&default_lang);
        if !chosen_lang.trim().is_empty() {
            fields.push(("language", chosen_lang.to_string()));
        }
        if let Some(beam) = env_opt("TINYASR_BEAM") {
            fields.push(("beam", beam));
        }
        let body = multipart_body(&boundary, &fields, Some(("file", &safe_name, file_mime, bytes)));
        let url = format!("{}/transcribe", tiny_base.trim_end_matches('/'));
        match client
            .post(&url)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .body(body)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                let val: Value = resp.json().await.unwrap_or(Value::Null);
                let text = val
                    .get("text")
                    .or_else(|| val.get("transcript"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !text.is_empty() {
                    return Ok(json!({
                        "provider": "tinyasr",
                        "model": val.get("model").cloned().unwrap_or(json!("ta-te-kn-ml")),
                        "language": val.get("language").cloned().unwrap_or(json!(chosen_lang)),
                        "duration_sec": val.get("duration_sec").cloned().unwrap_or(Value::Null),
                        "latency_ms": val.get("latency_ms").cloned().unwrap_or(Value::Null),
                        "rtf": val.get("rtf").cloned().unwrap_or(Value::Null),
                        "text": text
                    }));
                }
                tracing::warn!("tinyasr returned an empty transcript for {safe_name}");
            }
            Ok(resp) => {
                let st = resp.status();
                let detail = resp.text().await.unwrap_or_default();
                tracing::warn!("tinyasr HTTP {st}: {}", detail.chars().take(240).collect::<String>());
                // If no fallback STT provider is configured, surface tinyasr's real error cleanly.
                if env_opt("SARVAM_API_URL").is_none() && env_opt("STT_BASE_URL").is_none() && !state.config.ai_providers.iter().any(|p| p.base_url.contains("groq")) {
                    return Err(format!("tinyasr HTTP {st}: {}", detail.chars().take(240).collect::<String>()));
                }
            }
            Err(e) => {
                tracing::warn!("tinyasr unreachable at {url}: {e}");
                if env_opt("SARVAM_API_URL").is_none() && env_opt("STT_BASE_URL").is_none() && !state.config.ai_providers.iter().any(|p| p.base_url.contains("groq")) {
                    return Err(format!("tinyasr service unreachable: {e}"));
                }
            }
        }
    }

    // Preferred #2: Sarvam AI speech-to-text when configured.
    if let (Some(base), Some(key)) = (env_opt("SARVAM_API_URL"), env_opt("SARVAM_API_KEY")) {
        let model = model_opt.unwrap_or("saarika:v2.5");
        let mut fields = vec![("model", model.to_string())];
        if let Some(lang) = language {
            fields.push(("language_code", lang.to_string()));
        }
        let body = multipart_body(&boundary, &fields, Some(("file", &safe_name, file_mime, bytes)));
        let resp = client
            .post(format!("{}/speech-to-text", base.trim_end_matches('/')))
            .bearer_auth(&key)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .body(body)
            .send()
            .await
            .map_err(|e| format!("Sarvam speech-to-text failed: {e}"))?;
        let status = resp.status();
        let val: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(format!("Sarvam speech-to-text HTTP {status}: {val}"));
        }
        let text = val
            .get("transcript")
            .and_then(|v| v.as_str())
            .or_else(|| val.get("text").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        return Ok(json!({ "provider": "sarvam", "text": text, "language": language }));
    }

    // Fallback: OpenAI-compatible Whisper endpoint (explicit STT_BASE_URL or Groq only — skip providers without /audio/transcriptions).
    let mut candidates: Vec<(String, String, String)> = Vec::new();
    for p in &state.config.ai_providers {
        if !p.api_key.is_empty() && p.base_url.contains("groq") {
            candidates.push((p.base_url.clone(), p.api_key.clone(), p.model.clone()));
        }
    }
    // Also allow explicit STT_BASE_URL / STT_API_KEY.
    if let (Some(base), Some(key)) = (env_opt("STT_BASE_URL"), env_opt("STT_API_KEY")) {
        candidates.insert(0, (base, key, String::new()));
    }
    if candidates.is_empty() {
        return Err("Speech recognition is not configured. Ensure tinyasr is running (TINYASR_URL), or set SARVAM_API_URL/SARVAM_API_KEY or STT_BASE_URL/GROQ_API_KEY.".into());
    }
    let model = model_opt
        .map(String::from)
        .or_else(|| env_opt("STT_MODEL"))
        .unwrap_or_else(|| "whisper-large-v3-turbo".to_string());
    let mut fields = vec![("model", model.clone()), ("response_format", "json".to_string())];
    if let Some(lang) = language {
        fields.push(("language", lang.to_string()));
    }
    let body = multipart_body(&boundary, &fields, Some(("file", &safe_name, file_mime, bytes)));
    let mut last_err = String::from("No speech provider accepted the request.");
    for (base_url, api_key, _) in candidates {
        let url = format!("{}/audio/transcriptions", base_url.trim_end_matches('/'));
        let resp = client
            .post(&url)
            .bearer_auth(&api_key)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .body(body.clone())
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                let val: Value = r.json().await.unwrap_or(Value::Null);
                let text = val.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                return Ok(json!({ "provider": "whisper", "model": model, "text": text }));
            }
            Ok(r) => {
                let status = r.status();
                let text = r.text().await.unwrap_or_default();
                last_err = format!("Speech provider HTTP {status}: {}", text.chars().take(300).collect::<String>());
            }
            Err(e) => last_err = format!("Speech provider request failed: {e}"),
        }
    }
    Err(last_err)
}

// ─── Text to speech ──────────────────────────────────────────────────────────

pub async fn text_to_speech(
    text: &str,
    language_code: Option<&str>,
    speaker: Option<&str>,
    pace: Option<f64>,
) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Err("Missing required 'text' argument.".into());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let lang = language_code.unwrap_or("en-IN");
    let spk = speaker.unwrap_or("anushka");

    if let (Some(base), Some(key)) = (env_opt("SARVAM_API_URL"), env_opt("SARVAM_API_KEY")) {
        let body = json!({
            "inputs": [text],
            "target_language_code": lang,
            "speaker": spk,
            "model": env_opt("TTS_MODEL").unwrap_or_else(|| "bulbul:v2".into()),
            "pace": pace.unwrap_or(1.0)
        });
        let resp = client
            .post(format!("{}/text-to-speech", base.trim_end_matches('/')))
            .bearer_auth(&key)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Sarvam text-to-speech failed: {e}"))?;
        let status = resp.status();
        let val: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(format!("Sarvam text-to-speech HTTP {status}: {val}"));
        }
        let audio_b64 = val
            .get("audios")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Text-to-speech provider returned no audio.".to_string())?;
        let bytes = b64_decode(audio_b64)?;
        return Ok(json!({
            "provider": "sarvam",
            "language_code": lang,
            "speaker": spk,
            "format": "wav",
            "mime_type": "audio/wav",
            "size_bytes": bytes.len(),
            "audio_base64": b64_encode(&bytes)
        }));
    }

    Ok(json!({
        "configured": false,
        "message": "Text-to-speech is not configured. Set SARVAM_API_URL and SARVAM_API_KEY (Sarvam AI) to enable spoken audio output."
    }))
}

// ─── Image generation ────────────────────────────────────────────────────────

/// Parses `"WxH"` dimensions (e.g. `"1024x1024"`) clamped safely for image generation models.
fn parse_image_size(size: Option<&str>) -> (u32, u32) {
    if let Some(s) = size {
        let lower = s.trim().to_ascii_lowercase();
        let parts: Vec<&str> = lower.split('x').collect();
        if parts.len() == 2 {
            if let (Ok(w), Ok(h)) = (parts[0].trim().parse::<u32>(), parts[1].trim().parse::<u32>()) {
                return (w.clamp(256, 2048), h.clamp(256, 2048));
            }
        }
    }
    (1024, 1024)
}

/// Detects PNG vs JPEG from decoded image bytes.
pub fn sniff_generated_image_mime(bytes: &[u8]) -> (&'static str, &'static str) {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", "png")
    } else if bytes.starts_with(b"\xFF\xD8\xFF") {
        ("image/jpeg", "jpg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        ("image/webp", "webp")
    } else {
        ("image/jpeg", "jpg")
    }
}

pub async fn generate_image(prompt: &str, size: Option<&str>) -> Result<Value, String> {
    if prompt.trim().is_empty() {
        return Err("Missing required 'prompt' argument.".into());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    // Preferred when configured: Cloudflare Workers AI (free tier: 10,000 Neurons/day).
    if let Some(cf_token) = env_opt("CLOUDFLARE_API_TOKEN") {
        let Some(cf_account) = env_opt("CLOUDFLARE_ACCOUNT_ID") else {
            return Err("CLOUDFLARE_API_TOKEN is set, but CLOUDFLARE_ACCOUNT_ID is missing. Add your 32-character Cloudflare Account ID in .env and restart the backend.".into());
        };
        let model = env_opt("CLOUDFLARE_IMAGE_MODEL")
            .unwrap_or_else(|| "@cf/black-forest-labs/flux-1-schnell".into());
        let steps: u32 = env_opt("CLOUDFLARE_IMAGE_STEPS")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(4)
            .clamp(1, 8);
        let (w, h) = parse_image_size(size);
        let url = format!("https://api.cloudflare.com/client/v4/accounts/{cf_account}/ai/run/{model}");

        let is_schnell = model.contains("flux-1-schnell");
        let reported_size = if is_schnell { "1024x1024".to_string() } else { format!("{w}x{h}") };
        let resp = if is_schnell {
            let body = json!({ "prompt": prompt.trim(), "steps": steps });
            client.post(&url).bearer_auth(&cf_token).json(&body).send().await
        } else if model.contains("flux-2") {
            let boundary = format!("----aphcf{}", Uuid::new_v4().simple());
            let mut fields = vec![
                ("prompt", prompt.trim().to_string()),
                ("width", w.to_string()),
                ("height", h.to_string()),
            ];
            if !model.contains("klein") {
                fields.push(("steps", steps.to_string()));
            }
            let body = multipart_body(&boundary, &fields, None);
            client
                .post(&url)
                .bearer_auth(&cf_token)
                .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
                .body(body)
                .send()
                .await
        } else {
            let body = json!({
                "prompt": prompt.trim(),
                "width": w,
                "height": h,
                "num_steps": steps.min(20),
            });
            client.post(&url).bearer_auth(&cf_token).json(&body).send().await
        }
        .map_err(|e| format!("Cloudflare Workers AI request failed: {e}"))?;

        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if content_type.starts_with("image/") && status.is_success() {
            let raw = resp.bytes().await.map_err(|e| format!("Failed reading image bytes: {e}"))?;
            let (mime, ext) = sniff_generated_image_mime(&raw);
            return Ok(json!({
                "provider": "cloudflare",
                "model": model,
                "size": reported_size,
                "steps": steps,
                "mime_type": mime,
                "ext": ext,
                "image_base64": b64_encode(&raw),
            }));
        }

        let val: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() || val.get("success").and_then(|v| v.as_bool()) == Some(false) {
            return Err(format!("Cloudflare Workers AI HTTP {status}: {val}"));
        }
        let b64 = val
            .get("result")
            .and_then(|r| r.get("image"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Cloudflare Workers AI returned no image data.".to_string())?;
        let decoded = b64_decode(b64).unwrap_or_default();
        let (mime, ext) = sniff_generated_image_mime(&decoded);
        return Ok(json!({
            "provider": "cloudflare",
            "model": model,
            "size": reported_size,
            "steps": steps,
            "mime_type": mime,
            "ext": ext,
            "image_base64": b64,
        }));
    }

    // Fallback: OpenAI-compatible image generation endpoint.
    let (Some(base), Some(key)) = (env_opt("IMAGE_GEN_BASE_URL"), env_opt("IMAGE_GEN_API_KEY")) else {
        return Err("Image generation is not configured. Set CLOUDFLARE_ACCOUNT_ID + CLOUDFLARE_API_TOKEN (or IMAGE_GEN_BASE_URL + IMAGE_GEN_API_KEY).".into());
    };
    let model = env_opt("IMAGE_GEN_MODEL").unwrap_or_else(|| "gpt-image-1".into());
    let size_str = size.unwrap_or("1024x1024");
    let body = json!({ "model": model, "prompt": prompt, "n": 1, "size": size_str, "response_format": "b64_json" });
    let resp = client
        .post(format!("{}/images/generations", base.trim_end_matches('/')))
        .bearer_auth(&key)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Image generation request failed: {e}"))?;
    let status = resp.status();
    let val: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(format!("Image generation HTTP {status}: {val}"));
    }
    let item = val.get("data").and_then(|d| d.as_array()).and_then(|a| a.first()).cloned().unwrap_or(Value::Null);
    Ok(json!({
        "provider": "openai_compat",
        "model": model,
        "size": size_str,
        "mime_type": "image/png",
        "ext": "png",
        "image_url": item.get("url").cloned().unwrap_or(Value::Null),
        "image_base64": item.get("b64_json").cloned().unwrap_or(Value::Null)
    }))
}

// ─── Web search (DuckDuckGo HTML) + safe web fetch ───────────────────────────

fn decode_ddg_link(href: &str) -> String {
    if let Some(idx) = href.find("uddg=") {
        let rest = &href[idx + 5..];
        let encoded = rest.split('&').next().unwrap_or(rest);
        if let Ok(decoded) = urlencoding::decode(encoded) {
            return decoded.into_owned();
        }
        return encoded.to_string();
    }
    if href.starts_with("//") {
        format!("https:{href}")
    } else {
        href.to_string()
    }
}

pub async fn web_search(query: &str, limit: usize) -> Result<Value, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Missing required 'query' argument.".into());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let base = env_opt("WEB_SEARCH_URL").unwrap_or_else(|| "https://html.duckduckgo.com/html/".into());
    let resp = client
        .post(&base)
        .form(&[("q", q)])
        .send()
        .await
        .map_err(|e| format!("Web search request failed: {e}"))?;
    let status = resp.status();
    let html = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Web search HTTP {status}."));
    }
    let doc = scraper::Html::parse_document(&html);
    let res_sel = scraper::Selector::parse("div.result").unwrap();
    let a_sel = scraper::Selector::parse("a.result__a").unwrap();
    let snip_sel = scraper::Selector::parse(".result__snippet").unwrap();
    let mut results = Vec::new();
    for block in doc.select(&res_sel) {
        if results.len() >= limit.clamp(1, 15) {
            break;
        }
        let class = block.value().attr("class").unwrap_or("");
        if class.contains("result--ad") {
            continue;
        }
        let Some(a) = block.select(&a_sel).next() else {
            continue;
        };
        let title: String = a.text().collect::<Vec<_>>().join(" ").trim().to_string();
        let href = a.value().attr("href").unwrap_or("");
        if title.is_empty() || href.is_empty() {
            continue;
        }
        let snippet = block
            .select(&snip_sel)
            .next()
            .map(|s| s.text().collect::<Vec<_>>().join(" ").trim().to_string())
            .unwrap_or_default();
        results.push(json!({
            "title": title,
            "url": decode_ddg_link(href),
            "snippet": snippet
        }));
    }
    Ok(json!({
        "query": q,
        "provider": "duckduckgo",
        "count": results.len(),
        "results": results,
        "note": "Public web results only. Never include patient identifiers in web search queries."
    }))
}

fn is_private_host(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if h.is_empty()
        || h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h == "metadata.google.internal"
    {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || v4.is_broadcast() || v4.is_multicast()
            }
            std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified() || v6.is_unique_local() || v6.is_unicast_link_local() || v6.is_multicast(),
        };
    }
    false
}

fn validate_fetch_url(raw: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|_| "Invalid URL.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http/https URLs are allowed.".into());
    }
    if parsed.username() != "" || parsed.password().is_some() {
        return Err("URLs with embedded credentials are not allowed.".into());
    }
    let host = parsed.host_str().ok_or_else(|| "URL must include a host.".to_string())?;
    if is_private_host(host) {
        return Err(format!("Blocked host '{host}' (private/local/metadata address)."));
    }
    if let Some(allow) = env_opt("WEB_FETCH_ALLOWLIST") {
        let allowed = allow
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        if !allowed.is_empty() {
            let h = host.to_ascii_lowercase();
            if !allowed.iter().any(|a| h == *a || h.ends_with(&format!(".{a}"))) {
                return Err(format!("Host '{host}' is not in WEB_FETCH_ALLOWLIST."));
            }
        }
    }
    Ok(parsed)
}

fn collect_visible_text(el: scraper::ElementRef<'_>, out: &mut String) {
    for child in el.children() {
        match child.value() {
            scraper::node::Node::Text(t) => {
                let s = t.text.trim();
                if !s.is_empty() {
                    out.push_str(s);
                    out.push(' ');
                }
            }
            scraper::node::Node::Element(e) => {
                let name = e.name();
                if matches!(name, "script" | "style" | "noscript" | "svg" | "template" | "iframe" | "nav" | "footer") {
                    continue;
                }
                if let Some(child_el) = scraper::ElementRef::wrap(child) {
                    collect_visible_text(child_el, out);
                }
                if matches!(name, "p" | "div" | "br" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "section" | "article") {
                    out.push('\n');
                }
            }
            _ => {}
        }
    }
}

pub async fn web_fetch(raw_url: &str) -> Result<Value, String> {
    let parsed = validate_fetch_url(raw_url)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let mut resp = client
        .get(parsed.clone())
        .send()
        .await
        .map_err(|e| format!("Fetch failed: {e}"))?;
    let status = resp.status();
    if status.is_redirection() {
        return Err("Redirect responses are not followed for safety. Use the final URL directly.".into());
    }
    if !status.is_success() {
        return Err(format!("Fetch HTTP {status}."));
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut bytes: Vec<u8> = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        bytes.extend_from_slice(&chunk);
        if bytes.len() >= 1_500_000 {
            break;
        }
    }
    let truncated = bytes.len() >= 1_500_000;
    let raw_text = String::from_utf8_lossy(&bytes);
    let text = if content_type.contains("html") || raw_text.to_ascii_lowercase().contains("<html") {
        let doc = scraper::Html::parse_document(&raw_text);
        let mut out = String::new();
        if let Some(body) = doc.select(&scraper::Selector::parse("body").unwrap()).next() {
            collect_visible_text(body, &mut out);
        } else {
            collect_visible_text(doc.root_element(), &mut out);
        }
        out
    } else {
        raw_text.to_string()
    };
    let collapsed = text
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let (content, cut) = if collapsed.chars().count() > 6000 {
        (collapsed.chars().take(6000).collect::<String>(), true)
    } else {
        (collapsed, false)
    };
    Ok(json!({
        "url": parsed.to_string(),
        "status": status.as_u16(),
        "content_type": content_type,
        "bytes": bytes.len(),
        "truncated": truncated || cut,
        "text": content
    }))
}

// ─── GitHub PR review ────────────────────────────────────────────────────────

fn github_api_base() -> String {
    env_opt("GITHUB_API_BASE_URL").unwrap_or_else(|| "https://api.github.com".into())
}

pub async fn github_pr_review(args: &Value) -> Result<Value, String> {
    let Some(token) = env_opt("GITHUB_TOKEN") else {
        return Err("GitHub integration is not configured. Set GITHUB_TOKEN to a read-only personal access token.".into());
    };
    let (owner, repo, number) = if let Some(pr_url) = args.get("pr_url").and_then(|v| v.as_str()) {
        let parsed = url::Url::parse(pr_url.trim()).map_err(|_| "Invalid pr_url.".to_string())?;
        let segs: Vec<&str> = parsed.path().split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() < 4 || segs[2] != "pull" {
            return Err("pr_url must look like https://github.com/<owner>/<repo>/pull/<number>.".into());
        }
        (segs[0].to_string(), segs[1].to_string(), segs[3].parse::<u64>().map_err(|_| "Invalid PR number in pr_url.".to_string())?)
    } else {
        let owner = args.get("owner").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let repo = args.get("repo").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let number = args
            .get("pull_number")
            .or_else(|| args.get("number"))
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok())))
            .ok_or_else(|| "Provide 'pr_url' or 'owner', 'repo' and 'pull_number'.".to_string())?;
        if owner.is_empty() || repo.is_empty() {
            return Err("Provide 'pr_url' or 'owner', 'repo' and 'pull_number'.".to_string());
        }
        (owner, repo, number)
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .user_agent("aph-his-ai-tool")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let auth = |req: reqwest::RequestBuilder| {
        req.bearer_auth(&token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
    };
    let base = github_api_base();
    let pr_url = format!("{}/repos/{owner}/{repo}/pulls/{number}", base.trim_end_matches('/'));
    let pr_resp = auth(client.get(&pr_url)).send().await.map_err(|e| format!("GitHub request failed: {e}"))?;
    let pr_status = pr_resp.status();
    let pr: Value = pr_resp.json().await.unwrap_or(Value::Null);
    if !pr_status.is_success() {
        return Err(format!("GitHub PR fetch HTTP {pr_status}: {}", pr.get("message").cloned().unwrap_or(Value::Null)));
    }
    let files_url = format!("{}/repos/{owner}/{repo}/pulls/{number}/files?per_page=100", base.trim_end_matches('/'));
    let files_resp = auth(client.get(&files_url)).send().await.map_err(|e| format!("GitHub files request failed: {e}"))?;
    let files: Vec<Value> = files_resp.json().await.unwrap_or_else(|_| Vec::new());

    let mut notes: Vec<String> = Vec::new();
    let mut file_summaries = Vec::new();
    for f in files.iter().take(60) {
        let filename = f.get("filename").and_then(|v| v.as_str()).unwrap_or("");
        let status = f.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let additions = f.get("additions").and_then(|v| v.as_i64()).unwrap_or(0);
        let deletions = f.get("deletions").and_then(|v| v.as_i64()).unwrap_or(0);
        let patch = f.get("patch").and_then(|v| v.as_str()).unwrap_or("");
        if additions + deletions > 400 {
            notes.push(format!("Large change in {filename} (+{additions}/-{deletions})."));
        }
        if patch.lines().any(|l| l.starts_with('+') && (l.contains("TODO") || l.contains("FIXME") || l.contains("console.log"))) {
            notes.push(format!("Debug/TODO marker added in {filename}."));
        }
        if patch.lines().any(|l| l.starts_with('+') && (l.contains("panic!(") || l.contains(".unwrap()"))) {
            notes.push(format!("Possible panic/unwrap added in {filename}."));
        }
        if patch.lines().any(|l| l.starts_with('+') && (l.contains("BEGIN PRIVATE KEY") || l.contains("api_key") || l.contains("secret"))) {
            notes.push(format!("Possible secret or key string added in {filename}. Verify before merge."));
        }
        if patch.lines().any(|l| l.starts_with('+') && l.contains("DROP TABLE")) {
            notes.push(format!("Destructive SQL keyword added in {filename}."));
        }
        file_summaries.push(json!({
            "filename": filename,
            "status": status,
            "additions": additions,
            "deletions": deletions,
            "changes": f.get("changes").cloned().unwrap_or(json!(0))
        }));
    }

    let mut comment_url = Value::Null;
    if let Some(comment) = args.get("comment").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        let comment_url_api = format!("{}/repos/{owner}/{repo}/issues/{number}/comments", base.trim_end_matches('/'));
        let resp = auth(client.post(&comment_url_api))
            .json(&json!({ "body": comment }))
            .send()
            .await
            .map_err(|e| format!("GitHub comment request failed: {e}"))?;
        let status = resp.status();
        let val: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(format!("GitHub comment HTTP {status}: {val}"));
        }
        comment_url = val.get("html_url").cloned().unwrap_or(Value::Null);
    }

    Ok(json!({
        "owner": owner,
        "repo": repo,
        "pull_number": number,
        "title": pr.get("title").cloned().unwrap_or(Value::Null),
        "state": pr.get("state").cloned().unwrap_or(Value::Null),
        "author": pr.get("user").and_then(|u| u.get("login")).cloned().unwrap_or(Value::Null),
        "html_url": pr.get("html_url").cloned().unwrap_or(Value::Null),
        "head_ref": pr.get("head").and_then(|h| h.get("ref")).cloned().unwrap_or(Value::Null),
        "base_ref": pr.get("base").and_then(|b| b.get("ref")).cloned().unwrap_or(Value::Null),
        "additions": pr.get("additions").cloned().unwrap_or(json!(0)),
        "deletions": pr.get("deletions").cloned().unwrap_or(json!(0)),
        "changed_files": pr.get("changed_files").cloned().unwrap_or(json!(0)),
        "files": file_summaries,
        "review_notes": notes,
        "comment_url": comment_url
    }))
}

// ─── Communication integrations ──────────────────────────────────────────────

pub async fn send_email(args: &Value) -> Result<Value, String> {
    let (Some(api_url), Some(api_key)) = (env_opt("EMAIL_API_URL"), env_opt("EMAIL_API_KEY")) else {
        return Err("Email sending is not configured. Set EMAIL_API_URL, EMAIL_API_KEY and optional EMAIL_FROM (HTTP email relay/SMTP gateway).".into());
    };
    let to_val = args.get("to").cloned().unwrap_or(Value::Null);
    let to_list: Vec<String> = match &to_val {
        Value::String(s) => s.split([',', ';']).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        Value::Array(arr) => arr.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect(),
        _ => Vec::new(),
    };
    if to_list.is_empty() {
        return Err("Missing required 'to' recipient.".into());
    }
    let subject = args.get("subject").and_then(|v| v.as_str()).unwrap_or("").trim();
    let body = args
        .get("body")
        .or_else(|| args.get("text"))
        .or_else(|| args.get("message"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if subject.is_empty() && body.is_empty() {
        return Err("Provide 'subject' and 'body'.".into());
    }
    let from = env_opt("EMAIL_FROM").unwrap_or_else(|| "no-reply@mapims.local".into());
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let resp = client
        .post(&api_url)
        .bearer_auth(&api_key)
        .json(&json!({ "from": from, "to": to_list, "subject": subject, "text": body }))
        .send()
        .await
        .map_err(|e| format!("Email request failed: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Email relay HTTP {status}: {}", text.chars().take(300).collect::<String>()));
    }
    Ok(json!({ "sent": true, "to": to_list, "from": from, "subject": subject, "provider_status": status.as_u16() }))
}

pub async fn send_whatsapp_message(args: &Value) -> Result<Value, String> {
    let (Some(base), Some(key)) = (env_opt("WATI_BASE_URL"), env_opt("WATI_API_KEY")) else {
        return Err("WhatsApp sending is not configured. Set WATI_BASE_URL and WATI_API_KEY.".into());
    };
    let phone_raw = args.get("phone").or_else(|| args.get("to")).and_then(|v| v.as_str()).unwrap_or("");
    let digits: String = phone_raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 10 {
        return Err("Provide a valid 'phone' number with country code (10+ digits).".into());
    }
    let message = args.get("message").and_then(|v| v.as_str()).unwrap_or("").trim();
    if message.is_empty() {
        return Err("Missing required 'message' argument.".into());
    }
    let url = format!(
        "{}/api/v1/sendSessionMessage/{}?messageText={}",
        base.trim_end_matches('/'),
        digits,
        urlencoding::encode(message)
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let resp = client
        .post(&url)
        .bearer_auth(&key)
        .send()
        .await
        .map_err(|e| format!("WhatsApp request failed: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("WhatsApp gateway HTTP {status}: {}", text.chars().take(300).collect::<String>()));
    }
    Ok(json!({ "sent": true, "phone": digits, "provider_status": status.as_u16() }))
}

pub async fn send_sms(args: &Value) -> Result<Value, String> {
    let (Some(url), Some(key)) = (env_opt("SMS_GATEWAY_URL"), env_opt("SMS_API_KEY")) else {
        return Err("SMS sending is not configured. Set SMS_GATEWAY_URL, SMS_API_KEY and optional SMS_SENDER.".into());
    };
    let to = args.get("to").or_else(|| args.get("phone")).and_then(|v| v.as_str()).unwrap_or("").trim();
    let message = args.get("message").and_then(|v| v.as_str()).unwrap_or("").trim();
    if to.is_empty() || message.is_empty() {
        return Err("Provide 'to' and 'message' for SMS.".into());
    }
    let sender = args
        .get("sender")
        .and_then(|v| v.as_str())
        .map(String::from)
        .or_else(|| env_opt("SMS_SENDER"))
        .unwrap_or_else(|| "MAPIMS".into());
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let resp = client
        .post(&url)
        .bearer_auth(&key)
        .json(&json!({ "to": to, "message": message, "sender": sender }))
        .send()
        .await
        .map_err(|e| format!("SMS request failed: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("SMS gateway HTTP {status}: {}", text.chars().take(300).collect::<String>()));
    }
    Ok(json!({ "sent": true, "to": to, "sender": sender, "provider_status": status.as_u16() }))
}

pub async fn create_calendar_event(args: &Value) -> Result<Value, String> {
    let url = env_opt("CALENDAR_API_URL").or_else(|| env_opt("CALENDAR_WEBHOOK_URL"));
    let Some(url) = url else {
        return Err("Calendar integration is not configured. Set CALENDAR_API_URL (and optional CALENDAR_API_KEY).".into());
    };
    let title = args.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
    let start = args.get("start").or_else(|| args.get("start_time")).and_then(|v| v.as_str()).unwrap_or("").trim();
    if title.is_empty() || start.is_empty() {
        return Err("Provide 'title' and 'start' (ISO datetime).".into());
    }
    let end = args.get("end").or_else(|| args.get("end_time")).and_then(|v| v.as_str()).unwrap_or("").trim();
    let description = args.get("description").and_then(|v| v.as_str()).unwrap_or("").trim();
    let location = args.get("location").and_then(|v| v.as_str()).unwrap_or("").trim();
    let attendees = args.get("attendees").cloned().unwrap_or(Value::Null);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let mut req = client.post(&url).json(&json!({
        "title": title,
        "start": start,
        "end": end,
        "description": description,
        "location": location,
        "attendees": attendees
    }));
    if let Some(key) = env_opt("CALENDAR_API_KEY") {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.map_err(|e| format!("Calendar request failed: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Calendar API HTTP {status}: {}", text.chars().take(300).collect::<String>()));
    }
    Ok(json!({ "created": true, "title": title, "start": start, "end": end, "provider_status": status.as_u16() }))
}
