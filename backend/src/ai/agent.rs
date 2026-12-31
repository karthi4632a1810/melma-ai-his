use std::collections::HashSet;

use futures_util::future::join_all;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    ai::{
        knowledge::assemble_system_prompt,
        provider::ChatCompletionMessage,
        registry::select_openai_tools_for_query,
        tools::{execute_tool_with_state, human_status_label},
    },
    auth::AuthUser,
    db::write_audit_log,
    error::AppResult,
    AppState,
};

#[derive(Debug, Clone)]
pub struct AgentStreamEvent {
    pub event: &'static str,
    pub data: Value,
}

#[derive(Debug, Clone)]
pub struct AgentRunResult {
    pub conversation_id: Uuid,
    pub user_message_id: Uuid,
    pub assistant_message_id: Uuid,
    pub content: String,
    pub reasoning: Option<String>,
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    pub tool_trace: Vec<Value>,
    pub structured_cards: Vec<Value>,
    pub patient_context: Option<Value>,
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    pub tool_iterations: i32,
    pub latency_ms: i32,
    pub switched_from: Vec<String>,
    pub user_attachments: Vec<Value>,
}

fn call_fingerprint(name: &str, args: &str) -> String {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update(b":");
    h.update(args.trim().as_bytes());
    hex::encode(h.finalize())
}

