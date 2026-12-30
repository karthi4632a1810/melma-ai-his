# APH HIS AI Chat — Phase 1 Repository Audit & Upgrade Plan

**Audit Date:** 2026-12-26 (IST / `Asia/Kolkata`)  
**Workspace:** `/home/itmapims/Super Intelligent`

## 1. Existing Repository Inventory

| Path | Role | Technology | Status |
| :--- | :--- | :--- | :--- |
| `server.mjs` | Prototype chat server with 3-provider failover (`Free AI -> Groq -> Gemini`), SSE streaming, `/api/config`, `/api/health`, `/api/chat`, static serving, CSP headers | Node.js v20.20.2 (`node:http`, built-in `fetch`) | Preserved as legacy prototype |
| `public/index.html`, `styles.css`, `app.js`, `markdown.js`, `favicon.svg` | Melma chat UI with porcelain & deep fjord teal palette, light/dark mode, sidebar history (`localStorage`), search, export, edit/resend, safe DOM Markdown renderer | Vanilla HTML/CSS/ES modules | Visual identity, palette, and typography preserved in new React + Tailwind UI |
| `.env` / `.env.example` | Holds AI provider URLs/keys/models (`FREEAI_*`, `GROQ_*`, `GEMINI_*`) | Dotenv | Existing keys preserved untouched (never committed); extended with HIS/Postgres/Redis/MinIO/Auth settings |
| `.gitignore` | Excludes `.env`, `node_modules/`, logs | Git | Extended for Rust `target/`, Vite `dist/`, backups |
| `package.json` | Prototype npm scripts (`start`, `dev`) | npm 10.8.2 | Preserved |
| `OP_IP_FULL_DATA_GUIDE.md` | Authoritative MAPIMS / BB15SE HIS integration spec (1,185 lines). Note: prompt referenced `OP_IP_EMR_FULL_DATA_GUIDE.md`; actual file on disk is `OP_IP_FULL_DATA_GUIDE.md`. | Markdown | Read in full; all rules, SPs, tables, and schemas ported into Rust HIS adapter & hospital knowledge seed |

## 2. Audit Findings (Gaps vs Target Platform)

- **Backend runtime:** Prototype is Node.js single-file server (`server.mjs`). No Rust/Axum/SQLx backend existed.
- **Frontend:** Prototype is vanilla JS (`public/app.js`). No React/TypeScript/Vite/Tailwind/shadcn/ui existed.
- **Authentication & RBAC:** None. Chat history lived purely in browser `localStorage`.
- **Database / Persistence:** No PostgreSQL, SQLx migrations, or Redis Pub/Sub existed.
- **Real-time Staff Messaging:** No WebSocket (`/ws`), channels, receipts, or file attachments existed.
- **File Storage:** No MinIO / presigned URL upload pipeline existed.
- **HIS Integration:** None implemented yet; live connectivity verified during audit:
  - `https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` is **reachable and live** (`server_dt` returned `2026-12-26 13:39:42` IST).
  - `OPStatisticsView` returned live counts (`total: 2191, orig: 1012, zpat: 1179`).
  - `Mast_Dept` (`87`), `Mast_Ward` (`44`), `Mast_Doctor` (`345`), and `mast_concessionsource` (`8` types including `62 = ZPATIENT`) all verified live.
  - Note: Authenticated HIS session credentials (`EMR_USERNAME` / `EMR_PASSWORD`) are not present in the workspace; cookie-based endpoints (`LabResultHis.aspx`, `LabCultureResultHis.aspx`, `pSummary.aspx`) are fully implemented and gated by env config, returning clear `HIS_AUTH_NOT_CONFIGURED` errors until configured.
- **AI Agent / Tool Calling:** Prototype supports streaming text chat and failover, but no OpenAI-compatible `tools` / `tool_calls` execution loop. Live verification confirmed Groq `openai/gpt-oss-120b` executes native JSON `tool_calls` accurately.
- **Hospital Knowledge Base:** No document storage, chunking, prompt versioning, or testing sandbox existed.
- **Infrastructure:** No Dockerfiles, `docker-compose.yml`, Nginx proxy, or backup scripts existed.

## 3. Host Environment Constraints

