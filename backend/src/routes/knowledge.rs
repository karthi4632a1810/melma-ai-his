use axum::{
    extract::{Multipart, Path, Query, State},
    routing::{get, patch, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    ai::{
        knowledge::{
            assemble_system_prompt, extract_text_from_upload, reindex_document_chunks_tx,
            retrieve_relevant_chunks, sha256_checksum,
        },
        provider::ChatCompletionMessage,
    },
    auth::AuthUser,
    db::write_audit_log,
    error::{ApiEnvelope, AppError, AppResult},
    AppState,
};

const VALID_CATEGORIES: &[&str] = &[
    "hospital_rule",
    "op_workflow",
    "ip_workflow",
    "lab_reference",
    "his_schema",
    "api_docs",
    "tool_docs",
    "example_qa",
    "assistant_behaviour",
];

#[derive(Debug, Deserialize)]
pub struct CreateDocReq {
    pub title: String,
    pub category: String,
    pub content: String,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateDocReq {
    pub title: Option<String>,
    pub category: Option<String>,
    pub content: Option<String>,
    pub is_enabled: Option<bool>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct PreviewQuery {
    pub query: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreatePromptReq {
    pub content: String,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct KnowledgeTestReq {
    pub question: String,
    pub provider: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/ai/knowledge", get(list_docs).post(create_doc))
        .route("/api/v1/ai/knowledge/:id", patch(update_doc).delete(delete_doc))
        .route("/api/v1/ai/knowledge/upload", post(upload_doc))
        .route("/api/v1/ai/knowledge/prompt-preview", get(prompt_preview))
        .route("/api/v1/ai/knowledge/prompts", get(list_prompts).post(create_prompt_version))
        .route("/api/v1/ai/knowledge/test", post(test_knowledge))
}

async fn list_docs(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    let rows: Vec<(Uuid, String, String, String, Option<String>, String, i32, bool, Vec<String>, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, title, category, source_type, filename, content, version, is_enabled, tags, updated_at
            FROM ai_knowledge_documents
            ORDER BY updated_at DESC
            "#,
        )
        .fetch_all(&state.db)
        .await?;

    Ok(ApiEnvelope::ok(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.0, "title": r.1, "category": r.2, "source_type": r.3,
                    "filename": r.4, "content": r.5, "version": r.6,
                    "is_enabled": r.7, "tags": r.8, "updated_at": r.9
                })
            })
            .collect(),
    ))
}

async fn create_doc(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<CreateDocReq>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_manage_knowledge() {
        return Err(AppError::Forbidden("Only admins may manage AI knowledge documents.".into()));
    }
    let title = req.title.trim();
    let content = req.content.trim();
    if title.is_empty() || content.is_empty() {
        return Err(AppError::Validation("Title and content are required.".into()));
    }
    if !VALID_CATEGORIES.contains(&req.category.as_str()) {
        return Err(AppError::Validation("Invalid knowledge category.".into()));
    }
    let checksum = sha256_checksum(content);
    let tags = req.tags.unwrap_or_default();

    let mut tx = state.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as(
        r#"
        INSERT INTO ai_knowledge_documents
          (title, category, source_type, content, version, is_enabled, checksum_sha256, tags, created_by, updated_by)
        VALUES ($1, $2, 'manual', $3, 1, TRUE, $4, $5, $6, $6)
        RETURNING id
        "#,
    )
    .bind(title)
    .bind(&req.category)
    .bind(content)
    .bind(&checksum)
    .bind(&tags)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;

    reindex_document_chunks_tx(&mut tx, id, content).await?;
    tx.commit().await?;
    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "knowledge.create", "knowledge_doc", Some(&id.to_string()), None, false, "success", json!({ "title": title, "category": req.category })).await;

    Ok(ApiEnvelope::ok(json!({ "id": id, "version": 1 })))
}