pub async fn get_patient_context(pool: &sqlx::PgPool, conv_id: Uuid) -> Option<Value> {
    let row: Option<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as(
            "SELECT uhid, ip_no, patient_name, classification, department FROM ai_patient_context WHERE conversation_id = $1",
        )
        .bind(conv_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();

    row.map(|(uhid, ip_no, name, cls, dept)| {
        json!({ "uhid": uhid, "ip_no": ip_no, "patient_name": name, "classification": cls, "department": dept })
    })
}

async fn save_patient_context(
    pool: &sqlx::PgPool,
    conv_id: Uuid,
    user_id: Uuid,
    uhid: &str,
    ip_no: Option<&str>,
    name: &str,
    cls: &str,
    dept: &str,
) {
    let _ = sqlx::query(
        r#"
        INSERT INTO ai_patient_context (conversation_id, user_id, uhid, ip_no, patient_name, classification, department, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, NOW())
        ON CONFLICT (conversation_id) DO UPDATE
          SET uhid = EXCLUDED.uhid,
              ip_no = COALESCE(EXCLUDED.ip_no, ai_patient_context.ip_no),
              patient_name = EXCLUDED.patient_name,
              classification = EXCLUDED.classification,
              department = EXCLUDED.department,
              updated_at = NOW()
        "#,
    )
    .bind(conv_id)
    .bind(user_id)
    .bind(uhid)
    .bind(ip_no)
    .bind(name)
    .bind(cls)
    .bind(dept)
    .execute(pool)
    .await;
}

pub async fn run_agent(
    state: AppState,
    user: AuthUser,
    conversation_id: Uuid,
    user_message: String,
    attachment_ids: Vec<Uuid>,
    preferred_provider: Option<String>,
    tx: Option<mpsc::Sender<AgentStreamEvent>>,
) -> AppResult<AgentRunResult> {
    let start = std::time::Instant::now();

    let emit = |event: &'static str, data: Value| {
        let tx_clone = tx.clone();
        async move {
            if let Some(sender) = tx_clone {
                let _ = sender.send(AgentStreamEvent { event, data }).await;
            }
        }
    };

    emit("status", json!({ "label": "Understanding request", "step": "init" })).await;

    // 1. Load active patient context + recent conversation history.
    let mut active_ctx = get_patient_context(&state.db, conversation_id).await;
    let active_uhid: Option<String> = active_ctx
        .as_ref()
        .and_then(|c| c.get("uhid"))
        .and_then(|v| v.as_str())
        .map(String::from);

    let history: Vec<(String, String, Value)> = sqlx::query_as(
        r#"
        SELECT role, content, attachments
        FROM (
            SELECT role, content, attachments, created_at
            FROM ai_messages
            WHERE conversation_id = $1 AND role IN ('user', 'assistant') AND content <> ''
            ORDER BY created_at DESC
            LIMIT 12
        ) sub
        ORDER BY created_at ASC
        "#,
    )
    .bind(conversation_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    // 2. Load attached files for this turn (re-extracting corrupted PDF junk via pdftotext and
    //    running vision OCR lazily for images / scanned PDFs).
    let prev_ctx_uhid = active_uhid.clone();
    let prev_ctx_ip: Option<String> = active_ctx
        .as_ref()
        .and_then(|c| c.get("ip_no"))
        .and_then(|v| v.as_str())
        .map(String::from);
    let mut attached_meta: Vec<Value> = Vec::new();
    let mut attached_prompt_parts: Vec<String> = Vec::new();
    let mut attached_ids_loaded: Vec<Uuid> = Vec::new();
    let mut audio_transcripts: Vec<(String, String)> = Vec::new();
    let mut detected_notes: Vec<String> = Vec::new();
    let mut attached_differs_from_prev = false;
    let mut total_extracted_budget = 24_000usize;
    let has_attachments = !attachment_ids.is_empty();

    if has_attachments {
        emit("status", json!({ "label": "Reading attached files", "step": "attachments" })).await;
        let rows: Vec<(Uuid, String, String, String, i64, Option<String>, Option<String>)> =
            sqlx::query_as(
                r#"
                SELECT id, object_key, original_name, mime_type, size_bytes, extracted_kind, extracted_text
                FROM ai_attachments
                WHERE id = ANY($1) AND conversation_id = $2 AND user_id = $3
                ORDER BY created_at ASC
                "#,
            )
            .bind(&attachment_ids)
            .bind(conversation_id)
            .bind(user.id)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

        for (att_id, object_key, orig_name, mime_type, size_bytes, kind_opt, mut text_opt) in rows {
            let kind = kind_opt.unwrap_or_else(|| "file".to_string());
            let mut ocr_note: Option<String> = None;

            // Invalidate any stale/corrupted raw PDF syntax cached by older builds.
            if kind == "pdf" {
                if let Some(ref existing) = text_opt {
                    if crate::ai::integrations::looks_like_pdf_junk(existing) {
                        tracing::info!(attachment_id = %att_id, filename = %orig_name, "detected corrupted cached PDF text; re-extracting");
                        text_opt = None;
                    }
                }
            }

            if text_opt.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true)
                && matches!(kind.as_str(), "image" | "pdf" | "audio")
            {
                if let Ok(bytes) = state.storage.get_object(&object_key).await {
                    // For audio attachments, auto-transcribe via tinyasr (or configured STT fallback)
                    // and cache the transcript in Postgres so follow-up prompts work instantaneously.
                    if kind == "audio" {
                        emit("status", json!({ "label": "Transcribing audio with tinyasr", "step": "attachments" })).await;
                        let stt_res = tokio::time::timeout(
                            std::time::Duration::from_secs(90),
                            crate::ai::integrations::transcribe_audio(&state, &bytes, &orig_name, &mime_type, None, None),
                        )
                        .await;
                        match stt_res {
                            Ok(Ok(val)) => {
                                let transcript = val.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                                if !transcript.is_empty() {
                                    let _ = sqlx::query("UPDATE ai_attachments SET extracted_text = $2 WHERE id = $1")
                                        .bind(att_id)
                                        .bind(&transcript)
                                        .execute(&state.db)
                                        .await;
                                    text_opt = Some(transcript);
                                } else {
                                    ocr_note = Some("No speech was detected in the audio file.".into());
                                }
                            }
                            Ok(Err(e)) => {
                                ocr_note = Some(format!("Audio transcription failed: {e}"));
                            }
                            Err(_) => {
                                ocr_note = Some("Audio transcription timed out.".into());
                            }
                        }
                    } else {
                    // For PDFs, try fast exact UTF-8 `pdftotext` before calling vision OCR.
                    if kind == "pdf" {
                        if let Ok(pdf_txt) = crate::ai::integrations::extract_pdf_text(&bytes) {
                            if !pdf_txt.trim().is_empty()
                                && !crate::ai::integrations::looks_like_pdf_junk(&pdf_txt)
                            {
                                let _ = sqlx::query("UPDATE ai_attachments SET extracted_text = $2 WHERE id = $1")
                                    .bind(att_id)
                                    .bind(&pdf_txt)
                                    .execute(&state.db)
                                    .await;
                                text_opt = Some(pdf_txt);
                            }
                        }
                    }

                    // Fall back to vision OCR (images + scanned PDFs rendered via pdftoppm).
                    if text_opt.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true) {
                        let ocr_res = tokio::time::timeout(
                            std::time::Duration::from_secs(35),
                            crate::ai::integrations::ocr_document_via_vision(&state, &bytes, &mime_type, &orig_name),
                        )
                        .await;
                        match ocr_res {
                            Ok(Ok(extracted)) if !extracted.trim().is_empty() => {
                                let _ = sqlx::query("UPDATE ai_attachments SET extracted_text = $2 WHERE id = $1")
                                    .bind(att_id)
                                    .bind(&extracted)
                                    .execute(&state.db)
                                    .await;
                                text_opt = Some(extracted);
                            }
                            Ok(Ok(_)) => {
                                ocr_note = Some("No readable text was detected in the file.".into());
                            }
                            Ok(Err(e)) => {
                                ocr_note = Some(format!("Automatic OCR unavailable: {e}"));
                            }
                            Err(_) => {
                                ocr_note = Some("Automatic OCR timed out; file is saved for download.".into());
                            }
                        }
                    }
                    }
                }
            }

            let found_ids = crate::ai::integrations::extract_patient_identifiers_from_attachment(
                &orig_name,
                text_opt.as_deref(),
            );
            if crate::ai::integrations::attachment_differs_from_active_patient(
                &found_ids,
                prev_ctx_uhid.as_deref(),
                prev_ctx_ip.as_deref(),
            ) {
                attached_differs_from_prev = true;
            }
            if !found_ids.is_empty() {
                let mut parts = Vec::new();
                if !found_ids.patient_names.is_empty() {
                    parts.push(format!("patient name: {}", found_ids.patient_names.join(", ")));
                }
                if !found_ids.uhids.is_empty() {
                    parts.push(format!("UHID: {}", found_ids.uhids.join(", ")));
                }
                if !found_ids.ip_nos.is_empty() {
                    parts.push(format!("IP: {}", found_ids.ip_nos.join(", ")));
                }
                detected_notes.push(format!("`{orig_name}` -> {}", parts.join(" | ")));
            }

            let is_image = mime_type.starts_with("image/")
                && crate::storage::is_safe_inline_mime(&mime_type);
            let char_count = text_opt.as_ref().map(|s| s.chars().count()).unwrap_or(0);
            attached_meta.push(json!({
                "id": att_id,
                "original_name": orig_name,
                "mime_type": mime_type,
                "size_bytes": size_bytes,
                "download_url": format!("/api/v1/ai/attachments/{att_id}/download"),
                "is_image": is_image,
                "extracted_kind": kind,
                "char_count": char_count
            }));
            attached_ids_loaded.push(att_id);

            let mut block = format!(
                "- File: `{orig_name}` | type: `{mime_type}` | kind: `{kind}` | size: {size_bytes} bytes | attachment_id: `{att_id}`"
            );
            if !found_ids.is_empty() {
                let mut id_tags = Vec::new();
                if !found_ids.patient_names.is_empty() {
                    id_tags.push(format!("Name={}", found_ids.patient_names.join("/")));
                }
                if !found_ids.uhids.is_empty() {
                    id_tags.push(format!("UHID={}", found_ids.uhids.join("/")));
                }
                if !found_ids.ip_nos.is_empty() {
                    id_tags.push(format!("IP={}", found_ids.ip_nos.join("/")));
                }
                block.push_str(&format!("\n  Detected identifiers: {}", id_tags.join(", ")));
            }
            if let Some(txt) = text_opt.filter(|s| !s.trim().is_empty()) {
                if kind == "audio" {
                    audio_transcripts.push((orig_name.clone(), txt.trim().to_string()));
                }
                if total_extracted_budget > 0 {
                    let take = txt.chars().count().min(total_extracted_budget);
                    let snippet: String = txt.chars().take(take).collect();
                    let truncated_tag = if take < txt.chars().count() {
                        "\n[...truncated to fit prompt budget]"
                    } else {
                        ""
                    };
                    total_extracted_budget = total_extracted_budget.saturating_sub(take);
                    block.push_str(&format!("\nExtracted content:\n```\n{snippet}{truncated_tag}\n```"));
                } else {
                    block.push_str("\n(Content omitted due to prompt size limit; use file reading tools with attachment_id if needed.)");
                }
            } else if let Some(note) = ocr_note {
                block.push_str(&format!("\nNote: {note}"));
            } else if kind == "audio" || kind == "video" {
                block.push_str("\nNote: Use speech_to_text / video_transcribe with this attachment_id to transcribe it.");
            } else if kind == "legacy_office" {
                block.push_str("\nNote: Legacy binary Office format (.xls/.doc/.ppt) stored safely for download; ask user to export as .xlsx/.docx/.pptx for full table/text parsing.");
            } else {
                block.push_str("\nNote: File stored safely for download; no inline text preview was extracted.");
            }
            attached_prompt_parts.push(block);
        }
    }

    // 2b. Persist current user message and link attached files.
    let attachments_json = Value::Array(attached_meta.clone());
    let (user_message_id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO ai_messages (conversation_id, role, content, attachments) VALUES ($1, 'user', $2, $3) RETURNING id",
    )
    .bind(conversation_id)
    .bind(&user_message)
    .bind(&attachments_json)
    .fetch_one(&state.db)
    .await?;

    if !attached_ids_loaded.is_empty() {
        let _ = sqlx::query(
            "UPDATE ai_attachments SET message_id = $1 WHERE id = ANY($2) AND conversation_id = $3 AND user_id = $4",
        )
        .bind(user_message_id)
        .bind(&attached_ids_loaded)
        .bind(conversation_id)
        .bind(user.id)
        .execute(&state.db)
        .await;
    }

    // 3. Assemble system prompt with IST date, knowledge chunks, and active patient context.
    let mut system_prompt = assemble_system_prompt(
        &state.db,
        &state.config.system_prompt_path,
        &user_message,
    )
    .await;

    // Runtime session facts for identity/personalization answers (no secrets).
    let provider_chain: Vec<String> = state
        .config
        .ai_providers
        .iter()
        .map(|p| format!("{} ({})", p.name, p.model))
        .collect();
    let preferred_note = match preferred_provider.as_deref().filter(|s| !s.trim().is_empty() && *s != "auto") {
        Some(p) => format!("requested provider: {p}"),
        None => "provider selection: automatic failover in the order listed".to_string(),
    };
    system_prompt.push_str(&format!(
        "\n## Runtime Session\n- Signed-in staff account: {} | username: `{}` | role: {}\n- This is the chat login account, NOT a patient identity.\n- Configured AI providers in failover order: {}\n- Current turn {}; the exact provider and model used is recorded with each reply.\n",
        user.full_name,
        user.username,
        user.role.as_str(),
        if provider_chain.is_empty() { "not configured".to_string() } else { provider_chain.join(" -> ") },
        preferred_note,
    ));

    // If the user attached a new file in this turn, NEVER blindly reuse the previous turn's patient!
    if has_attachments {
        if let Some(ref ctx) = active_ctx {
            let prev_name = ctx.get("patient_name").and_then(|v| v.as_str()).unwrap_or("Unknown");
            let prev_uhid = ctx.get("uhid").and_then(|v| v.as_str()).unwrap_or("");
            let prev_ip = ctx.get("ip_no").and_then(|v| v.as_str()).unwrap_or("N/A");
            if attached_differs_from_prev {
                system_prompt.push_str(&format!(
                    "\n## Previous Turn Patient (OVERRIDDEN BY CURRENT TURN'S ATTACHED FILE)\n- Earlier in this chat you discussed: {prev_name} | UHID: `{prev_uhid}` | IP: `{prev_ip}`.\n- The file(s) attached in THIS turn reference a DIFFERENT patient. DO NOT use `{prev_uhid}` / `{prev_ip}` unless the user explicitly asks to compare or go back to {prev_name}.\n",
                ));
            } else {
                system_prompt.push_str(&format!(
                    "\n## Previous Turn Patient (check CURRENT turn's attached file FIRST)\n- Earlier in this chat you discussed: {prev_name} | UHID: `{prev_uhid}` | IP: `{prev_ip}`.\n- Because the user attached file(s) in THIS turn, read the attached file(s) FIRST and verify whether they belong to {prev_name} or a DIFFERENT patient before calling any patient/lab lookup tool.\n",
                ));
            }
        }
        let mut att_rules = String::from("\n## Current Turn Attached File — Priority Rules\n- The user attached file(s) in THIS turn. Any phrase like \"this patient\", \"this file\", \"this report\", \"find lab report\", or \"full details\" refers to the patient inside the CURRENT turn's attached file(s) — NOT a patient from an earlier turn.\n");
        if !detected_notes.is_empty() {
            att_rules.push_str("- Identifiers detected from the CURRENT turn's attached file(s):\n");
            for note in &detected_notes {
                att_rules.push_str(&format!("  - {note}\n"));
            }
            att_rules.push_str("- Always pass the UHID or IP number from the CURRENT turn's attached file explicitly to lookup tools (`find_patient`, `patient_details`, `get_lab_report`, `get_discharge_summary`). When switching from an earlier patient, briefly state the switch clearly (e.g. \"Switching to <New Patient> from your uploaded file\").\n");
        } else if audio_transcripts.is_empty() {
            att_rules.push_str("- If the attached file could NOT be read (no extracted text and OCR unavailable), DO NOT fall back to the earlier patient! Tell the user clearly that the file could not be parsed and ask them to confirm the patient's UHID or IP number.\n");
        }
        if !audio_transcripts.is_empty() {
            att_rules.push_str("- Audio transcript attached in THIS turn: the app automatically displays the exact verbatim `### Original Transcription` block above your reply. Do NOT refuse with \"I'm unable to interpret medical records\" — summarizing, translating, or cleaning up the user's own dictation is documentation support, NOT diagnosing a patient. Write a clear, structured summary (and translate Tamil phrases into English) preserving all spoken measurements/terms faithfully, gently noting obvious ASR phonetic spellings in brackets (e.g., `Presenta -> Placenta`) without inventing new findings.\n");
        }
        system_prompt.push_str(&att_rules);
    } else if let Some(ref ctx) = active_ctx {
        system_prompt.push_str(&format!(
            "\n## Active Patient Context in This Conversation\n- Selected Patient: {} | UHID: `{}` | IP: `{}` | Dept: `{}`\n- Use this UHID automatically when the user refers to \"this patient\", \"his\", \"her\", \"latest lab\", or \"compare last two\". Do not switch patients silently.\n",
            ctx.get("patient_name").and_then(|v| v.as_str()).unwrap_or("Unknown"),
            ctx.get("uhid").and_then(|v| v.as_str()).unwrap_or(""),
            ctx.get("ip_no").and_then(|v| v.as_str()).unwrap_or("N/A"),
            ctx.get("department").and_then(|v| v.as_str()).unwrap_or(""),
        ));
    }

    // Include a concise index of previously uploaded files in this conversation for follow-up questions.
    let prev_files: Vec<(Uuid, String, String, Option<String>)> = sqlx::query_as(
        r#"
        SELECT id, original_name, mime_type, extracted_kind
        FROM ai_attachments
        WHERE conversation_id = $1 AND user_id = $2
        ORDER BY created_at DESC
        LIMIT 12
        "#,
    )
    .bind(conversation_id)
    .bind(user.id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    if !prev_files.is_empty() {
        let mut listing = String::from("\n## Files Attached in This Conversation\n");
        for (fid, fname, fmime, fkind) in prev_files {
            listing.push_str(&format!(
                "- `{fname}` ({fmime}, kind: {}, attachment_id: `{fid}`)\n",
                fkind.as_deref().unwrap_or("file")
            ));
        }
        listing.push_str("Use these attachment_ids with read_xlsx, read_pptx, read_scanned_pdf, image_ocr, speech_to_text, or video_transcribe when needed.\n");
        system_prompt.push_str(&listing);
    }

    let llm_user_content = if attached_prompt_parts.is_empty() {
        user_message.clone()
    } else {
        format!(
            "{}\n\n[Attached Files — CURRENT TURN]\n{}",
            user_message,
            attached_prompt_parts.join("\n\n")
        )
    };

    let mut messages = vec![ChatCompletionMessage {
        role: "system".into(),
        content: Some(system_prompt),
        tool_calls: None,
        tool_call_id: None,
    }];
    for (role, content, hist_atts) in history {
        let enriched = if role == "user" {
            let names: Vec<String> = hist_atts
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| a.get("original_name").and_then(|v| v.as_str()).map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            if names.is_empty() {
                content
            } else {
                format!("{content}\n[Earlier turn attachment(s): {}]", names.join(", "))
            }
        } else {
            content
        };
        messages.push(ChatCompletionMessage {
            role,
            content: Some(enriched),
            tool_calls: None,
            tool_call_id: None,
        });
    }
    messages.push(ChatCompletionMessage {
        role: "user".into(),
        content: Some(llm_user_content),
        tool_calls: None,
        tool_call_id: None,
    });

    let max_iters = state.config.ai_max_tool_iterations.max(1).min(10);
    let tool_timeout = std::time::Duration::from_secs(state.config.ai_tool_timeout_secs.max(5));

    let mut seen_calls: HashSet<String> = HashSet::new();
    let mut discovered_extra: HashSet<String> = HashSet::new();
    let mut tool_trace: Vec<Value> = Vec::new();
    let mut structured_cards: Vec<Value> = Vec::new();
    let mut total_prompt_tokens = 0i32;
    let mut total_completion_tokens = 0i32;
    let mut last_provider_id = String::new();
    let mut last_provider_name = String::new();
    let mut last_model = String::new();
    let mut last_reasoning: Option<String> = None;
    let mut switched_from: Vec<String> = Vec::new();
    let mut phi_used = false;
    let mut final_content = String::new();
    let mut iterations = 0usize;

    let mut tool_fallback_uhid: Option<String> = if has_attachments {
        None
    } else {
        active_uhid.clone()
    };

    for iter in 0..max_iters {
        iterations = iter + 1;
        let tool_query = if has_attachments {
            format!("{user_message} attached file")
        } else {
            user_message.clone()
        };
        let tools = select_openai_tools_for_query(&tool_query, &discovered_extra);

        let turn = state
            .llm
            .complete(&messages, &tools, preferred_provider.as_deref())
            .await?;

        total_prompt_tokens += turn.prompt_tokens;
        total_completion_tokens += turn.completion_tokens;
        last_provider_id = turn.provider_id.clone();
        last_provider_name = turn.provider_name.clone();
        last_model = turn.model.clone();
        if turn.reasoning.is_some() {
            last_reasoning = turn.reasoning.clone();
        }
        if !turn.switched_from.is_empty() {
            switched_from = turn.switched_from.clone();
        }

        if turn.tool_calls.is_empty() {
            final_content = turn.content.unwrap_or_default();
            break;
        }

        messages.push(ChatCompletionMessage {
            role: "assistant".into(),
            content: turn.content.clone(),
            tool_calls: Some(turn.tool_calls.clone()),
            tool_call_id: None,
        });

        // Separate duplicate calls from executable calls, then run independent calls IN PARALLEL.
        let mut to_run = Vec::new();
        for tc in turn.tool_calls {
            let fp = call_fingerprint(&tc.function.name, &tc.function.arguments);
            if !seen_calls.insert(fp) {
                let dup_msg = json!({
                    "success": false,
                    "error": { "code": "DUPLICATE_TOOL_CALL", "message": "Already executed in this turn. Reuse previous result." }
                })
                .to_string();
                messages.push(ChatCompletionMessage {
                    role: "tool".into(),
                    content: Some(dup_msg),
                    tool_calls: None,
                    tool_call_id: Some(tc.id),
                });
                continue;
            }
            emit(
                "tool_start",
                json!({
                    "tool_call_id": tc.id,
                    "tool_name": tc.function.name,
                    "label": human_status_label(&tc.function.name)
                }),
            )
            .await;
            to_run.push(tc);
        }

        let turn_cards_snapshot = structured_cards.clone();
        let futs = to_run.iter().map(|tc| {
            let st = state.clone();
            let usr = user.clone();
            let uhid_ref = tool_fallback_uhid.clone();
            let tc_snap = turn_cards_snapshot.clone();
            let name = tc.function.name.clone();
            let args = tc.function.arguments.clone();
            async move {
                let t0 = std::time::Instant::now();
                let res = tokio::time::timeout(
                    tool_timeout,
                    execute_tool_with_state(&name, &args, &usr, &st, conversation_id, uhid_ref.as_deref(), &tc_snap),
                )
                .await;
                (res, t0.elapsed().as_millis() as i32)
            }
        });

        let outcomes = join_all(futs).await;

        for (tc, (exec_res, duration_ms)) in to_run.into_iter().zip(outcomes.into_iter()) {
            let label = human_status_label(&tc.function.name);
            let (status, llm_content, summary, ui_card, err_code, err_msg, accessed_phi, pat_ref, discovered, upd_ctx) =
                match exec_res {
                    Ok(out) => (
                        out.status, out.llm_content, out.result_summary, out.ui_card,
                        out.error_code, out.error_message, out.phi_accessed, out.patient_ref,
                        out.discovered_tools, out.updated_patient_context,
                    ),
                    Err(_) => (
                        "timeout",
                        json!({ "success": false, "error": { "code": "TOOL_TIMEOUT", "message": "Tool timed out." } }).to_string(),
                        json!({ "error": "timeout" }), None,
                        Some("TOOL_TIMEOUT".into()), Some("Tool execution timed out.".into()),
                        false, None, Vec::new(), None,
                    ),
                };

            if accessed_phi {
                phi_used = true;
            }
            for d_name in discovered {
                discovered_extra.insert(d_name);
            }
            if let Some((uhid, ip_no, pname, cls, dept)) = upd_ctx {
                save_patient_context(&state.db, conversation_id, user.id, &uhid, ip_no.as_deref(), &pname, &cls, &dept).await;
                tool_fallback_uhid = Some(uhid.clone());
                active_ctx = Some(json!({ "uhid": uhid, "ip_no": ip_no, "patient_name": pname, "classification": cls, "department": dept }));
                emit("patient_context", active_ctx.clone().unwrap()).await;
            }

            let safe_args: Value = serde_json::from_str(&tc.function.arguments).unwrap_or(json!({}));
            let _ = sqlx::query(
                r#"
                INSERT INTO ai_tool_calls
                  (conversation_id, user_id, tool_call_id, tool_name, arguments_json, result_summary, status, error_code, error_message, duration_ms)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                "#,
            )
            .bind(conversation_id)
            .bind(user.id)
            .bind(&tc.id)
            .bind(&tc.function.name)
            .bind(&safe_args)
            .bind(&summary)
            .bind(status)
            .bind(err_code.as_deref())
            .bind(err_msg.as_deref())
            .bind(duration_ms)
            .execute(&state.db)
            .await;

            write_audit_log(
                &state.db,
                Some(user.id),
                Some(user.role.as_str()),
                &format!("ai_tool.{}", tc.function.name),
                "his_tool",
                Some(&tc.id),
                pat_ref.as_deref(),
                accessed_phi,
                if status == "ok" { "success" } else if status == "denied" { "denied" } else { "error" },
                json!({ "status": status, "duration_ms": duration_ms }),
            )
            .await;

            let trace_entry = json!({
                "tool_call_id": tc.id,
                "tool_name": tc.function.name,
                "label": label,
                "status": status,
                "duration_ms": duration_ms,
                "summary": summary
            });
            tool_trace.push(trace_entry.clone());

            let mut tool_payload = llm_content;
            if let Some(mut card) = ui_card {
                let result_num = structured_cards.len() + 1;
                if let Some(obj) = card.as_object_mut() {
                    obj.insert("resultNumber".into(), json!(result_num));
                }
                structured_cards.push(card.clone());
                emit("card", card).await;
                if let Ok(mut v) = serde_json::from_str::<Value>(&tool_payload) {
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("resultNumber".into(), json!(result_num));
                    }
                    tool_payload = v.to_string();
                }
            }

            emit("tool_end", trace_entry).await;

            messages.push(ChatCompletionMessage {
                role: "tool".into(),
                content: Some(tool_payload),
                tool_calls: None,
                tool_call_id: Some(tc.id),
            });
        }
    }

    if final_content.is_empty() {
        final_content = "I reached the maximum tool steps without receiving a final response. Please narrow your question by specifying a UHID or date range.".into();
    }
    final_content = sanitize_user_facing_text(&final_content);

    final_content = ensure_original_transcript_block(&final_content, &audio_transcripts);
    let latency_ms = start.elapsed().as_millis() as i32;
    let cards_val = Value::Array(structured_cards.clone());

    let (assistant_message_id,): (Uuid,) = sqlx::query_as(
        r#"
        INSERT INTO ai_messages
          (conversation_id, role, content, reasoning, structured_cards, provider_id, model_name, prompt_tokens, completion_tokens, latency_ms, contains_phi)
        VALUES ($1, 'assistant', $2, $3, $4, $5, $6, $7, $8, $9, $10)
        RETURNING id
        "#,
    )
    .bind(conversation_id)
    .bind(&final_content)
    .bind(last_reasoning.as_deref())
    .bind(&cards_val)
    .bind(&last_provider_id)
    .bind(&last_model)
    .bind(total_prompt_tokens)
    .bind(total_completion_tokens)
    .bind(latency_ms)
    .bind(phi_used)
    .fetch_one(&state.db)
    .await?;

    let _ = sqlx::query("UPDATE ai_conversations SET updated_at = NOW(), provider_id = $2, model_name = $3 WHERE id = $1")
        .bind(conversation_id)
        .bind(&last_provider_id)
        .bind(&last_model)
        .execute(&state.db)
        .await;

    let _ = sqlx::query(
        r#"
        INSERT INTO ai_usage_logs
          (user_id, conversation_id, provider_id, model_name, prompt_tokens, completion_tokens, total_tokens, tool_iterations, latency_ms, status, switched_from)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'ok', $10)
        "#,
    )
    .bind(user.id)
    .bind(conversation_id)
    .bind(&last_provider_id)
    .bind(&last_model)
    .bind(total_prompt_tokens)
    .bind(total_completion_tokens)
    .bind(total_prompt_tokens + total_completion_tokens)
    .bind(iterations as i32)
    .bind(latency_ms)
    .bind(&switched_from)
    .execute(&state.db)
    .await;

    Ok(AgentRunResult {
        conversation_id,
        user_message_id,
        assistant_message_id,
        content: final_content,
        reasoning: last_reasoning,
        provider_id: last_provider_id,
        provider_name: last_provider_name,
        model: last_model,
        tool_trace,
        structured_cards,
        patient_context: active_ctx,
        prompt_tokens: total_prompt_tokens,
        completion_tokens: total_completion_tokens,
        tool_iterations: iterations as i32,
        latency_ms,
        switched_from,
        user_attachments: attached_meta,
    })
}

