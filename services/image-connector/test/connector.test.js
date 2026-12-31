import test from "node:test";
import assert from "node:assert/strict";
import crypto from "node:crypto";
import { detectImageMime, sanitizeFilename, validateImageBuffer } from "../src/modules/storage/image.storage.js";
import { encryptSecret, decryptSecret, constantTimeEqual } from "../src/config/crypto.js";
import { verifyHs256Jwt } from "../src/middleware/auth.middleware.js";
import { isAllowedFlowUrl } from "../src/modules/browser-connector/browser.session.js";

test("detectImageMime validates magic bytes and rejects SVG/HTML/executables", () => {
  const png = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0, 0, 0, 0]);
  const jpg = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0, 0x10, 0x4a, 0x46, 0x49, 0x46, 0, 1]);
  const webp = Buffer.from("RIFF\x24\x00\x00\x00WEBPVP8 ", "binary");
  const gif = Buffer.from("GIF89a\x01\x00\x01\x00\x00\x00", "binary");

  assert.equal(detectImageMime(png), "image/png");
  assert.equal(detectImageMime(jpg), "image/jpeg");
  assert.equal(detectImageMime(webp), "image/webp");
  assert.equal(detectImageMime(gif), "image/gif");
  assert.equal(detectImageMime(Buffer.from("<svg xmlns='http://www.w3.org/2000/svg'></svg>")), null);
  assert.equal(detectImageMime(Buffer.from("<html><body>bad</body></html>")), null);
  assert.equal(detectImageMime(Buffer.from("MZ\x90\x00\x03\x00\x00\x00\x04\x00\x00\x00")), null);
  assert.throws(() => validateImageBuffer(Buffer.from("<svg></svg>"), "evil.svg"));
  assert.equal(sanitizeFilename("../../etc/passwd.png"), "passwd.png");
});

test("AES-256-GCM encryption helper round-trips secrets safely", () => {
  const key = "test-encryption-secret-32-chars-minimum!";
  const enc = encryptSecret("super-sensitive-api-key", key);
  assert.ok(enc.startsWith("v1:"));
  assert.ok(!enc.includes("super-sensitive"));
  assert.equal(decryptSecret(enc, key), "super-sensitive-api-key");
  assert.throws(() => decryptSecret(enc, "wrong-secret-key-32-chars-minimum!"));
  assert.equal(constantTimeEqual("abc", "abc"), true);
  assert.equal(constantTimeEqual("abc", "abd"), false);
});

test("HS256 JWT verification matches Melma AI backend token format", () => {
  const secret = "unit-test-jwt-secret-must-be-32-chars-long";
  const b64u = (b) => b.toString("base64").replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  const now = Math.floor(Date.now() / 1000);
  const h = b64u(Buffer.from(JSON.stringify({ alg: "HS256", typ: "JWT" })));
  const p = b64u(Buffer.from(JSON.stringify({ sub: "user-1", role: "admin", exp: now + 60 })));
  const sig = b64u(crypto.createHmac("sha256", secret).update(`${h}.${p}`).digest());
  const valid = verifyHs256Jwt(`${h}.${p}.${sig}`, secret);
  assert.equal(valid.sub, "user-1");
  assert.equal(valid.role, "admin");
  assert.equal(verifyHs256Jwt(`${h}.${p}.bad`, secret), null);

  const expiredP = b64u(Buffer.from(JSON.stringify({ sub: "user-1", role: "admin", exp: now - 10 })));
  const expiredSig = b64u(crypto.createHmac("sha256", secret).update(`${h}.${expiredP}`).digest());
  assert.equal(verifyHs256Jwt(`${h}.${expiredP}.${expiredSig}`, secret), null);
});

test("Flow host allowlist blocks arbitrary URL navigation and non-HTTPS schemes", () => {
  assert.equal(isAllowedFlowUrl("https://labs.google/fx/tools/flow"), true);
  assert.equal(isAllowedFlowUrl("https://accounts.google.com/signin"), true);
  assert.equal(isAllowedFlowUrl("http://labs.google/fx/tools/flow"), false);
  assert.equal(isAllowedFlowUrl("https://evil.example.com/phish"), false);
  assert.equal(isAllowedFlowUrl("http://169.254.169.254/latest/meta-data"), false);
  assert.equal(isAllowedFlowUrl("file:///etc/passwd"), false);
});
