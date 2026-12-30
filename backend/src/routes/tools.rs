use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{get, patch},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    ai::agent::get_patient_context,
    auth::{AuthUser, Role},
    db::{extract_client_meta, write_audit_log, write_audit_log_ctx},
    error::{ApiEnvelope, AppError, AppResult},
    his::pharmacy_billing::default_today_iso,
    AppState,
};

#[derive(Debug, Deserialize)]
pub struct ToolsQuery {
    pub category: Option<String>,
    pub status: Option<String>,
    pub q: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateToolReq {
    pub enabled: Option<bool>,
    pub required_roles: Option<Vec<String>>,
    pub timeout_secs: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct DomainQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub q: Option<String>,
    pub store_id: Option<String>,
    pub days: Option<i32>,
    pub include_expired: Option<bool>,
    pub include_zpatient: Option<bool>,
    pub ward: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/tools", get(list_tools))
        .route("/api/v1/tools/history", get(tools_history))
        .route("/api/v1/tools/:name", patch(update_tool))
        .route("/api/v1/chat/context/:conversation_id", get(read_context).delete(clear_context))
        // Direct Pharmacy REST APIs
        .route("/api/v1/pharmacy/stores", get(pharmacy_stores))
        .route("/api/v1/pharmacy/sales", get(pharmacy_sales))
        .route("/api/v1/pharmacy/stock", get(pharmacy_stock))
        .route("/api/v1/pharmacy/low-stock", get(pharmacy_low_stock))
        .route("/api/v1/pharmacy/expiring", get(pharmacy_expiring))
        .route("/api/v1/pharmacy/medications", get(pharmacy_meds))
        .route("/api/v1/pharmacy/po", get(pharmacy_po))
        .route("/api/v1/pharmacy/grn", get(pharmacy_grn))
        // Direct Billing REST APIs
        .route("/api/v1/billing/revenue", get(billing_revenue))
        .route("/api/v1/billing/collections", get(billing_collections))
        .route("/api/v1/billing/statistics", get(billing_stats))
        .route("/api/v1/billing/outstanding", get(billing_outstanding))
        .route("/api/v1/billing/running/:ip_no", get(billing_running))
        // Direct Radiology & Bed APIs
        .route("/api/v1/radiology/reports", get(radiology_reports))
        .route("/api/v1/radiology/statistics", get(radiology_stats))
        .route("/api/v1/beds/availability", get(beds_availability))
}

async fn list_tools(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ToolsQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let rows: Vec<(String, String, String, bool, String, Vec<String>, i32, bool, bool, Option<String>)> =
        sqlx::query_as(
            r#"
            SELECT tool_name, category, description, enabled, implementation_status,
                   required_roles, timeout_secs, audit_phi, requires_approval, status_note
            FROM tool_registry
            ORDER BY category ASC, tool_name ASC
            "#,
        )
        .fetch_all(&state.db)
        .await?;

    let cat_f = q.category.as_deref().map(str::to_ascii_lowercase).filter(|s| !s.is_empty());
    let st_f = q.status.as_deref().map(str::to_ascii_lowercase).filter(|s| !s.is_empty());
    let q_f = q.q.as_deref().map(str::to_ascii_lowercase).filter(|s| !s.is_empty());

    let mut counts = serde_json::Map::new();
    let mut items = Vec::new();
    for r in rows {
        let cur_count = counts.get(&r.4).and_then(|v| v.as_i64()).unwrap_or(0) + 1;
        counts.insert(r.4.clone(), json!(cur_count));

        if let Some(ref c) = cat_f { if r.1.to_ascii_lowercase() != *c { continue; } }
        if let Some(ref s) = st_f { if r.4.to_ascii_lowercase() != *s { continue; } }
        if let Some(ref s) = q_f {
            let hay = format!("{} {} {}", r.0, r.1, r.2).to_ascii_lowercase();
            if !hay.contains(s) { continue; }
        }
        items.push(json!({
            "tool_name": r.0, "category": r.1, "description": r.2,
            "enabled": r.3, "implementation_status": r.4,
            "required_roles": r.5, "timeout_secs": r.6,
            "audit_phi": r.7, "requires_approval": r.8, "status_note": r.9
        }));
    }

    Ok(ApiEnvelope::ok(json!({ "status_counts": counts, "total": items.len(), "tools": items })))
}

async fn update_tool(
    State(state): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
    Json(req): Json<UpdateToolReq>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if user.role != Role::Admin {
        return Err(AppError::Forbidden("Admin privileges required to configure tools.".into()));
    }
    let row: Option<(String,)> = sqlx::query_as("SELECT implementation_status FROM tool_registry WHERE tool_name = $1")
        .bind(&name)
        .fetch_optional(&state.db)
        .await?;
    let Some((status,)) = row else {
        return Err(AppError::NotFound("Tool not found.".into()));
    };
    if req.enabled == Some(true) && status != "implemented" {
        return Err(AppError::Validation(format!("Cannot enable '{name}' while status is '{status}'.")));
    }
    sqlx::query(
        r#"
        UPDATE tool_registry
        SET enabled = COALESCE($2, enabled),
            required_roles = COALESCE($3, required_roles),
            timeout_secs = COALESCE($4, timeout_secs),
            updated_at = NOW()
        WHERE tool_name = $1
        "#,
    )
    .bind(&name)
    .bind(req.enabled)
    .bind(req.required_roles.as_deref())
    .bind(req.timeout_secs)
    .execute(&state.db)
    .await?;

    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "admin.tool_updated", "tool_registry", Some(&name), None, false, "success", json!({ "enabled": req.enabled })).await;
    Ok(ApiEnvelope::ok(json!({ "tool_name": name, "updated": true })))
}

