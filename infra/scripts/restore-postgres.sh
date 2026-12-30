#!/usr/bin/env bash
set -euo pipefail

# Restores a gzipped PostgreSQL backup produced by backup-postgres.sh.
# Usage:
#   infra/scripts/restore-postgres.sh backups/aph_his_chat_20261228T000000Z.sql.gz [target_db] [--force]
# Default target_db is a safe staging name (aph_his_chat_restore) so production is never overwritten accidentally.

if [[ $# -lt 1 ]]; then
  echo "Usage: $0 <backup.sql.gz> [target_db] [--force]" >&2
  exit 1
fi

BACKUP_FILE="$1"
TARGET_DB="${2:-aph_his_chat_restore}"
FORCE_FLAG="${3:-}"
CONTAINER="${PG_CONTAINER:-aph-his-postgres}"
DB_USER="${POSTGRES_USER:-aph}"
PROD_DB="${POSTGRES_DB:-aph_his_chat}"

if [[ ! -f "$BACKUP_FILE" ]]; then
  echo "ERROR: Backup file not found: $BACKUP_FILE" >&2
  exit 1
fi

if [[ "$TARGET_DB" == "$PROD_DB" && "$FORCE_FLAG" != "--force" ]]; then
  echo "REFUSED: Target DB matches production DB ($PROD_DB). Pass --force as the 3rd arg only during an approved outage window." >&2
  exit 1
fi

if ! [[ "$TARGET_DB" =~ ^[a-zA-Z0-9_]+$ ]]; then
  echo "ERROR: Invalid target database name: $TARGET_DB" >&2
  exit 1
fi

echo "1/4 Verifying gzip archive integrity..."
gzip -t "$BACKUP_FILE"

echo "2/4 Recreating target database '$TARGET_DB' in container '$CONTAINER'..."
docker exec "$CONTAINER" psql -U "$DB_USER" -d postgres -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS \"${TARGET_DB}\";"
docker exec "$CONTAINER" psql -U "$DB_USER" -d postgres -v ON_ERROR_STOP=1 -c "CREATE DATABASE \"${TARGET_DB}\";"

echo "3/4 Restoring SQL dump into '$TARGET_DB'..."
gunzip -c "$BACKUP_FILE" | docker exec -i "$CONTAINER" psql -U "$DB_USER" -d "$TARGET_DB" -v ON_ERROR_STOP=1 -q

echo "4/4 Verifying restored table counts..."
docker exec "$CONTAINER" psql -U "$DB_USER" -d "$TARGET_DB" -tAc "
  SELECT table_name || ': ' || (xpath('/row/cnt/text()', query_to_xml(format('SELECT count(*) AS cnt FROM %I.%I', table_schema, table_name), false, true, '')))[1]::text
  FROM information_schema.tables
  WHERE table_schema = 'public' AND table_name IN ('users','ai_knowledge_documents','ai_prompt_versions','tool_registry','_sqlx_migrations')
  ORDER BY table_name;
"
echo "Restore verification complete for '$TARGET_DB'."
