import { config } from "../../config/env.js";
import { BrowserManager } from "./browser.manager.js";
import { isAllowedFlowUrl } from "./browser.session.js";
import { detectFlowAuthStatus } from "./flow.status.js";
import { attachDownloadListener } from "./flow.download.js";

/**
 * Experimental user-operated Google Flow connector.
 * Workflow:
 *  1. Opens official Google Flow URL inside an isolated persistent Chromium profile.
 *  2. Checks auth status without inspecting cookies or credentials.
 *  3. Presents the Flow window so the user signs in, approves/enters the prompt,
 *     generates the image, and clicks Download.
 *  4. Captures the validated download, sends it to image-connector storage, and
 *     marks the job completed ONLY after actual image bytes are persisted.
 */
export class FlowConnector {
  constructor() {
    this.manager = new BrowserManager();
    this.detachDownload = null;
    this.statusTimer = null;
  }

  async pushStatusToApi(snapshot) {
    if (!config.internalKey) return;
    const apiBase = process.env.IMAGE_CONNECTOR_API_URL || "http://image-connector:8095";
    await fetch(`${apiBase.replace(/\/+$/, "")}/internal/flow/status`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "x-internal-service-key": config.internalKey,
      },
      body: JSON.stringify(snapshot),
    }).catch(() => {});
  }

  async forwardDownloadedImage({ jobId, bytes, filename }) {
    const apiBase = process.env.IMAGE_CONNECTOR_API_URL || "http://image-connector:8095";
    const headers = { "Content-Type": "application/json" };
    if (config.internalKey) {
      headers["x-internal-service-key"] = config.internalKey;
    }
    const res = await fetch(`${apiBase.replace(/\/+$/, "")}/internal/flow/jobs/${encodeURIComponent(jobId)}/complete`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        filename,
        image_base64: bytes.toString("base64"),
      }),
    });
    if (!res.ok) {
      const txt = await res.text().catch(() => "");
      throw new Error(`Failed to persist Flow download (HTTP ${res.status}): ${txt.slice(0, 180)}`);
    }
    this.manager.session.update({ activeJobId: null, lastError: null });
    await this.pushStatusToApi(this.manager.session.snapshot());
  }

  startMonitoring() {
    if (this.statusTimer) return;
    this.statusTimer = setInterval(async () => {
      if (!this.manager.isOpen() || !this.manager.page || this.manager.page.isClosed()) {
        return;
      }
      const prev = this.manager.session.status;
      const detected = await detectFlowAuthStatus(this.manager.page, prev).catch(() => null);
      if (detected && (detected.status !== prev || detected.current_origin !== this.manager.session.currentOrigin)) {
        const snap = this.manager.session.update({
          status: detected.status,
          currentOrigin: detected.current_origin,
          connectedAt:
            detected.status === "connected"
              ? this.manager.session.connectedAt || new Date().toISOString()
              : this.manager.session.connectedAt,
        });
        await this.pushStatusToApi({ ...snap, message: detected.message });
      }
    }, 5000);
  }

  stopMonitoring() {
    if (this.statusTimer) {
      clearInterval(this.statusTimer);
      this.statusTimer = null;
    }
    if (this.detachDownload) {
      this.detachDownload();
      this.detachDownload = null;
    }
  }

  async connect({ userId = null } = {}) {
    if (!isAllowedFlowUrl(config.flowUrl)) {
      throw new Error(`FLOW_URL (${config.flowUrl}) is not in FLOW_ALLOWED_HOSTS.`);
    }
    const page = await this.manager.open({ userId });
    if (!this.detachDownload) {
      this.detachDownload = attachDownloadListener({
        page,
        getActiveJobId: () => this.manager.session.activeJobId,
        onImageReady: (payload) => this.forwardDownloadedImage(payload),
        onError: (jobId, err) => {
          console.error(`[flow-download] job=${jobId} rejected:`, err.message);
          this.manager.session.update({ lastError: err.message });
        },
      });
    }
    await page.goto(config.flowUrl, { waitUntil: "domcontentloaded", timeout: 30_000 }).catch(() => {});
    const detected = await detectFlowAuthStatus(page, this.manager.session.status);
    const snap = this.manager.session.update({
      status: detected.status,
      currentOrigin: detected.current_origin,
      connectedAt: detected.status === "connected" ? new Date().toISOString() : null,
      lastError: null,
    });
    this.startMonitoring();
    await this.pushStatusToApi({ ...snap, message: detected.message });
    return { ...snap, message: detected.message };
  }

  async getStatus() {
    if (!this.manager.isOpen() || !this.manager.page || this.manager.page.isClosed()) {
      return {
        ...this.manager.session.snapshot(),
        status: "disconnected",
        auth_required: false,
        message: "Flow browser session is disconnected.",
      };
    }
    const detected = await detectFlowAuthStatus(this.manager.page, this.manager.session.status);
    const snap = this.manager.session.update({
      status: detected.status,
      currentOrigin: detected.current_origin,
    });
    return { ...snap, message: detected.message };
  }

  async prepareJob({ jobId, prompt, userId }) {
    if (this.manager.session.activeJobId && this.manager.session.activeJobId !== jobId) {
      const err = new Error("Another Google Flow generation job is already active. Finish or cancel it first.");
      err.code = "FLOW_BUSY";
      throw err;
    }
    if (!this.manager.isOpen() || !this.manager.page || this.manager.page.isClosed()) {
      const err = new Error("Google Flow browser session is not connected. An admin must click Connect first.");
      err.code = "AUTH_REQUIRED";
      throw err;
    }

    const status = await this.getStatus();
    if (status.status !== "connected") {
      const err = new Error(status.message || "Google Flow sign-in is required before generating.");
      err.code = status.status === "session_expired" ? "SESSION_EXPIRED" : "AUTH_REQUIRED";
      throw err;
    }

    // Track active job strictly for user-operated workflow; DO NOT click generate silently.
    // Attempt non-intrusive clipboard copy so user can paste/approve the prompt easily in Flow.
    this.manager.session.update({ activeJobId: jobId, ownerUserId: userId, lastError: null });
    await this.manager.page
      .evaluate((text) => navigator.clipboard?.writeText?.(text).catch(() => {}), String(prompt || ""))
      .catch(() => {});
    await this.manager.page.bringToFront().catch(() => {});

    return {
      ...this.manager.session.snapshot(),
      job_id: jobId,
      message:
        "Google Flow is ready. Paste/approve your prompt in the Flow window, initiate generation, and click Download to import the validated image automatically (or upload manually in Image Studio).",
    };
  }

  cancelJob(jobId) {
    if (this.manager.session.activeJobId === jobId) {
      this.manager.session.update({ activeJobId: null });
      return { cancelled: true, job_id: jobId };
    }
    return { cancelled: false, job_id: jobId };
  }

  async disconnect({ clearProfile = false } = {}) {
    this.stopMonitoring();
    return this.manager.close({ clearProfile });
  }
}
