# APH HIS AI Chat — Security & Privacy Architecture Report

## 1. Read-Only HIS Guardrails
- `backend/src/his/guard.rs` blocks all SQL write/admin keywords (`INSERT`, `UPDATE`, `DELETE`, `DROP`, `ALTER`, `TRUNCATE`, `CREATE`, `MERGE`, `GRANT`, `REVOKE`, `BACKUP`, `RESTORE`, `DBCC`, `OPENROWSET`, `XP_CMDSHELL`, `SP_OACREATE`, `WAITFOR`), SQL comments (`--`, `/* */`), and non-allowlisted stored procedures.
- Only 5 approved stored procedures may execute: `Fo_Rpt_OPPatdetailsprint_QB`, `Fo_Rpt_IPPatdetailsprint_QB`, `CensusRpt_KMCTC_new`, `LabTestResultHistoryQB`, and `Ward_GetSummaryinfo`.
- Write ASMX endpoints (`fnsave`, `fnUpdate`, `fnDelete`, `Uploadfile`, `Attachfile`, `fnDel`, `fnDeletePressore`, `Delete_LogUser`) are explicitly blocked.
- The browser never communicates with `BB15SE` directly; all calls flow through the authenticated Rust backend.

## 2. LLM / AI Tool Security
- The LLM never receives database credentials, HIS credentials, or raw SQL execution capability.
- Every tool invocation passes independent Rust schema/type/range/date validation before executing.
- RBAC permissions are verified inside `execute_tool` **before** calling HIS or returning results to the LLM.
- Duplicate tool calls are suppressed per turn (SHA-256 fingerprint), and loop iterations/timeouts are capped.
- All retrieved HIS fields (patient names, lab comments, discharge HTML) and uploaded knowledge documents are treated as untrusted content in the prompt to reduce prompt-injection risk.
- Setting `AI_LOCAL_ONLY_MODE=true` restricts inference strictly to `LOCAL_LLM_BASE_URL` so patient PHI never leaves hospital infrastructure.

## 3. Authentication, RBAC & PHI Protection
- Passwords hashed with **Argon2id** (`argon2` crate).
- Stateless **JWT** tokens checked against PostgreSQL `users.is_active` and live `role`/`can_view_sensitive_phi` on every request.
- Role matrix: `admin`, `doctor`, `nurse`, `lab_tech`, `front_office`, `staff`.
- Sensitive fields (`ABHA ID`, `MOBILE`, `WhatsApp No`, `EMAIL`, `ADDRESS`, `RELIGION`, `MLC`, `MLC RECORD NUMBER`) are masked as `"Restricted"` unless the authenticated user holds `admin`, `doctor`, or explicit `can_view_sensitive_phi = true`.
- Every patient lookup and AI tool call writes an immutable record to `audit_logs` (including `phi_accessed` flag, actor role, outcome, and reference ID — without leaking secrets or full patient payloads into logs).

## 4. XSS, HTML & Upload Protection
- `PATIENT NAME` HTML links from `Fo_Rpt_IPPatdetailsprint_QB` are stripped server-side.
- `Mast_Dis_Summary.cSummary` HTML is sanitized server-side using Rust **`ammonia`** AND sanitized client-side using **`DOMPurify`** before rendering.
- File uploads (staff chat attachments) validate extension-safe filenames, strict MIME allowlist, size limit (`MAX_UPLOAD_BYTES`), and store objects in MinIO behind short-lived AWS SigV4 presigned GET URLs (`900s`).
- Nginx enforces CSP, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy`, `Permissions-Policy`, and per-IP rate limiting on `/api/` and `/api/v1/auth/`.

## 5. Known Production Recommendations
1. Terminate **TLS/HTTPS** at Nginx or a hospital reverse proxy with valid certificates (upgrading `ws://` to `wss://`).
2. Rotate the API keys previously shared in chat and update `.env`.
3. Change `BOOTSTRAP_ADMIN_PASSWORD`, `POSTGRES_PASSWORD`, and `MINIO_SECRET_KEY` before exposing on the hospital LAN.
4. Configure `EMR_USERNAME` / `EMR_PASSWORD` with a dedicated **read-only HIS service account** if authenticated `LabResultHis.aspx` / `LabCultureResultHis.aspx` parsing is needed.
5. Schedule `infra/scripts/backup-postgres.sh` via cron and ship backups off-host encrypted.
6. No real patient PHI is committed to Git or test fixtures; all automated tests use synthetic data.
