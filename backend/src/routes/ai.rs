use std::convert::Infallible;

use axum::{
    extract::{Multipart, Path, Query, State},
    http::{header, HeaderMap},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    ai::{
        agent::{run_agent, AgentStreamEvent},
        integrations::{build_attachment_preview_json, extract_attachment_content},
    },
    auth::AuthUser,
    db::{extract_client_meta, write_audit_log_ctx},
    error::{ApiEnvelope, AppError, AppResult},
    storage::{is_safe_inline_mime, safe_download_headers, validate_chat_attachment},
    AppState,
};

#[derive(Debug, Deserialize)]
pub struct AiChatRequest {
    pub message: String,
    pub conversation_id: Option<Uuid>,
    pub provider: Option<String>,
    pub stream: Option<bool>,
    pub edit_last_turn: Option<bool>,
    pub edit_last_message_id: Option<Uuid>,
    pub attachment_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Deserialize)]
pub struct AttachmentDownloadQuery {
    pub download: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    pub conversation_id: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
pub struct FeedbackRequest {
    pub conversation_id: Option<Uuid>,
    pub message_id: Uuid,
    pub rating: i16,
    pub comment: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/ai/providers", get(list_providers))
        .route("/api/v1/ai/attachments", post(upload_ai_attachment))
        .route("/api/v1/ai/attachments/:id", delete(delete_ai_attachment))
        .route("/api/v1/ai/attachments/:id/download", get(download_ai_attachment))
        .route("/api/v1/ai/attachments/:id/preview", get(preview_ai_attachment))
        .route("/api/v1/chat/completions", post(chat_completions))
        .route("/api/v1/chat/history", get(chat_history))
        .route("/api/v1/chat/history/:id", delete(delete_history))
        .route("/api/v1/ai/feedback", post(submit_feedback))
}

async fn upload_ai_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    mut multipart: Multipart,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    state.storage.ensure_bucket().await;

    let mut conv_id_opt: Option<Uuid> = None;
    let mut uploaded: Option<(String, String, Vec<u8>)> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| AppError::BadRequest("Invalid multipart upload.".into()))?
    {
        match field.name() {
            Some("conversation_id") => {
                if let Ok(txt) = field.text().await {
                    let trimmed = txt.trim();
                    if !trimmed.is_empty() {
                        conv_id_opt = Some(
                            Uuid::parse_str(trimmed)
                                .map_err(|_| AppError::Validation("Invalid conversation_id.".into()))?,
                        );
                    }
                }
            }
            Some("file") => {
                let filename = field.file_name().unwrap_or("attachment.bin").to_string();
                let mime = field
                    .content_type()
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|_| AppError::BadRequest("Could not read uploaded bytes.".into()))?;
                uploaded = Some((filename, mime, bytes.to_vec()));
            }
            _ => continue,
        }
    }

    let Some((raw_name, raw_mime, bytes)) = uploaded else {
        return Err(AppError::Validation("No file field provided.".into()));
    };

    let (safe_name, final_mime) =
        validate_chat_attachment(&raw_name, &raw_mime, &bytes, state.config.max_upload_bytes)?;
    let conv_id = resolve_or_create_ai_conv(&state, &user, conv_id_opt, &format!("File: {safe_name}")).await?;

    let (extracted_kind, extracted_text) = extract_attachment_content(&safe_name, &final_mime, &bytes);
    let object_key = format!("ai/{conv_id}/{}-{safe_name}", Uuid::new_v4());
    let sha = state.storage.put_object(&object_key, &bytes, &final_mime).await?;

    let (att_id,): (Uuid,) = sqlx::query_as(
        r#"
        INSERT INTO ai_attachments
          (conversation_id, user_id, object_key, original_name, mime_type, size_bytes, sha256_hex, extracted_kind, extracted_text)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
        RETURNING id
        "#,
    )
    .bind(conv_id)
    .bind(user.id)
    .bind(&object_key)
    .bind(&safe_name)
    .bind(&final_mime)
    .bind(bytes.len() as i64)
    .bind(&sha)
    .bind(&extracted_kind)
    .bind(extracted_text.as_deref())
    .fetch_one(&state.db)
    .await?;

    let is_image = final_mime.starts_with("image/") && is_safe_inline_mime(&final_mime);
    let char_count = extracted_text.as_ref().map(|s| s.chars().count()).unwrap_or(0);

    Ok(ApiEnvelope::ok(json!({
        "id": att_id,
        "conversation_id": conv_id,
        "original_name": safe_name,
        "mime_type": final_mime,
        "size_bytes": bytes.len(),
        "sha256": sha,
        "is_image": is_image,
        "extracted_kind": extracted_kind,
        "char_count": char_count,
        "download_url": format!("/api/v1/ai/attachments/{att_id}/download")
    })))
}

