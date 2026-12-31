import crypto from "node:crypto";
import { config } from "./env.js";

function deriveKey(rawSecret) {
  const secret = String(rawSecret || config.encryptionKey || config.jwtSecret || "");
  if (secret.length < 16) {
    throw new Error("CONNECTOR_ENCRYPTION_KEY (or JWT_SECRET) must be at least 16 characters.");
  }
  return crypto.createHash("sha256").update(`melma-image-connector:${secret}`).digest();
}

export function encryptSecret(plaintext, secretOverride) {
  const key = deriveKey(secretOverride);
  const iv = crypto.randomBytes(12);
  const cipher = crypto.createCipheriv("aes-256-gcm", key, iv);
  const data = Buffer.isBuffer(plaintext) ? plaintext : Buffer.from(String(plaintext), "utf8");
  const encrypted = Buffer.concat([cipher.update(data), cipher.final()]);
  const tag = cipher.getAuthTag();
  return `v1:${iv.toString("base64url")}:${tag.toString("base64url")}:${encrypted.toString("base64url")}`;
}

export function decryptSecret(encoded, secretOverride) {
  if (!encoded || typeof encoded !== "string") return null;
  const parts = encoded.split(":");
  if (parts.length !== 4 || parts[0] !== "v1") {
    throw new Error("Unsupported encrypted secret format.");
  }
  const key = deriveKey(secretOverride);
  const iv = Buffer.from(parts[1], "base64url");
  const tag = Buffer.from(parts[2], "base64url");
  const ciphertext = Buffer.from(parts[3], "base64url");
  const decipher = crypto.createDecipheriv("aes-256-gcm", key, iv);
  decipher.setAuthTag(tag);
  return Buffer.concat([decipher.update(ciphertext), decipher.final()]).toString("utf8");
}

export function constantTimeEqual(a, b) {
  const bufA = Buffer.from(String(a || ""), "utf8");
  const bufB = Buffer.from(String(b || ""), "utf8");
  if (bufA.length === 0 || bufA.length !== bufB.length) return false;
  return crypto.timingSafeEqual(bufA, bufB);
}
