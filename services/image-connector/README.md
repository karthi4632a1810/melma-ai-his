# Melma Image Generation Connector & Experimental Google Flow Browser Worker

An independent **Node.js + Fastify + BullMQ + Redis + PostgreSQL + Playwright** microservice that plugs cleanly into Melma AI without replacing its existing Rust/Axum backend, authentication, conversation history, or AI providers.

> **Experimental Disclaimer:** The Google Flow connector (`flow-experimental`) is an **experimental, user-operated browser workflow**, not an official Google Flow API. It can be completely disabled (`FLOW_EXPERIMENTAL_ENABLED=false`, default) without affecting Pollinations, Gemini Image API, Cloudflare Workers AI, or local PNG report cards.

## Architecture

```text
services/image-connector/
├── Dockerfile                  # Lightweight Fastify + BullMQ API (no Chromium)
├── Dockerfile.browser-worker   # Isolated Playwright Chromium + loopback noVNC worker
├── migrations/
│   └── 0008_image_generation.sql
├── scripts/
│   └── start-flow-worker.sh
├── src/
│   ├── config/                 # env.js, crypto.js (AES-256-GCM), db.js, redis.js
│   ├── middleware/             # auth.middleware.js (shared HS256 JWT + CSRF + RBAC)
│   ├── modules/
│   │   ├── image-generation/   # image.controller.js, service, queue, repository, events
│   │   ├── browser-connector/  # browser.manager, session, flow.connector, download, status
│   │   ├── providers/          # interface, pollinations, gemini, flow-experimental
│   │   └── storage/            # image.storage.js (local volume or Cloudflare R2)
│   ├── routes/
│   │   └── index.js
│   ├── server.js
│   └── browser-worker.js
└── test/
    └── connector.test.js
```

## Security Guarantees

- **Zero credential/cookie scraping:** Never collects Google passwords and never calls `context.cookies()` or reads `document.cookie`.
- **No CAPTCHA/anti-bot bypass:** Users manually sign in, approve prompts, generate, and click Download inside Google Flow.
- **Strict navigation allowlist:** Main-frame navigations are blocked outside `FLOW_ALLOWED_HOSTS` (`https://` only).
- **Isolated worker:** `flow-browser-worker` holds **no** PostgreSQL, Redis, HIS, or `JWT_SECRET` credentials.
- **No public debugging ports:** Chromium CDP is not exposed; optional noVNC viewer binds strictly to `127.0.0.1:${FLOW_NOVNC_PORT:-9022}`.
- **Shared Melma AI auth, CSRF & RBAC:** Verifies existing `aph_session` HttpOnly JWT cookies (or Bearer JWT) and double-submit `X-CSRF-Token`. Browser connect/disconnect endpoints require `admin`.
- **Strict image validation:** Validates binary magic bytes (PNG/JPEG/WebP/GIF only; rejects SVG/HTML/executables), enforces `IMAGE_MAX_BYTES`, sanitizes filenames, and stores SHA-256 checksums.
- **Audit logging:** Every job, connect/disconnect, RBAC denial, and CSRF rejection is logged to `image_audit_logs`.

## API Endpoints

Proxied automatically via Nginx (`infra/nginx/aph-routes.inc`):

- `POST   /api/images/generate`
- `GET    /api/images/jobs/:jobId`
- `GET    /api/images/jobs/:jobId/events` (SSE live updates)
- `POST   /api/images/jobs/:jobId/cancel`
- `POST   /api/images/jobs/:jobId/import` (manual fallback upload of downloaded image)
- `GET    /api/images/history`
- `GET    /api/images/:imageId` (`?download=1` for attachment)
- `GET    /api/providers`
- `GET    /api/providers/status`
- `POST   /api/browser/flow/connect` *(admin only)*
- `GET    /api/browser/flow/status`
- `POST   /api/browser/flow/disconnect` *(admin only; accepts `{ "clear_profile": true }`)*

## Environment Variables

Configure in root `.env` (see `.env.example`):

- `IMAGE_CONNECTOR_INTERNAL_KEY` (32+ char random secret shared between `backend`, `image-connector`, and `flow-browser-worker`)
- `CONNECTOR_ENCRYPTION_KEY` (32+ char random key for AES-256-GCM encryption at rest)
- `IMAGE_STORAGE_DRIVER`: `local` (default, persisted volume `aph_image_storage`) or `r2` (requires `R2_ENDPOINT`, `R2_BUCKET`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY`)
- `POLLINATIONS_ENABLED`: `true` (default, works out of the box with zero key)
- `GEMINI_IMAGE_ENABLED` / `GEMINI_API_KEY` / `GEMINI_IMAGE_MODEL`
- `FLOW_EXPERIMENTAL_ENABLED`: `false` (default) or `true` when using the browser worker

## Deployment

### Standard (Pollinations / Gemini API, Flow disabled)

```bash
docker compose up -d --build image-connector backend frontend
docker exec aph-his-nginx nginx -s reload
```

### Enable Experimental Google Flow Browser Worker (Opt-in)

1. Set `FLOW_EXPERIMENTAL_ENABLED=true` in `.env`.
2. Build and start the isolated worker:

```bash
docker compose --profile flow-browser up -d --build flow-browser-worker image-connector
```

3. Open **Image Studio** in Melma AI as an `admin` and click **Connect Flow**.
4. Open the loopback viewer (`http://127.0.0.1:9022/vnc.html?autoconnect=true`, or over SSH tunnel on a remote host: `ssh -L 9022:127.0.0.1:9022 user@host`).
5. Sign in manually to your Google account inside Google Flow.
6. Submit prompts from **Image Studio** or **AI Assistant** (`generate_image` with `provider="flow-experimental"`). Approve/generate inside Flow and click **Download** — the validated image is automatically imported, stored, and displayed in chat.

### Disable & Clean Up Flow

- In **Image Studio**, click **Clear session** (`POST /api/browser/flow/disconnect` with `{ "clear_profile": true }`).
- Set `FLOW_EXPERIMENTAL_ENABLED=false` and run `docker compose --profile flow-browser stop flow-browser-worker`.

## Running Tests

```bash
cd services/image-connector
npm test
```
