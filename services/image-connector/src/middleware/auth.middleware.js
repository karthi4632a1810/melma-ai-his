import crypto from "node:crypto";
import { config } from "../config/env.js";
import { constantTimeEqual } from "../config/crypto.js";
import { writeAuditLog } from "../config/db.js";

export const SESSION_COOKIE = "aph_session";
export const CSRF_COOKIE = "aph_csrf";

function parseCookies(cookieHeader) {
  const out = {};
  if (!cookieHeader) return out;
  for (const part of String(cookieHeader).split(";")) {
    const idx = part.indexOf("=");
    if (idx === -1) continue;
    const k = part.slice(0, idx).trim();
    const v = part.slice(idx + 1).trim();
    if (k) out[k] = decodeURIComponent(v);
  }
  return out;
}

function base64UrlDecode(str) {
  const normalized = str.replace(/-/g, "+").replace(/_/g, "/");
  const pad = normalized.length % 4 === 0 ? "" : "=".repeat(4 - (normalized.length % 4));
  return Buffer.from(normalized + pad, "base64");
}

function base64UrlEncode(buf) {
  return buf.toString("base64").replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

/**
 * Verifies HS256 JWT tokens issued by the existing Melma AI Rust backend (zero new login needed).
 */
export function verifyHs256Jwt(token, secret = config.jwtSecret) {
  if (!token || typeof token !== "string" || !secret) return null;
  const parts = token.split(".");
  if (parts.length !== 3) return null;
  const [hB64, pB64, sB64] = parts;
  let header;
  let payload;
  try {
    header = JSON.parse(base64UrlDecode(hB64).toString("utf8"));
    payload = JSON.parse(base64UrlDecode(pB64).toString("utf8"));
  } catch {
    return null;
  }
  if (!header || header.alg !== "HS256") return null;
  const expected = base64UrlEncode(
    crypto.createHmac("sha256", secret).update(`${hB64}.${pB64}`).digest()
  );
  if (!constantTimeEqual(expected, sB64)) return null;
  const nowSec = Math.floor(Date.now() / 1000);
  if (typeof payload.exp !== "number" || payload.exp <= nowSec) return null;
  if (!payload.sub || !payload.role) return null;
  return payload;
}

function envelopeError(reply, status, code, message) {
  return reply.code(status).send({
    success: false,
    data: null,
    error: { code, message },
    meta: {
      request_id: crypto.randomUUID(),
      timestamp: new Date().toISOString(),
    },
  });
}

export function envelopeOk(data, metaExtra = {}) {
  return {
    success: true,
    data,
    error: null,
    meta: {
      request_id: crypto.randomUUID(),
      timestamp: new Date().toISOString(),
      ...metaExtra,
    },
  };
}

export function getClientIp(req) {
  const fwd = req.headers["x-forwarded-for"];
  if (typeof fwd === "string" && fwd.trim()) {
    return fwd.split(",")[0].trim().slice(0, 64);
  }
  return String(req.ip || "").slice(0, 64) || null;
}

export async function requireAuth(req, reply) {
  const authHeader = String(req.headers.authorization || "");
  const hasBearer = authHeader.startsWith("Bearer ");
  const cookies = parseCookies(req.headers.cookie);

  // Trusted internal backend -> image-connector call (e.g. Melma AI tool handler).
  const internalHdr = req.headers["x-internal-service-key"];
  if (
    internalHdr &&
    config.internalKey &&
    constantTimeEqual(String(internalHdr), config.internalKey)
  ) {
    const uid = String(req.headers["x-user-id"] || "").trim();
    const role = String(req.headers["x-user-role"] || "staff").trim().toLowerCase();
    if (!uid) {
      return envelopeError(reply, 401, "UNAUTHORIZED", "Missing internal x-user-id header.");
    }
    req.user = {
      id: uid,
      username: String(req.headers["x-username"] || "service"),
      full_name: String(req.headers["x-user-name"] || "Melma User"),
      role,
      internal: true,
    };
    return;
  }

  let token = null;
  let viaCookie = false;
  if (hasBearer) {
    token = authHeader.slice("Bearer ".length).trim();
  } else if (cookies[SESSION_COOKIE]) {
    token = cookies[SESSION_COOKIE];
    viaCookie = true;
  }

  if (!token) {
    return envelopeError(reply, 401, "UNAUTHORIZED", "Authentication required.");
  }

  const claims = verifyHs256Jwt(token);
  if (!claims) {
    return envelopeError(reply, 401, "INVALID_SESSION", "Session expired or invalid.");
  }

  // Enforce double-submit CSRF on mutating requests authenticated via HttpOnly session cookie.
  const isMutating = ["POST", "PUT", "PATCH", "DELETE"].includes(req.method.toUpperCase());
  if (viaCookie && isMutating) {
    const csrfCookie = cookies[CSRF_COOKIE] || "";
    const csrfHeader = String(req.headers["x-csrf-token"] || "").trim();
    if (!csrfCookie || !csrfHeader || !constantTimeEqual(csrfCookie, csrfHeader)) {
      await writeAuditLog({
        userId: claims.sub,
        userRole: claims.role,
        action: "csrf.rejected",
        resourceType: "http_request",
        resourceId: req.url,
        outcome: "denied",
        ipAddress: getClientIp(req),
      });
      return envelopeError(reply, 403, "CSRF_FAILED", "Missing or invalid CSRF token.");
    }
  }

  req.user = {
    id: String(claims.sub),
    username: String(claims.username || ""),
    email: String(claims.email || ""),
    full_name: String(claims.full_name || claims.username || ""),
    role: String(claims.role || "staff").toLowerCase(),
    can_view_sensitive_phi: Boolean(claims.can_view_sensitive_phi),
    internal: false,
  };
}

export function requireRole(allowedRoles) {
  const allowed = new Set(allowedRoles.map((r) => r.toLowerCase()));
  return async function roleGuard(req, reply) {
    if (!req.user) {
      return envelopeError(reply, 401, "UNAUTHORIZED", "Authentication required.");
    }
    if (!allowed.has(String(req.user.role || "").toLowerCase())) {
      await writeAuditLog({
        userId: req.user.id,
        userRole: req.user.role,
        action: "rbac.denied",
        resourceType: "endpoint",
        resourceId: `${req.method} ${req.url}`,
        outcome: "denied",
        detail: { required_roles: [...allowed] },
        ipAddress: getClientIp(req),
      });
      return envelopeError(
        reply,
        403,
        "FORBIDDEN",
        `Insufficient permissions. Required role: ${[...allowed].join(" or ")}.`
      );
    }
  };
}

export async function requireInternalWorkerKey(req, reply) {
  const provided = String(req.headers["x-internal-service-key"] || "");
  if (!config.internalKey || !constantTimeEqual(provided, config.internalKey)) {
    return envelopeError(reply, 403, "FORBIDDEN", "Invalid internal service key.");
  }
}

export { envelopeError };
