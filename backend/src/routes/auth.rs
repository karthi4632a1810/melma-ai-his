use axum::{
    extract::{Path, Query, State},
    http::{header, header::HeaderValue, HeaderMap},
    routing::{get, patch, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    auth::{
        build_csrf_cookie, build_session_cookie, clear_auth_cookie, hash_password, issue_jwt,
        verify_password, AuthUser, Role, CSRF_COOKIE_NAME, SESSION_COOKIE_NAME,
    },
    db::{extract_client_meta, write_audit_log, write_audit_log_ctx},
    error::{ApiEnvelope, AppError, AppResult},
    AppState,
};

fn build_auth_cookies(config: &crate::config::AppConfig, token: &str) -> AppResult<HeaderMap> {
    let csrf_tok = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let mut headers = HeaderMap::new();
    let sess = HeaderValue::from_str(&build_session_cookie(config, token))
        .map_err(|_| AppError::Internal("invalid session cookie header".into()))?;
    let csrf = HeaderValue::from_str(&build_csrf_cookie(config, &csrf_tok))
        .map_err(|_| AppError::Internal("invalid csrf cookie header".into()))?;
    headers.append(header::SET_COOKIE, sess);
    headers.append(header::SET_COOKIE, csrf);
    Ok(headers)
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub identifier: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub username: String,
    pub full_name: String,
    pub password: String,
    pub department_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub user: Value,
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserRequest {
    pub role: Option<String>,
    pub can_view_sensitive_phi: Option<bool>,
    pub is_active: Option<bool>,
    pub department_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LimitQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/register", post(register))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/auth/ws-ticket", post(ws_ticket))
        .route("/api/v1/auth/me", get(me))
        .route("/api/v1/admin/users", get(list_users))
        .route("/api/v1/admin/users/:id", patch(update_user))
        .route("/api/v1/admin/audit-logs", get(list_audit_logs))
        .route("/api/v1/admin/ai-usage", get(list_ai_usage))
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> AppResult<(HeaderMap, Json<ApiEnvelope<AuthResponse>>)> {
    let (ip, ua) = extract_client_meta(&headers);
    let ident = req.identifier.trim().to_ascii_lowercase();
    if ident.is_empty() || req.password.is_empty() {
        return Err(AppError::Validation("Username/email and password are required.".into()));
    }

    let row: Option<(Uuid, String, String, String, String, String, Vec<i32>, bool, bool)> = sqlx::query_as(
        r#"
        SELECT id, email, username, full_name, password_hash, role, department_ids, can_view_sensitive_phi, is_active
        FROM users
        WHERE LOWER(email) = $1 OR LOWER(username) = $1
        LIMIT 1
        "#,
    )
    .bind(&ident)
    .fetch_optional(&state.db)
    .await?;

    let Some((id, email, username, full_name, pw_hash, role_s, dept_ids, can_phi, is_active)) = row else {
        return Err(AppError::Unauthorized("Invalid credentials.".into()));
    };
    if !is_active {
        return Err(AppError::Forbidden("Account is disabled.".into()));
    }

    // Per-account brute-force lockout: 5+ failed attempts within 15 minutes.
    let (recent_fails,): (i64,) = sqlx::query_as(
        r#"
        SELECT COUNT(*) FROM audit_logs
        WHERE action = 'auth.login_failed'
          AND resource_id = $1
          AND created_at > NOW() - INTERVAL '15 minutes'
        "#,
    )
    .bind(id.to_string())
    .fetch_one(&state.db)
    .await
    .unwrap_or((0,));
    if recent_fails >= 5 {
        write_audit_log_ctx(
            &state.db, Some(id), Some(&role_s), "auth.login_locked", "user",
            Some(&id.to_string()), None, false, "denied",
            json!({ "recent_fails": recent_fails }), ip.as_deref(), ua.as_deref(),
        )
        .await;
        return Err(AppError::TooManyRequests(
            "Too many failed login attempts. Please wait 15 minutes before trying again.".into(),
        ));
    }

    if !verify_password(&req.password, &pw_hash) {
        write_audit_log_ctx(
            &state.db, Some(id), Some(&role_s), "auth.login_failed", "user",
            Some(&id.to_string()), None, false, "denied",
            json!({}), ip.as_deref(), ua.as_deref(),
        )
        .await;
        return Err(AppError::Unauthorized("Invalid credentials.".into()));
    }

    let user = AuthUser {
        id,
        username: username.clone(),
        email: email.clone(),
        full_name: full_name.clone(),
        role: Role::from_str(&role_s),
        department_ids: dept_ids,
        can_view_sensitive_phi: can_phi,
    };
    let token = issue_jwt(&state.config.jwt_secret, state.config.jwt_ttl_hours, &user)?;

    let _ = sqlx::query("UPDATE users SET last_login_at = NOW() WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await;

    write_audit_log_ctx(
        &state.db, Some(id), Some(&role_s), "auth.login", "user",
        Some(&id.to_string()), None, false, "success",
        json!({}), ip.as_deref(), ua.as_deref(),
    )
    .await;

    let cookies = build_auth_cookies(&state.config, &token)?;
    Ok((
        cookies,
        ApiEnvelope::ok(AuthResponse {
            token,
            user: json!({
                "id": user.id,
                "email": user.email,
                "username": user.username,
                "full_name": user.full_name,
                "role": user.role.as_str(),
                "can_view_sensitive_phi": user.can_view_sensitive(),
                "department_ids": user.department_ids
            }),
        }),
    ))
}

async fn register(
    State(state): State<AppState>,
    Json(req): Json<RegisterRequest>,
) -> AppResult<(HeaderMap, Json<ApiEnvelope<AuthResponse>>)> {
    if !state.config.allow_self_registration {
        return Err(AppError::Forbidden(
            "Self-registration is disabled. Contact your hospital administrator for an account.".into(),
        ));
    }
    let email = req.email.trim().to_ascii_lowercase();
    let username = req.username.trim().to_ascii_lowercase();
    let full_name = req.full_name.trim().to_string();

    if !email.contains('@') || username.len() < 3 || full_name.len() < 2 {
        return Err(AppError::Validation("Valid email, username (3+ chars), and full name are required.".into()));
    }
    if req.password.len() < 8 {
        return Err(AppError::Validation("Password must be at least 8 characters.".into()));
    }

    let pw_hash = hash_password(&req.password)?;
    let res = sqlx::query_as::<_, (Uuid,)>(
        r#"
        INSERT INTO users (email, username, full_name, password_hash, role, department_name, can_view_sensitive_phi)
        VALUES ($1, $2, $3, $4, 'staff', $5, FALSE)
        RETURNING id
        "#,
    )
    .bind(&email)
    .bind(&username)
    .bind(&full_name)
    .bind(&pw_hash)
    .bind(req.department_name.as_deref())
    .fetch_one(&state.db)
    .await;

    let (id,) = res.map_err(|_| AppError::Conflict("Email or username already exists.".into()))?;

    // Auto-join broadcast announcement channel.
    if let Ok(Some((ch_id,))) = sqlx::query_as::<_, (Uuid,)>(
        "SELECT id FROM conversations WHERE kind = 'announcement' ORDER BY created_at ASC LIMIT 1",
    )
    .fetch_optional(&state.db)
    .await
    {
        let _ = sqlx::query(
            "INSERT INTO conversation_members (conversation_id, user_id, member_role) VALUES ($1, $2, 'member') ON CONFLICT DO NOTHING",
        )
        .bind(ch_id)
        .bind(id)
        .execute(&state.db)
        .await;
    }

    let user = AuthUser {
        id,
        username: username.clone(),
        email: email.clone(),
        full_name: full_name.clone(),
        role: Role::Staff,
        department_ids: Vec::new(),
        can_view_sensitive_phi: false,
    };
    let token = issue_jwt(&state.config.jwt_secret, state.config.jwt_ttl_hours, &user)?;

    let cookies = build_auth_cookies(&state.config, &token)?;
    Ok((
        cookies,
        ApiEnvelope::ok(AuthResponse {
            token,
            user: json!({
                "id": user.id,
                "email": user.email,
                "username": user.username,
                "full_name": user.full_name,
                "role": user.role.as_str(),
                "can_view_sensitive_phi": false
            }),
        }),
    ))
}

async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<(HeaderMap, Json<ApiEnvelope<Value>>)> {
    let (ip, ua) = extract_client_meta(&headers);
    let mut resp_headers = HeaderMap::new();
    let clear_sess = HeaderValue::from_str(&clear_auth_cookie(&state.config, SESSION_COOKIE_NAME, true))
        .map_err(|_| AppError::Internal("invalid clear session cookie".into()))?;
    let clear_csrf = HeaderValue::from_str(&clear_auth_cookie(&state.config, CSRF_COOKIE_NAME, false))
        .map_err(|_| AppError::Internal("invalid clear csrf cookie".into()))?;
    resp_headers.append(header::SET_COOKIE, clear_sess);
    resp_headers.append(header::SET_COOKIE, clear_csrf);
    write_audit_log_ctx(
        &state.db, None, None, "auth.logout", "user", None, None, false, "success",
        json!({}), ip.as_deref(), ua.as_deref(),
    )
    .await;
    Ok((resp_headers, ApiEnvelope::ok(json!({ "logged_out": true }))))
}

async fn ws_ticket(
    State(state): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    let ticket = state.realtime.issue_ws_ticket(user.id).await;
    Ok(ApiEnvelope::ok(json!({
        "ticket": ticket,
        "expires_in_secs": 30
    })))
}

async fn me(user: AuthUser) -> AppResult<Json<ApiEnvelope<Value>>> {
    Ok(ApiEnvelope::ok(json!({
        "id": user.id,
        "username": user.username,
        "email": user.email,
        "full_name": user.full_name,
        "role": user.role.as_str(),
        "department_ids": user.department_ids,
        "can_view_sensitive_phi": user.can_view_sensitive()
    })))
}

async fn list_users(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<LimitQuery>,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    if !user.role.can_view_audit() {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);
    let rows: Vec<(Uuid, String, String, String, String, Option<String>, bool, bool, Option<chrono::DateTime<chrono::Utc>>)> =
        sqlx::query_as(
            r#"
            SELECT id, email, username, full_name, role, department_name, can_view_sensitive_phi, is_active, last_login_at
            FROM users
            ORDER BY created_at DESC
            LIMIT $1 OFFSET $2
            "#,
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await?;

    Ok(ApiEnvelope::ok(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.0, "email": r.1, "username": r.2, "full_name": r.3,
                    "role": r.4, "department_name": r.5, "can_view_sensitive_phi": r.6,
                    "is_active": r.7, "last_login_at": r.8
                })
            })
            .collect(),
    ))
}

