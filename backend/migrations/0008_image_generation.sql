-- 0008_image_generation.sql
-- Independent Image Generation Connector & Experimental Google Flow Browser Session tables.
-- Fully idempotent so both backend sqlx::migrate! and standalone image-connector can apply it safely.

CREATE TABLE IF NOT EXISTS image_provider_status (
    provider_id       TEXT PRIMARY KEY,
    display_name      TEXT NOT NULL,
    enabled           BOOLEAN NOT NULL DEFAULT TRUE,
    experimental      BOOLEAN NOT NULL DEFAULT FALSE,
    health_status     TEXT NOT NULL DEFAULT 'unknown'
                      CHECK (health_status IN ('healthy', 'degraded', 'auth_required', 'offline', 'disabled', 'unknown')),
    status_message    TEXT,
    encrypted_config  TEXT,
    last_checked_at   TIMESTAMPTZ,
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS image_assets (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id           UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    conversation_id   UUID REFERENCES ai_conversations(id) ON DELETE SET NULL,
    provider_id       TEXT NOT NULL,
    storage_driver    TEXT NOT NULL CHECK (storage_driver IN ('local', 'r2')),
    storage_key       TEXT NOT NULL UNIQUE,
    original_name     TEXT NOT NULL,
    mime_type         TEXT NOT NULL CHECK (mime_type IN ('image/png', 'image/jpeg', 'image/webp', 'image/gif')),
    width             INTEGER,
    height            INTEGER,
    size_bytes        BIGINT NOT NULL CHECK (size_bytes > 0),
    sha256_hex        TEXT NOT NULL,
    prompt            TEXT NOT NULL,
    metadata_json     JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_image_assets_user_created ON image_assets(user_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_image_assets_conv_created ON image_assets(conversation_id, created_at DESC);

CREATE TABLE IF NOT EXISTS image_generation_jobs (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id   UUID REFERENCES ai_conversations(id) ON DELETE SET NULL,
    user_id           UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    provider_id       TEXT NOT NULL,
    prompt            TEXT NOT NULL,
    width             INTEGER NOT NULL DEFAULT 1024 CHECK (width BETWEEN 256 AND 2048),
    height            INTEGER NOT NULL DEFAULT 1024 CHECK (height BETWEEN 256 AND 2048),
    count             INTEGER NOT NULL DEFAULT 1 CHECK (count BETWEEN 1 AND 4),
    status            TEXT NOT NULL DEFAULT 'queued'
                      CHECK (status IN ('queued', 'waiting_for_user', 'running', 'completed', 'failed', 'cancelled')),
    idempotency_key   TEXT,
    image_id          UUID REFERENCES image_assets(id) ON DELETE SET NULL,
    image_ids_json    JSONB NOT NULL DEFAULT '[]'::jsonb,
    attempts          INTEGER NOT NULL DEFAULT 0,
    error_code        TEXT,
    error_message     TEXT,
    progress_message  TEXT,
    metadata_json     JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    started_at        TIMESTAMPTZ,
    completed_at      TIMESTAMPTZ,
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_image_jobs_user_created ON image_generation_jobs(user_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_image_jobs_status ON image_generation_jobs(status, created_at ASC);
CREATE UNIQUE INDEX IF NOT EXISTS idx_image_jobs_idempotency
    ON image_generation_jobs(user_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL AND status IN ('queued', 'waiting_for_user', 'running');

CREATE TABLE IF NOT EXISTS browser_sessions (
    session_id        TEXT PRIMARY KEY,
    provider_id       TEXT NOT NULL DEFAULT 'flow-experimental',
    owner_user_id     UUID REFERENCES users(id) ON DELETE SET NULL,
    status            TEXT NOT NULL DEFAULT 'disconnected'
                      CHECK (status IN ('disconnected', 'starting', 'auth_required', 'connected', 'session_expired', 'error')),
    current_origin    TEXT,
    active_job_id     UUID REFERENCES image_generation_jobs(id) ON DELETE SET NULL,
    last_error        TEXT,
    last_seen_at      TIMESTAMPTZ,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS image_audit_logs (
    id                BIGSERIAL PRIMARY KEY,
    user_id           UUID REFERENCES users(id) ON DELETE SET NULL,
    user_role         TEXT,
    action            TEXT NOT NULL,
    resource_type     TEXT NOT NULL,
    resource_id       TEXT,
    outcome           TEXT NOT NULL CHECK (outcome IN ('success', 'denied', 'error')),
    detail_json       JSONB NOT NULL DEFAULT '{}'::jsonb,
    ip_address        TEXT,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_image_audit_created ON image_audit_logs(created_at DESC);

-- Seed default provider registry entries cleanly.
INSERT INTO image_provider_status (provider_id, display_name, enabled, experimental, health_status, status_message)
VALUES
    ('pollinations', 'Pollinations AI', TRUE, FALSE, 'unknown', 'Free public endpoint (no API key required).'),
    ('gemini-api', 'Gemini Image API', FALSE, FALSE, 'disabled', 'Set GEMINI_API_KEY and GEMINI_IMAGE_MODEL to enable.'),
    ('flow-experimental', 'Google Flow (Experimental Browser)', FALSE, TRUE, 'disabled', 'Disabled by default. Enable FLOW_EXPERIMENTAL_ENABLED=true and start flow-browser-worker.')
ON CONFLICT (provider_id) DO NOTHING;
