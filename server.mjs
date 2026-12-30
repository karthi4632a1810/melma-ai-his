import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PUBLIC_DIR = path.join(__dirname, "public");

// Lightweight .env loader (does not overwrite existing process.env variables).
function loadEnvFile(envPath) {
  if (!fs.existsSync(envPath)) return;
  const content = fs.readFileSync(envPath, "utf8");
  for (const rawLine of content.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const eqIdx = line.indexOf("=");
    if (eqIdx === -1) continue;
    const key = line.slice(0, eqIdx).trim();
    if (!key || Object.prototype.hasOwnProperty.call(process.env, key)) continue;
    let val = line.slice(eqIdx + 1).trim();
    if (
      (val.startsWith('"') && val.endsWith('"')) ||
      (val.startsWith("'") && val.endsWith("'"))
    ) {
      val = val.slice(1, -1);
    }
    process.env[key] = val;
  }
}

loadEnvFile(path.join(__dirname, ".env"));

const PORT = Number(process.env.PORT) || 3000;
const HOST = process.env.HOST || "127.0.0.1";
const PROVIDER_TIMEOUT_MS = Number(process.env.PROVIDER_TIMEOUT_MS) || 30000;
const FIRST_TOKEN_TIMEOUT_MS = Number(process.env.FIRST_TOKEN_TIMEOUT_MS) || 15000;
const SYSTEM_PROMPT =
  process.env.MELMA_SYSTEM_PROMPT ||
  "You are Melma, a helpful, clear, and capable AI assistant. Give direct, well-structured answers. Format code in fenced code blocks with the language specified.";

function normalizeBaseUrl(url, fallback) {
  const cleaned = String(url || fallback || "").trim().replace(/\/+$/, "");
  return cleaned;
}

const FREEAI_ALLOWED_MODELS = new Set([
  "auto/coding:free",
  "auto/chat:free",
  "auto/reasoning:free",
]);

function getProviders() {
  return [
    {
      id: "freeai",
      name: "Free AI",
      role: "Primary",
      baseUrl: normalizeBaseUrl(process.env.FREEAI_BASE_URL, "https://www.freeai.com/api/v1"),
      apiKey: (process.env.FREEAI_API_KEY || "").trim(),
      model: (process.env.FREEAI_MODEL || "auto/coding:free").trim(),
      models: [
        { id: "auto/coding:free", label: "Auto coding" },
        { id: "auto/chat:free", label: "Auto fast chat" },
        { id: "auto/reasoning:free", label: "Auto reasoning" },
      ],
      maxTokens: 4096,
    },
    {
      id: "groq",
      name: "Groq",
      role: "Fallback 1",
      baseUrl: normalizeBaseUrl(process.env.GROQ_BASE_URL, "https://api.groq.com/openai/v1"),
      apiKey: (process.env.GROQ_API_KEY || "").trim(),
      model: (process.env.GROQ_MODEL || "openai/gpt-oss-120b").trim(),
      models: [
        { id: process.env.GROQ_MODEL || "openai/gpt-oss-120b", label: "GPT-OSS 120B" },
      ],
      maxTokens: 4096,
    },
    {
      id: "gemini",
      name: "Gemini",
      role: "Fallback 2",
      baseUrl: normalizeBaseUrl(
        process.env.GEMINI_BASE_URL,
        "https://generativelanguage.googleapis.com/v1beta/openai"
      ),
      apiKey: (process.env.GEMINI_API_KEY || "").trim(),
      model: (process.env.GEMINI_MODEL || "gemini-3.5-flash-lite").trim(),
      models: [
        {
          id: process.env.GEMINI_MODEL || "gemini-3.5-flash-lite",
          label: "Gemini 3.5 Flash-Lite",
        },
      ],
      maxTokens: 4096,
    },
  ];
}

const MIME_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".ico": "image/x-icon",
  ".woff2": "font/woff2",
};

const SECURITY_HEADERS = {
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "strict-origin-when-cross-origin",
  "X-Frame-Options": "DENY",
  "Content-Security-Policy":
    "default-src 'self'; script-src 'self'; style-src 'self' https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com; img-src 'self' data:; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'",
};

function sendJson(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    ...SECURITY_HEADERS,
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
    "Content-Length": Buffer.byteLength(body),
  });
  res.end(body);
}

function writeSse(res, event, data) {
  if (res.writableEnded || res.destroyed) return;
  res.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
}

