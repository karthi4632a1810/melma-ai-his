import { config } from "../../config/env.js";
import { BaseImageProvider, providerError } from "./provider.interface.js";

/**
 * Experimental user-operated Google Flow browser provider.
 * Communicates strictly with the isolated flow-browser-worker container over internal Docker network.
 * Never scrapes passwords, never extracts cookies, never bypasses CAPTCHAs or private APIs.
 */
export class FlowExperimentalProvider extends BaseImageProvider {
  constructor() {
    super({
      id: "flow-experimental",
      displayName: "Google Flow (Experimental Browser)",
      experimental: true,
      requiresUserAction: true,
    });
  }

  isEnabled() {
    return Boolean(config.flowEnabled);
  }

  workerHeaders(extra = {}) {
    const headers = { "Content-Type": "application/json", ...extra };
    if (config.internalKey) {
      headers["x-internal-service-key"] = config.internalKey;
    }
    return headers;
  }

  async getWorkerStatus() {
    if (!this.isEnabled()) {
      return {
        enabled: false,
        status: "disabled",
        message: "Experimental Google Flow connector is disabled (FLOW_EXPERIMENTAL_ENABLED=false).",
        auth_required: false,
        viewer_url: null,
        active_job_id: null,
      };
    }
    try {
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), 5000);
      const res = await fetch(`${config.flowWorkerUrl.replace(/\/+$/, "")}/internal/flow/status`, {
        method: "GET",
        headers: this.workerHeaders(),
        signal: controller.signal,
      }).finally(() => clearTimeout(timer));
      if (!res.ok) {
        return {
          enabled: true,
          status: "offline",
          message: `Browser worker returned HTTP ${res.status}.`,
          auth_required: false,
          viewer_url: config.flowViewerUrl || null,
          active_job_id: null,
        };
      }
      const payload = await res.json();
      return {
        enabled: true,
        ...payload,
        viewer_url: config.flowViewerUrl || payload.viewer_url || null,
      };
    } catch (err) {
      return {
        enabled: true,
        status: "offline",
        message: `Browser worker unreachable (${err.message}). Start it with docker compose --profile flow-browser up -d flow-browser-worker.`,
        auth_required: false,
        viewer_url: config.flowViewerUrl || null,
        active_job_id: null,
      };
    }
  }

  async healthCheck() {
    if (!this.isEnabled()) {
      return {
        provider_id: this.id,
        display_name: this.displayName,
        enabled: false,
        experimental: true,
        requires_user_action: true,
        status: "disabled",
        message: "Disabled (set FLOW_EXPERIMENTAL_ENABLED=true and start flow-browser-worker).",
      };
    }
    const st = await this.getWorkerStatus();
    let health = "offline";
    if (st.status === "connected") health = "healthy";
    else if (st.status === "auth_required" || st.status === "session_expired") health = "auth_required";
    else if (st.status === "starting" || st.status === "disconnected") health = "degraded";
    return {
      provider_id: this.id,
      display_name: this.displayName,
      enabled: true,
      experimental: true,
      requires_user_action: true,
      status: health,
      browser_status: st.status,
      auth_required: st.status === "auth_required" || st.status === "session_expired",
      viewer_url: st.viewer_url || null,
      message: st.message || `Browser status: ${st.status}.`,
    };
  }

  async connectBrowser({ userId, userRole }) {
    if (!this.isEnabled()) {
      throw providerError("Google Flow experimental connector is disabled.", "PROVIDER_DISABLED", false);
    }
    const res = await fetch(`${config.flowWorkerUrl.replace(/\/+$/, "")}/internal/flow/connect`, {
      method: "POST",
      headers: this.workerHeaders(),
      body: JSON.stringify({ user_id: userId, user_role: userRole }),
    });
    const json = await res.json().catch(() => ({}));
    if (!res.ok) {
      throw providerError(json.error || `Worker connect failed (HTTP ${res.status})`, "FLOW_CONNECT_FAILED", false);
    }
    return json;
  }

  async disconnectBrowser({ clearProfile = false }) {
    if (!this.isEnabled()) {
      return { status: "disconnected", cleared_profile: false };
    }
    const res = await fetch(`${config.flowWorkerUrl.replace(/\/+$/, "")}/internal/flow/disconnect`, {
      method: "POST",
      headers: this.workerHeaders(),
      body: JSON.stringify({ clear_profile: Boolean(clearProfile) }),
    });
    const json = await res.json().catch(() => ({}));
    if (!res.ok) {
      throw providerError(json.error || `Worker disconnect failed (HTTP ${res.status})`, "FLOW_DISCONNECT_FAILED", false);
    }
    return json;
  }

  async prepareUserJob({ jobId, prompt, userId }) {
    if (!this.isEnabled()) {
      throw providerError("Google Flow experimental connector is disabled.", "PROVIDER_DISABLED", false);
    }
    const res = await fetch(`${config.flowWorkerUrl.replace(/\/+$/, "")}/internal/flow/jobs/prepare`, {
      method: "POST",
      headers: this.workerHeaders(),
      body: JSON.stringify({ job_id: jobId, prompt, user_id: userId }),
    });
    const json = await res.json().catch(() => ({}));
    if (!res.ok) {
      const authError = json.code === "AUTH_REQUIRED" || json.code === "SESSION_EXPIRED";
      throw providerError(
        json.error || `Flow worker prepare failed (HTTP ${res.status})`,
        json.code || "FLOW_PREPARE_FAILED",
        false
      );
    }
    return json;
  }

  async cancelWorkerJob({ jobId }) {
    if (!this.isEnabled()) return { cancelled: false };
    const res = await fetch(
      `${config.flowWorkerUrl.replace(/\/+$/, "")}/internal/flow/jobs/${encodeURIComponent(jobId)}/cancel`,
      { method: "POST", headers: this.workerHeaders() }
    ).catch(() => null);
    return res && res.ok ? res.json().catch(() => ({ cancelled: true })) : { cancelled: false };
  }
}
