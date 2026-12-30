-- AI assistant chat attachments (supports images, PDF, DOCX, Excel, PPTX, audio, video, and any non-executable file)
CREATE TABLE IF NOT EXISTS ai_attachments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES ai_conversations(id) ON DELETE CASCADE,
    message_id UUID REFERENCES ai_messages(id) ON DELETE SET NULL,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    object_key TEXT NOT NULL UNIQUE,
    original_name TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    sha256_hex TEXT,
    extracted_kind TEXT,
    extracted_text TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_ai_attachments_conv_created
    ON ai_attachments (conversation_id, created_at ASC);
CREATE INDEX IF NOT EXISTS idx_ai_attachments_message
    ON ai_attachments (message_id);

ALTER TABLE ai_messages
    ADD COLUMN IF NOT EXISTS attachments JSONB NOT NULL DEFAULT '[]'::jsonb;
