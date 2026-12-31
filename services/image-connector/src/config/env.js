import path from "node:path";

function envStr(key, fallback = "") {
  const val = process.env[key];
  if (val === undefined || val === null) return fallback;
  const trimmed = String(val).trim().replace(/^"(.*)"$/, "$1");
  return trimmed === "" ? fallback : trimmed;
}

function envInt(key, fallback, min = 0, max = Number.MAX_SAFE_INTEGER) {
  const parsed = Number.parseInt(envStr(key, ""), 10);
  if (!Number.isFinite(parsed)) return fallback;
  return Math.max(min, Math.min(max, parsed));
}

function envBool(key, fallback = false) {
  const raw = envStr(key, "").toLowerCase();
  if (["1", "true", "yes", "on"].includes(raw)) return true;
  if (["0", "false", "no", "off"].includes(raw)) return false;
  return fallback;
}

export const config = {
  host: envStr("IMAGE_CONNECTOR_HOST", "0.0.0.0"),
  port: envInt("IMAGE_CONNECTOR_PORT", 8095, 1, 65535),
  databaseUrl: envStr("DATABASE_URL", ""),
  redisUrl: envStr("REDIS_URL", "redis://redis:6379"),
  jwtSecret: envStr("JWT_SECRET", ""),
  internalKey: envStr("IMAGE_CONNECTOR_INTERNAL_KEY", ""),
  encryptionKey: envStr("CONNECTOR_ENCRYPTION_KEY", ""),
  corsAllowedOrigins: envStr("CORS_ALLOWED_ORIGINS", "http://localhost:1022,http://127.0.0.1:1022")
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean),

  // Storage (local or Cloudflare R2 / S3-compatible)
  storageDriver: envStr("IMAGE_STORAGE_DRIVER", "local").toLowerCase() === "r2" ? "r2" : "local",
  storageLocalDir: path.resolve(envStr("IMAGE_STORAGE_LOCAL_DIR", "/data/images")),
  maxImageBytes: envInt("IMAGE_MAX_BYTES", 15 * 1024 * 1024, 65536, 50 * 1024 * 1024),
  r2Endpoint: envStr("R2_ENDPOINT", ""),
  r2Bucket: envStr("R2_BUCKET", ""),
  r2AccessKeyId: envStr("R2_ACCESS_KEY_ID", ""),
  r2SecretAccessKey: envStr("R2_SECRET_ACCESS_KEY", ""),
  r2Region: envStr("R2_REGION", "auto"),

  // Queue & limits
  jobTimeoutMs: envInt("IMAGE_JOB_TIMEOUT_MS", 120_000, 10_000, 600_000),
  flowJobTimeoutMs: envInt("FLOW_JOB_TIMEOUT_MS", 15 * 60_000, 60_000, 60 * 60_000),
  maxUserConcurrentJobs: envInt("IMAGE_MAX_USER_CONCURRENT", 2, 1, 10),
  queuePrefix: envStr("IMAGE_QUEUE_PREFIX", "melma-img"),

  // Providers
  pollinationsEnabled: envBool("POLLINATIONS_ENABLED", true),
  pollinationsBaseUrl: envStr("POLLINATIONS_BASE_URL", "https://image.pollinations.ai"),
  pollinationsModel: envStr("POLLINATIONS_MODEL", "flux"),
  pollinationsApiKey: envStr("POLLINATIONS_API_KEY", ""),

  geminiEnabled: envBool("GEMINI_IMAGE_ENABLED", true),
  geminiApiKey: envStr("GEMINI_API_KEY", ""),
  geminiImageBaseUrl: envStr("GEMINI_IMAGE_BASE_URL", "https://generativelanguage.googleapis.com/v1beta"),
  geminiImageModel: envStr("GEMINI_IMAGE_MODEL", "gemini-2.0-flash-exp-image-generation"),

  // Experimental Google Flow browser worker
  flowEnabled: envBool("FLOW_EXPERIMENTAL_ENABLED", false),
  flowUrl: envStr("FLOW_URL", "https://labs.google/fx/tools/flow"),
  flowWorkerUrl: envStr("FLOW_BROWSER_WORKER_URL", "http://flow-browser-worker:8096"),
  flowWorkerHost: envStr("FLOW_WORKER_HOST", "0.0.0.0"),
  flowWorkerPort: envInt("FLOW_WORKER_PORT", 8096, 1, 65535),
  flowProfileDir: path.resolve(envStr("FLOW_PROFILE_DIR", "/data/flow-profile")),
  flowDownloadDir: path.resolve(envStr("FLOW_DOWNLOAD_DIR", "/data/flow-downloads")),
  flowHeadless: envBool("FLOW_HEADLESS", false),
  flowViewerUrl: envStr("FLOW_VIEWER_URL", ""),
  flowAllowedHosts: envStr(
    "FLOW_ALLOWED_HOSTS",
    "labs.google,flow.google,accounts.google.com,myaccount.google.com,aitestkitchen.withgoogle.com"
  )
    .split(",")
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean),
};

export function validateApiConfig() {
  const issues = [];
  if (!config.databaseUrl) issues.push("DATABASE_URL is required.");
  if (!config.jwtSecret || config.jwtSecret.length < 32) {
    issues.push("JWT_SECRET must be set (32+ characters) to share Melma AI session verification.");
  }
  if (issues.length > 0) {
    throw new Error(`Invalid image-connector configuration: ${issues.join(" ")}`);
  }
}