async fn update_user(
    State(state): State<AppState>,
    admin: AuthUser,
    Path(target_id): Path<Uuid>,
    Json(req): Json<UpdateUserRequest>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if admin.role != Role::Admin {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    if let Some(ref r) = req.role {
        if !matches!(r.as_str(), "admin" | "doctor" | "nurse" | "lab_tech" | "front_office" | "staff") {
            return Err(AppError::Validation("Invalid role.".into()));
        }
    }
    sqlx::query(
        r#"
        UPDATE users
        SET role = COALESCE($2, role),
            can_view_sensitive_phi = COALESCE($3, can_view_sensitive_phi),
            is_active = COALESCE($4, is_active),
            department_name = COALESCE($5, department_name),
            updated_at = NOW()
        WHERE id = $1
        "#,
    )
    .bind(target_id)
    .bind(req.role.as_deref())
    .bind(req.can_view_sensitive_phi)
    .bind(req.is_active)
    .bind(req.department_name.as_deref())
    .execute(&state.db)
    .await?;

    write_audit_log(
        &state.db,
        Some(admin.id),
        Some(admin.role.as_str()),
        "admin.user_updated",
        "user",
        Some(&target_id.to_string()),
        None,
        false,
        "success",
        json!({ "role": req.role, "is_active": req.is_active, "can_view_sensitive_phi": req.can_view_sensitive_phi }),
    )
    .await;

    Ok(ApiEnvelope::ok(json!({ "id": target_id, "updated": true })))
}

async fn list_audit_logs(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<LimitQuery>,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    if !user.role.can_view_audit() {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let rows: Vec<(Uuid, Option<String>, String, String, Option<String>, bool, String, Value, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, actor_role, action, resource_type, patient_ref, phi_accessed, outcome, details, created_at
            FROM audit_logs
            ORDER BY created_at DESC
            LIMIT $1
            "#,
        )
        .bind(limit)
        .fetch_all(&state.db)
        .await?;

    Ok(ApiEnvelope::ok(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.0, "actor_role": r.1, "action": r.2, "resource_type": r.3,
                    "patient_ref": r.4, "phi_accessed": r.5, "outcome": r.6,
                    "details": r.7, "created_at": r.8
                })
            })
            .collect(),
    ))
}

async fn list_ai_usage(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<LimitQuery>,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    if !user.role.can_view_audit() {
        return Err(AppError::Forbidden("Admin privileges required.".into()));
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let rows: Vec<(Uuid, String, String, i32, i32, i32, i32, i32, String, Vec<String>, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, provider_id, model_name, prompt_tokens, completion_tokens, total_tokens, tool_iterations, latency_ms, status, switched_from, created_at
            FROM ai_usage_logs
            ORDER BY created_at DESC
            LIMIT $1
            "#,
        )
        .bind(limit)
        .fetch_all(&state.db)
        .await?;

    Ok(ApiEnvelope::ok(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.0, "provider_id": r.1, "model_name": r.2,
                    "prompt_tokens": r.3, "completion_tokens": r.4, "total_tokens": r.5,
                    "tool_iterations": r.6, "latency_ms": r.7, "status": r.8,
                    "switched_from": r.9, "created_at": r.10
                })
            })
            .collect(),
    ))
}