async fn tools_history(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<HistoryQuery>,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    if !user.role.can_view_audit() {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);
    let rows: Vec<(Uuid, String, String, Option<i32>, Option<String>, Option<String>, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            "SELECT id, tool_name, status, duration_ms, error_code, error_message, created_at FROM ai_tool_calls ORDER BY created_at DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await?;
    Ok(ApiEnvelope::ok(rows.into_iter().map(|r| json!({ "id": r.0, "tool_name": r.1, "status": r.2, "duration_ms": r.3, "error_code": r.4, "error_message": r.5, "created_at": r.6 })).collect()))
}

async fn read_context(State(state): State<AppState>, user: AuthUser, Path(cid): Path<Uuid>) -> AppResult<Json<ApiEnvelope<Value>>> {
    let owns: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM ai_conversations WHERE id = $1 AND user_id = $2").bind(cid).bind(user.id).fetch_optional(&state.db).await?;
    if owns.is_none() { return Err(AppError::NotFound("Conversation not found.".into())); }
    let ctx = get_patient_context(&state.db, cid).await;
    Ok(ApiEnvelope::ok(ctx.unwrap_or(Value::Null)))
}

async fn clear_context(State(state): State<AppState>, user: AuthUser, Path(cid): Path<Uuid>) -> AppResult<Json<ApiEnvelope<Value>>> {
    sqlx::query("DELETE FROM ai_patient_context WHERE conversation_id = $1 AND user_id = $2").bind(cid).bind(user.id).execute(&state.db).await?;
    Ok(ApiEnvelope::ok(json!({ "cleared": true })))
}

// ─── Direct Pharmacy / Billing / Radiology / Bed REST Handlers ──────────────

async fn pharmacy_stores(State(state): State<AppState>, _u: AuthUser) -> AppResult<Json<ApiEnvelope<Value>>> {
    const CACHE_KEY: &str = "aph:masters:pharmacy_stores";
    if let Some(cached) = state.realtime.cache_get(CACHE_KEY).await {
        if let Ok(val) = serde_json::from_str::<Value>(&cached) {
            return Ok(ApiEnvelope::ok(val));
        }
    }
    let val = Value::Array(state.his.get_pharmacy_stores().await?);
    if let Ok(serialized) = serde_json::to_string(&val) {
        state.realtime.cache_set(CACHE_KEY, &serialized, 600).await;
    }
    Ok(ApiEnvelope::ok(val))
}
async fn pharmacy_sales(State(state): State<AppState>, u: AuthUser, headers: HeaderMap, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_pharmacy() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let t = default_today_iso();
    let f = q.from.unwrap_or_else(|| t.clone());
    let to = q.to.unwrap_or(t);
    let data = state.his.get_pharmacy_sales_summary(&f, &to, q.include_zpatient.unwrap_or(false)).await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "pharmacy.sales", "pharmacy", None, None, false, "success", json!({ "from": f, "to": to }), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(data))
}
async fn pharmacy_stock(State(state): State<AppState>, u: AuthUser, headers: HeaderMap, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_pharmacy() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let data = state.his.get_pharmacy_stock(q.q.as_deref(), q.store_id.as_deref()).await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "pharmacy.stock", "pharmacy", q.store_id.as_deref(), None, false, "success", json!({ "rows": data.len() }), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(Value::Array(data)))
}
async fn pharmacy_low_stock(State(state): State<AppState>, u: AuthUser, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_pharmacy() { return Err(AppError::Forbidden("Not authorized.".into())); }
    Ok(ApiEnvelope::ok(Value::Array(state.his.get_low_stock_items(q.store_id.as_deref()).await?)))
}
async fn pharmacy_expiring(State(state): State<AppState>, u: AuthUser, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_pharmacy() { return Err(AppError::Forbidden("Not authorized.".into())); }
    Ok(ApiEnvelope::ok(state.his.get_expired_or_expiring_stock(q.days.unwrap_or(90), q.include_expired.unwrap_or(false), q.store_id.as_deref()).await?))
}
async fn pharmacy_meds(State(state): State<AppState>, _u: AuthUser, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    Ok(ApiEnvelope::ok(Value::Array(state.his.search_medications(q.q.as_deref().unwrap_or("")).await?)))
}
async fn pharmacy_po(State(state): State<AppState>, u: AuthUser, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_billing() { return Err(AppError::Forbidden("Not authorized.".into())); }
    Ok(ApiEnvelope::ok(Value::Array(state.his.get_purchase_orders(q.days.unwrap_or(30)).await?)))
}
async fn pharmacy_grn(State(state): State<AppState>, u: AuthUser, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_billing() { return Err(AppError::Forbidden("Not authorized.".into())); }
    Ok(ApiEnvelope::ok(Value::Array(state.his.get_grn_receipts(q.days.unwrap_or(30)).await?)))
}
async fn billing_revenue(State(state): State<AppState>, u: AuthUser, headers: HeaderMap, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_billing() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let t = default_today_iso();
    let f = q.from.unwrap_or_else(|| t.clone());
    let to = q.to.unwrap_or(t);
    let data = state.his.get_department_revenue(&f, &to).await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "billing.revenue", "billing", None, None, false, "success", json!({ "from": f, "to": to }), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(data))
}
async fn billing_collections(State(state): State<AppState>, u: AuthUser, headers: HeaderMap, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_billing() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let t = default_today_iso();
    let f = q.from.unwrap_or_else(|| t.clone());
    let to = q.to.unwrap_or(t);
    let data = state.his.get_billing_collections(&f, &to).await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "billing.collections", "billing", None, None, false, "success", json!({ "from": f, "to": to }), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(data))
}
async fn billing_stats(State(state): State<AppState>, u: AuthUser, headers: HeaderMap, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_billing() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let t = default_today_iso();
    let f = q.from.unwrap_or_else(|| t.clone());
    let to = q.to.unwrap_or(t);
    let data = state.his.get_billing_statistics(&f, &to).await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "billing.statistics", "billing", None, None, false, "success", json!({ "from": f, "to": to }), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(data))
}
async fn billing_outstanding(State(state): State<AppState>, u: AuthUser, headers: HeaderMap) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_billing() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let data = state.his.get_outstanding_receivables().await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "billing.outstanding", "billing", None, None, false, "success", json!({}), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(data))
}
async fn billing_running(State(state): State<AppState>, u: AuthUser, headers: HeaderMap, Path(ip_no): Path<String>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_billing() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let data = state.his.get_ip_running_charges(&ip_no).await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "billing.running_charges", "billing", Some(&ip_no), Some(&ip_no), true, "success", json!({}), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(data))
}
async fn radiology_reports(State(state): State<AppState>, u: AuthUser, headers: HeaderMap, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_radiology() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let t = default_today_iso();
    let data = state.his.search_radiology_reports(q.q.as_deref(), &q.from.unwrap_or_else(|| t.clone()), &q.to.unwrap_or(t), None, None).await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "radiology.reports", "radiology", None, q.q.as_deref(), true, "success", json!({}), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(data))
}
async fn radiology_stats(State(state): State<AppState>, u: AuthUser, headers: HeaderMap, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !u.role.can_access_radiology() { return Err(AppError::Forbidden("Not authorized.".into())); }
    let (ip, ua) = extract_client_meta(&headers);
    let t = default_today_iso();
    let data = state.his.get_radiology_statistics(&q.from.unwrap_or_else(|| t.clone()), &q.to.unwrap_or(t)).await?;
    write_audit_log_ctx(&state.db, Some(u.id), Some(u.role.as_str()), "radiology.statistics", "radiology", None, None, false, "success", json!({}), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(data))
}
async fn beds_availability(State(state): State<AppState>, _u: AuthUser, Query(q): Query<DomainQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    Ok(ApiEnvelope::ok(state.his.get_bed_availability(q.ward.as_deref()).await?))
}
