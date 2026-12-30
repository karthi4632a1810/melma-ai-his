use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    auth::AuthUser,
    db::{extract_client_meta, write_audit_log, write_audit_log_ctx},
    error::{ApiEnvelope, AppError, AppResult},
    his::ist_today,
    AppState,
};

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub date: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RangeQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub department: Option<String>,
    pub ward: Option<String>,
    pub patient_type: Option<String>,
    pub report_type: Option<String>,
    pub scope: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MasterQuery {
    pub department: Option<String>,
    pub query: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/his/health", get(his_health))
        .route("/api/v1/patients/search", get(search_patients))
        .route("/api/v1/patients/:id", get(patient_detail))
        .route("/api/v1/patients/:id/op", get(patient_op))
        .route("/api/v1/patients/:id/ip", get(patient_ip))
        .route("/api/v1/patients/:id/labs", get(patient_labs))
        .route("/api/v1/patients/:id/labs/:order_id", get(patient_lab_detail))
        .route("/api/v1/patients/:id/discharge", get(patient_discharge))
        .route("/api/v1/patients/:id/journey", get(patient_journey))
        .route("/api/v1/op/statistics", get(op_statistics))
        .route("/api/v1/ip/census", get(ip_census))
        .route("/api/v1/ip/active", get(ip_active))
        .route("/api/v1/masters/departments", get(departments))
        .route("/api/v1/masters/wards", get(wards))
        .route("/api/v1/masters/doctors", get(doctors))
        .route("/api/v1/masters/patient-types", get(patient_types))
        .route("/api/v1/masters/lab-tests", get(lab_tests))
}

async fn his_health(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let (ok, latency_ms, detail) = state.his.client.health_check().await;
    let (server_time_ist, error) = if ok { (detail, None) } else { (None, detail) };
    Ok(ApiEnvelope::ok(json!({
        "ok": ok,
        "latency_ms": latency_ms,
        "server_time_ist": server_time_ist,
        "error": error,
        "lab_reports_via_querybuilder": true,
        "login_required_for_data": false,
        "his_html_auth_configured": state.his.client.has_his_credentials(),
        "read_only": true
    })))
}

async fn search_patients(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<SearchQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_clinical_data() {
        return Err(AppError::Forbidden("Not authorized to search patients.".into()));
    }
    let matches = state.his.find_patient(&q.q, q.date.as_deref()).await?;
    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "patient.search", "patient", None, Some(&q.q), true, "success", json!({ "count": matches.len() })).await;
    Ok(ApiEnvelope::ok(json!({ "query": q.q, "count": matches.len(), "matches": matches })))
}

async fn patient_detail(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_clinical_data() {
        return Err(AppError::Forbidden("Not authorized to view patient details.".into()));
    }
    let (ip, ua) = extract_client_meta(&headers);
    let profile = state
        .his
        .get_patient_profile(
            &id,
            None,
            user.can_view_sensitive(),
            user.role.can_access_lab_results(),
            user.role.can_access_discharge_summary(),
        )
        .await?;
    write_audit_log_ctx(&state.db, Some(user.id), Some(user.role.as_str()), "patient.view", "patient", Some(&profile.uhid), Some(&profile.uhid), true, "success", json!({}), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(serde_json::to_value(profile).unwrap_or(Value::Null)))
}

async fn patient_op(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Query(q): Query<RangeQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_clinical_data() {
        return Err(AppError::Forbidden("Not authorized to view OP history.".into()));
    }
    let today = ist_today();
    let from = q.from.unwrap_or_else(|| (today - chrono::Duration::days(180)).format("%Y-%m-%d").to_string());
    let to = q.to.unwrap_or_else(|| today.format("%Y-%m-%d").to_string());
    let (reg, name) = if id.chars().all(|c| c.is_ascii_digit()) { (id.as_str(), "") } else { ("", id.as_str()) };
    let visits = state.his.get_op_visits(&from, &to, reg, name, "0", "all", user.can_view_sensitive()).await?;
    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "patient.op", "patient", Some(&id), Some(&id), true, "success", json!({ "count": visits.len() })).await;
    Ok(ApiEnvelope::ok(json!({ "from": from, "to": to, "count": visits.len(), "visits": visits })))
}