async fn download_ai_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(att_id): Path<Uuid>,
    Query(q): Query<AttachmentDownloadQuery>,
) -> AppResult<Response> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT object_key, original_name, mime_type FROM ai_attachments WHERE id = $1 AND user_id = $2",
    )
    .bind(att_id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await?;

    let Some((object_key, orig_name, mime_type)) = row else {
        return Err(AppError::NotFound("Attachment not found.".into()));
    };
    let bytes = state.storage.get_object(&object_key).await?;
    let force_download = matches!(q.download.as_deref(), Some("1" | "true" | "yes"));
    let mut headers = HeaderMap::new();
    for (k, v) in safe_download_headers(&orig_name, &mime_type) {
        let final_v = if force_download && k == header::CONTENT_DISPOSITION {
            v.replacen("inline;", "attachment;", 1)
        } else {
            v
        };
        if let Ok(hv) = axum::http::HeaderValue::from_str(&final_v) {
            headers.insert(k, hv);
        }
    }
    Ok((headers, bytes).into_response())
}

async fn preview_ai_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(att_id): Path<Uuid>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let row: Option<(String, String, String, i64, Option<String>)> = sqlx::query_as(
        "SELECT object_key, original_name, mime_type, size_bytes, sha256_hex FROM ai_attachments WHERE id = $1 AND user_id = $2",
    )
    .bind(att_id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await?;

    let Some((object_key, orig_name, mime_type, size_bytes, sha)) = row else {
        return Err(AppError::NotFound("Attachment not found.".into()));
    };
    let bytes = state.storage.get_object(&object_key).await?;
    let mut payload = build_attachment_preview_json(&orig_name, &mime_type, size_bytes, sha.as_deref(), &bytes);
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("id".into(), json!(att_id));
        obj.insert("download_url".into(), json!(format!("/api/v1/ai/attachments/{att_id}/download")));
    }
    Ok(ApiEnvelope::ok(payload))
}

async fn delete_ai_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(att_id): Path<Uuid>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let row: Option<(String,)> = sqlx::query_as(
        "DELETE FROM ai_attachments WHERE id = $1 AND user_id = $2 RETURNING object_key",
    )
    .bind(att_id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await?;

    let Some((object_key,)) = row else {
        return Err(AppError::NotFound("Attachment not found.".into()));
    };
    state.storage.delete_object(&object_key).await;
    Ok(ApiEnvelope::ok(json!({ "deleted": true, "id": att_id })))
}

async fn list_providers(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    Ok(ApiEnvelope::ok(json!({
        "local_only_mode": state.config.ai_local_only_mode,
        "providers": state.llm.list_public_providers()
    })))
}

async fn resolve_or_create_ai_conv(
    state: &AppState,
    user: &AuthUser,
    conv_id_opt: Option<Uuid>,
    first_msg: &str,
) -> AppResult<Uuid> {
    if let Some(cid) = conv_id_opt {
        let owns: Option<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM ai_conversations WHERE id = $1 AND user_id = $2",
        )
        .bind(cid)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await?;
        if owns.is_none() {
            return Err(AppError::NotFound("AI conversation not found.".into()));
        }
        return Ok(cid);
    }
    let clean_title: String = first_msg
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(56)
        .collect();
    let title = if clean_title.is_empty() {
        "New hospital inquiry".to_string()
    } else {
        clean_title
    };
    let expires = chrono::Utc::now() + chrono::Duration::days(state.config.ai_phi_retention_days.max(1));
    let (id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO ai_conversations (user_id, title, retention_expires_at) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(user.id)
    .bind(&title)
    .bind(expires)
    .fetch_one(&state.db)
    .await?;
    Ok(id)
}

