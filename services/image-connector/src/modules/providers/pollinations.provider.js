import { config } from "../../config/env.js";
import { validateImageBuffer } from "../storage/image.storage.js";
import { BaseImageProvider, providerError } from "./provider.interface.js";

export class PollinationsProvider extends BaseImageProvider {
  constructor() {
    super({
      id: "pollinations",
      displayName: "Pollinations AI",
      experimental: false,
      requiresUserAction: false,
    });
  }

  isEnabled() {
    return Boolean(config.pollinationsEnabled);
  }

  async healthCheck() {
    if (!this.isEnabled()) {
      return {
        provider_id: this.id,
        display_name: this.displayName,
        enabled: false,
        experimental: false,
        requires_user_action: false,
        status: "disabled",
        message: "Disabled via POLLINATIONS_ENABLED=false.",
      };
    }
    try {
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), 6000);
      const res = await fetch(config.pollinationsBaseUrl, {
        method: "HEAD",
        signal: controller.signal,
      }).finally(() => clearTimeout(timer));
      const ok = res.status < 500;
      return {
        provider_id: this.id,
        display_name: this.displayName,
        enabled: true,
        experimental: false,
        requires_user_action: false,
        status: ok ? "healthy" : "degraded",
        message: ok
          ? `Reachable (model: ${config.pollinationsModel}).`
          : `Upstream returned HTTP ${res.status}.`,
      };
    } catch (err) {
      return {
        provider_id: this.id,
        display_name: this.displayName,
        enabled: true,
        experimental: false,
        requires_user_action: false,
        status: "offline",
        message: `Unreachable: ${err.message}`,
      };
    }
  }

  async generate({ prompt, width = 1024, height = 1024, count = 1, signal }) {
    if (!this.isEnabled()) {
      throw providerError("Pollinations provider is disabled.", "PROVIDER_DISABLED", false);
    }
    const w = Math.max(256, Math.min(1536, Math.round(Number(width) || 1024)));
    const h = Math.max(256, Math.min(1536, Math.round(Number(height) || 1024)));
    const n = Math.max(1, Math.min(4, Math.round(Number(count) || 1)));
    const results = [];

    for (let i = 0; i < n; i++) {
      const seed = Math.floor(Math.random() * 1_000_000_000);
      const encoded = encodeURIComponent(prompt.trim());
      const base = config.pollinationsBaseUrl.replace(/\/+$/, "");
      const url = `${base}/prompt/${encoded}?width=${w}&height=${h}&model=${encodeURIComponent(config.pollinationsModel)}&seed=${seed}&nologo=true`;
      const headers = {};
      if (config.pollinationsApiKey) {
        headers.Authorization = `Bearer ${config.pollinationsApiKey}`;
      }
      const res = await fetch(url, { method: "GET", headers, signal });
      if (!res.ok) {
        const retryable = res.status === 429 || res.status >= 500;
        const bodyTxt = await res.text().catch(() => "");
        throw providerError(
          `Pollinations HTTP ${res.status}: ${bodyTxt.slice(0, 180) || res.statusText}`,
          res.status === 401 || res.status === 403 ? "AUTH_ERROR" : "UPSTREAM_ERROR",
          retryable
        );
      }
      const bytes = Buffer.from(await res.arrayBuffer());
      const checked = validateImageBuffer(bytes, `pollinations_${seed}.jpg`);
      results.push({
        bytes,
        filename: checked.filename,
        width: w,
        height: h,
        meta: { model: config.pollinationsModel, seed },
      });
    }
    return results;
  }
}
