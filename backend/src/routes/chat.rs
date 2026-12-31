use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Multipart, Path, Query, State,
    },
    http::{header, HeaderMap},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    auth::{decode_jwt, extract_cookie_value, AuthUser, Role, SESSION_COOKIE_NAME},
    error::{ApiEnvelope, AppError, AppResult},
    realtime::RealtimeEvent,
    storage::{is_safe_inline_mime, safe_download_headers, validate_chat_attachment},
    AppState,
};

#[derive(Debug, Deserialize)]
pub struct CreateConversationReq {
    pub title: Option<String>,
    pub kind: Option<String>,
    pub member_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Deserialize)]
pub struct SendMessageReq {
    pub content: String,
    pub message_type: Option<String>,
    pub reply_to_id: Option<Uuid>,
    pub metadata: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct ReceiptReq {
    pub message_id: Uuid,
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    pub ticket: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PaginationQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct DownloadQuery {
    pub download: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/staff-directory", get(staff_directory))
        .route("/api/v1/conversations", get(list_conversations).post(create_conversation))
        .route("/api/v1/conversations/:id/messages", get(list_messages).post(send_message))
        .route("/api/v1/conversations/:id/receipts", post(mark_receipt))
        .route("/api/v1/conversations/:id/attachments", post(upload_attachment))
        .route("/api/v1/attachments/:id/url", get(get_attachment_url))
        .route("/api/v1/attachments/:id/download", get(download_attachment))
        .route("/api/v1/attachments/:id/preview", get(preview_attachment))
        .route("/ws", get(ws_handler))
}

async fn ensure_member(pool: &sqlx::PgPool, conv_id: Uuid, user_id: Uuid) -> AppResult<()> {
    let row: Option<(Uuid,)> = sqlx::query_as(
        "SELECT conversation_id FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    if row.is_none() {
        return Err(AppError::Forbidden("You are not a member of this conversation.".into()));
    }
    Ok(())
}

async fn staff_directory(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<PaginationQuery>,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    let limit = q.limit.unwrap_or(200).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);
    let rows: Vec<(Uuid, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, username, full_name, role, department_name FROM users WHERE is_active = TRUE ORDER BY full_name ASC LIMIT $1 OFFSET $2",
    )
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    Ok(ApiEnvelope::ok(
        rows.into_iter()
            .map(|r| json!({ "id": r.0, "username": r.1, "full_name": r.2, "role": r.3, "department_name": r.4 }))
            .collect(),
    ))
}

async fn list_conversations(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<PaginationQuery>,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);
    let rows: Vec<(Uuid, Option<String>, String, Option<chrono::DateTime<chrono::Utc>>, chrono::DateTime<chrono::Utc>, i64)> =
        sqlx::query_as(
            r#"
            SELECT c.id, c.title, c.kind, c.last_message_at, c.created_at,
                   (SELECT COUNT(*) FROM conversation_members cm2 WHERE cm2.conversation_id = c.id) AS member_count
            FROM conversations c
            INNER JOIN conversation_members cm ON cm.conversation_id = c.id
            WHERE cm.user_id = $1 AND c.is_archived = FALSE
            ORDER BY COALESCE(c.last_message_at, c.created_at) DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(user.id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await?;

    Ok(ApiEnvelope::ok(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.0,
                    "title": r.1.unwrap_or_else(|| "Direct conversation".into()),
                    "kind": r.2,
                    "last_message_at": r.3,
                    "created_at": r.4,
                    "member_count": r.5
                })
            })
            .collect(),
    ))
}

async fn create_conversation(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<CreateConversationReq>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let kind = req.kind.unwrap_or_else(|| "group".into());
    if !matches!(kind.as_str(), "direct" | "group" | "department" | "announcement") {
        return Err(AppError::Validation("Invalid conversation kind.".into()));
    }
    let title = req
        .title
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut tx = state.db.begin().await?;
    let (conv_id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO conversations (title, kind, created_by) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(title.as_deref())
    .bind(&kind)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO conversation_members (conversation_id, user_id, member_role) VALUES ($1, $2, 'owner') ON CONFLICT DO NOTHING",
    )
    .bind(conv_id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;

    if let Some(members) = req.member_ids {
        for m in members {
            sqlx::query(
                "INSERT INTO conversation_members (conversation_id, user_id, member_role) VALUES ($1, $2, 'member') ON CONFLICT DO NOTHING",
            )
            .bind(conv_id)
            .bind(m)
            .execute(&mut *tx)
            .await?;
        }
    }

    tx.commit().await?;

    Ok(ApiEnvelope::ok(json!({ "id": conv_id, "title": title, "kind": kind })))
}

async fn list_messages(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conv_id): Path<Uuid>,
    Query(q): Query<PaginationQuery>,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    ensure_member(&state.db, conv_id, user.id).await?;
    let limit = q.limit.unwrap_or(200).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);

    // Fetch the latest window via DESC LIMIT/OFFSET, then return chronologically ASC.
    let rows: Vec<(Uuid, Option<Uuid>, Option<String>, Option<String>, String, String, Value, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, sender_id, full_name, role, content, message_type, metadata, created_at
            FROM (
                SELECT m.id, m.sender_id, u.full_name, u.role, m.content, m.message_type, m.metadata, m.created_at
                FROM messages m
                LEFT JOIN users u ON u.id = m.sender_id
                WHERE m.conversation_id = $1 AND m.deleted_at IS NULL
                ORDER BY m.created_at DESC
                LIMIT $2 OFFSET $3
            ) sub
            ORDER BY created_at ASC
            "#,
        )
        .bind(conv_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await?;

    Ok(ApiEnvelope::ok(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.0,
                    "conversation_id": conv_id,
                    "sender_id": r.1,
                    "sender_name": r.2.unwrap_or_else(|| "System".into()),
                    "sender_role": r.3.unwrap_or_else(|| "system".into()),
                    "content": r.4,
                    "message_type": r.5,
                    "metadata": r.6,
                    "created_at": r.7
                })
            })
            .collect(),
    ))
}

