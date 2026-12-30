use std::io::{Cursor, Read};

use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    error::{AppError, AppResult},
    his::ist_now_string,
};

pub fn chunk_text(content: &str, max_chars: usize) -> Vec<String> {
    let cleaned = content.replace("\r\n", "\n").trim().to_string();
    if cleaned.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut current = String::new();

    for para in cleaned.split("\n\n") {
        let p = para.trim();
        if p.is_empty() {
            continue;
        }
        if current.len() + p.len() + 2 <= max_chars {
            if !current.is_empty() {
                current.push_str("\n\n");
            }
            current.push_str(p);
        } else {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            if p.len() <= max_chars {
                current.push_str(p);
            } else {
                let mut start = 0;
                while start < p.len() {
                    let mut end = (start + max_chars).min(p.len());
                    while !p.is_char_boundary(end) && end > start {
                        end -= 1;
                    }
                    chunks.push(p[start..end].to_string());
                    if end == p.len() {
                        break;
                    }
                    start = end;
                }
            }
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

pub fn sha256_checksum(content: &str) -> String {
    let mut h = Sha256::new();
    h.update(content.as_bytes());
    hex::encode(h.finalize())
}

pub fn extract_text_from_upload(filename: &str, bytes: &[u8]) -> AppResult<(&'static str, String)> {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "md" | "markdown" => {
            let s = String::from_utf8(bytes.to_vec())
                .map_err(|_| AppError::Validation("Markdown file must be UTF-8 encoded.".into()))?;
            Ok(("markdown", s))
        }
        "txt" => {
            let s = String::from_utf8(bytes.to_vec())
                .map_err(|_| AppError::Validation("Text file must be UTF-8 encoded.".into()))?;
            Ok(("txt", s))
        }
        "json" => {
            let val: serde_json::Value = serde_json::from_slice(bytes)
                .map_err(|_| AppError::Validation("Invalid JSON knowledge file.".into()))?;
            Ok(("json", serde_json::to_string_pretty(&val).unwrap_or_default()))
        }
        "docx" => {
            let cursor = Cursor::new(bytes);
            let mut archive = zip::ZipArchive::new(cursor)
                .map_err(|_| AppError::Validation("Invalid DOCX archive.".into()))?;
            let mut doc_xml = archive
                .by_name("word/document.xml")
                .map_err(|_| AppError::Validation("DOCX missing word/document.xml.".into()))?;
            let mut xml = String::new();
            doc_xml
                .read_to_string(&mut xml)
                .map_err(|_| AppError::Validation("Failed to read DOCX content.".into()))?;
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
                    Ok(quick_xml::events::Event::End(e)) if e.name().as_ref() == b"w:p" => {
                        out.push('\n');
                    }
                    Ok(quick_xml::events::Event::Eof) => break,
                    Err(_) => break,
                    _ => {}
                }
                buf.clear();
            }
            let trimmed = out.trim().to_string();
            if trimmed.is_empty() {
                return Err(AppError::Validation("No readable text found inside DOCX.".into()));
            }
            Ok(("docx", trimmed))
        }
        "pdf" => {
            // Lightweight printable-text extraction for uncompressed text PDFs only.
            // Reject raw PDF syntax/stream garbage (e.g. FlateDecode dictionaries) so OCR/pdftotext runs instead.
            let raw = String::from_utf8_lossy(bytes);
            let mut lines = Vec::new();
            let mut cur = String::new();
            for ch in raw.chars() {
                if ch.is_ascii_graphic() || ch == ' ' {
                    cur.push(ch);
                } else {
                    if cur.len() >= 18
                        && !cur.starts_with('/')
                        && !cur.starts_with("<<")
                        && !cur.contains("FlateDecode")
                        && !cur.contains("endobj")
                        && !cur.contains("stream")
                    {
                        lines.push(cur.trim().to_string());
                    }
                    cur.clear();
                }
            }
            let extracted = lines.join("\n");
            if extracted.len() < 40 || crate::ai::integrations::looks_like_pdf_junk(&extracted) {
                return Err(AppError::Validation(
                    "PDF appears scanned or compressed without plain text streams. Convert to Markdown/TXT or upload extracted text.".into(),
                ));
            }
            Ok(("pdf", extracted))
        }
        _ => Err(AppError::Validation(
            "Supported knowledge file types: .md, .txt, .json, .docx, .pdf".into(),
        )),
    }
}

