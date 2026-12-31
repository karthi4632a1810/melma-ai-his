import { pool } from "../../config/db.js";

export async function listProvidersFromDb() {
  const { rows } = await pool.query(
    `SELECT provider_id, display_name, enabled, experimental, health_status, status_message, last_checked_at, updated_at
     FROM image_provider_status
     ORDER BY experimental ASC, provider_id ASC`
  );
  return rows;
}

export async function upsertProviderHealth({ providerId, displayName, enabled, experimental, healthStatus, statusMessage }) {
  await pool.query(
    `INSERT INTO image_provider_status
       (provider_id, display_name, enabled, experimental, health_status, status_message, last_checked_at, updated_at)
     VALUES ($1, $2, $3, $4, $5, $6, NOW(), NOW())
     ON CONFLICT (provider_id) DO UPDATE SET
       enabled = EXCLUDED.enabled,
       health_status = EXCLUDED.health_status,
       status_message = EXCLUDED.status_message,
       last_checked_at = NOW(),
       updated_at = NOW()`,
    [providerId, displayName, Boolean(enabled), Boolean(experimental), healthStatus, statusMessage || null]
  );
}

export async function countActiveJobsForUser(userId) {
  const { rows } = await pool.query(
    `SELECT COUNT(*)::int AS cnt
     FROM image_generation_jobs
     WHERE user_id = $1 AND status IN ('queued', 'waiting_for_user', 'running')`,
    [userId]
  );
  return rows[0]?.cnt || 0;
}

export async function findActiveJobByIdempotency(userId, idempotencyKey) {
  if (!idempotencyKey) return null;
  const { rows } = await pool.query(
    `SELECT * FROM image_generation_jobs
     WHERE user_id = $1 AND idempotency_key = $2
       AND status IN ('queued', 'waiting_for_user', 'running')
     ORDER BY created_at DESC LIMIT 1`,
    [userId, idempotencyKey]
  );
  return rows[0] || null;
}

export async function createJob({
  conversationId = null,
  userId,
  providerId,
  prompt,
  width,
  height,
  count,
  idempotencyKey = null,
  status = "queued",
  progressMessage = "Queued for generation.",
  metadata = {},
}) {
  const { rows } = await pool.query(
    `INSERT INTO image_generation_jobs
       (conversation_id, user_id, provider_id, prompt, width, height, count, status, idempotency_key, progress_message, metadata_json)
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::jsonb)
     RETURNING *`,
    [
      conversationId || null,
      userId,
      providerId,
      prompt,
      width,
      height,
      count,
      status,
      idempotencyKey || null,
      progressMessage,
      JSON.stringify(metadata || {}),
    ]
  );
  return rows[0];
}

export async function getJobById(jobId) {
  const { rows } = await pool.query(
    `SELECT j.*,
            a.mime_type AS image_mime_type,
            a.original_name AS image_filename,
            a.size_bytes AS image_size_bytes
     FROM image_generation_jobs j
     LEFT JOIN image_assets a ON a.id = j.image_id
     WHERE j.id = $1`,
    [jobId]
  );
  return rows[0] || null;
}

export async function updateJob(jobId, patch) {
  const sets = ["updated_at = NOW()"];
  const vals = [jobId];
  let idx = 2;
  const map = {
    status: "status",
    imageId: "image_id",
    imageIdsJson: "image_ids_json",
    attempts: "attempts",
    errorCode: "error_code",
    errorMessage: "error_message",
    progressMessage: "progress_message",
    startedAt: "started_at",
    completedAt: "completed_at",
    metadata: "metadata_json",
  };
  for (const [key, col] of Object.entries(map)) {
    if (patch[key] !== undefined) {
      if (col === "image_ids_json" || col === "metadata_json") {
        sets.push(`${col} = $${idx++}::jsonb`);
        vals.push(JSON.stringify(patch[key]));
      } else {
        sets.push(`${col} = $${idx++}`);
        vals.push(patch[key]);
      }
    }
  }
  const { rows } = await pool.query(
    `UPDATE image_generation_jobs SET ${sets.join(", ")} WHERE id = $1 RETURNING *`,
    vals
  );
  return rows[0] || null;
}

export async function insertImageAsset({
  userId,
  conversationId = null,
  providerId,
  storageDriver,
  storageKey,
  originalName,
  mimeType,
  width,
  height,
  sizeBytes,
  sha256Hex,
  prompt,
  metadata = {},
}) {
  const { rows } = await pool.query(
    `INSERT INTO image_assets
       (user_id, conversation_id, provider_id, storage_driver, storage_key, original_name, mime_type, width, height, size_bytes, sha256_hex, prompt, metadata_json)
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13::jsonb)
     RETURNING *`,
    [
      userId,
      conversationId || null,
      providerId,
      storageDriver,
      storageKey,
      originalName,
      mimeType,
      width || null,
      height || null,
      sizeBytes,
      sha256Hex,
      prompt,
      JSON.stringify(metadata || {}),
    ]
  );
  return rows[0];
}

export async function getImageAssetById(imageId) {
  const { rows } = await pool.query(`SELECT * FROM image_assets WHERE id = $1`, [imageId]);
  return rows[0] || null;
}

export async function listHistory({ userId, isAdmin = false, limit = 40 }) {
  const safeLimit = Math.max(1, Math.min(100, Number(limit) || 40));
  const { rows } = isAdmin
    ? await pool.query(
        `SELECT j.*,
                a.mime_type AS image_mime_type,
                a.original_name AS image_filename,
                a.size_bytes AS image_size_bytes,
                a.storage_driver AS image_storage_driver
         FROM image_generation_jobs j
         LEFT JOIN image_assets a ON a.id = j.image_id
         ORDER BY j.created_at DESC
         LIMIT $1`,
        [safeLimit]
      )
    : await pool.query(
        `SELECT j.*,
                a.mime_type AS image_mime_type,
                a.original_name AS image_filename,
                a.size_bytes AS image_size_bytes,
                a.storage_driver AS image_storage_driver
         FROM image_generation_jobs j
         LEFT JOIN image_assets a ON a.id = j.image_id
         WHERE j.user_id = $1
         ORDER BY j.created_at DESC
         LIMIT $2`,
        [userId, safeLimit]
      );
  return rows;
}

export async function upsertBrowserSession({
  sessionId = "flow-default",
  providerId = "flow-experimental",
  ownerUserId = null,
  status = "disconnected",
  currentOrigin = null,
  activeJobId = null,
  lastError = null,
}) {
  const { rows } = await pool.query(
    `INSERT INTO browser_sessions
       (session_id, provider_id, owner_user_id, status, current_origin, active_job_id, last_error, last_seen_at, updated_at)
     VALUES ($1, $2, $3, $4, $5, $6, $7, NOW(), NOW())
     ON CONFLICT (session_id) DO UPDATE SET
       owner_user_id = COALESCE(EXCLUDED.owner_user_id, browser_sessions.owner_user_id),
       status = EXCLUDED.status,
       current_origin = EXCLUDED.current_origin,
       active_job_id = EXCLUDED.active_job_id,
       last_error = EXCLUDED.last_error,
       last_seen_at = NOW(),
       updated_at = NOW()
     RETURNING *`,
    [sessionId, providerId, ownerUserId, status, currentOrigin, activeJobId, lastError]
  );
  return rows[0];
}
