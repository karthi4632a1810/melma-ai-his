import Fastify from "fastify";
import multipart from "@fastify/multipart";
import { config, validateApiConfig } from "./config/env.js";
import { pool, runMigrations } from "./config/db.js";
import { imageStorage } from "./modules/storage/image.storage.js";
import { startImageWorker, closeQueue } from "./modules/image-generation/image.queue.js";
import { processQueuedJob } from "./modules/image-generation/image.service.js";
import { registerImageRoutes } from "./routes/index.js";

validateApiConfig();

const app = Fastify({
  logger: {
    level: process.env.LOG_LEVEL || "info",
    redact: ["req.headers.authorization", "req.headers.cookie", "req.headers['x-internal-service-key']"],
  },
  bodyLimit: 25 * 1024 * 1024,
});

await app.register(multipart, {
  limits: {
    fileSize: config.maxImageBytes,
    files: 1,
  },
});

app.addHook("onSend", async (_req, reply, payload) => {
  reply.header("X-Content-Type-Options", "nosniff");
  return payload;
});

await runMigrations();
await imageStorage.ensureReady();
await registerImageRoutes(app);
startImageWorker(processQueuedJob);

const shutdown = async () => {
  app.log.info("shutting down image-connector");
  await closeQueue();
  await app.close();
  await pool.end().catch(() => {});
  process.exit(0);
};
process.on("SIGINT", shutdown);
process.on("SIGTERM", shutdown);

await app.listen({ host: config.host, port: config.port });
app.log.info(
  {
    port: config.port,
    storageDriver: imageStorage.driver,
    pollinationsEnabled: config.pollinationsEnabled,
    geminiEnabled: Boolean(config.geminiEnabled && config.geminiApiKey),
    flowEnabled: config.flowEnabled,
  },
  "melma-image-connector listening"
);
