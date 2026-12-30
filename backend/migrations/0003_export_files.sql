-- Migration 0003: Authenticated custom multi-format exports (PDF, XLSX, DOCX, CSV, JSON, TXT, XML)

CREATE TABLE IF NOT EXISTS export_files (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    conversation_id UUID REFERENCES ai_conversations(id) ON DELETE SET NULL,
    filename TEXT NOT NULL,
    format TEXT NOT NULL,
    content_type TEXT NOT NULL,
    row_count INT NOT NULL DEFAULT 0,
    size_bytes INT NOT NULL DEFAULT 0,
    contains_phi BOOLEAN NOT NULL DEFAULT FALSE,
    data BYTEA NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_export_files_user_created ON export_files(user_id, created_at DESC);
