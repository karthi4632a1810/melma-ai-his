import { envelopeOk, envelopeError, getClientIp } from "../../middleware/auth.middleware.js";
import { imageStorage } from "../storage/image.storage.js";
import { imageEvents } from "./image.events.js";
import * as repo from "./image.repository.js";
import * as service from "./image.service.js";

function mapErrorStatus(code) {
  if (code === "NOT_FOUND") return 404;
  if (code === "FORBIDDEN") return 403;
  if (code === "CONCURRENCY_LIMIT") return 429;
  if (code === "IMAGE_TOO_LARGE") return 413;
  if (code === "PROVIDER_DISABLED" || code === "NO_PROVIDER") return 503;
  if (["INVALID_PROMPT", "UNKNOWN_PROVIDER", "JOB_CANCELLED", "INVALID_IMAGE"].includes(code)) return 400;
  return 500;
}

export async function handleGenerateImage(req, reply) {
  try {
    const body = req.body || {};
    const result = await service.submitGenerationJob({
      user: req.user,
      prompt: body.prompt,
      providerId: body.provider || body.provider_id || "auto",
      conversationId: body.conversation_id || body.conversationId || null,
      width: body.width,
      height: body.height,
      count: body.count,
      idempotencyKey: body.idempotency_key || req.headers["idempotency-key"] || null,
      ipAddress: getClientIp(req),
    });
    const statusCode = result.job.status === "waiting_for_user" || result.job.status === "queued" ? 202 : 200;
    return reply.code(statusCode).send(envelopeOk(result.job, { duplicate: result.duplicate }));
  } catch (err) {
    return envelopeError(reply, mapErrorStatus(err.code), err.code || "GENERATE_ERROR", err.message);
  }
}

export async function handleGetJob(req, reply) {
  const { jobId } = req.params;
  const job = await repo.getJobById(jobId).catch(() => null);
  if (!job) return envelopeError(reply, 404, "NOT_FOUND", "Image generation job not found.");
  if (req.user.role !== "admin" && job.user_id !== req.user.id) {
    return envelopeError(reply, 403, "FORBIDDEN", "Not authorized to view this job.");
  }
  return reply.send(envelopeOk(service.formatJob(job)));
}

export async function handleCancelJob(req, reply) {
  try {
    const cancelled = await service.cancelJob({
      jobId: req.params.jobId,
      user: req.user,
      ipAddress: getClientIp(req),
    });
    return reply.send(envelopeOk(cancelled));
  } catch (err) {
    return envelopeError(reply, mapErrorStatus(err.code), err.code || "CANCEL_ERROR", err.message);
  }
}

export async function handleJobEventsSse(req, reply) {
  const { jobId } = req.params;
  const job = await repo.getJobById(jobId).catch(() => null);
  if (!job) return envelopeError(reply, 404, "NOT_FOUND", "Image generation job not found.");
  if (req.user.role !== "admin" && job.user_id !== req.user.id) {
    return envelopeError(reply, 403, "FORBIDDEN", "Not authorized to stream this job.");
  }

  reply.raw.writeHead(200, {
    "Content-Type": "text/event-stream",
    "Cache-Control": "no-cache, no-transform",
    Connection: "keep-alive",
    "X-Accel-Buffering": "no",
  });
  const send = (payload) => {
    reply.raw.write(`event: job\ndata: ${JSON.stringify(payload)}\n\n`);
  };
  send(service.formatJob(job));

  const onUpdate = (updated) => {
    send(updated);
    if (["completed", "failed", "cancelled"].includes(updated.status)) {
      cleanup();
      reply.raw.end();
    }
  };
  const heartbeat = setInterval(() => reply.raw.write(": ping\n\n"), 15_000);
  const cleanup = () => {
    clearInterval(heartbeat);
    imageEvents.off(`job:${jobId}`, onUpdate);
  };
  imageEvents.on(`job:${jobId}`, onUpdate);
  req.raw.on("close", cleanup);

  if (["completed", "failed", "cancelled"].includes(job.status)) {
    cleanup();
    reply.raw.end();
  }
}

