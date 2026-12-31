import Fastify from "fastify";
import { config } from "./config/env.js";
import { requireInternalWorkerKey } from "./middleware/auth.middleware.js";
import { FlowConnector } from "./modules/browser-connector/flow.connector.js";

const connector = new FlowConnector();
const app = Fastify({
  logger: {
    level: process.env.LOG_LEVEL || "info",
    redact: ["req.headers['x-internal-service-key']"],
  },
  bodyLimit: 25 * 1024 * 1024,
});

app.get("/health", async () => ({
  status: "ok",
  service: "melma-flow-browser-worker",
  browser_status: connector.manager.session.status,
}));

app.get("/internal/flow/status", { preHandler: [requireInternalWorkerKey] }, async () => {
  return connector.getStatus();
});

app.post("/internal/flow/connect", { preHandler: [requireInternalWorkerKey] }, async (req, reply) => {
  try {
    return await connector.connect({ userId: req.body?.user_id || null });
  } catch (err) {
    return reply.code(500).send({ error: err.message, code: err.code || "FLOW_CONNECT_FAILED" });
  }
});

app.post("/internal/flow/disconnect", { preHandler: [requireInternalWorkerKey] }, async (req, reply) => {
  try {
    return await connector.disconnect({ clearProfile: Boolean(req.body?.clear_profile) });
  } catch (err) {
    return reply.code(500).send({ error: err.message, code: err.code || "FLOW_DISCONNECT_FAILED" });
  }
});

app.post("/internal/flow/jobs/prepare", { preHandler: [requireInternalWorkerKey] }, async (req, reply) => {
  try {
    const { job_id: jobId, prompt, user_id: userId } = req.body || {};
    if (!jobId) return reply.code(400).send({ error: "job_id is required.", code: "INVALID_REQUEST" });
    return await connector.prepareJob({ jobId, prompt, userId });
  } catch (err) {
    const code = err.code || "FLOW_PREPARE_FAILED";
    const status = code === "AUTH_REQUIRED" || code === "SESSION_EXPIRED" ? 401 : code === "FLOW_BUSY" ? 409 : 500;
    return reply.code(status).send({ error: err.message, code });
  }
});

app.post("/internal/flow/jobs/:jobId/cancel", { preHandler: [requireInternalWorkerKey] }, async (req) => {
  return connector.cancelJob(req.params.jobId);
});

const shutdown = async () => {
  await connector.disconnect({ clearProfile: false }).catch(() => {});
  await app.close().catch(() => {});
  process.exit(0);
};
process.on("SIGINT", shutdown);
process.on("SIGTERM", shutdown);

await app.listen({ host: config.flowWorkerHost, port: config.flowWorkerPort });
app.log.info({ port: config.flowWorkerPort, headless: config.flowHeadless }, "flow-browser-worker listening");
