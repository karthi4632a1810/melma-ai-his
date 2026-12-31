import crypto from "node:crypto";
import { config } from "../../config/env.js";
import { writeAuditLog } from "../../config/db.js";
import { imageStorage } from "../storage/image.storage.js";
import { PollinationsProvider } from "../providers/pollinations.provider.js";
import { GeminiImageProvider } from "../providers/gemini.provider.js";
import { FlowExperimentalProvider } from "../providers/flow-experimental.provider.js";
import { providerError } from "../providers/provider.interface.js";
import { imageEvents } from "./image.events.js";
import * as repo from "./image.repository.js";
import {
  getImageQueue,
  registerAbortController,
  clearAbortController,
  abortRunningJob,
} from "./image.queue.js";

const pollinations = new PollinationsProvider();
const gemini = new GeminiImageProvider();
const flow = new FlowExperimentalProvider();

export const providers = {
  pollinations,
  "gemini-api": gemini,
  "flow-experimental": flow,
};

export function formatJob(row) {
  if (!row) return null;
  const imageIds = Array.isArray(row.image_ids_json)
    ? row.image_ids_json
    : row.image_id
      ? [row.image_id]
      : [];
  const primaryImageId = row.image_id || imageIds[0] || null;
  return {
    id: row.id,
    conversation_id: row.conversation_id,
    user_id: row.user_id,
    provider_id: row.provider_id,
    prompt: row.prompt,
    width: row.width,
    height: row.height,
    count: row.count,
    status: row.status,
    progress_message: row.progress_message,
    error_code: row.error_code,
    error_message: row.error_message,
    attempts: row.attempts,
    image_id: primaryImageId,
    image_ids: imageIds,
    image_url: primaryImageId ? `/api/images/${primaryImageId}` : null,
    download_url: primaryImageId ? `/api/images/${primaryImageId}?download=1` : null,
    image_mime_type: row.image_mime_type || null,
    image_filename: row.image_filename || null,
    image_size_bytes: row.image_size_bytes ? Number(row.image_size_bytes) : null,
    metadata: row.metadata_json || {},
    created_at: row.created_at,
    started_at: row.started_at,
    completed_at: row.completed_at,
    updated_at: row.updated_at,
  };
}

export async function listProvidersWithHealth() {
  const checks = await Promise.all(
    Object.values(providers).map(async (p) => {
      const st = await p.healthCheck();
      await repo
        .upsertProviderHealth({
          providerId: st.provider_id,
          displayName: st.display_name,
          enabled: st.enabled,
          experimental: st.experimental,
          healthStatus: st.status,
          statusMessage: st.message,
        })
        .catch(() => {});
      return st;
    })
  );
  return checks;
}

export async function selectProvider(requested) {
  const req = String(requested || "").trim().toLowerCase();
  if (req && req !== "auto") {
    const p = providers[req];
    if (!p) {
      throw providerError(
        `Unknown image provider '${req}'. Supported: ${Object.keys(providers).join(", ")}.`,
        "UNKNOWN_PROVIDER",
        false
      );
    }
    if (!p.isEnabled()) {
      throw providerError(`Provider '${req}' is currently disabled.`, "PROVIDER_DISABLED", false);
    }
    return p;
  }
  // Auto-selection prefers Pollinations first (works free without billing), then Gemini API, then experimental Flow.
  if (pollinations.isEnabled()) return pollinations;
  if (gemini.isEnabled()) return gemini;
  if (flow.isEnabled()) return flow;
  throw providerError("No image generation providers are currently enabled.", "NO_PROVIDER", false);
}