/// Atomically removes the last user message and its associated assistant reply, tool calls,
/// feedback (via FK cascade), and any patient context created/updated during that turn.
/// Enforces strictly that only the latest user message may be edited (`409 Conflict` otherwise).
async fn truncate_last_turn(
    pool: &sqlx::PgPool,
    conv_id: Uuid,
    user_id: Uuid,
    expected_msg_id: Option<Uuid>,
    new_message: &str,
) -> AppResult<bool> {
    let mut tx = pool.begin().await?;
    let owns: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM ai_conversations WHERE id = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(conv_id)
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    if owns.is_none() {
        return Err(AppError::NotFound("AI conversation not found.".into()));
    }

    let last_user: Option<(Uuid, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        r#"
        SELECT id, created_at
        FROM ai_messages
        WHERE conversation_id = $1 AND role = 'user'
        ORDER BY created_at DESC, id DESC
        LIMIT 1
        "#,
    )
    .bind(conv_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((last_user_id, last_user_at)) = last_user else {
        return Err(AppError::NotFound("No previous user message to edit.".into()));
    };
    if let Some(eid) = expected_msg_id {
        if eid != last_user_id {
            return Err(AppError::Conflict(
                "Only the last user message can be edited.".into(),
            ));
        }
    }

    let (earlier_users,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM ai_messages WHERE conversation_id = $1 AND role = 'user' AND id <> $2 AND created_at <= $3",
    )
    .bind(conv_id)
    .bind(last_user_id)
    .bind(last_user_at)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query("DELETE FROM ai_tool_calls WHERE conversation_id = $1 AND created_at >= $2")
        .bind(conv_id)
        .bind(last_user_at)
        .execute(&mut *tx)
        .await?;

    sqlx::query(
        r#"
        DELETE FROM ai_messages
        WHERE conversation_id = $1
          AND (created_at > $2 OR id = $3 OR (created_at = $2 AND role <> 'user'))
        "#,
    )
    .bind(conv_id)
    .bind(last_user_at)
    .bind(last_user_id)
    .execute(&mut *tx)
    .await?;

    let ctx_res = sqlx::query(
        "DELETE FROM ai_patient_context WHERE conversation_id = $1 AND updated_at >= $2",
    )
    .bind(conv_id)
    .bind(last_user_at)
    .execute(&mut *tx)
    .await?;
    let cleared_patient_ctx = ctx_res.rows_affected() > 0;

    if earlier_users == 0 {
        let clean_title: String = new_message
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(56)
            .collect();
        let title = if clean_title.is_empty() {
            "New hospital inquiry".to_string()
        } else {
            clean_title
        };
        sqlx::query("UPDATE ai_conversations SET title = $2, updated_at = NOW() WHERE id = $1")
            .bind(conv_id)
            .bind(&title)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("UPDATE ai_conversations SET updated_at = NOW() WHERE id = $1")
            .bind(conv_id)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(cleared_patient_ctx)
}

async fn chat_completions(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Json(req): Json<AiChatRequest>,
) -> AppResult<Response> {
    let (ip, ua) = extract_client_meta(&headers);
    let attachment_ids = req.attachment_ids.unwrap_or_default();
    let raw_message = req.message.trim().to_string();
    let message = if raw_message.is_empty() && !attachment_ids.is_empty() {
        "Please review and summarize the attached file(s).".to_string()
    } else {
        raw_message
    };
    if message.is_empty() || message.len() > 16000 {
        return Err(AppError::Validation("Message must be between 1 and 16000 characters.".into()));
    }
    let is_edit = req.edit_last_turn.unwrap_or(false) || req.edit_last_message_id.is_some();
    let (conv_id, cleared_patient_ctx) = if is_edit {
        let Some(cid) = req.conversation_id else {
            return Err(AppError::Validation(
                "conversation_id is required to edit the last message.".into(),
            ));
        };
        let cleared = truncate_last_turn(
            &state.db,
            cid,
            user.id,
            req.edit_last_message_id,
            &message,
        )
        .await?;
        write_audit_log_ctx(
            &state.db, Some(user.id), Some(user.role.as_str()), "ai.edit_last_turn", "ai_conversation",
            Some(&cid.to_string()), None, false, "success",
            json!({ "cleared_patient_context": cleared }),
            ip.as_deref(), ua.as_deref(),
        )
        .await;
        (cid, cleared)
    } else {
        (resolve_or_create_ai_conv(&state, &user, req.conversation_id, &message).await?, false)
    };
    let wants_stream = req.stream.unwrap_or(false);

    if !wants_stream {
        let res = run_agent(state.clone(), user.clone(), conv_id, message, attachment_ids, req.provider, None).await?;
        write_audit_log_ctx(
            &state.db, Some(user.id), Some(user.role.as_str()), "ai.chat", "ai_conversation",
            Some(&conv_id.to_string()), None, false, "success",
            json!({ "provider_id": res.provider_id, "tool_iterations": res.tool_iterations, "latency_ms": res.latency_ms, "stream": false, "edited": is_edit }),
            ip.as_deref(), ua.as_deref(),
        )
        .await;
        return Ok(ApiEnvelope::ok(json!({
            "conversation_id": res.conversation_id,
            "user_message_id": res.user_message_id,
            "user_attachments": res.user_attachments,
            "message_id": res.assistant_message_id,
            "content": res.content,
            "reasoning": res.reasoning,
            "provider_id": res.provider_id,
            "provider_name": res.provider_name,
            "model": res.model,
            "tool_trace": res.tool_trace,
            "structured_cards": res.structured_cards,
            "patient_context": res.patient_context,
            "cleared_patient_context": cleared_patient_ctx,
            "usage": {
                "prompt_tokens": res.prompt_tokens,
                "completion_tokens": res.completion_tokens,
                "tool_iterations": res.tool_iterations,
                "latency_ms": res.latency_ms
            },
            "switched_from": res.switched_from
        }))
        .into_response());
    }

    let (tx, mut rx) = mpsc::channel::<AgentStreamEvent>(64);
    let state_clone = state.clone();
    let user_clone = user.clone();
    let provider_clone = req.provider.clone();

    tokio::spawn(async move {
        let _ = tx
            .send(AgentStreamEvent {
                event: "conversation",
                data: json!({ "conversation_id": conv_id }),
            })
            .await;
        if cleared_patient_ctx {
            let _ = tx
                .send(AgentStreamEvent {
                    event: "patient_context",
                    data: Value::Null,
                })
                .await;
        }

        let audit_db = state_clone.db.clone();
        let audit_uid = user_clone.id;
        let audit_role = user_clone.role.as_str().to_string();
        let cancel_metrics = state_clone.metrics.clone();
        let agent_fut = run_agent(
            state_clone,
            user_clone,
            conv_id,
            message,
            attachment_ids,
            provider_clone,
            Some(tx.clone()),
        );
        // Cancel in-flight LLM/HIS tool execution immediately when the SSE client disconnects.
        let outcome = tokio::select! {
            _ = tx.closed() => {
                cancel_metrics
                    .sse_client_cancels_total
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tracing::info!(conversation_id = %conv_id, "SSE client disconnected; cancelled in-flight AI agent run");
                return;
            }
            res = agent_fut => res,
        };
        match outcome {
            Ok(res) => {
                write_audit_log_ctx(
                    &audit_db, Some(audit_uid), Some(&audit_role), "ai.chat", "ai_conversation",
                    Some(&conv_id.to_string()), None, false, "success",
                    json!({ "provider_id": res.provider_id, "tool_iterations": res.tool_iterations, "latency_ms": res.latency_ms, "stream": true }),
                    ip.as_deref(), ua.as_deref(),
                )
                .await;
                let _ = tx
                    .send(AgentStreamEvent {
                        event: "final",
                        data: json!({
                            "conversation_id": res.conversation_id,
                            "user_message_id": res.user_message_id,
                            "user_attachments": res.user_attachments,
                            "message_id": res.assistant_message_id,
                            "content": res.content,
                            "reasoning": res.reasoning,
                            "provider_id": res.provider_id,
                            "provider_name": res.provider_name,
                            "model": res.model,
                            "tool_trace": res.tool_trace,
                            "structured_cards": res.structured_cards,
                            "patient_context": res.patient_context,
                            "usage": {
                                "prompt_tokens": res.prompt_tokens,
                                "completion_tokens": res.completion_tokens,
                                "tool_iterations": res.tool_iterations,
                                "latency_ms": res.latency_ms
                            },
                            "switched_from": res.switched_from
                        }),
                    })
                    .await;
            }
            Err(err) => {
                let (_, code, msg) = err.status_and_code();
                let _ = tx
                    .send(AgentStreamEvent {
                        event: "error",
                        data: json!({ "code": code, "message": msg }),
                    })
                    .await;
            }
        }
    });

    let stream = async_stream::stream! {
        while let Some(evt) = rx.recv().await {
            yield Ok::<_, Infallible>(Event::default().event(evt.event).data(evt.data.to_string()));
        }
    };

    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

async fn chat_history(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<HistoryQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if let Some(cid) = q.conversation_id {
        let owns: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT id, title FROM ai_conversations WHERE id = $1 AND user_id = $2",
        )
        .bind(cid)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await?;
        let Some((_, title)) = owns else {
            return Err(AppError::NotFound("AI conversation not found.".into()));
        };

        let msgs: Vec<(Uuid, String, String, Option<String>, Value, Value, Option<String>, Option<String>, Option<i32>, chrono::DateTime<chrono::Utc>)> =
            sqlx::query_as(
                r#"
                SELECT id, role, content, reasoning, structured_cards, attachments, provider_id, model_name, latency_ms, created_at
                FROM ai_messages
                WHERE conversation_id = $1 AND role IN ('user', 'assistant')
                ORDER BY created_at ASC
                "#,
            )
            .bind(cid)
            .fetch_all(&state.db)
            .await?;

        let tools: Vec<(String, String, String, Option<i32>, Value, chrono::DateTime<chrono::Utc>)> =
            sqlx::query_as(
                r#"
                SELECT tool_call_id, tool_name, status, duration_ms, result_summary, created_at
                FROM ai_tool_calls
                WHERE conversation_id = $1
                ORDER BY created_at ASC
                "#,
            )
            .bind(cid)
            .fetch_all(&state.db)
            .await?;

        return Ok(ApiEnvelope::ok(json!({
            "conversation_id": cid,
            "title": title,
            "messages": msgs.into_iter().map(|m| json!({
                "id": m.0, "role": m.1, "content": m.2, "reasoning": m.3,
                "structured_cards": m.4, "attachments": m.5, "provider_id": m.6, "model": m.7,
                "latency_ms": m.8, "created_at": m.9
            })).collect::<Vec<_>>(),
            "tool_calls": tools.into_iter().map(|t| json!({
                "tool_call_id": t.0, "tool_name": t.1, "status": t.2,
                "duration_ms": t.3, "summary": t.4, "created_at": t.5
            })).collect::<Vec<_>>()
        })));
    }

    let convs: Vec<(Uuid, String, Option<String>, Option<String>, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, title, provider_id, model_name, updated_at
            FROM ai_conversations
            WHERE user_id = $1 AND is_archived = FALSE
            ORDER BY updated_at DESC
            LIMIT 100
            "#,
        )
        .bind(user.id)
        .fetch_all(&state.db)
        .await?;

    Ok(ApiEnvelope::ok(json!({
        "conversations": convs.into_iter().map(|c| json!({
            "id": c.0, "title": c.1, "provider_id": c.2, "model_name": c.3, "updated_at": c.4
        })).collect::<Vec<_>>()
    })))
}

async fn delete_history(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let res = sqlx::query("DELETE FROM ai_conversations WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("AI conversation not found.".into()));
    }
    Ok(ApiEnvelope::ok(json!({ "deleted": true, "id": id })))
}

async fn submit_feedback(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<FeedbackRequest>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if req.rating != 1 && req.rating != -1 {
        return Err(AppError::Validation("Rating must be 1 or -1.".into()));
    }
    // Prevent IDOR: verify target message belongs to a conversation owned by this user.
    let owns: Option<(Uuid,)> = sqlx::query_as(
        r#"
        SELECT m.conversation_id
        FROM ai_messages m
        INNER JOIN ai_conversations c ON c.id = m.conversation_id
        WHERE m.id = $1 AND c.user_id = $2
        "#,
    )
    .bind(req.message_id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await?;
    let Some((real_conv_id,)) = owns else {
        return Err(AppError::NotFound("AI message not found.".into()));
    };
    if let Some(cid) = req.conversation_id {
        if cid != real_conv_id {
            return Err(AppError::Forbidden("Message does not belong to the specified conversation.".into()));
        }
    }
    sqlx::query(
        "INSERT INTO ai_feedback (conversation_id, message_id, user_id, rating, comment) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(real_conv_id)
    .bind(req.message_id)
    .bind(user.id)
    .bind(req.rating)
    .bind(req.comment.as_deref())
    .execute(&state.db)
    .await?;

    Ok(ApiEnvelope::ok(json!({ "saved": true })))
}