/// Remove internal tool/function names and raw execution notes from user-facing answers
/// without clobbering unrelated backticked snake_case identifiers.
pub(crate) fn sanitize_user_facing_text(content: &str) -> String {
    let filtered: Vec<&str> = content
        .lines()
        .filter(|l| !l.contains("[Executed tool") && !l.contains("[Tool result data for call"))
        .collect();
    let mut text = filtered.join("\n");

    let mut names: Vec<String> = crate::ai::registry::all_tool_specs()
        .into_iter()
        .map(|s| s.tool_name)
        .collect();
    names.sort_by(|a, b| b.len().cmp(&a.len()));
    for n in names {
        if n.is_empty() || !text.contains(&n) {
            continue;
        }
        text = text.replace(&format!("`{n}`"), "the hospital records");
        let pattern = format!(r"\b{}\b", regex::escape(&n));
        if let Ok(re) = regex::Regex::new(&pattern) {
            text = re.replace_all(&text, "the hospital records").into_owned();
        }
    }

    // Translate raw HRMS/table/column identifiers into plain staff language.
    let replacements: &[(&str, &str)] = &[
        ("bSuperUserQB", "QueryBuilder superuser flag"),
        ("bSuperUser", "superuser flag"),
        ("bResign_Flag", "resignation flag"),
        ("iHR_Emp_id", "HR link"),
        ("iComp_User_Id", "target user id"),
        ("iLogin_User_id", "login user id"),
        ("iUpdate_User_Id", "last updated by"),
        ("dUpdate_Date", "last updated date"),
        ("dLogin_Time", "login time"),
        ("cSession_Id", "session token"),
        ("cLogin", "login name"),
        ("bActive", "active status"),
        ("Mast_Log_User", "the login log"),
        ("Mast_Users_PassLog", "password history"),
        ("Mast_Users", "user accounts"),
        ("Mast_Employee", "employee records"),
        ("Mast_Doctor", "doctor records"),
        ("Mast_Role", "role records"),
        ("Emp_DutyRoster_Day", "HR duty roster records"),
        ("Emp_Leave", "HR leave records"),
        ("MIS_Category_Datewise_Entry", "category-entry records"),
        ("KMCH_HR", "HR records"),
        ("kmch_frontoffice", "hospital records"),
    ];
    for (from, to) in replacements {
        if !text.contains(from) {
            continue;
        }
        let pattern = format!(r"\b{}\b", regex::escape(from));
        if let Ok(re) = regex::Regex::new(&pattern) {
            text = re.replace_all(&text, *to).into_owned();
        }
    }
    if let Ok(re) = regex::Regex::new(r"\b(Mast|Emp|KMCH|kmch)_[A-Za-z0-9_]+\b") {
        text = re.replace_all(&text, "hospital records").into_owned();
    }

    let out = text.trim().to_string();
    if out.is_empty() {
        "I checked the hospital records, but I could not prepare a summary. Please ask again with the patient name/UHID or the specific detail you need.".to_string()
    } else {
        out
    }
}

