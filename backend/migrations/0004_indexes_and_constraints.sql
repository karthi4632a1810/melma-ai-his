-- Migration 0004: Expand-only performance & retention indexes (non-destructive, zero lock on hot data)

CREATE INDEX IF NOT EXISTS idx_ai_conversations_retention
    ON ai_conversations (retention_expires_at)
    WHERE retention_expires_at IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_export_files_created
    ON export_files (created_at);

CREATE INDEX IF NOT EXISTS idx_attachments_message
    ON message_attachments (message_id)
    WHERE message_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_messages_reply_to
    ON messages (reply_to_id)
    WHERE reply_to_id IS NOT NULL;
