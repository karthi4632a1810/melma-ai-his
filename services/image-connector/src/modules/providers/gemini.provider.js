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
    return {
      provider_id: this.id,
      display_name: this.displayName,
      enabled: true,
      experimental: false,
      requires_user_action: false,
      status: "healthy",
      message: `Configured (model: ${config.geminiImageModel}).`,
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
        throw providerError(
          `Gemini API HTTP ${res.status}: ${errBody.slice(0, 220)}`,
          authFail ? "AUTH_ERROR" : "UPSTREAM_ERROR",
          res.status === 429 || res.status >= 500
        );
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
