use std::env;

#[derive(Debug, Clone)]
pub struct LlmProviderConfig {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub is_local: bool,
    pub supports_tools: bool,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub database_url: String,
    pub redis_url: String,
    pub jwt_secret: String,
    pub jwt_ttl_hours: i64,
    pub cookie_secure: bool,
    pub cors_allowed_origins: Vec<String>,
    pub bootstrap_admin_email: String,
    pub bootstrap_admin_username: String,
    pub bootstrap_admin_password: String,
    pub bootstrap_admin_name: String,
    pub bootstrap_reset_admin_password: bool,
    pub allow_self_registration: bool,

    // HIS (MAPIMS / BB15SE)
    pub emr_base_url: String,
    pub emr_lan_base_url: String,
    pub emr_username: String,
    pub emr_password: String,
    pub emr_log_opt: String,
    pub his_timeout_secs: u64,
    pub original_patient_types: String,
    pub zpatient_type_id: String,
    pub hospital_timezone: String,

    // AI / LLM
    pub ai_providers: Vec<LlmProviderConfig>,
    pub ai_temperature: f32,
    pub ai_max_tokens: u32,
    pub ai_max_tool_iterations: usize,
    pub ai_request_timeout_secs: u64,
    pub ai_tool_timeout_secs: u64,
    pub ai_phi_retention_days: i64,
    pub ai_local_only_mode: bool,
    pub ai_redact_phi_for_cloud: bool,
    pub system_prompt_path: String,

    // MinIO / S3
    pub minio_endpoint: String,
    pub minio_public_endpoint: String,
    pub minio_bucket: String,
    pub minio_access_key: String,
    pub minio_secret_key: String,
    pub minio_region: String,
    pub max_upload_bytes: usize,
}

