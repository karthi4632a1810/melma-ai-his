use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    async_trait,
    extract::FromRequestParts,
    http::{header, request::Parts, HeaderMap},
};
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{config::AppConfig, error::AppError, AppState};

pub const SESSION_COOKIE_NAME: &str = "aph_session";
pub const CSRF_COOKIE_NAME: &str = "aph_csrf";

pub fn extract_cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    for hdr in headers.get_all(header::COOKIE) {
        if let Ok(raw) = hdr.to_str() {
            for part in raw.split(';') {
                if let Some((k, v)) = part.trim().split_once('=') {
                    if k.trim() == name {
                        let val = v.trim();
                        if !val.is_empty() {
                            return Some(val.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() || ab.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn build_session_cookie(config: &AppConfig, token: &str) -> String {
    let max_age = (config.jwt_ttl_hours.max(1)) * 3600;
    let secure = if config.cookie_secure { "; Secure" } else { "" };
    format!("{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}")
}

pub fn build_csrf_cookie(config: &AppConfig, csrf_token: &str) -> String {
    let max_age = (config.jwt_ttl_hours.max(1)) * 3600;
    let secure = if config.cookie_secure { "; Secure" } else { "" };
    format!("{CSRF_COOKIE_NAME}={csrf_token}; SameSite=Lax; Path=/; Max-Age={max_age}{secure}")
}

pub fn clear_auth_cookie(config: &AppConfig, name: &str, http_only: bool) -> String {
    let ho = if http_only { "; HttpOnly" } else { "" };
    let secure = if config.cookie_secure { "; Secure" } else { "" };
    format!("{name}=; Path=/; SameSite=Lax; Max-Age=0{ho}{secure}")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    Doctor,
    Nurse,
    LabTech,
    FrontOffice,
    Staff,
}

impl Role {
    pub fn from_str(s: &str) -> Self {
        match s {
            "admin" => Role::Admin,
            "doctor" => Role::Doctor,
            "nurse" => Role::Nurse,
            "lab_tech" => Role::LabTech,
            "front_office" => Role::FrontOffice,
            _ => Role::Staff,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Doctor => "doctor",
            Role::Nurse => "nurse",
            Role::LabTech => "lab_tech",
            Role::FrontOffice => "front_office",
            Role::Staff => "staff",
        }
    }

    pub fn can_manage_knowledge(&self) -> bool {
        matches!(self, Role::Admin)
    }

    pub fn can_view_audit(&self) -> bool {
        matches!(self, Role::Admin)
    }

    pub fn can_access_clinical_data(&self) -> bool {
        matches!(
            self,
            Role::Admin | Role::Doctor | Role::Nurse | Role::LabTech | Role::FrontOffice
        )
    }

    pub fn can_access_discharge_summary(&self) -> bool {
        matches!(self, Role::Admin | Role::Doctor | Role::Nurse)
    }

    pub fn can_access_lab_results(&self) -> bool {
        matches!(self, Role::Admin | Role::Doctor | Role::Nurse | Role::LabTech)
    }

    pub fn can_access_census(&self) -> bool {
        matches!(
            self,
            Role::Admin | Role::Doctor | Role::Nurse | Role::FrontOffice | Role::LabTech | Role::Staff
        )
    }

    pub fn can_access_pharmacy(&self) -> bool {
        matches!(self, Role::Admin | Role::Doctor | Role::Nurse | Role::FrontOffice)
    }

    pub fn can_access_billing(&self) -> bool {
        matches!(self, Role::Admin | Role::FrontOffice | Role::Doctor)
    }

    pub fn can_access_radiology(&self) -> bool {
        matches!(self, Role::Admin | Role::Doctor | Role::Nurse | Role::LabTech)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub username: String,
    pub email: String,
    pub full_name: String,
    pub role: String,
    pub department_ids: Vec<i32>,
    pub can_view_sensitive_phi: bool,
    pub exp: usize,
    pub iat: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuthUser {
    pub id: Uuid,
    pub username: String,
    pub email: String,
    pub full_name: String,
    pub role: Role,
    pub department_ids: Vec<i32>,
    pub can_view_sensitive_phi: bool,
}

impl AuthUser {
    pub fn can_view_sensitive(&self) -> bool {
        self.can_view_sensitive_phi || self.role == Role::Admin || self.role == Role::Doctor
    }
}

pub fn hash_password(plain: &str) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(plain.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(format!("password hashing failed: {e}")))
}

pub fn verify_password(plain: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .ok()
        .and_then(|parsed| Argon2::default().verify_password(plain.as_bytes(), &parsed).ok())
        .is_some()
}

pub fn issue_jwt(
    secret: &str,
    ttl_hours: i64,
    user: &AuthUser,
) -> Result<String, AppError> {
    let now = Utc::now();
    let exp = now + Duration::hours(ttl_hours.max(1));
    let claims = Claims {
        sub: user.id,
        username: user.username.clone(),
        email: user.email.clone(),
        full_name: user.full_name.clone(),
        role: user.role.as_str().to_string(),
        department_ids: user.department_ids.clone(),
        can_view_sensitive_phi: user.can_view_sensitive_phi,
        iat: now.timestamp() as usize,
        exp: exp.timestamp() as usize,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| AppError::Internal(format!("token signing failed: {e}")))
}

pub fn decode_jwt(secret: &str, token: &str) -> Result<AuthUser, AppError> {
    let validation = Validation::default();
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .map_err(|_| AppError::Unauthorized("Invalid or expired authentication token.".into()))?;
    let c = data.claims;
    Ok(AuthUser {
        id: c.sub,
        username: c.username,
        email: c.email,
        full_name: c.full_name,
        role: Role::from_str(&c.role),
        department_ids: c.department_ids,
        can_view_sensitive_phi: c.can_view_sensitive_phi,
    })
}

#[async_trait]
impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let auth_header = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok());

        let token = if let Some(h) = auth_header {
            h.strip_prefix("Bearer ").map(|t| t.trim().to_string())
        } else {
            extract_cookie_value(&parts.headers, SESSION_COOKIE_NAME)
        };

        let token = token
            .filter(|t| !t.is_empty())
            .ok_or_else(|| AppError::Unauthorized("Missing authentication token or session cookie.".into()))?;

        let user = decode_jwt(&state.config.jwt_secret, &token)?;

        // Confirm account is still active in PostgreSQL.
        let active: Option<(bool, String, bool)> = sqlx::query_as(
            "SELECT is_active, role, can_view_sensitive_phi FROM users WHERE id = $1",
        )
        .bind(user.id)
        .fetch_optional(&state.db)
        .await?;

        match active {
            Some((true, role, can_phi)) => Ok(AuthUser {
                role: Role::from_str(&role),
                can_view_sensitive_phi: can_phi,
                ..user
            }),
            _ => Err(AppError::Unauthorized("User account is inactive or removed.".into())),
        }
    }
}
