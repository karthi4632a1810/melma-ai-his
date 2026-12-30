pub mod ai;
pub mod auth;
pub mod chat;
pub mod exports;
pub mod hospital;
pub mod knowledge;
pub mod reports;
pub mod tools;

use std::sync::atomic::Ordering;

use axum::{
    body::Body,
    extract::State,
    http::{header, header::HeaderValue, Method, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use tower_http::{
    compression::CompressionLayer,
    cors::{AllowOrigin, CorsLayer},
    limit::RequestBodyLimitLayer,
    trace::TraceLayer,
};

use crate::{
    auth::{constant_time_eq, extract_cookie_value, CSRF_COOKIE_NAME, SESSION_COOKIE_NAME},
    his::ist_now_string,
    AppState,
};

async fn metrics_middleware(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let resp = next.run(req).await;
    state.metrics.http_requests_total.fetch_add(1, Ordering::Relaxed);
    if resp.status().is_server_error() {
        state.metrics.http_errors_5xx_total.fetch_add(1, Ordering::Relaxed);
    }
    resp
}

async fn metrics_handler(State(state): State<AppState>) -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
        state.metrics.render_prometheus(),
    )
}

/// Enforces double-submit CSRF protection on mutating requests authenticated via session cookie.
/// Requests authenticating with an explicit `Authorization: Bearer` header are exempt.
async fn csrf_protect(req: Request<Body>, next: Next) -> Response {
    let method = req.method();
    let is_mutating = matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    if is_mutating {
        let path = req.uri().path();
        let is_auth_entry = path == "/api/v1/auth/login" || path == "/api/v1/auth/register";
        let has_bearer = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.starts_with("Bearer "))
            .unwrap_or(false);
        if !is_auth_entry && !has_bearer {
            if extract_cookie_value(req.headers(), SESSION_COOKIE_NAME).is_some() {
                let csrf_cookie = extract_cookie_value(req.headers(), CSRF_COOKIE_NAME);
                let csrf_header = req
                    .headers()
                    .get("x-csrf-token")
                    .and_then(|v| v.to_str().ok())
                    .map(|s| s.trim().to_string());
                let valid = matches!(
                    (csrf_cookie.as_deref(), csrf_header.as_deref()),
                    (Some(c), Some(h)) if constant_time_eq(c, h)
                );
                if !valid {
                    return (
                        StatusCode::FORBIDDEN,
                        Json(json!({
                            "success": false,
                            "data": null,
                            "error": { "code": "CSRF_FAILED", "message": "Missing or invalid CSRF token." },
                            "meta": { "request_id": uuid::Uuid::new_v4().to_string(), "timestamp": chrono::Utc::now().to_rfc3339() }
                        })),
                    )
                        .into_response();
                }
            }
        }
    }
    next.run(req).await
}

pub fn build_router(state: AppState) -> Router {
    let origins: Vec<HeaderValue> = state
        .config
        .cors_allowed_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();

    let cors = if origins.is_empty() {
        CorsLayer::permissive()
    } else {
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([
                axum::http::header::AUTHORIZATION,
                axum::http::header::CONTENT_TYPE,
                axum::http::header::ACCEPT,
                axum::http::HeaderName::from_static("x-csrf-token"),
            ])
            .allow_credentials(true)
    };

    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/metrics", get(metrics_handler))
        .route("/api/v1/openapi.json", get(openapi_spec))
        .merge(auth::router())
        .merge(chat::router())
        .merge(ai::router())
        .merge(knowledge::router())
        .merge(hospital::router())
        .merge(exports::router())
        .merge(reports::router())
        .merge(tools::router())
        .layer(middleware::from_fn(csrf_protect))
        .layer(middleware::from_fn_with_state(state.clone(), metrics_middleware))
        .layer(RequestBodyLimitLayer::new(20 * 1024 * 1024))
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        .with_state(state)
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "aph-his-ai-backend",
        "timestamp_ist": ist_now_string()
    }))
}

async fn ready(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let db_ok = sqlx::query("SELECT 1").execute(&state.db).await.is_ok();
    let redis_ok = state.realtime.ping_redis().await;
    let status = if db_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (
        status,
        Json(json!({
            "status": if db_ok { "ready" } else { "degraded" },
            "postgres": db_ok,
            "redis": redis_ok,
            "timestamp_ist": ist_now_string()
        })),
    )
}

async fn openapi_spec() -> Json<Value> {
    Json(json!({
        "openapi": "3.0.3",
        "info": {
            "title": "Melma AI API",
            "version": "1.0.0",
            "description": "AOSTA HIS Hospital Intelligence & Real-Time Staff Messaging API"
        },
        "paths": {
            "/health": { "get": { "summary": "Liveness check" } },
            "/ready": { "get": { "summary": "Readiness check (PostgreSQL & Redis)" } },
            "/api/v1/auth/login": { "post": { "summary": "Staff login" } },
            "/api/v1/auth/register": { "post": { "summary": "Register staff account" } },
            "/api/v1/auth/me": { "get": { "summary": "Current user profile" } },
            "/api/v1/chat/completions": { "post": { "summary": "AI Hospital Intelligence Agent (JSON or SSE)" } },
            "/api/v1/chat/history": { "get": { "summary": "List AI conversations and messages" } },
            "/api/v1/ai/knowledge": { "get": { "summary": "List knowledge documents" }, "post": { "summary": "Create knowledge document" } },
            "/api/v1/ai/knowledge/upload": { "post": { "summary": "Upload MD/TXT/JSON/DOCX/PDF knowledge document" } },
            "/api/v1/ai/knowledge/test": { "post": { "summary": "Test assistant against knowledge base" } },
            "/api/v1/patients/search": { "get": { "summary": "Search OP/IP patients safely" } },
            "/api/v1/patients/{id}": { "get": { "summary": "Authorized patient profile" } },
            "/api/v1/patients/{id}/op": { "get": { "summary": "Patient OP visit history" } },
            "/api/v1/patients/{id}/ip": { "get": { "summary": "Patient IP admission/discharge history" } },
            "/api/v1/patients/{id}/labs": { "get": { "summary": "Patient OP/IP lab orders" } },
            "/api/v1/patients/{id}/discharge": { "get": { "summary": "Sanitized IP discharge summary" } },
            "/api/v1/op/statistics": { "get": { "summary": "OP counts separating ZPATIENT (ID 62)" } },
            "/api/v1/ip/census": { "get": { "summary": "IP census (OPENING + ADM - DIS = ACTIVE)" } },
            "/api/v1/ip/active": { "get": { "summary": "Live active occupied inpatient list" } },
            "/api/v1/conversations": { "get": { "summary": "List staff chat conversations" }, "post": { "summary": "Create conversation" } },
            "/api/v1/conversations/{id}/messages": { "get": { "summary": "Fetch messages" }, "post": { "summary": "Send message" } },
            "/ws": { "get": { "summary": "Authenticated real-time WebSocket" } }
        }
    }))
}