export async function submitGenerationJob({
  user,
  prompt,
  providerId = "auto",
  conversationId = null,
  width = 1024,
  height = 1024,
  count = 1,
  idempotencyKey = null,
  ipAddress = null,
}) {
  const cleanPrompt = String(prompt || "").trim();
  if (cleanPrompt.length < 2) {
    throw providerError("Prompt must be at least 2 characters.", "INVALID_PROMPT", false);
  }
  if (cleanPrompt.length > 2000) {
    throw providerError("Prompt exceeds maximum length (2000 chars).", "INVALID_PROMPT", false);
  }

  const chosen = await selectProvider(providerId);
  const w = Math.max(256, Math.min(2048, Math.round(Number(width) || 1024)));
  const h = Math.max(256, Math.min(2048, Math.round(Number(height) || 1024)));
  const c = Math.max(1, Math.min(4, Math.round(Number(count) || 1)));

  // Duplicate job prevention (explicit idempotencyKey OR matching prompt+provider within 15s hash).
  const key =
    idempotencyKey ||
    crypto
      .createHash("sha256")
      .update(`${user.id}:${chosen.id}:${w}x${h}:${c}:${cleanPrompt}:${Math.floor(Date.now() / 15_000)}`)
      .digest("hex")
      .slice(0, 32);

  const dup = await repo.findActiveJobByIdempotency(user.id, key);
  if (dup) {
    return { job: formatJob(dup), duplicate: true };
  }

  // Per-user concurrency limit.
  const activeCount = await repo.countActiveJobsForUser(user.id);
  if (activeCount >= config.maxUserConcurrentJobs) {
    throw providerError(
      `Too many active image jobs (${activeCount}/${config.maxUserConcurrentJobs}). Wait for an existing job to finish or cancel it.`,
      "CONCURRENCY_LIMIT",
      false
    );
  }

  // User-operated experimental Google Flow job: never runs silently in background queue.
  if (chosen.id === "flow-experimental") {
    const jobRow = await repo.createJob({
      conversationId,
      userId: user.id,
      providerId: chosen.id,
      prompt: cleanPrompt,
      width: w,
      height: h,
      count: 1,
      idempotencyKey: key,
      status: "waiting_for_user",
      progressMessage: "Open Google Flow to approve the prompt, generate, and download the image.",
      metadata: { experimental: true, requires_user_action: true },
    });

    // Notify isolated browser worker to prepare session & listen for user-initiated download.
    try {
      const prepared = await flow.prepareUserJob({
        jobId: jobRow.id,
        prompt: cleanPrompt,
        userId: user.id,
      });
      const updated = await repo.updateJob(jobRow.id, {
        status: "waiting_for_user",
        progressMessage:
          prepared.message ||
          "Prompt ready in Google Flow. Generate and click Download inside Flow to import automatically.",
        metadata: {
          experimental: true,
          requires_user_action: true,
          viewer_url: config.flowViewerUrl || prepared.viewer_url || null,
          browser_status: prepared.status || "connected",
        },
      });
      await repo.upsertBrowserSession({
        ownerUserId: user.id,
        status: prepared.status || "connected",
        activeJobId: jobRow.id,
        currentOrigin: prepared.current_origin || null,
      });
      imageEvents.emitJobUpdate(formatJob(updated));
      await writeAuditLog({
        userId: user.id,
        userRole: user.role,
        action: "image_job.flow_prepared",
        resourceType: "image_job",
        resourceId: jobRow.id,
        outcome: "success",
        detail: { provider_id: chosen.id },
        ipAddress,
      });
      return { job: formatJob(updated), duplicate: false };
    } catch (err) {
      const isAuth = err.code === "AUTH_REQUIRED" || err.code === "SESSION_EXPIRED";
      const updated = await repo.updateJob(jobRow.id, {
        status: isAuth ? "waiting_for_user" : "failed",
        errorCode: err.code || "FLOW_PREPARE_FAILED",
        errorMessage: err.message,
        progressMessage: isAuth
          ? "Google Flow sign-in required. Connect your Flow browser session and retry or upload the downloaded image."
          : err.message,
        completedAt: isAuth ? null : new Date().toISOString(),
      });
      imageEvents.emitJobUpdate(formatJob(updated));
      await writeAuditLog({
        userId: user.id,
        userRole: user.role,
        action: "image_job.flow_prepare_failed",
        resourceType: "image_job",
        resourceId: jobRow.id,
        outcome: "error",
        detail: { code: err.code, message: err.message },
        ipAddress,
      });
      return { job: formatJob(updated), duplicate: false };
    }
  }

  // Standard API providers -> enqueue via BullMQ + Redis.
  const jobRow = await repo.createJob({
    conversationId,
    userId: user.id,
    providerId: chosen.id,
    prompt: cleanPrompt,
    width: w,
    height: h,
    count: c,
    idempotencyKey: key,
    status: "queued",
    progressMessage: `Queued on ${chosen.displayName}.`,
  });

  imageEvents.emitJobUpdate(formatJob(jobRow));
  await getImageQueue().add("generate", { jobId: jobRow.id }, { jobId: jobRow.id });

  await writeAuditLog({
    userId: user.id,
    userRole: user.role,
    action: "image_job.queued",
    resourceType: "image_job",
    resourceId: jobRow.id,
    outcome: "success",
    detail: { provider_id: chosen.id, width: w, height: h, count: c },
    ipAddress,
  });

  return { job: formatJob(jobRow), duplicate: false };
}