fn env_or(key: &str, default: &str) -> String {
    env::var(key)
        .ok()
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn env_opt(key: &str) -> String {
    env::var(key)
        .ok()
        .map(|s| s.trim().trim_matches('"').to_string())
        .unwrap_or_default()
}

fn env_parse<T: std::str::FromStr>(key: &str, default: T) -> T {
    env::var(key)
        .ok()
        .and_then(|s| s.trim().parse::<T>().ok())
        .unwrap_or(default)
}

fn env_bool(key: &str, default: bool) -> bool {
    match env::var(key).ok().as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

pub fn validate_required_secrets(
    database_url: &str,
    jwt_secret: &str,
    bootstrap_admin_password: &str,
) -> Result<(), String> {
    if database_url.trim().is_empty() {
        return Err("DATABASE_URL must be set.".into());
    }
    if jwt_secret.trim().len() < 32
        || jwt_secret.contains("CHANGE_ME")
        || jwt_secret.contains("replace_with")
    {
        return Err("JWT_SECRET must be set to a random secret of at least 32 characters.".into());
    }
    if bootstrap_admin_password.trim().len() < 10
        || bootstrap_admin_password == "ChangeMe@APH2026!"
        || bootstrap_admin_password.contains("replace_with")
    {
        return Err("BOOTSTRAP_ADMIN_PASSWORD must be set to a strong password (10+ chars, not a default placeholder).".into());
    }
    Ok(())
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let host = env_or("APP_HOST", "0.0.0.0");
        let port = env_parse("APP_PORT", 8080);

        let database_url = env_opt("DATABASE_URL");
        let redis_url = env_or("REDIS_URL", "redis://redis:6379");
        let jwt_secret = env_opt("JWT_SECRET");
        let jwt_ttl_hours = env_parse("JWT_TTL_HOURS", 12);
        let cookie_secure = env_bool("COOKIE_SECURE", false);

        let cors_allowed_origins = env_or("CORS_ALLOWED_ORIGINS", "http://localhost:1022,http://127.0.0.1:1022")
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let bootstrap_admin_email = env_or("BOOTSTRAP_ADMIN_EMAIL", "admin@mapims.local");
        let bootstrap_admin_username = env_or("BOOTSTRAP_ADMIN_USERNAME", "admin");
        let bootstrap_admin_password = env_opt("BOOTSTRAP_ADMIN_PASSWORD");
        let bootstrap_admin_name = env_or("BOOTSTRAP_ADMIN_NAME", "APH System Admin");
        let bootstrap_reset_admin_password = env_bool("BOOTSTRAP_RESET_ADMIN_PASSWORD", false);
        let allow_self_registration = env_bool("ALLOW_SELF_REGISTRATION", false);

        validate_required_secrets(&database_url, &jwt_secret, &bootstrap_admin_password)?;

        let emr_base_url = env_or("EMR_BASE_URL", "https://emr.mapims.edu.in/BB15SE")
            .trim_end_matches('/')
            .to_string();
        let emr_lan_base_url = env_or("EMR_LAN_BASE_URL", "http://192.168.103.37/BB15SE")
            .trim_end_matches('/')
            .to_string();
        let emr_username = env_opt("EMR_USERNAME");
        let emr_password = env_opt("EMR_PASSWORD");
        let emr_log_opt = env_or("EMR_LOG_OPT", "2");
        let his_timeout_secs = env_parse("HIS_TIMEOUT_SECS", 45);
        let original_patient_types = env_or("ORIGINAL_PATIENT_TYPES", "1,2,3,4,6,10,52");
        let zpatient_type_id = env_or("ZPATIENT_TYPE_ID", "62");
        let hospital_timezone = env_or("HOSPITAL_TIMEZONE", "Asia/Kolkata");

        let mut ai_providers = Vec::new();

        // Optional local/on-prem OpenAI-compatible LLM (vLLM, Ollama, LM Studio)
        let local_base = env_opt("LOCAL_LLM_BASE_URL");
        if !local_base.is_empty() {
            ai_providers.push(LlmProviderConfig {
                id: "local".into(),
                name: "Hospital Local LLM".into(),
                base_url: local_base.trim_end_matches('/').to_string(),
                api_key: env_or("LOCAL_LLM_API_KEY", "local"),
                model: env_or("LOCAL_LLM_MODEL", "openai/gpt-oss-120b"),
                is_local: true,
                supports_tools: true,
            });
        }

        // Configurable provider priority order (default: freeai -> groq -> gemini)
        let ai_primary_id = env_or("AI_PRIMARY_PROVIDER", "freeai");
        let ai_provider_order: Vec<String> = env_or("AI_PROVIDER_ORDER", "freeai,groq,gemini")
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let groq_key = env_opt("GROQ_API_KEY");
        if !groq_key.is_empty() {
            ai_providers.push(LlmProviderConfig {
                id: "groq".into(),
                name: "Groq".into(),
                base_url: env_or("GROQ_BASE_URL", "https://api.groq.com/openai/v1")
                    .trim_end_matches('/')
                    .to_string(),
                api_key: groq_key,
                model: env_or("GROQ_MODEL", "openai/gpt-oss-120b"),
                is_local: false,
                supports_tools: true,
            });
        }

        let freeai_key = env_opt("FREEAI_API_KEY");
        if !freeai_key.is_empty() {
            ai_providers.push(LlmProviderConfig {
                id: "freeai".into(),
                name: "Free AI".into(),
                base_url: env_or("FREEAI_BASE_URL", "https://www.freeai.com/api/v1")
                    .trim_end_matches('/')
                    .to_string(),
                api_key: freeai_key,
                model: env_or("FREEAI_TOOL_MODEL", "auto/coding:free"),
                is_local: false,
                supports_tools: true,
            });
        }

        let gemini_key = env_opt("GEMINI_API_KEY");
        if !gemini_key.is_empty() {
            ai_providers.push(LlmProviderConfig {
                id: "gemini".into(),
                name: "Gemini".into(),
                base_url: env_or(
                    "GEMINI_BASE_URL",
                    "https://generativelanguage.googleapis.com/v1beta/openai",
                )
                .trim_end_matches('/')
                .to_string(),
                api_key: gemini_key,
                model: env_or("GEMINI_MODEL", "gemini-3.5-flash-lite"),
                is_local: false,
                supports_tools: true,
            });
        }

        let openai_key = env_opt("OPENAI_API_KEY");
        if !openai_key.is_empty() {
            ai_providers.push(LlmProviderConfig {
                id: "openai".into(),
                name: "OpenAI-Compatible".into(),
                base_url: env_or("OPENAI_BASE_URL", "https://api.openai.com/v1")
                    .trim_end_matches('/')
                    .to_string(),
                api_key: openai_key,
                model: env_or("OPENAI_MODEL", "openai/gpt-oss-120b"),
                is_local: false,
                supports_tools: true,
            });
        }

        // Order strictly by AI_PROVIDER_ORDER (with AI_PRIMARY_PROVIDER override if set outside list).
        ai_providers.sort_by_key(|p| {
            let pid = p.id.to_ascii_lowercase();
            if let Some(pos) = ai_provider_order.iter().position(|x| x == &pid) {
                if pid == ai_primary_id.to_ascii_lowercase() && pos > 0 {
                    0
                } else {
                    pos + 1
                }
            } else if pid == ai_primary_id.to_ascii_lowercase() {
                0
            } else if p.is_local {
                50
            } else {
                100
            }
        });

        let ai_local_only_mode = env_bool("AI_LOCAL_ONLY_MODE", false);
        if ai_local_only_mode {
            ai_providers.retain(|p| p.is_local);
        }

        let ai_temperature = env_parse("AI_TEMPERATURE", 0.2_f32);
        let ai_max_tokens = env_parse("AI_MAX_TOKENS", 2048_u32);
        let ai_max_tool_iterations = env_parse("AI_MAX_TOOL_ITERATIONS", 6_usize);
        let ai_request_timeout_secs = env_parse("AI_REQUEST_TIMEOUT_SECS", 45_u64);
        let ai_tool_timeout_secs = env_parse("AI_TOOL_TIMEOUT_SECS", 35_u64);
        let ai_phi_retention_days = env_parse("AI_PHI_RETENTION_DAYS", 90_i64);
        let ai_redact_phi_for_cloud = env_bool("AI_REDACT_PHI_FOR_CLOUD", false);
        let system_prompt_path = env_or("SYSTEM_PROMPT_PATH", "prompts/hospital_assistant.md");

        let minio_endpoint = env_or("MINIO_ENDPOINT", "http://minio:9000")
            .trim_end_matches('/')
            .to_string();
        let minio_public_endpoint = env_or("MINIO_PUBLIC_ENDPOINT", "http://localhost:9000")
            .trim_end_matches('/')
            .to_string();
        let minio_bucket = env_or("MINIO_BUCKET", "aph-chat-attachments");
        let minio_access_key = env_or("MINIO_ACCESS_KEY", "minioadmin");
        let minio_secret_key = env_or("MINIO_SECRET_KEY", "minioadmin_change_me");
        let minio_region = env_or("MINIO_REGION", "us-east-1");
        let max_upload_bytes = env_parse("MAX_UPLOAD_BYTES", 15 * 1024 * 1024_usize);

        Ok(Self {
            host,
            port,
            database_url,
            redis_url,
            jwt_secret,
            jwt_ttl_hours,
            cookie_secure,
            cors_allowed_origins,
            bootstrap_admin_email,
            bootstrap_admin_username,
            bootstrap_admin_password,
            bootstrap_admin_name,
            bootstrap_reset_admin_password,
            allow_self_registration,
            emr_base_url,
            emr_lan_base_url,
            emr_username,
            emr_password,
            emr_log_opt,
            his_timeout_secs,
            original_patient_types,
            zpatient_type_id,
            hospital_timezone,
            ai_providers,
            ai_temperature,
            ai_max_tokens,
            ai_max_tool_iterations,
            ai_request_timeout_secs,
            ai_tool_timeout_secs,
            ai_phi_retention_days,
            ai_local_only_mode,
            ai_redact_phi_for_cloud,
            system_prompt_path,
            minio_endpoint,
            minio_public_endpoint,
            minio_bucket,
            minio_access_key,
            minio_secret_key,
            minio_region,
            max_upload_bytes,
        })
    }
}