async fn update_doc(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateDocReq>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_manage_knowledge() {
        return Err(AppError::Forbidden("Only admins may edit AI knowledge documents.".into()));
    }
    if let Some(ref cat) = req.category {
        if !VALID_CATEGORIES.contains(&cat.as_str()) {
            return Err(AppError::Validation("Invalid knowledge category.".into()));
        }
    }
    let new_checksum = req.content.as_deref().map(sha256_checksum);
    let bump = req.content.is_some();

    let mut tx = state.db.begin().await?;
    let res = sqlx::query_as::<_, (String, i32)>(
        r#"
        UPDATE ai_knowledge_documents
        SET title = COALESCE($2, title),
            category = COALESCE($3, category),
            content = COALESCE($4, content),
            is_enabled = COALESCE($5, is_enabled),
            tags = COALESCE($6, tags),
            checksum_sha256 = COALESCE($7, checksum_sha256),
            version = CASE WHEN $8 THEN version + 1 ELSE version END,
            updated_by = $9,
            updated_at = NOW()
        WHERE id = $1
        RETURNING content, version
        "#,
    )
    .bind(id)
    .bind(req.title.as_deref())
    .bind(req.category.as_deref())
    .bind(req.content.as_deref())
    .bind(req.is_enabled)
    .bind(req.tags.as_deref())
    .bind(new_checksum.as_deref())
    .bind(bump)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((updated_content, version)) = res else {
        return Err(AppError::NotFound("Knowledge document not found.".into()));
    };
    if bump {
        reindex_document_chunks_tx(&mut tx, id, &updated_content).await?;
    }
    tx.commit().await?;
    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "knowledge.update", "knowledge_doc", Some(&id.to_string()), None, false, "success", json!({ "version": version, "is_enabled": req.is_enabled })).await;

    Ok(ApiEnvelope::ok(json!({ "id": id, "version": version })))
}

async fn delete_doc(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_manage_knowledge() {
        return Err(AppError::Forbidden("Only admins may delete AI knowledge documents.".into()));
    }
    let res = sqlx::query("DELETE FROM ai_knowledge_documents WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Knowledge document not found.".into()));
    }
    Ok(ApiEnvelope::ok(json!({ "deleted": true, "id": id })))
}

async fn upload_doc(
    State(state): State<AppState>,
    user: AuthUser,
    mut multipart: Multipart,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_manage_knowledge() {
        return Err(AppError::Forbidden("Only admins may upload AI knowledge documents.".into()));
    }

    let mut title = String::new();
    let mut category = "hospital_rule".to_string();
    let mut filename = String::new();
    let mut file_bytes: Vec<u8> = Vec::new();

    while let Some(field) = multipart.next_field().await.map_err(|_| AppError::BadRequest("Invalid multipart request.".into()))? {
        match field.name() {
            Some("title") => title = field.text().await.unwrap_or_default().trim().to_string(),
            Some("category") => category = field.text().await.unwrap_or_default().trim().to_string(),
            Some("file") => {
                filename = field.file_name().unwrap_or("upload.txt").to_string();
                let b = field.bytes().await.map_err(|_| AppError::BadRequest("Failed reading upload bytes.".into()))?;
                if b.len() > 10 * 1024 * 1024 {
                    return Err(AppError::Validation("Knowledge document exceeds 10 MB limit.".into()));
                }
                file_bytes = b.to_vec();
            }
            _ => {}
        }
    }

    if file_bytes.is_empty() {
        return Err(AppError::Validation("Please attach a file.".into()));
    }
    if !VALID_CATEGORIES.contains(&category.as_str()) {
        category = "hospital_rule".into();
    }
    let (source_type, extracted) = extract_text_from_upload(&filename, &file_bytes)?;
    // Verify file content magic bytes match declared extension.
    let ext = filename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let expected_mime = match ext.as_str() {
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "json" => "application/json",
        "md" | "markdown" => "text/markdown",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    };
    crate::storage::validate_upload_bytes(&filename, expected_mime, &file_bytes, 10 * 1024 * 1024)?;
    let doc_title = if title.is_empty() { filename.clone() } else { title };
    let checksum = sha256_checksum(&extracted);

    let mut tx = state.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as(
        r#"
        INSERT INTO ai_knowledge_documents
          (title, category, source_type, filename, content, version, is_enabled, checksum_sha256, created_by, updated_by)
        VALUES ($1, $2, $3, $4, $5, 1, TRUE, $6, $7, $7)
        RETURNING id
        "#,
    )
    .bind(&doc_title)
    .bind(&category)
    .bind(source_type)
    .bind(&filename)
    .bind(&extracted)
    .bind(&checksum)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;

    reindex_document_chunks_tx(&mut tx, id, &extracted).await?;
    tx.commit().await?;
    Ok(ApiEnvelope::ok(json!({
        "id": id,
        "title": doc_title,
        "source_type": source_type,
        "characters": extracted.len()
    })))
}