function readJsonBody(req, maxBytes = 512 * 1024) {
  return new Promise((resolve, reject) => {
    let total = 0;
    const chunks = [];
    req.on("data", (chunk) => {
      total += chunk.length;
      if (total > maxBytes) {
        req.destroy();
        reject(new Error("Request payload is too large."));
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => {
      try {
        const raw = Buffer.concat(chunks).toString("utf8");
        resolve(raw ? JSON.parse(raw) : {});
      } catch {
        reject(new Error("Invalid JSON request body."));
      }
    });
    req.on("error", reject);
  });
}

function sanitizeErrorMessage(status, rawText) {
  let detail = "";
  try {
    const parsed = JSON.parse(rawText);
    if (typeof parsed?.error?.message === "string") {
      detail = parsed.error.message;
    } else if (Array.isArray(parsed) && typeof parsed[0]?.error?.message === "string") {
      detail = parsed[0].error.message;
    } else if (typeof parsed?.message === "string") {
      detail = parsed.message;
    }
  } catch {
    detail = String(rawText || "").slice(0, 140);
  }
  detail = detail.replace(/\s+/g, " ").trim().slice(0, 160);
  if (status === 401 || status === 403) return `Authentication failed (HTTP ${status})`;
  if (status === 429) return "Rate limit reached (HTTP 429)";
  if (status >= 500) return `Provider error (HTTP ${status})`;
  return detail ? `HTTP ${status}: ${detail}` : `HTTP ${status}`;
}

function sanitizeMessages(rawMessages) {
  if (!Array.isArray(rawMessages) || rawMessages.length === 0) {
    throw new Error("Please provide at least one message.");
  }
  const cleaned = [];
  for (const item of rawMessages.slice(-40)) {
    if (!item || typeof item !== "object") continue;
    const role = item.role;
    if (role !== "user" && role !== "assistant") continue;
    const content = typeof item.content === "string" ? item.content.trim() : "";
    if (!content) continue;
    cleaned.push({ role, content: content.slice(0, 32000) });
  }
  if (cleaned.length === 0 || cleaned[cleaned.length - 1].role !== "user") {
    throw new Error("The last message must be from the user.");
  }
  return [{ role: "system", content: SYSTEM_PROMPT }, ...cleaned];
}

function extractTextFromDelta(delta) {
  if (!delta || typeof delta !== "object") return { content: "", reasoning: "" };
  let content = "";
  if (typeof delta.content === "string") {
    content = delta.content;
  } else if (Array.isArray(delta.content)) {
    content = delta.content
      .map((part) => (typeof part === "string" ? part : part?.text || ""))
      .join("");
  }
  let reasoning = "";
  if (typeof delta.reasoning === "string") {
    reasoning = delta.reasoning;
  } else if (typeof delta.reasoning_content === "string") {
    reasoning = delta.reasoning_content;
  }
  return { content, reasoning };
}

function parseSseDataBlock(block) {
  const dataLines = [];
  for (const rawLine of block.split("\n")) {
    const line = rawLine.trimEnd();
    if (!line || line.startsWith(":")) continue;
    if (line.startsWith("data:")) {
      dataLines.push(line.slice(5).trimStart());
    }
  }
  return dataLines.length > 0 ? dataLines.join("\n") : null;
}

async function streamFromProvider({
  provider,
  model,
  messages,
  temperature,
  clientSignal,
  onFirstSignal,
  onReasoning,
  onContent,
}) {
  const controller = new AbortController();
  let timedOutReason = null;

  const onClientAbort = () => controller.abort(new Error("client_aborted"));
  clientSignal.addEventListener("abort", onClientAbort, { once: true });

  let firstTokenTimer = setTimeout(() => {
    timedOutReason = `Timed out waiting for response (${Math.round(FIRST_TOKEN_TIMEOUT_MS / 1000)}s)`;
    controller.abort(new Error(timedOutReason));
  }, FIRST_TOKEN_TIMEOUT_MS);

  let idleTimer = null;
  const resetIdleTimer = () => {
    if (idleTimer) clearTimeout(idleTimer);
    idleTimer = setTimeout(() => {
      timedOutReason = `Stream stalled (${Math.round(PROVIDER_TIMEOUT_MS / 1000)}s)`;
      controller.abort(new Error(timedOutReason));
    }, PROVIDER_TIMEOUT_MS);
  };

  const clearTimers = () => {
    if (firstTokenTimer) {
      clearTimeout(firstTokenTimer);
      firstTokenTimer = null;
    }
    if (idleTimer) {
      clearTimeout(idleTimer);
      idleTimer = null;
    }
  };

  const endpoint = `${provider.baseUrl}/chat/completions`;
  const body = {
    model,
    messages,
    stream: true,
    max_tokens: provider.maxTokens,
  };
  if (typeof temperature === "number" && Number.isFinite(temperature)) {
    body.temperature = Math.min(2, Math.max(0, temperature));
  }

  let gotContent = false;
  let gotReasoning = false;
  let resolvedModel = model;

  try {
    const response = await fetch(endpoint, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${provider.apiKey}`,
        "Content-Type": "application/json",
        Accept: "text/event-stream, application/json",
        "User-Agent": "Melma/1.0",
      },
      body: JSON.stringify(body),
      signal: controller.signal,
    });

    if (!response.ok) {
      const errText = await response.text().catch(() => "");
      throw new Error(sanitizeErrorMessage(response.status, errText));
    }

    const contentType = (response.headers.get("content-type") || "").toLowerCase();

    // Handle providers that reply with JSON instead of SSE.
    if (contentType.includes("application/json")) {
      clearTimers();
      const json = await response.json();
      if (json?.model) resolvedModel = String(json.model);
      const msg = json?.choices?.[0]?.message || {};
      const reasoning = typeof msg.reasoning === "string"
        ? msg.reasoning
        : typeof msg.reasoning_content === "string"
          ? msg.reasoning_content
          : "";
      const content = typeof msg.content === "string" ? msg.content : "";
      if (!content && !reasoning) {
        throw new Error("Provider returned an empty response.");
      }
      onFirstSignal(resolvedModel);
      if (reasoning) {
        gotReasoning = true;
        onReasoning(reasoning);
      }
      if (content) {
        gotContent = true;
        onContent(content);
      }
      if (!gotContent) {
        throw new Error("Provider returned reasoning without a final answer.");
      }
      return { resolvedModel, gotContent, gotReasoning };
    }

    if (!response.body) {
      throw new Error("Provider returned an empty stream.");
    }

    const reader = response.body.getReader();
    const decoder = new TextDecoder("utf-8");
    let buffer = "";
    let signaled = false;

    const markSignaled = () => {
      if (signaled) return;
      signaled = true;
      if (firstTokenTimer) {
        clearTimeout(firstTokenTimer);
        firstTokenTimer = null;
      }
      onFirstSignal(resolvedModel);
    };

    resetIdleTimer();

    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      resetIdleTimer();

      buffer += decoder.decode(value, { stream: true });
      buffer = buffer.replace(/\r\n/g, "\n");

      let sepIdx;
      while ((sepIdx = buffer.indexOf("\n\n")) !== -1) {
        const block = buffer.slice(0, sepIdx);
        buffer = buffer.slice(sepIdx + 2);
        const payload = parseSseDataBlock(block);
        if (!payload) continue;
        if (payload === "[DONE]") {
          if (!gotContent) {
            throw new Error("Provider finished without returning answer text.");
          }
          return { resolvedModel, gotContent, gotReasoning };
        }
        let parsed;
        try {
          parsed = JSON.parse(payload);
        } catch {
          continue;
        }
        if (parsed?.error) {
          throw new Error(sanitizeErrorMessage(500, JSON.stringify(parsed)));
        }
        if (typeof parsed?.model === "string" && parsed.model) {
          resolvedModel = parsed.model;
        }
        const delta = parsed?.choices?.[0]?.delta;
        const { content, reasoning } = extractTextFromDelta(delta);
        if (reasoning) {
          gotReasoning = true;
          markSignaled();
          onReasoning(reasoning);
        }
        if (content) {
          gotContent = true;
          markSignaled();
          onContent(content);
        }
      }
    }

    // Flush any remaining SSE line after EOF.
    const tail = parseSseDataBlock(buffer);
    if (tail && tail !== "[DONE]") {
      try {
        const parsed = JSON.parse(tail);
        if (typeof parsed?.model === "string" && parsed.model) {
          resolvedModel = parsed.model;
        }
        const { content, reasoning } = extractTextFromDelta(parsed?.choices?.[0]?.delta);
        if (reasoning) {
          gotReasoning = true;
          markSignaled();
          onReasoning(reasoning);
        }
        if (content) {
          gotContent = true;
          markSignaled();
          onContent(content);
        }
      } catch {
        // ignore trailing non-JSON fragment
      }
    }

    if (!gotContent) {
      throw new Error("Provider finished without returning answer text.");
    }

    return { resolvedModel, gotContent, gotReasoning };
  } catch (err) {
    if (clientSignal.aborted) {
      const abortErr = new Error("client_aborted");
      abortErr.name = "ClientAbortError";
      throw abortErr;
    }
    const reason = timedOutReason || err?.message || "Connection error";
    const wrapped = new Error(reason);
    wrapped.gotContent = gotContent;
    wrapped.gotReasoning = gotReasoning;
    throw wrapped;
  } finally {
    clearTimers();
    clientSignal.removeEventListener("abort", onClientAbort);
  }
}

async function handleHealthCheck(res) {
  const providers = getProviders();
  const checks = await Promise.all(
    providers.map(async (p) => {
      if (!p.apiKey) {
        return {
          id: p.id,
          name: p.name,
          role: p.role,
          model: p.model,
          configured: false,
          ok: false,
          latencyMs: null,
          error: "API key not configured in .env",
        };
      }
      const start = Date.now();
      const ctrl = new AbortController();
      const timer = setTimeout(() => ctrl.abort(), 7000);
      try {
        const r = await fetch(`${p.baseUrl}/models`, {
          method: "GET",
          headers: {
            Authorization: `Bearer ${p.apiKey}`,
            "User-Agent": "Melma/1.0",
          },
          signal: ctrl.signal,
        });
        const latencyMs = Date.now() - start;
        if (!r.ok) {
          const text = await r.text().catch(() => "");
          return {
            id: p.id,
            name: p.name,
            role: p.role,
            model: p.model,
            configured: true,
            ok: false,
            latencyMs,
            error: sanitizeErrorMessage(r.status, text),
          };
        }
        return {
          id: p.id,
          name: p.name,
          role: p.role,
          model: p.model,
          configured: true,
          ok: true,
          latencyMs,
        };
      } catch (err) {
        return {
          id: p.id,
          name: p.name,
          role: p.role,
          model: p.model,
          configured: true,
          ok: false,
          latencyMs: Date.now() - start,
          error: err?.name === "AbortError" ? "Timed out (7s)" : "Unreachable",
        };
      } finally {
        clearTimeout(timer);
      }
    })
  );

  sendJson(res, 200, { checkedAt: new Date().toISOString(), providers: checks });
}

async function handleChat(req, res) {
  let body;
  try {
    body = await readJsonBody(req);
  } catch (err) {
    sendJson(res, 400, { error: err.message });
    return;
  }

  let messages;
  try {
    messages = sanitizeMessages(body.messages);
  } catch (err) {
    sendJson(res, 400, { error: err.message });
    return;
  }

  const route = typeof body.route === "string" ? body.route : "auto";
  const freeaiModelOverride =
    typeof body.freeaiModel === "string" && FREEAI_ALLOWED_MODELS.has(body.freeaiModel)
      ? body.freeaiModel
      : null;
  const temperature =
    typeof body.temperature === "number" && Number.isFinite(body.temperature)
      ? body.temperature
      : undefined;

  const allProviders = getProviders();
  let queue;
  if (route === "auto") {
    queue = allProviders;
  } else {
    const pinned = allProviders.find((p) => p.id === route);
    if (!pinned) {
      sendJson(res, 400, { error: "Unknown routing mode." });
      return;
    }
    queue = [pinned];
  }

  const configuredQueue = queue.filter((p) => Boolean(p.apiKey));
  if (configuredQueue.length === 0) {
    sendJson(res, 503, { error: "No API keys are configured on the server. Add keys to .env." });
    return;
  }

  res.writeHead(200, {
    ...SECURITY_HEADERS,
    "Content-Type": "text/event-stream; charset=utf-8",
    "Cache-Control": "no-cache, no-transform",
    Connection: "keep-alive",
    "X-Accel-Buffering": "no",
  });

  const clientAbort = new AbortController();
  const handleClose = () => {
    if (!res.writableEnded) {
      clientAbort.abort();
    }
  };
  res.on("close", handleClose);

  const attempts = [];
  let succeeded = false;
  let finalMeta = null;

  try {
    for (let i = 0; i < configuredQueue.length; i++) {
      const provider = configuredQueue[i];
      const model =
        provider.id === "freeai" && freeaiModelOverride ? freeaiModelOverride : provider.model;
      const attemptStart = Date.now();

      writeSse(res, "status", {
        state: i === 0 ? "connecting" : "fallback",
        provider: provider.id,
        providerName: provider.name,
        model,
        attempt: i + 1,
        total: configuredQueue.length,
        previousReason: i > 0 ? attempts[attempts.length - 1]?.reason : null,
      });

      let emittedMeta = false;
      let emittedReasoning = false;
      let emittedContent = false;

      try {
        const result = await streamFromProvider({
          provider,
          model,
          messages,
          temperature,
          clientSignal: clientAbort.signal,
          onFirstSignal(resolvedModel) {
            if (!emittedMeta) {
              emittedMeta = true;
              finalMeta = {
                provider: provider.id,
                providerName: provider.name,
                requestedModel: model,
                model: resolvedModel,
                switchedFrom: i > 0 ? attempts.map((a) => a.name) : [],
                attempts: [...attempts],
              };
              writeSse(res, "meta", finalMeta);
            }
          },
          onReasoning(delta) {
            emittedReasoning = true;
            writeSse(res, "reasoning", { delta });
          },
          onContent(delta) {
            emittedContent = true;
            writeSse(res, "token", { delta });
          },
        });

        const durationMs = Date.now() - attemptStart;
        attempts.push({
          id: provider.id,
          name: provider.name,
          model: result.resolvedModel,
          requestedModel: model,
          status: "ok",
          durationMs,
        });
        finalMeta = {
          ...(finalMeta || {}),
          provider: provider.id,
          providerName: provider.name,
          requestedModel: model,
          model: result.resolvedModel,
          switchedFrom: i > 0 ? attempts.slice(0, -1).map((a) => a.name) : [],
          durationMs,
          attempts,
        };
        succeeded = true;
        break;
      } catch (err) {
        if (err?.name === "ClientAbortError" || clientAbort.signal.aborted) {
          return;
        }
        const durationMs = Date.now() - attemptStart;
        const reason = err?.message || "Provider failed";
        attempts.push({
          id: provider.id,
          name: provider.name,
          model,
          status: "failed",
          reason,
          durationMs,
        });

        // If partial content was already streamed to the user, don't splice another provider onto it.
        if (emittedContent) {
          writeSse(res, "error", {
            message: `${provider.name} stopped mid-response: ${reason}`,
            attempts,
          });
          return;
        }

        // If only reasoning or meta was emitted before failure, reset UI turn before trying fallback.
        if (emittedReasoning || emittedMeta) {
          writeSse(res, "reset", {
            reason,
            failedProvider: provider.name,
          });
        }
      }
    }

    if (succeeded) {
      writeSse(res, "done", finalMeta);
    } else {
      writeSse(res, "error", {
        message: "All configured AI providers failed to respond.",
        attempts,
      });
    }
  } finally {
    res.off("close", handleClose);
    if (!res.writableEnded) {
      res.end();
    }
  }
}

function serveStatic(req, res, pathname) {
  let relPath = pathname === "/" ? "/index.html" : pathname;
  try {
    relPath = decodeURIComponent(relPath);
  } catch {
    sendJson(res, 400, { error: "Malformed URL." });
    return;
  }
  const resolved = path.resolve(PUBLIC_DIR, `.${relPath}`);
  if (!resolved.startsWith(PUBLIC_DIR + path.sep) && resolved !== PUBLIC_DIR) {
    sendJson(res, 403, { error: "Forbidden." });
    return;
  }

  fs.stat(resolved, (err, stat) => {
    if (err || !stat.isFile()) {
      sendJson(res, 404, { error: "Not found." });
      return;
    }
    const ext = path.extname(resolved).toLowerCase();
    const contentType = MIME_TYPES[ext] || "application/octet-stream";
    res.writeHead(200, {
      ...SECURITY_HEADERS,
      "Content-Type": contentType,
      "Cache-Control": ext === ".html" ? "no-cache" : "public, max-age=300",
      "Content-Length": stat.size,
    });
    fs.createReadStream(resolved).pipe(res);
  });
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url || "/", `http://${req.headers.host || "localhost"}`);
  const { pathname } = url;

  if (pathname === "/api/config" && req.method === "GET") {
    const providers = getProviders().map((p) => ({
      id: p.id,
      name: p.name,
      role: p.role,
      model: p.model,
      models: p.models,
      configured: Boolean(p.apiKey),
    }));
    sendJson(res, 200, {
      assistantName: "Melma",
      providers,
    });
    return;
  }

  if (pathname === "/api/health" && req.method === "GET") {
    await handleHealthCheck(res);
    return;
  }

  if (pathname === "/api/chat" && req.method === "POST") {
    await handleChat(req, res);
    return;
  }

  if (pathname.startsWith("/api/")) {
    sendJson(res, 404, { error: "API route not found." });
    return;
  }

  if (req.method === "GET" || req.method === "HEAD") {
    serveStatic(req, res, pathname);
    return;
  }

  sendJson(res, 405, { error: "Method not allowed." });
});

server.listen(PORT, HOST, () => {
  const providers = getProviders();
  const chain = providers
    .map((p) => `${p.name}(${p.apiKey ? "ready" : "missing"}:${p.model})`)
    .join(" -> ");
  console.log(`Melma chat server running at http://${HOST}:${PORT}`);
  console.log(`Failover chain: ${chain}`);
});
