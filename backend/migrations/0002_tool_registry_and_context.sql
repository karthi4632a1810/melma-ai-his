-- Migration 0002: Central Tool Registry, Patient Context, and Agent Memory

CREATE TABLE IF NOT EXISTS tool_registry (
    tool_name TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    description TEXT NOT NULL,
    input_schema JSONB NOT NULL DEFAULT '{}'::jsonb,
    output_schema JSONB NOT NULL DEFAULT '{}'::jsonb,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    implementation_status TEXT NOT NULL DEFAULT 'implemented'
        CHECK (implementation_status IN ('implemented', 'needs_configuration', 'unsupported', 'disabled', 'failed')),
    required_roles TEXT[] NOT NULL DEFAULT '{}',
    department_restricted BOOLEAN NOT NULL DEFAULT FALSE,
    timeout_secs INT NOT NULL DEFAULT 35,
    retry_count INT NOT NULL DEFAULT 1,
    provider_compatibility TEXT[] NOT NULL DEFAULT ARRAY['groq', 'gemini', 'freeai', 'openai', 'local'],
    audit_phi BOOLEAN NOT NULL DEFAULT FALSE,
    requires_approval BOOLEAN NOT NULL DEFAULT FALSE,
    status_note TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS ai_patient_context (
    conversation_id UUID PRIMARY KEY REFERENCES ai_conversations(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    uhid TEXT,
    ip_no TEXT,
    patient_name TEXT,
    classification TEXT,
    department TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS agent_memories (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    topic TEXT NOT NULL,
    content TEXT NOT NULL,
    tags TEXT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_agent_memories_user ON agent_memories (user_id, created_at DESC);
