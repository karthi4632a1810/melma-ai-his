import fs from "node:fs/promises";
import path from "node:path";
import { config } from "../../config/env.js";

/**
 * Checks whether a URL host is permitted by the strict Flow allowlist.
 * Prevents arbitrary URL navigation / SSRF through the browser worker.
 */
export function isAllowedFlowUrl(rawUrl) {
  try {
    const u = new URL(rawUrl);
    if (u.protocol !== "https:") return false;
    const host = u.hostname.toLowerCase();
    return config.flowAllowedHosts.some((allowed) => host === allowed || host.endsWith(`.${allowed}`));
  } catch {
    return false;
  }
}

export class BrowserSession {
  constructor() {
    this.status = "disconnected"; // disconnected | starting | auth_required | connected | session_expired | error
    this.ownerUserId = null;
    this.currentOrigin = null;
    this.activeJobId = null;
    this.lastError = null;
    this.connectedAt = null;
    this.lastSeenAt = null;
  }

  update(patch = {}) {
    Object.assign(this, patch);
    this.lastSeenAt = new Date().toISOString();
    return this.snapshot();
  }

  snapshot() {
    return {
      status: this.status,
      auth_required: this.status === "auth_required" || this.status === "session_expired",
      owner_user_id: this.ownerUserId,
      current_origin: this.currentOrigin,
      active_job_id: this.activeJobId,
      last_error: this.lastError,
      connected_at: this.connectedAt,
      last_seen_at: this.lastSeenAt,
      viewer_url: config.flowViewerUrl || null,
    };
  }
}

export async function ensureDir(dirPath) {
  const resolved = path.resolve(dirPath);
  await fs.mkdir(resolved, { recursive: true, mode: 0o700 });
  return resolved;
}
