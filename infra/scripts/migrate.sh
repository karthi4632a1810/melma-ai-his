#!/usr/bin/env bash
set -euo pipefail

# SQLx migrations run automatically inside the Rust backend on startup.
# Use this helper to re-apply migrations manually against a running Postgres container.
CONTAINER="${PG_CONTAINER:-aph-his-postgres}"
DB_USER="${POSTGRES_USER:-aph}"
DB_NAME="${POSTGRES_DB:-aph_his_chat}"

for sql in ./backend/migrations/*.sql; do
  echo "Applying migration: $sql"
  docker exec -i "$CONTAINER" psql -v ON_ERROR_STOP=1 -U "$DB_USER" -d "$DB_NAME" < "$sql"
done
echo "All migrations applied."