async fn send_message(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conv_id): Path<Uuid>,
    Json(req): Json<SendMessageReq>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    ensure_member(&state.db, conv_id, user.id).await?;
    let content = req.content.trim().to_string();
    if content.is_empty() || content.len() > 16000 {
        return Err(AppError::Validation("Message content must be between 1 and 16000 characters.".into()));
    }
    let mtype = req.message_type.unwrap_or_else(|| "text".into());
    if !matches!(mtype.as_str(), "text" | "file" | "patient_ref") {
        return Err(AppError::Validation("Invalid message_type.".into()));
    }
    let metadata = req.metadata.unwrap_or_else(|| json!({}));

    let mut tx = state.db.begin().await?;
    let (msg_id, created_at): (Uuid, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        r#"
        INSERT INTO messages (conversation_id, sender_id, content, message_type, reply_to_id, metadata)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING id, created_at
        "#,
    )
    .bind(conv_id)
    .bind(user.id)
    .bind(&content)
    .bind(&mtype)
    .bind(req.reply_to_id)
    .bind(&metadata)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query("UPDATE conversations SET last_message_at = NOW(), updated_at = NOW() WHERE id = $1")
        .bind(conv_id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;

    let payload = json!({
        "id": msg_id,
        "conversation_id": conv_id,
        "sender_id": user.id,
        "sender_name": user.full_name,
        "sender_role": user.role.as_str(),
        "content": content,
        "message_type": mtype,
        "metadata": metadata,
        "created_at": created_at
    });

    state
        .realtime
        .publish(RealtimeEvent {
            event: "message.created".into(),
            conversation_id: conv_id,
            payload: payload.clone(),
            timestamp: Utc::now().to_rfc3339(),
        })
        .await;

    Ok(ApiEnvelope::ok(payload))
}

async fn mark_receipt(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conv_id): Path<Uuid>,
    Json(req): Json<ReceiptReq>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    ensure_member(&state.db, conv_id, user.id).await?;
    if !matches!(req.status.as_str(), "delivered" | "read") {
        return Err(AppError::Validation("Status must be 'delivered' or 'read'.".into()));
    }
    let msg_exists: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM messages WHERE id = $1 AND conversation_id = $2",
    )
    .bind(req.message_id)
    .bind(conv_id)
    .fetch_optional(&state.db)
    .await?;
    if msg_exists.is_none() {
        return Err(AppError::NotFound("Message not found in this conversation.".into()));
    }
    sqlx::query(
        r#"
        INSERT INTO message_receipts (message_id, user_id, status, updated_at)
        VALUES ($1, $2, $3, NOW())
        ON CONFLICT (message_id, user_id) DO UPDATE SET status = EXCLUDED.status, updated_at = NOW()
        "#,
    )
    .bind(req.message_id)
    .bind(user.id)
    .bind(&req.status)
    .execute(&state.db)
    .await?;

    state
        .realtime
        .publish(RealtimeEvent {
            event: "receipt.updated".into(),
            conversation_id: conv_id,
            payload: json!({
                "message_id": req.message_id,
                "user_id": user.id,
                "status": req.status
            }),
            timestamp: Utc::now().to_rfc3339(),
        })
        .await;

    Ok(ApiEnvelope::ok(json!({ "ok": true })))
}