export async function processQueuedJob(jobId, attemptNumber = 1) {
  const existing = await repo.getJobById(jobId);
  if (!existing) return;
  if (["cancelled", "completed"].includes(existing.status)) return;

  const provider = providers[existing.provider_id];
  if (!provider || !provider.isEnabled()) {
    const failed = await repo.updateJob(jobId, {
      status: "failed",
      attempts: attemptNumber,
      errorCode: "PROVIDER_DISABLED",
      errorMessage: `Provider '${existing.provider_id}' is unavailable.`,
      completedAt: new Date().toISOString(),
      progressMessage: "Failed: provider unavailable.",
    });
    imageEvents.emitJobUpdate(formatJob(failed));
    throw providerError(failed.error_message, "PROVIDER_DISABLED", false);
  }

  const running = await repo.updateJob(jobId, {
    status: "running",
    attempts: attemptNumber,
    startedAt: existing.started_at || new Date().toISOString(),
    progressMessage: `Generating with ${provider.displayName}...`,
    errorCode: null,
    errorMessage: null,
  });
  imageEvents.emitJobUpdate(formatJob(running));

  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), config.jobTimeoutMs);
  registerAbortController(jobId, controller);

  try {
    const generated = await provider.generate({
      prompt: existing.prompt,
      width: existing.width,
      height: existing.height,
      count: existing.count,
      signal: controller.signal,
    });

    // Re-check cancellation before committing output.
    const latest = await repo.getJobById(jobId);
    if (!latest || latest.status === "cancelled") {
      return;
    }

    const savedIds = [];
    for (const item of generated) {
      const stored = await imageStorage.saveImage({
        userId: existing.user_id,
        providerId: existing.provider_id,
        bytes: item.bytes,
        originalName: item.filename,
      });
      const asset = await repo.insertImageAsset({
        userId: existing.user_id,
        conversationId: existing.conversation_id,
        providerId: existing.provider_id,
        storageDriver: stored.storageDriver,
        storageKey: stored.storageKey,
        originalName: stored.filename,
        mimeType: stored.mime,
        width: item.width,
        height: item.height,
        sizeBytes: stored.sizeBytes,
        sha256Hex: stored.sha256,
        prompt: existing.prompt,
        metadata: item.meta || {},
      });
      savedIds.push(asset.id);
    }

    if (savedIds.length === 0) {
      throw providerError("No valid image bytes were returned.", "EMPTY_RESULT", false);
    }

    const completed = await repo.updateJob(jobId, {
      status: "completed",
      imageId: savedIds[0],
      imageIdsJson: savedIds,
      completedAt: new Date().toISOString(),
      progressMessage: `Completed (${savedIds.length} image${savedIds.length > 1 ? "s" : ""}).`,
    });
    const fullCompleted = await repo.getJobById(completed.id);
    imageEvents.emitJobUpdate(formatJob(fullCompleted));
    await writeAuditLog({
      userId: existing.user_id,
      action: "image_job.completed",
      resourceType: "image_job",
      resourceId: jobId,
      outcome: "success",
      detail: { provider_id: existing.provider_id, image_count: savedIds.length },
    });
  } catch (err) {
    const latest = await repo.getJobById(jobId);
    if (latest && latest.status === "cancelled") return;

    const timedOut = err?.name === "AbortError";
    const retryable = !timedOut && Boolean(err?.retryable) && attemptNumber < 2;
    const msg = timedOut
      ? `Generation timed out after ${Math.round(config.jobTimeoutMs / 1000)}s.`
      : err?.message || "Image generation failed.";
    const code = timedOut ? "TIMEOUT" : err?.code || "GENERATION_FAILED";

    const updated = await repo.updateJob(jobId, {
      status: retryable ? "queued" : "failed",
      attempts: attemptNumber,
      errorCode: code,
      errorMessage: msg,
      progressMessage: retryable ? `Retrying after error: ${msg}` : `Failed: ${msg}`,
      completedAt: retryable ? null : new Date().toISOString(),
    });
    imageEvents.emitJobUpdate(formatJob(updated));
    await writeAuditLog({
      userId: existing.user_id,
      action: "image_job.failed",
      resourceType: "image_job",
      resourceId: jobId,
      outcome: "error",
      detail: { code, retryable, attempt: attemptNumber },
    });
    throw err;
  } finally {
    clearTimeout(timeout);
    clearAbortController(jobId);
  }
}