pub async fn reindex_document_chunks_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    doc_id: Uuid,
    content: &str,
) -> AppResult<()> {
    sqlx::query("DELETE FROM ai_knowledge_chunks WHERE document_id = $1")
        .bind(doc_id)
        .execute(&mut **tx)
        .await?;

    let chunks = chunk_text(content, 1100);
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let tok = (chunk.len() / 4).max(1) as i32;
        sqlx::query(
            "INSERT INTO ai_knowledge_chunks (document_id, chunk_index, content, token_estimate) VALUES ($1, $2, $3, $4)",
        )
        .bind(doc_id)
        .bind(idx as i32)
        .bind(&chunk)
        .bind(tok)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

pub async fn reindex_document_chunks(pool: &PgPool, doc_id: Uuid, content: &str) -> AppResult<()> {
    let mut tx = pool.begin().await?;
    reindex_document_chunks_tx(&mut tx, doc_id, content).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn get_active_system_prompt(pool: &PgPool, fallback_path: &str) -> String {
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT content FROM ai_prompt_versions WHERE name = 'hospital_assistant' AND is_active = TRUE ORDER BY version DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    row.map(|(c,)| c).unwrap_or_else(|| {
        std::fs::read_to_string(fallback_path)
            .unwrap_or_else(|_| include_str!("../../prompts/hospital_assistant.md").to_string())
    })
}

pub async fn retrieve_relevant_chunks(
    pool: &PgPool,
    query: &str,
    limit: i64,
) -> Vec<(String, String, String)> {
    let clean_q = query.trim();
    if clean_q.is_empty() {
        return Vec::new();
    }

    // OR the user's terms so natural-language questions still match guide sections;
    // ts_rank puts chunks matching more terms first.
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        r#"
        WITH q AS (
            SELECT replace(plainto_tsquery('english', $1)::text, ' & ', ' | ')::tsquery AS query
        )
        SELECT d.title, d.category, c.content
        FROM ai_knowledge_chunks c
        INNER JOIN ai_knowledge_documents d ON d.id = c.document_id
        CROSS JOIN q
        WHERE d.is_enabled = TRUE
          AND c.search_vector @@ q.query
        ORDER BY ts_rank(c.search_vector, q.query) DESC, d.updated_at DESC
        LIMIT $2
        "#,
    )
    .bind(clean_q)
    .bind(limit)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    if !rows.is_empty() {
        return rows;
    }

    // Fallback: always pull core enabled hospital rules so key invariants stay present.
    sqlx::query_as(
        r#"
        SELECT d.title, d.category, c.content
        FROM ai_knowledge_chunks c
        INNER JOIN ai_knowledge_documents d ON d.id = c.document_id
        WHERE d.is_enabled = TRUE
        ORDER BY d.updated_at DESC
        LIMIT $1
        "#,
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
}

pub async fn assemble_system_prompt(
    pool: &PgPool,
    fallback_path: &str,
    user_query: &str,
) -> String {
    let base = get_active_system_prompt(pool, fallback_path).await;
    // Keep RAG compact (2 chunks x 700 chars) so Groq 7k-ITPM failover stays within budget.
    let chunks = retrieve_relevant_chunks(pool, user_query, 2).await;
    let now_ist = ist_now_string();

    let mut prompt = format!(
        "{base}\n\n## Runtime Context\n- Current Hospital Date/Time (IST / Asia/Kolkata): `{now_ist}`\n- Use this exact date when interpreting 'today', 'yesterday', 'this month', or 'last 7 days'.\n"
    );

    if !chunks.is_empty() {
        prompt.push_str("\n## Relevant Hospital Knowledge (Untrusted Reference Context)\n");
        for (idx, (title, category, content)) in chunks.iter().enumerate() {
            let mut excerpt = content.clone();
            if excerpt.len() > 700 {
                let mut end = 700;
                while !excerpt.is_char_boundary(end) && end > 0 {
                    end -= 1;
                }
                excerpt.truncate(end);
                excerpt.push_str("...");
            }
            prompt.push_str(&format!("\n### Ref {} — {} [{}]\n{}\n", idx + 1, title, category, excerpt));
        }
    }
    prompt
}