async fn patient_ip(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Query(q): Query<RangeQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_clinical_data() {
        return Err(AppError::Forbidden("Not authorized to view IP history.".into()));
    }
    let today = ist_today();
    let from = q.from.unwrap_or_else(|| (today - chrono::Duration::days(180)).format("%Y-%m-%d").to_string());
    let to = q.to.unwrap_or_else(|| today.format("%Y-%m-%d").to_string());
    let (reg, ip, name) = if id.to_ascii_uppercase().starts_with("IP") {
        ("", id.as_str(), "")
    } else if id.chars().all(|c| c.is_ascii_digit()) {
        (id.as_str(), "", "")
    } else {
        ("", "", id.as_str())
    };
    let adm = state.his.get_ip_movements(&from, &to, "0", reg, ip, name, "0", "0", "all", user.can_view_sensitive()).await?;
    let dis = state.his.get_ip_movements(&from, &to, "1", reg, ip, name, "0", "0", "all", user.can_view_sensitive()).await?;
    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "patient.ip", "patient", Some(&id), Some(&id), true, "success", json!({ "admissions": adm.len(), "discharges": dis.len() })).await;
    Ok(ApiEnvelope::ok(json!({ "from": from, "to": to, "admissions": adm, "discharges": dis })))
}

async fn patient_labs(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Query(q): Query<RangeQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_lab_results() {
        return Err(AppError::Forbidden("Not authorized to view laboratory records.".into()));
    }
    let today = ist_today();
    let from = q.from.unwrap_or_else(|| (today - chrono::Duration::days(30)).format("%Y-%m-%d").to_string());
    let to = q.to.unwrap_or_else(|| today.format("%Y-%m-%d").to_string());
    let scope = q.scope.unwrap_or_else(|| "all".into());
    let (reg, ip, name) = if id.to_ascii_uppercase().starts_with("IP") {
        ("", id.as_str(), "")
    } else if id.chars().all(|c| c.is_ascii_digit()) {
        (id.as_str(), "", "")
    } else {
        ("", "", id.as_str())
    };
    let orders = state.his.get_lab_orders(&from, &to, reg, ip, name, &scope, true).await?;
    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "patient.labs", "lab", Some(&id), Some(&id), true, "success", json!({ "count": orders.len() })).await;
    Ok(ApiEnvelope::ok(json!({ "from": from, "to": to, "scope": scope, "count": orders.len(), "orders": orders })))
}

async fn patient_lab_detail(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, order_id)): Path<(String, String)>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_lab_results() {
        return Err(AppError::Forbidden("Not authorized to view laboratory results.".into()));
    }
    let report = state.his.get_detailed_lab_report(&order_id, false).await?;
    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "patient.lab_detail", "lab", Some(&order_id), Some(&id), true, "success", json!({})).await;
    Ok(ApiEnvelope::ok(serde_json::to_value(report).unwrap_or(Value::Null)))
}

async fn patient_discharge(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_discharge_summary() {
        return Err(AppError::Forbidden("Not authorized to view discharge summaries.".into()));
    }
    let summaries = state.his.get_discharge_summaries(&id, None).await?;
    write_audit_log(&state.db, Some(user.id), Some(user.role.as_str()), "patient.discharge", "discharge_summary", Some(&id), Some(&id), true, "success", json!({ "count": summaries.len() })).await;
    Ok(ApiEnvelope::ok(json!({ "count": summaries.len(), "summaries": summaries })))
}

async fn patient_journey(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_clinical_data() {
        return Err(AppError::Forbidden("Not authorized to view patient journey.".into()));
    }
    let (ip, ua) = extract_client_meta(&headers);
    let events = state.his.get_patient_journey(&id, user.role.can_access_lab_results(), user.role.can_access_discharge_summary()).await?;
    write_audit_log_ctx(&state.db, Some(user.id), Some(user.role.as_str()), "patient.journey", "patient", Some(&id), Some(&id), true, "success", json!({ "events": events.len() }), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(json!({ "patient_id": id, "events": events })))
}

async fn op_statistics(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<RangeQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_census() {
        return Err(AppError::Forbidden("Not authorized to view OP statistics.".into()));
    }
    let today = ist_today().format("%Y-%m-%d").to_string();
    let from = q.from.unwrap_or_else(|| today.clone());
    let to = q.to.unwrap_or(today);
    let pt = q.patient_type.unwrap_or_else(|| "original".into());
    let stats = state.his.get_op_statistics(&from, &to, q.department.as_deref(), &pt).await?;
    Ok(ApiEnvelope::ok(serde_json::to_value(stats).unwrap_or(Value::Null)))
}

async fn ip_census(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<RangeQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_census() {
        return Err(AppError::Forbidden("Not authorized to view IP census.".into()));
    }
    let today = ist_today().format("%Y-%m-%d").to_string();
    let from = q.from.unwrap_or_else(|| today.clone());
    let to = q.to.unwrap_or(today);
    let pt = q.patient_type.unwrap_or_else(|| "original".into());
    let rpt = q.report_type.unwrap_or_else(|| "1".into());
    let census = state.his.get_ip_census(&from, &to, &rpt, "0", "0", &pt).await?;
    Ok(ApiEnvelope::ok(serde_json::to_value(census).unwrap_or(Value::Null)))
}