export async function completeJobWithUploadedBytes({ jobId, bytes, filename, source = "flow-download", userId = null, userRole = null, ipAddress = null }) {
  const job = await repo.getJobById(jobId);
  if (!job) {
    throw providerError("Image job not found.", "NOT_FOUND", false);
  }
  if (userId && userRole !== "admin" && job.user_id !== userId) {
    throw providerError("Not authorized to update this job.", "FORBIDDEN", false);
  }
  if (job.status === "cancelled") {
    throw providerError("Cannot complete a cancelled job.", "JOB_CANCELLED", false);
  }

  // Validates real magic bytes (PNG/JPEG/WebP/GIF only), max size, sanitized filename, SHA-256.
  const stored = await imageStorage.saveImage({
    userId: job.user_id,
    providerId: job.provider_id,
    bytes,
    originalName: filename || `flow_${jobId.slice(0, 8)}.png`,
  });
  const asset = await repo.insertImageAsset({
    userId: job.user_id,
    conversationId: job.conversation_id,
    providerId: job.provider_id,
    storageDriver: stored.storageDriver,
    storageKey: stored.storageKey,
    originalName: stored.filename,
    mimeType: stored.mime,
    width: job.width,
    height: job.height,
    sizeBytes: stored.sizeBytes,
    sha256Hex: stored.sha256,
    prompt: job.prompt,
    metadata: { source },
  });

  const existingIds = Array.isArray(job.image_ids_json) ? job.image_ids_json : [];
  const nextIds = [...existingIds, asset.id];
  await repo.updateJob(jobId, {
    status: "completed",
    imageId: asset.id,
    imageIdsJson: nextIds,
    errorCode: null,
    errorMessage: null,
    completedAt: new Date().toISOString(),
    progressMessage: "Image received, validated, and saved.",
  });
  await repo.upsertBrowserSession({
    status: "connected",
    activeJobId: null,
  });

  const full = await repo.getJobById(jobId);
  imageEvents.emitJobUpdate(formatJob(full));
  await writeAuditLog({
    userId: userId || job.user_id,
    userRole: userRole || null,
    action: "image_job.imported",
    resourceType: "image_job",
    resourceId: jobId,
    outcome: "success",
    detail: { image_id: asset.id, mime: stored.mime, size_bytes: stored.sizeBytes, source },
    ipAddress,
  });
  return { job: formatJob(full), image: asset };
}

export async function cancelJob({ jobId, user, ipAddress = null }) {
  const job = await repo.getJobById(jobId);
  if (!job) throw providerError("Job not found.", "NOT_FOUND", false);
  if (user.role !== "admin" && job.user_id !== user.id) {
    throw providerError("Not authorized to cancel this job.", "FORBIDDEN", false);
  }
  if (["completed", "failed", "cancelled"].includes(job.status)) {
    return formatJob(job);
  }

  abortRunningJob(jobId);
  if (job.provider_id === "flow-experimental") {
    await flow.cancelWorkerJob({ jobId });
    await repo.upsertBrowserSession({ activeJobId: null });
  } else {
    const bull = await getImageQueue().getJob(jobId).catch(() => null);
    if (bull) await bull.remove().catch(() => {});
  }

  const updated = await repo.updateJob(jobId, {
    status: "cancelled",
    completedAt: new Date().toISOString(),
    progressMessage: "Cancelled by user.",
  });
  imageEvents.emitJobUpdate(formatJob(updated));
  await writeAuditLog({
    userId: user.id,
    userRole: user.role,
    action: "image_job.cancelled",
    resourceType: "image_job",
    resourceId: jobId,
    outcome: "success",
    ipAddress,
  });
  return formatJob(updated);
}

export async function getFlowStatus() {
  const st = await flow.getWorkerStatus();
  if (st.enabled) {
    await repo
      .upsertBrowserSession({
        status: ["disconnected", "starting", "auth_required", "connected", "session_expired", "error"].includes(st.status)
          ? st.status
          : "error",
        currentOrigin: st.current_origin || null,
        activeJobId: st.active_job_id || null,
        lastError: st.last_error || null,
      })
      .catch(() => {});
  }
  return st;
}

export async function connectFlow({ user, ipAddress = null }) {
  const res = await flow.connectBrowser({ userId: user.id, userRole: user.role });
  await repo.upsertBrowserSession({
    ownerUserId: user.id,
    status: res.status || "auth_required",
    currentOrigin: res.current_origin || null,
    lastError: null,
  });
  imageEvents.emitBrowserStatus(res);
  await writeAuditLog({
    userId: user.id,
    userRole: user.role,
    action: "flow_browser.connect",
    resourceType: "browser_session",
    resourceId: "flow-default",
    outcome: "success",
    detail: { status: res.status },
    ipAddress,
  });
  return res;
}

export async function disconnectFlow({ user, clearProfile = false, ipAddress = null }) {
  const res = await flow.disconnectBrowser({ clearProfile });
  await repo.upsertBrowserSession({
    ownerUserId: user.id,
    status: "disconnected",
    currentOrigin: null,
    activeJobId: null,
    lastError: null,
  });
  imageEvents.emitBrowserStatus(res);
  await writeAuditLog({
    userId: user.id,
    userRole: user.role,
    action: "flow_browser.disconnect",
    resourceType: "browser_session",
    resourceId: "flow-default",
    outcome: "success",
    detail: { clear_profile: Boolean(clearProfile) },
    ipAddress,
  });
  return res;
}
