# APH HIS AI Chat — Deployment & Operations Guide

## Prerequisites
- Docker Engine (`24+`) and Docker Compose (`v2+`)
- Network reachability to `https://emr.mapims.edu.in/BB15SE` (or LAN `http://192.168.103.37/BB15SE`)

## Quick Start

1. Configure secrets in `.env` (never commit `.env`):
   ```bash
   cp .env.example .env
   # Edit POSTGRES_PASSWORD, JWT_SECRET, BOOTSTRAP_ADMIN_PASSWORD, MINIO_SECRET_KEY, and AI provider keys.
   ```
2. Build and launch the full stack:
   ```bash
   docker compose up -d --build
   ```
3. Verify services:
   ```bash
   docker compose ps
   curl -sS http://127.0.0.1:1022/health
   curl -sS http://127.0.0.1:1022/ready
   ```
4. Open **http://127.0.0.1:1022** and sign in with your configured `BOOTSTRAP_ADMIN_USERNAME` / `BOOTSTRAP_ADMIN_PASSWORD`.

## Services & Ports
- `nginx`: `1022` (HTTP) / `8022` (HTTPS/TLS) — Unprivileged reverse proxy (`uid 101`, `TLSv1.2`/`TLSv1.3` + HSTS on `:8022`)
- `frontend`: `2022` — Unprivileged React + Vite TypeScript static bundle (`127.0.0.1:${FRONTEND_PORT:-2022}`)
- `backend`: `3022` — Non-root Rust + Axum + SQLx API (`127.0.0.1:${BACKEND_PORT:-3022}`)
- `postgres`: `4022` — PostgreSQL 16 (`127.0.0.1:${POSTGRES_PORT:-4022}`, persistent volume `aph_pg_data`)
- `redis`: `5022` — Redis 7 with AOF persistence & `--requirepass` (`127.0.0.1:${REDIS_PORT:-5022}`)
- `minio`: `6022` (S3 API) / `7022` (Console) — RustFS S3-compatible object storage for attachments & generated exports (`127.0.0.1:${MINIO_PORT:-6022}` / `127.0.0.1:${MINIO_CONSOLE_PORT:-7022}`)

## TLS, Cookies, CSRF & WebSocket Tickets
- Generate a local/LAN self-signed SAN cert for dev testing:
  ```bash
  ./infra/scripts/generate-dev-cert.sh
  ```
- In production, mount a CA/ACME-issued `tls.crt` + `tls.key` at `TLS_CERT_DIR` (owned by uid `101`, `chmod 600` on `tls.key`), redirect HTTP to HTTPS at the perimeter, and set:
  ```env
  COOKIE_SECURE=true
  ```
- Browser sessions use `aph_session` (`HttpOnly; SameSite=Lax`) and `aph_csrf` (double-submit `X-CSRF-Token` header on mutating calls). WebSockets obtain a single-use 30 s Redis-backed ticket from `POST /api/v1/auth/ws-ticket` (`/ws?ticket=...`) so JWTs never appear in query strings or `localStorage`.
- API scripts may continue using `Authorization: Bearer <token>`.

## Local-Only Private AI Mode
For hospital deployments where patient PHI must remain strictly inside the LAN:
```env
AI_LOCAL_ONLY_MODE=true
LOCAL_LLM_BASE_URL=http://192.168.x.x:8000/v1
LOCAL_LLM_MODEL=openai/gpt-oss-120b
LOCAL_LLM_API_KEY=local
```
To strip direct identifiers from outbound cloud LLM tool payloads while keeping UI cards intact, set `AI_REDACT_PHI_FOR_CLOUD=true`.

## Database Migrations, Backups & Restore
- Migrations run automatically at backend startup (`backend/migrations/0001`–`0005`).
- Manual run: `./infra/scripts/migrate.sh`
- Backup: `./infra/scripts/backup-postgres.sh` (creates gzipped dumps in `./backups/` with 14-day retention)
- Safe restore verification (stages into `aph_his_chat_restore` by default; refuses to overwrite production without `--force`):
  ```bash
  ./infra/scripts/restore-postgres.sh backups/<dump>.sql.gz aph_his_chat_restore
  ```

### Migration Rollback Notes
- `0004_indexes_and_constraints.sql` (expand-only): drop indexes `idx_ai_conversations_retention`, `idx_export_files_created`, `idx_attachments_message`, `idx_messages_reply_to`.
- `0005_export_objects.sql` (expand-migrate-contract): legacy rows keep `data` BYTEA and new rows store `object_key` in RustFS/MinIO with `data = NULL`. Before ever restoring `NOT NULL` on `export_files.data`, backfill or purge object-backed rows; never drop `object_key` while active exports reference S3 objects.

## Running Automated Rust Tests
```bash
docker run --rm -v "$(pwd)/backend:/app" -v aph_cargo_registry:/usr/local/cargo/registry -v aph_cargo_target:/app/target -w /app rust:1.90-bookworm cargo test
```