async fn upload_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conv_id): Path<Uuid>,
    mut multipart: Multipart,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    ensure_member(&state.db, conv_id, user.id).await?;
    state.storage.ensure_bucket().await;

    while let Some(field) = multipart.next_field().await.map_err(|_| AppError::BadRequest("Invalid multipart upload.".into()))? {
        if field.name() != Some("file") {
            continue;
        }
        let filename = field.file_name().unwrap_or("attachment.bin").to_string();
        let mime = field.content_type().unwrap_or("application/octet-stream").to_string();
        let bytes = field
            .bytes()
            .await
            .map_err(|_| AppError::BadRequest("Could not read uploaded bytes.".into()))?;

        let (safe_name, final_mime) =
            validate_chat_attachment(&filename, &mime, &bytes, state.config.max_upload_bytes)?;
        let object_key = format!("conversations/{conv_id}/{}-{safe_name}", Uuid::new_v4());
        let sha = state.storage.put_object(&object_key, &bytes, &final_mime).await?;

        let (att_id,): (Uuid,) = sqlx::query_as(
            r#"
            INSERT INTO message_attachments
              (conversation_id, uploaded_by, object_key, original_name, mime_type, size_bytes, sha256_hex, scan_status)
            VALUES ($1, $2, $3, $4, $5, $6, $7, 'validated')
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
        .fetch_one(&state.db)
        .await?;

        let download_url = format!("/api/v1/attachments/{att_id}/download");

        return Ok(ApiEnvelope::ok(json!({
            "id": att_id,
            "original_name": safe_name,
            "mime_type": final_mime,
            "size_bytes": bytes.len(),
            "sha256": sha,
            "is_image": final_mime.starts_with("image/") && is_safe_inline_mime(&final_mime),
            "download_url": download_url
        })));
    }

    Err(AppError::Validation("No file field provided.".into()))
}

async fn get_attachment_url(
    State(state): State<AppState>,
    user: AuthUser,
    Path(att_id): Path<Uuid>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        "SELECT conversation_id, original_name, mime_type FROM message_attachments WHERE id = $1",
    )
    .bind(att_id)
    .fetch_optional(&state.db)
    .await?;

    let Some((conv_id, orig_name, mime_type)) = row else {
        return Err(AppError::NotFound("Attachment not found.".into()));
    };
    ensure_member(&state.db, conv_id, user.id).await?;
    Ok(ApiEnvelope::ok(json!({
        "id": att_id,
        "original_name": orig_name,
        "mime_type": mime_type,
        "download_url": format!("/api/v1/attachments/{att_id}/download")
    })))
}

async fn download_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(att_id): Path<Uuid>,
    Query(q): Query<DownloadQuery>,
) -> AppResult<axum::response::Response> {
    let row: Option<(Uuid, String, String, String)> = sqlx::query_as(
        "SELECT conversation_id, object_key, original_name, mime_type FROM message_attachments WHERE id = $1",
    )
    .bind(att_id)
    .fetch_optional(&state.db)
    .await?;

    let Some((conv_id, object_key, orig_name, mime_type)) = row else {
        return Err(AppError::NotFound("Attachment not found.".into()));
    };
    ensure_member(&state.db, conv_id, user.id).await?;
    let bytes = state.storage.get_object(&object_key).await?;
    let force_download = matches!(q.download.as_deref(), Some("1" | "true" | "yes"));
    let mut headers = axum::http::HeaderMap::new();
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

async fn preview_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(att_id): Path<Uuid>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let row: Option<(Uuid, String, String, String, i64, Option<String>)> = sqlx::query_as(
        "SELECT conversation_id, object_key, original_name, mime_type, size_bytes, sha256_hex FROM message_attachments WHERE id = $1",
    )
    .bind(att_id)
    .fetch_optional(&state.db)
    .await?;

    let Some((conv_id, object_key, orig_name, mime_type, size_bytes, sha)) = row else {
        return Err(AppError::NotFound("Attachment not found.".into()));
    };
    ensure_member(&state.db, conv_id, user.id).await?;
    let bytes = state.storage.get_object(&object_key).await?;
    let mut payload = crate::ai::integrations::build_attachment_preview_json(
        &orig_name,
        &mime_type,
        size_bytes,
        sha.as_deref(),
        &bytes,
    );
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("id".into(), json!(att_id));
        obj.insert("download_url".into(), json!(format!("/api/v1/attachments/{att_id}/download")));
    }
    Ok(ApiEnvelope::ok(payload))
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<WsQuery>,
) -> impl IntoResponse {
    // Prefer single-use Redis-backed ticket (`?ticket=`) so JWTs never appear in WS URLs.
    // Fallback to Authorization: Bearer header or HttpOnly session cookie.
    let resolved_user_id: Option<Uuid> = if let Some(ref ticket) = q.ticket {
        match state.realtime.consume_ws_ticket(ticket).await {
            Some(uid) => Some(uid),
            None => return AppError::Unauthorized("Invalid or expired WebSocket ticket.".into()).into_response(),
        }
    } else {
        let jwt_opt = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer ").map(|t| t.trim().to_string()))
            .or_else(|| extract_cookie_value(&headers, SESSION_COOKIE_NAME));
        match jwt_opt {
            Some(tok) if !tok.is_empty() => match decode_jwt(&state.config.jwt_secret, &tok) {
                Ok(u) => Some(u.id),
                Err(err) => return err.into_response(),
            },
            _ => None,
        }
    };

    let Some(uid) = resolved_user_id else {
        return AppError::Unauthorized("Missing WebSocket ticket or session.".into()).into_response();
    };

    // Enforce live account revocation check against PostgreSQL on every WS upgrade.
    let active: Option<(String, String, String, String, Vec<i32>, bool, bool)> = sqlx::query_as(
        "SELECT username, email, full_name, role, department_ids, can_view_sensitive_phi, is_active FROM users WHERE id = $1",
    )
    .bind(uid)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();

    match active {
        Some((username, email, full_name, role_s, dept_ids, can_phi, true)) => {
            let user = AuthUser {
                id: uid,
                username,
                email,
                full_name,
                role: Role::from_str(&role_s),
                department_ids: dept_ids,
                can_view_sensitive_phi: can_phi,
            };
            ws.on_upgrade(move |socket| handle_socket(socket, state, user)).into_response()
        }
        _ => AppError::Unauthorized("User account is inactive or removed.".into()).into_response(),
    }
}

