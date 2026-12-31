import fs from "node:fs/promises";
import { config } from "../../config/env.js";
import { validateImageBuffer } from "../storage/image.storage.js";

/**
 * Captures a user-initiated download inside Google Flow, strictly validates image bytes
 * (PNG/JPEG/WebP/GIF only, size limit, filename sanitization), and notifies image-connector.
 */
export function attachDownloadListener({ page, getActiveJobId, onImageReady, onError }) {
  const handler = async (download) => {
    const jobId = getActiveJobId();
    if (!jobId) {
      // Ignore unrelated downloads when no Flow generation job is active.
      return;
    }
    try {
      const suggested = download.suggestedFilename() || `flow_${jobId.slice(0, 8)}.png`;
      const tempPath = await download.path();
      if (!tempPath) {
        throw new Error("Download path unavailable.");
      }
      const stat = await fs.stat(tempPath);
      if (stat.size > config.maxImageBytes) {
        throw new Error(`Downloaded image exceeds ${Math.round(config.maxImageBytes / (1024 * 1024))} MB limit.`);
      }
      const bytes = await fs.readFile(tempPath);
      // Reject non-image downloads (HTML/SVG/ZIP/etc.) before forwarding.
      const validated = validateImageBuffer(bytes, suggested);
      await onImageReady({
        jobId,
        bytes,
        filename: validated.filename,
        mime: validated.mime,
      });
    } catch (err) {
      if (typeof onError === "function") {
        onError(jobId, err);
      }
    }
  };
  page.on("download", handler);
  return () => page.off("download", handler);
}
