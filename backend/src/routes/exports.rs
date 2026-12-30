use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    auth::{AuthUser, Role},
    db::{extract_client_meta, write_audit_log_ctx},
    error::{ApiEnvelope, AppError, AppResult},
    export::{
        extract_rows_from_card, load_conversation_cards, render_export, store_export_file,
        ExportRequest,
    },
    AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/exports", get(list_exports))
        .route("/api/v1/exports/generate", post(generate_export))
        .route("/api/v1/exports/:id/download", get(download_export))
}

async fn list_exports(
    State(state): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    let rows: Vec<(Uuid, String, String, i32, i32, bool, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, filename, format, row_count, size_bytes, contains_phi, created_at
            FROM export_files
            WHERE user_id = $1
            ORDER BY created_at DESC
            LIMIT 40
            "#,
        )
        .bind(user.id)
        .fetch_all(&state.db)
        .await?;

    let items = rows
        .into_iter()
        .map(|r| {
            json!({
                "export_id": r.0,
                "filename": r.1,
                "format": r.2,
                "row_count": r.3,
                "size_bytes": r.4,
                "contains_phi": r.5,
                "download_url": format!("/api/v1/exports/{}/download", r.0),
                "created_at": r.6
            })
        })
        .collect();
    Ok(ApiEnvelope::ok(items))
}

async fn generate_export(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Json(req): Json<ExportRequest>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let (ip, ua) = extract_client_meta(&headers);
    let mut rows: Vec<Value> = Vec::new();
    let mut answers_text: Option<String> = None;
    let mut contains_phi = false;
    let mut default_title = "APH_HIS_Export".to_string();

    if let Some(direct_rows) = req.rows.as_ref().filter(|r| !r.is_empty()) {
        rows = direct_rows.clone();
        const PHI_KEYS: &[&str] = &[
            "uhid", "reg_no", "patient_name", "ip_no", "abha_id", "mp_abha_id",
            "mobile", "phone", "whatsapp_no", "email", "address", "mlc",
            "mlc_record_number", "relation_name", "dob",
        ];
        contains_phi = rows.iter().any(|r| {
            r.as_object()
                .map(|m| {
                    m.keys().any(|k| {
                        let kl = k.to_ascii_lowercase();
                        PHI_KEYS.iter().any(|pk| kl.contains(pk))
                    })
                })
                .unwrap_or(false)
        });
    } else if let Some(cid) = req.conversation_id {
        let (cards, qa) = load_conversation_cards(&state.db, user.id, cid).await?;
        let selected: Vec<&Value> = if req.result_numbers.is_empty() {
            cards.iter().collect()
        } else {
            cards
                .iter()
                .enumerate()
                .filter(|(idx, c)| {
                    let num = c
                        .get("resultNumber")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as usize)
                        .unwrap_or(idx + 1);
                    req.result_numbers.contains(&num)
                })
                .map(|(_, c)| c)
                .collect()
        };

        if selected.is_empty() {
            return Err(AppError::Validation(
                "No matching result tables found to export in this conversation.".into(),
            ));
        }
        if let Some(t) = selected[0].get("title").and_then(|v| v.as_str()) {
            default_title = t.to_string();
        }
        for c in &selected {
            let ct = c.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if matches!(
                ct,
                "discharge_report"
                    | "ip_admissions"
                    | "op_history"
                    | "patient_matches"
                    | "patient_profile"
                    | "lab_results"
                    | "lab_detail"
                    | "lab_orders"
                    | "active_inpatients"
                    | "discharge_summaries"
                    | "patient_journey"
            ) {
                contains_phi = true;
            }
            rows.extend(extract_rows_from_card(c));
        }
        if req.include_answers && !qa.is_empty() {
            answers_text = Some(
                qa.into_iter()
                    .map(|(role, content)| {
                        format!(
                            "[{}]: {}",
                            if role == "user" { "Question" } else { "Melma" },
                            content
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            );
        }
    } else {
        return Err(AppError::Validation(
            "Provide either direct 'rows' or a 'conversation_id' with result cards.".into(),
        ));
    }

    if rows.is_empty() {
        return Err(AppError::Validation("Selected table has 0 rows to export.".into()));
    }

    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_title);

    let rendered = render_export(
        &rows,
        &req.format,
        title,
        req.columns.as_ref(),
        req.date_format.as_deref(),
        answers_text.as_deref(),
    )?;

    let meta = store_export_file(
        &state.db,
        &state.storage,
        user.id,
        req.conversation_id,
        rendered,
        req.date_format.clone(),
        contains_phi,
    )
    .await?;

    write_audit_log_ctx(
        &state.db,
        Some(user.id),
        Some(user.role.as_str()),
        "export.generated",
        "export_files",
        Some(&meta.export_id.to_string()),
        None,
        contains_phi,
        "success",
        json!({
            "format": meta.format,
            "row_count": meta.row_count,
            "size_bytes": meta.size_bytes,
            "date_format": meta.date_format_applied
        }),
        ip.as_deref(),
        ua.as_deref(),
    )
    .await;

    Ok(ApiEnvelope::ok(serde_json::to_value(meta).unwrap_or(Value::Null)))
}

async fn download_export(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Response, AppError> {
    let (ip, ua) = extract_client_meta(&headers);
    let row: Option<(Uuid, String, String, bool, Option<String>, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT user_id, filename, content_type, contains_phi, object_key, data FROM export_files WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;

    let Some((owner_id, filename, content_type, contains_phi, object_key, legacy_data)) = row else {
        return Err(AppError::NotFound("Export file not found or expired.".into()));
    };

    if owner_id != user.id && user.role != Role::Admin {
        return Err(AppError::Forbidden("You are not authorized to download this file.".into()));
    }

    let data = if let Some(key) = object_key {
        state.storage.get_object(&key).await?
    } else if let Some(bytes) = legacy_data {
        bytes
    } else {
        return Err(AppError::NotFound("Export file payload is unavailable or expired.".into()));
    };

    write_audit_log_ctx(
        &state.db,
        Some(user.id),
        Some(user.role.as_str()),
        "export.downloaded",
        "export_files",
        Some(&id.to_string()),
        None,
        contains_phi,
        "success",
        json!({ "filename": filename }),
        ip.as_deref(),
        ua.as_deref(),
    )
    .await;

    let safe_name = filename.replace('"', "_");
    let resp = (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{safe_name}\""),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        data,
    )
        .into_response();
    Ok(resp)
}
