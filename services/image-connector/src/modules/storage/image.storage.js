import crypto from "node:crypto";
import fs from "node:fs/promises";
import path from "node:path";
import { S3Client, PutObjectCommand, GetObjectCommand, DeleteObjectCommand } from "@aws-sdk/client-s3";
import { config } from "../../config/env.js";

const ALLOWED_MIME_EXT = {
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/webp": "webp",
  "image/gif": "gif",
};

/**
 * Sniffs actual binary magic bytes to validate safe raster images only.
 * Rejects SVG, HTML, scripts, executables, and spoofed Content-Type headers.
 */
export function detectImageMime(bytes) {
  if (!Buffer.isBuffer(bytes) || bytes.length < 12) return null;
  // PNG: 89 50 4E 47 0D 0A 1A 0A
  if (
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47 &&
    bytes[4] === 0x0d &&
    bytes[5] === 0x0a &&
    bytes[6] === 0x1a &&
    bytes[7] === 0x0a
  ) {
    return "image/png";
  }
  // JPEG: FF D8 FF
  if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return "image/jpeg";
  }
  // GIF: GIF87a / GIF89a
  const ascii6 = bytes.subarray(0, 6).toString("ascii");
  if (ascii6 === "GIF87a" || ascii6 === "GIF89a") {
    return "image/gif";
  }
  // WebP: RIFF....WEBP
  if (
    bytes.subarray(0, 4).toString("ascii") === "RIFF" &&
    bytes.subarray(8, 12).toString("ascii") === "WEBP"
  ) {
    return "image/webp";
  }
  return null;
}

export function sanitizeFilename(rawName, fallbackExt = "png") {
  const base = path.basename(String(rawName || "image")).replace(/[^a-zA-Z0-9._-]+/g, "_");
  const stripped = base.replace(/^\.+/, "").replace(/\.{2,}/g, ".").slice(0, 80);
  if (!stripped) return `generated.${fallbackExt}`;
  const hasAllowedExt = /\.(png|jpg|jpeg|webp|gif)$/i.test(stripped);
  return hasAllowedExt ? stripped : `${stripped}.${fallbackExt}`;
}

export function validateImageBuffer(bytes, rawName = "generated.png", maxBytes = config.maxImageBytes) {
  if (!Buffer.isBuffer(bytes) || bytes.length === 0) {
    const err = new Error("Image payload is empty.");
    err.code = "INVALID_IMAGE";
    throw err;
  }
  if (bytes.length > maxBytes) {
    const err = new Error(`Image exceeds maximum allowed size (${Math.round(maxBytes / (1024 * 1024))} MB).`);
    err.code = "IMAGE_TOO_LARGE";
    throw err;
  }
  const mime = detectImageMime(bytes);
  if (!mime || !ALLOWED_MIME_EXT[mime]) {
    const err = new Error("Invalid or unsupported image format. Only PNG, JPEG, WebP, and GIF images are allowed.");
    err.code = "INVALID_IMAGE";
    throw err;
  }
  const ext = ALLOWED_MIME_EXT[mime];
  const filename = sanitizeFilename(rawName, ext);
  const sha256 = crypto.createHash("sha256").update(bytes).digest("hex");
  return { mime, ext, filename, sizeBytes: bytes.length, sha256 };
}

class ImageStorage {
  constructor() {
    this.driver = config.storageDriver;
    this.localRoot = config.storageLocalDir;
    this.s3 = null;
    if (this.driver === "r2") {
      if (!config.r2Endpoint || !config.r2Bucket || !config.r2AccessKeyId || !config.r2SecretAccessKey) {
        console.warn("[image-storage] R2 credentials incomplete; falling back to local storage.");
        this.driver = "local";
      } else {
        this.s3 = new S3Client({
          region: config.r2Region,
          endpoint: config.r2Endpoint,
          forcePathStyle: true,
          credentials: {
            accessKeyId: config.r2AccessKeyId,
            secretAccessKey: config.r2SecretAccessKey,
          },
        });
      }
    }
  }

  resolveSafeLocalPath(storageKey) {
    const cleaned = String(storageKey || "").replace(/^\/+/, "");
    if (!cleaned || cleaned.includes("..") || cleaned.includes("\0")) {
      throw new Error("Invalid storage key.");
    }
    const resolved = path.resolve(this.localRoot, cleaned);
    if (!resolved.startsWith(this.localRoot + path.sep)) {
      throw new Error("Path traversal blocked.");
    }
    return resolved;
  }

  async ensureReady() {
    if (this.driver === "local") {
      await fs.mkdir(this.localRoot, { recursive: true });
    }
  }

  async saveImage({ userId, providerId, bytes, originalName }) {
    const validated = validateImageBuffer(bytes, originalName);
    const id = crypto.randomUUID();
    const safeProvider = String(providerId || "img").replace(/[^a-z0-9_-]/gi, "").slice(0, 24) || "img";
    const safeUser = String(userId || "anon").replace(/[^a-z0-9_-]/gi, "").slice(0, 48) || "anon";
    const storageKey = `${safeUser}/${safeProvider}/${Date.now()}-${id}.${validated.ext}`;

    if (this.driver === "r2" && this.s3) {
      await this.s3.send(
        new PutObjectCommand({
          Bucket: config.r2Bucket,
          Key: storageKey,
          Body: bytes,
          ContentType: validated.mime,
          CacheControl: "private, max-age=86400",
        })
      );
    } else {
      const target = this.resolveSafeLocalPath(storageKey);
      await fs.mkdir(path.dirname(target), { recursive: true });
      await fs.writeFile(target, bytes, { mode: 0o600 });
    }

    return {
      storageDriver: this.driver,
      storageKey,
      ...validated,
    };
  }

  async readImage(storageDriver, storageKey) {
    if (storageDriver === "r2" && this.s3) {
      const res = await this.s3.send(
        new GetObjectCommand({
          Bucket: config.r2Bucket,
          Key: storageKey,
        })
      );
      const chunks = [];
      for await (const chunk of res.Body) {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
      }
      return Buffer.concat(chunks);
    }
    const target = this.resolveSafeLocalPath(storageKey);
    return fs.readFile(target);
  }

  async deleteImage(storageDriver, storageKey) {
    try {
      if (storageDriver === "r2" && this.s3) {
        await this.s3.send(new DeleteObjectCommand({ Bucket: config.r2Bucket, Key: storageKey }));
      } else {
        const target = this.resolveSafeLocalPath(storageKey);
        await fs.unlink(target);
      }
    } catch {
      // ignore missing file cleanup
    }
  }
}

export const imageStorage = new ImageStorage();