async fn prompt_preview(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<PreviewQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_manage_knowledge() {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    let sample = q.query.unwrap_or_else(|| "ZPATIENT OP census and creatinine rules".into());
    let assembled = assemble_system_prompt(&state.db, &state.config.system_prompt_path, &sample).await;
    let chunks = retrieve_relevant_chunks(&state.db, &sample, 5).await;
    Ok(ApiEnvelope::ok(json!({
        "query": sample,
        "matched_chunks": chunks.into_iter().map(|c| json!({ "title": c.0, "category": c.1, "excerpt": c.2.chars().take(240).collect::<String>() })).collect::<Vec<_>>(),
        "assembled_prompt": assembled
    })))
}

async fn list_prompts(
    State(state): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    if !user.role.can_manage_knowledge() {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    let rows: Vec<(Uuid, String, i32, String, bool, Option<String>, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            "SELECT id, name, version, content, is_active, notes, created_at FROM ai_prompt_versions ORDER BY version DESC",
        )
        .fetch_all(&state.db)
        .await?;

    Ok(ApiEnvelope::ok(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.0, "name": r.1, "version": r.2, "content": r.3,
                    "is_active": r.4, "notes": r.5, "created_at": r.6
                })
            })
            .collect(),
    ))
}

async fn create_prompt_version(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<CreatePromptReq>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_manage_knowledge() {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    let content = req.content.trim();
    if content.is_empty() {
        return Err(AppError::Validation("Prompt content is required.".into()));
    }
    let mut tx = state.db.begin().await?;
    // Serialize concurrent prompt version creation so version numbers never collide.
    sqlx::query("SELECT pg_advisory_xact_lock(728391002)")
        .execute(&mut *tx)
        .await?;

    let (max_v,): (i32,) = sqlx::query_as(
        "SELECT COALESCE(MAX(version), 0) FROM ai_prompt_versions WHERE name = 'hospital_assistant'",
    )
    .fetch_one(&mut *tx)
    .await?;
    let next_v = max_v + 1;

    sqlx::query("UPDATE ai_prompt_versions SET is_active = FALSE WHERE name = 'hospital_assistant'")
        .execute(&mut *tx)
        .await?;

    let (id,): (Uuid,) = sqlx::query_as(
        r#"
        INSERT INTO ai_prompt_versions (name, version, content, is_active, notes, created_by)
        VALUES ('hospital_assistant', $1, $2, TRUE, $3, $4)
        RETURNING id
        "#,
    )
    .bind(next_v)
    .bind(content)
    .bind(req.notes.as_deref())
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(ApiEnvelope::ok(json!({ "id": id, "version": next_v, "is_active": true })))
}

async fn test_knowledge(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<KnowledgeTestReq>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_manage_knowledge() {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    let q = req.question.trim();
    if q.is_empty() {
        return Err(AppError::Validation("Please enter a test question.".into()));
    }
    let prompt = assemble_system_prompt(&state.db, &state.config.system_prompt_path, q).await;
    let chunks = retrieve_relevant_chunks(&state.db, q, 5).await;

    let messages = vec![
        ChatCompletionMessage {
            role: "system".into(),
            content: Some(format!("{prompt}\n\nNote: This is a knowledge-only sandbox test. Answer using hospital rules/knowledge only without claiming live patient values.")),
            tool_calls: None,
            tool_call_id: None,
        },
        ChatCompletionMessage {
            role: "user".into(),
            content: Some(q.to_string()),
            tool_calls: None,
            tool_call_id: None,
        },
    ];

    let turn = state.llm.complete(&messages, &[], req.provider.as_deref()).await?;
    Ok(ApiEnvelope::ok(json!({
        "answer": turn.content.unwrap_or_default(),
        "provider": turn.provider_name,
        "model": turn.model,
        "retrieved_sources": chunks.into_iter().map(|c| json!({ "title": c.0, "category": c.1 })).collect::<Vec<_>>()
    })))
}