async fn handle_socket(socket: WebSocket, state: AppState, user: AuthUser) {
    struct WsGaugeGuard(crate::metrics::AppMetrics);
    impl Drop for WsGaugeGuard {
        fn drop(&mut self) {
            self.0
                .ws_connections_active
                .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    state
        .metrics
        .ws_connections_active
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let _ws_guard = WsGaugeGuard(state.metrics.clone());

    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.realtime.tx.subscribe();

    let hello = json!({
        "event": "connected",
        "payload": { "user_id": user.id, "full_name": user.full_name },
        "timestamp": Utc::now().to_rfc3339()
    });
    let _ = sender.send(Message::Text(hello.to_string())).await;

    let db = state.db.clone();
    let uid = user.id;

    // Preload conversation memberships once per socket to eliminate N+1 queries on WS broadcasts.
    let initial_memberships: Vec<(Uuid,)> = sqlx::query_as(
        "SELECT conversation_id FROM conversation_members WHERE user_id = $1",
    )
    .bind(uid)
    .fetch_all(&db)
    .await
    .unwrap_or_default();
    let mut member_cache: std::collections::HashSet<Uuid> =
        initial_memberships.into_iter().map(|(cid,)| cid).collect();

    let mut send_task = tokio::spawn(async move {
        let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(25));
        loop {
            tokio::select! {
                _ = ping_interval.tick() => {
                    if sender.send(Message::Ping(vec![])).await.is_err() {
                        break;
                    }
                }
                evt = rx.recv() => {
                    match evt {
                        Ok(event) => {
                            let mut allowed = member_cache.contains(&event.conversation_id);
                            if !allowed {
                                // Check DB once on cache miss (handles conversations created after socket connect).
                                let is_member: Option<(Uuid,)> = sqlx::query_as(
                                    "SELECT conversation_id FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
                                )
                                .bind(event.conversation_id)
                                .bind(uid)
                                .fetch_optional(&db)
                                .await
                                .ok()
                                .flatten();
                                if is_member.is_some() {
                                    member_cache.insert(event.conversation_id);
                                    allowed = true;
                                }
                            }

                            if allowed {
                                if let Ok(text) = serde_json::to_string(&event) {
                                    if sender.send(Message::Text(text)).await.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
            }
        }
    });

    let hub = state.realtime.clone();
    let db_recv = state.db.clone();
    let uid_recv = user.id;
    let mut recv_task = tokio::spawn(async move {
        while let Some(Ok(msg)) = receiver.next().await {
            if let Message::Text(text) = msg {
                if let Ok(parsed) = serde_json::from_str::<Value>(&text) {
                    if parsed.get("event").and_then(|v| v.as_str()) == Some("typing") {
                        if let Some(conv_id_s) = parsed.get("conversation_id").and_then(|v| v.as_str()) {
                            if let Ok(conv_id) = Uuid::parse_str(conv_id_s) {
                                if ensure_member(&db_recv, conv_id, uid_recv).await.is_ok() {
                                    hub.publish(RealtimeEvent {
                                        event: "typing".into(),
                                        conversation_id: conv_id,
                                        payload: json!({ "user_id": user.id, "full_name": user.full_name }),
                                        timestamp: Utc::now().to_rfc3339(),
                                    })
                                    .await;
                                }
                            }
                        }
                    }
                }
            }
        }
    });

    tokio::select! {
        _ = (&mut send_task) => recv_task.abort(),
        _ = (&mut recv_task) => send_task.abort(),
    }
}
