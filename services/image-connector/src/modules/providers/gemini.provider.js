import { config } from "../../config/env.js";
import { validateImageBuffer } from "../storage/image.storage.js";
import { BaseImageProvider, providerError } from "./provider.interface.js";

export class GeminiImageProvider extends BaseImageProvider {
  constructor() {
    super({
      id: "gemini-api",
      displayName: "Gemini Image API",
      experimental: false,
      requiresUserAction: false,
    });
    this.modelCache = { checkedAt: 0, ok: false, message: "" };
  }

  isEnabled() {
    return Boolean(config.geminiEnabled && config.geminiApiKey);
  }

  async healthCheck() {
    if (!config.geminiEnabled) {
      return {
        provider_id: this.id,
        display_name: this.displayName,
        enabled: false,
        experimental: false,
        requires_user_action: false,
        status: "disabled",
        message: "Disabled via GEMINI_IMAGE_ENABLED=false.",
      };
    }
    if (!config.geminiApiKey) {
      return {
        provider_id: this.id,
        display_name: this.displayName,
        enabled: false,
        experimental: false,
        requires_user_action: false,
        status: "disabled",
        message: "Missing GEMINI_API_KEY.",
      };
    }
    // Cache model existence check for 5 minutes so health polling doesn't spam Google APIs.
    const now = Date.now();
    if (now - this.modelCache.checkedAt > 5 * 60_000) {
      try {
        const base = config.geminiImageBaseUrl.replace(/\/+$/, "");
        const controller = new AbortController();
        const timer = setTimeout(() => controller.abort(), 5000);
        const res = await fetch(
          `${base}/models/${encodeURIComponent(config.geminiImageModel)}?key=${encodeURIComponent(config.geminiApiKey)}`,
          { method: "GET", signal: controller.signal }
        ).finally(() => clearTimeout(timer));
        if (res.ok) {
          this.modelCache = {
            checkedAt: now,
            ok: true,
            message: `Configured (model: ${config.geminiImageModel}; paid/billed quota required for image generation).`,
          };
        } else {
          this.modelCache = {
            checkedAt: now,
            ok: false,
            message: `Model '${config.geminiImageModel}' unavailable (HTTP ${res.status}). Update GEMINI_IMAGE_MODEL.`,
          };
        }
      } catch (err) {
        this.modelCache = { checkedAt: now, ok: false, message: `Unreachable: ${err.message}` };
      }
    }
    return {
      provider_id: this.id,
      display_name: this.displayName,
      enabled: true,
      experimental: false,
      requires_user_action: false,
      status: this.modelCache.ok ? "healthy" : "degraded",
      message: this.modelCache.message,
    };
  }

  async generate({ prompt, width = 1024, height = 1024, count = 1, signal }) {
    if (!this.isEnabled()) {
      throw providerError(
        "Gemini Image API is not configured (set GEMINI_API_KEY).",
        "PROVIDER_DISABLED",
        false
      );
    }
    const base = config.geminiImageBaseUrl.replace(/\/+$/, "");
    const model = config.geminiImageModel;
    const n = Math.max(1, Math.min(4, Math.round(Number(count) || 1)));
    const results = [];

    for (let i = 0; i < n; i++) {
      const endpoint = `${base}/models/${encodeURIComponent(model)}:generateContent?key=${encodeURIComponent(config.geminiApiKey)}`;
      const res = await fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        signal,
        body: JSON.stringify({
          contents: [{ parts: [{ text: `${prompt.trim()} (aspect target ${width}x${height})` }] }],
          generationConfig: { responseModalities: ["IMAGE", "TEXT"] },
        }),
      });
      if (!res.ok) {
        const errBody = await res.text().catch(() => "");
        const authFail = res.status === 401 || res.status === 403;
        const quotaFail = res.status === 429 && /quota|billing|exceeded/i.test(errBody);
        const notFound = res.status === 404;
        const code = authFail ? "AUTH_ERROR" : quotaFail ? "QUOTA_EXHAUSTED" : notFound ? "MODEL_NOT_FOUND" : "UPSTREAM_ERROR";
        const msg = quotaFail
          ? `Gemini image quota exceeded for '${model}'. Enable billing in Google AI Studio or use Pollinations / Cloudflare.`
          : `Gemini API HTTP ${res.status}: ${errBody.slice(0, 220)}`;
        throw providerError(msg, code, !authFail && !quotaFail && !notFound && (res.status === 429 || res.status >= 500));
      }
      const json = await res.json();
      const parts = json?.candidates?.[0]?.content?.parts || [];
      const inline = parts.find((p) => p?.inlineData?.data || p?.inline_data?.data);
      const b64 = inline?.inlineData?.data || inline?.inline_data?.data;
      if (!b64) {
        throw providerError(
          "Gemini API did not return image bytes for this prompt.",
          "NO_IMAGE_RETURNED",
          false
        );
      }
      const bytes = Buffer.from(b64, "base64");
      const checked = validateImageBuffer(bytes, `gemini_${Date.now()}_${i}.png`);
      results.push({
        bytes,
        filename: checked.filename,
        width: Number(width) || 1024,
        height: Number(height) || 1024,
        meta: { model },
      });
    }
    return results;
  }
}