export async function handleImportJobImage(req, reply) {
  try {
    const file = await req.file();
    if (!file) {
      return envelopeError(reply, 400, "MISSING_FILE", "Multipart image file field is required.");
    }
    const bytes = await file.toBuffer();
    const res = await service.completeJobWithUploadedBytes({
      jobId: req.params.jobId,
      bytes,
      filename: file.filename || "flow-image.png",
      source: "manual-import",
      userId: req.user.id,
      userRole: req.user.role,
      ipAddress: getClientIp(req),
    });
    return reply.send(envelopeOk(res.job));
  } catch (err) {
    return envelopeError(reply, mapErrorStatus(err.code), err.code || "IMPORT_ERROR", err.message);
  }
}

export async function handleInternalFlowComplete(req, reply) {
  try {
    const body = req.body || {};
    const b64 = String(body.image_base64 || "");
    if (!b64) return envelopeError(reply, 400, "MISSING_IMAGE", "image_base64 is required.");
    const bytes = Buffer.from(b64, "base64");
    const res = await service.completeJobWithUploadedBytes({
      jobId: req.params.jobId,
      bytes,
      filename: body.filename || "flow-download.png",
      source: "flow-playwright-download",
    });
    return reply.send(envelopeOk({ completed: true, job_id: res.job.id, image_id: res.image.id }));
  } catch (err) {
    return envelopeError(reply, mapErrorStatus(err.code), err.code || "FLOW_COMPLETE_ERROR", err.message);
  }
}

export async function handleInternalFlowStatusPush(req, reply) {
  const body = req.body || {};
  await repo
    .upsertBrowserSession({
      status: body.status || "disconnected",
      currentOrigin: body.current_origin || null,
      activeJobId: body.active_job_id || null,
      lastError: body.last_error || null,
    })
    .catch(() => {});
  imageEvents.emitBrowserStatus(body);
  return reply.send(envelopeOk({ ok: true }));
}

export async function handleListProviders(_req, reply) {
  const list = await service.listProvidersWithHealth();
  return reply.send(envelopeOk({ providers: list }));
}

export async function handleProviderStatus(_req, reply) {
  const list = await service.listProvidersWithHealth();
  const flowStatus = await service.getFlowStatus();
  return reply.send(envelopeOk({ providers: list, flow_browser: flowStatus }));
}

export async function handleFlowConnect(req, reply) {
  try {
    const st = await service.connectFlow({ user: req.user, ipAddress: getClientIp(req) });
    return reply.send(envelopeOk(st));
  } catch (err) {
    return envelopeError(reply, mapErrorStatus(err.code), err.code || "FLOW_CONNECT_ERROR", err.message);
  }
}

export async function handleFlowStatus(_req, reply) {
  const st = await service.getFlowStatus();
  return reply.send(envelopeOk(st));
}

export async function handleFlowDisconnect(req, reply) {
  try {
    const clearProfile = Boolean(req.body?.clear_profile);
    const st = await service.disconnectFlow({
      user: req.user,
      clearProfile,
      ipAddress: getClientIp(req),
    });
    return reply.send(envelopeOk(st));
  } catch (err) {
    return envelopeError(reply, mapErrorStatus(err.code), err.code || "FLOW_DISCONNECT_ERROR", err.message);
  }
}

export async function handleHistory(req, reply) {
  const limit = Number(req.query?.limit || 40);
  const rows = await repo.listHistory({
    userId: req.user.id,
    isAdmin: req.user.role === "admin",
    limit,
  });
  return reply.send(envelopeOk({ jobs: rows.map(service.formatJob) }));
}

export async function handleGetImage(req, reply) {
  const { imageId } = req.params;
  const asset = await repo.getImageAssetById(imageId).catch(() => null);
  if (!asset) return envelopeError(reply, 404, "NOT_FOUND", "Image not found.");
  if (req.user.role !== "admin" && asset.user_id !== req.user.id) {
    return envelopeError(reply, 403, "FORBIDDEN", "Not authorized to view this image.");
  }
  const bytes = await imageStorage.readImage(asset.storage_driver, asset.storage_key).catch(() => null);
  if (!bytes) return envelopeError(reply, 404, "FILE_MISSING", "Stored image file could not be read.");
  const download = String(req.query?.download || "") === "1";
  const disp = download ? "attachment" : "inline";
  return reply
    .header("Content-Type", asset.mime_type)
    .header("Content-Disposition", `${disp}; filename="${asset.original_name}"`)
    .header("X-Content-Type-Options", "nosniff")
    .header("Content-Security-Policy", "default-src 'none'; img-src 'self'; sandbox")
    .header("Cache-Control", "private, max-age=3600")
    .send(bytes);
}
