-- Migration 0005: Expand-migrate-contract to move export_files binary payloads to RustFS/MinIO object storage
-- Legacy rows retain `data` BYTEA for backward-compatible downloads; new exports write `object_key` and leave `data` NULL.

ALTER TABLE export_files
    ADD COLUMN IF NOT EXISTS object_key TEXT;

ALTER TABLE export_files
    ALTER COLUMN data DROP NOT NULL;

CREATE INDEX IF NOT EXISTS idx_export_files_object_key
    ON export_files (object_key)
    WHERE object_key IS NOT NULL;