/// Deterministically prepend the verbatim audio transcript(s) whenever an audio attachment was
/// processed in the current turn and the model omitted or summarized away the raw transcript.
pub(crate) fn ensure_original_transcript_block(
    content: &str,
    audio_transcripts: &[(String, String)],
) -> String {
    if audio_transcripts.is_empty() {
        return content.to_string();
    }
    let norm = |s: &str| -> String {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let content_norm = norm(content);
    let missing: Vec<&(String, String)> = audio_transcripts
        .iter()
        .filter(|(_, transcript)| {
            let t_norm = norm(transcript);
            if t_norm.is_empty() {
                return false;
            }
            let total_chars = t_norm.chars().count();
            if total_chars <= 80 {
                !content_norm.contains(&t_norm)
            } else {
                let head: String = t_norm.chars().take(40).collect();
                let tail: String = t_norm.chars().skip(total_chars - 40).collect();
                !(content_norm.contains(&head) && content_norm.contains(&tail))
            }
        })
        .collect();

    if missing.is_empty() {
        return content.to_string();
    }

    let mut sections: Vec<String> = Vec::new();
    for (name, transcript) in missing {
        let quoted = transcript
            .lines()
            .map(|l| {
                if l.trim().is_empty() {
                    ">".to_string()
                } else {
                    format!("> {l}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!("**`{name}`**\n{quoted}"));
    }

    let trimmed = content.trim();
    let header_block = format!("### Original Transcription\n\n{}", sections.join("\n\n"));
    if trimmed.is_empty() {
        header_block
    } else if trimmed.starts_with('#') || trimmed.starts_with("**") {
        format!("{header_block}\n\n---\n\n{trimmed}")
    } else {
        format!("{header_block}\n\n---\n\n### Summary\n{trimmed}")
    }
}