async fn ip_active(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Query(q): Query<RangeQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_clinical_data() {
        return Err(AppError::Forbidden("Not authorized to view active inpatients.".into()));
    }
    let (ip, ua) = extract_client_meta(&headers);
    let date = q.date.unwrap_or_else(|| ist_today().format("%Y-%m-%d").to_string());
    let pt = q.patient_type.unwrap_or_else(|| "original".into());
    let rows = state.his.get_active_inpatients(&date, q.department.as_deref(), q.ward.as_deref(), &pt).await?;
    write_audit_log_ctx(&state.db, Some(user.id), Some(user.role.as_str()), "ip.active", "ip_list", None, None, true, "success", json!({ "count": rows.len(), "patient_type": pt }), ip.as_deref(), ua.as_deref()).await;
    Ok(ApiEnvelope::ok(json!({ "date": date, "patient_type": pt, "count": rows.len(), "inpatients": rows })))
}

fn normalized_cache_suffix(raw: Option<&str>) -> String {
    raw.map(|s| {
        s.trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == ' ')
            .take(64)
            .collect::<String>()
            .replace(' ', "_")
    })
    .filter(|s| !s.is_empty())
    .unwrap_or_else(|| "all".into())
}

async fn departments(State(state): State<AppState>, _user: AuthUser) -> AppResult<Json<ApiEnvelope<Value>>> {
    const CACHE_KEY: &str = "aph:masters:departments";
    if let Some(cached) = state.realtime.cache_get(CACHE_KEY).await {
        if let Ok(val) = serde_json::from_str::<Value>(&cached) {
            return Ok(ApiEnvelope::ok(val));
        }
    }
    let val = serde_json::to_value(state.his.get_departments().await?).unwrap_or(Value::Null);
    if let Ok(serialized) = serde_json::to_string(&val) {
        state.realtime.cache_set(CACHE_KEY, &serialized, 600).await;
    }
    Ok(ApiEnvelope::ok(val))
}

async fn wards(State(state): State<AppState>, _user: AuthUser, Query(q): Query<MasterQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    let key = format!("aph:masters:wards:{}", normalized_cache_suffix(q.department.as_deref()));
    if let Some(cached) = state.realtime.cache_get(&key).await {
        if let Ok(val) = serde_json::from_str::<Value>(&cached) {
            return Ok(ApiEnvelope::ok(val));
        }
    }
    let val = serde_json::to_value(state.his.get_wards(q.department.as_deref()).await?).unwrap_or(Value::Null);
    if let Ok(serialized) = serde_json::to_string(&val) {
        state.realtime.cache_set(&key, &serialized, 600).await;
    }
    Ok(ApiEnvelope::ok(val))
}

async fn doctors(State(state): State<AppState>, _user: AuthUser, Query(q): Query<MasterQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    let key = format!("aph:masters:doctors:{}", normalized_cache_suffix(q.department.as_deref()));
    if let Some(cached) = state.realtime.cache_get(&key).await {
        if let Ok(val) = serde_json::from_str::<Value>(&cached) {
            return Ok(ApiEnvelope::ok(val));
        }
    }
    let val = serde_json::to_value(state.his.get_doctors(q.department.as_deref()).await?).unwrap_or(Value::Null);
    if let Ok(serialized) = serde_json::to_string(&val) {
        state.realtime.cache_set(&key, &serialized, 600).await;
    }
    Ok(ApiEnvelope::ok(val))
}

async fn patient_types(State(state): State<AppState>, _user: AuthUser) -> AppResult<Json<ApiEnvelope<Value>>> {
    const CACHE_KEY: &str = "aph:masters:patient_types";
    if let Some(cached) = state.realtime.cache_get(CACHE_KEY).await {
        if let Ok(val) = serde_json::from_str::<Value>(&cached) {
            return Ok(ApiEnvelope::ok(val));
        }
    }
    let val = serde_json::to_value(state.his.get_patient_types().await?).unwrap_or(Value::Null);
    if let Ok(serialized) = serde_json::to_string(&val) {
        state.realtime.cache_set(CACHE_KEY, &serialized, 600).await;
    }
    Ok(ApiEnvelope::ok(val))
}

async fn lab_tests(State(state): State<AppState>, _user: AuthUser, Query(q): Query<MasterQuery>) -> AppResult<Json<ApiEnvelope<Value>>> {
    let items = state.his.list_lab_tests(q.query.as_deref().unwrap_or("")).await?;
    Ok(ApiEnvelope::ok(Value::Array(items)))
}