- `rustc` / `cargo` / `psql` / `redis-cli` / `nginx` / `minio`: **not installed directly on host**.
- `docker`: **Docker 29.10.1** and **Docker Compose v5.8.1** are installed and running.
- Pre-cached local Rust image: `apiman-local-rust:1.85-fmt` (`rustc 1.85.1`, `cargo 1.85.1`, `gcc`, `pkg-config`, `openssl`).
- Pre-occupied host ports detected (`3000, 3010, 3011, 3099, 8080, ...`). Docker Compose exposes Nginx on configurable port `APP_PORT` (default `8480`) to avoid any conflict, while keeping PostgreSQL, Redis, MinIO, and the Rust backend isolated on an internal Docker network (with optional localhost port bindings).

## 4. Reusable Assets & Preserved Identity

- **Brand & Visual Design:** The **Melma** geometric interlocking-arc SVG mark, **Porcelain & Deep Fjord Teal** daylight palette (`#f4f7f6` / `#0e7c7b`), **Deep Slate-Tide** dark mode (`#0f1718` / `#3ab6b0`), and `Instrument Sans` + `JetBrains Mono` typography are carried directly into the React + Tailwind frontend.
- **AI Provider Keys:** Existing `.env` keys (`FREEAI_API_KEY`, `GROQ_API_KEY`, `GEMINI_API_KEY`) are preserved inside `.env` and wired into the configurable Rust AI provider layer (default primary for tool-calling agent: `openai/gpt-oss-120b` via Groq-compatible API, with configurable failover to Free AI, Gemini, or local OpenAI-compatible servers like vLLM/Ollama).
- **Legacy Prototype:** `server.mjs` and `public/` remain untouched so nothing existing is destroyed.

## 5. Phased Implementation Plan

1. **Database & Prompt Foundation:** PostgreSQL schema migration (`backend/migrations/0001_initial_schema.sql`) covering all 15 required tables + indexes + RBAC roles + initial prompt version; externalized hospital prompt (`backend/prompts/hospital_assistant.md`).
2. **Rust / Axum Backend (`backend/`):**
   - Config, structured `AppError` envelopes, tracing, health/readiness endpoints, OpenAPI (`utoipa`).
   - Auth (Argon2id passwords, JWT access tokens, RBAC: `admin`, `doctor`, `nurse`, `lab_tech`, `front_office`, `staff`, department scoping, PHI field permissions, audit logs).
   - BB15SE Read-Only HIS Adapter (`guard.rs`, `client.rs`, `models.rs`, `service.rs`) enforcing `SELECT`/approved-SP allowlist, double-encoded JSON parsing, IST dates, `ZPATIENT = 62` rules, `ACTIVE = OPENING + ADM - DIS`, HTML stripping & `ammonia` sanitization, `Orderid` extraction & dedup, cookie login & `#OrdID`/culture parsing, and `L/H` numeric flagging.
   - AI Agent (`provider.rs`, `tools.rs`, `agent.rs`) implementing OpenAI-compatible JSON `tools`/`tool_calls` multi-step execution across all **16 validated backend tools**, duplicate/loop guards, timeouts, audit logging, and live SSE progress events.
   - AI Knowledge Base (`knowledge.rs`) supporting manual rules, MD/TXT/JSON/DOCX/PDF upload, chunking, lexical+keyword retrieval, versioned system prompt assembly, preview, and test sandbox.
   - Real-time Staff Messaging (`chat.rs`, `realtime.rs`) with PostgreSQL persistence, Redis Pub/Sub fan-out, `/ws` WebSocket with reconnect/heartbeat, read receipts, and MinIO S3 SigV4 presigned attachment URLs.
3. **React + TypeScript + Vite Frontend (`frontend/`):**
   - Melma-styled shell with tabs/routes for **AI Assistant**, **Staff Chat**, **Patient Explorer & Census**, **AI Knowledge**, and **Admin & Audit**.
   - Live tool execution status timeline, structured Patient Cards, Lab Result Tables (with `H`/`L` status badges), Patient Journey Timeline, sanitized Discharge Summary view, and mobile-responsive drawer layout.
4. **Production Infrastructure (`infra/`, `docker-compose.yml`):**
   - Multi-stage non-root Dockerfiles for Rust backend and React frontend, PostgreSQL 16, Redis 7, MinIO, Nginx reverse proxy with WebSocket upgrade and security headers, backup & migrate scripts, `SECURITY_REPORT.md`, and `DEPLOYMENT.md`.
5. **Testing & Verification:**
   - Rust unit & integration tests (synthetic fixtures only, zero real PHI) covering all 20 required test scenarios.
   - Full Docker Compose build & live end-to-end verification (including read-only live HIS count parity checks and synthetic acceptance scenarios).
