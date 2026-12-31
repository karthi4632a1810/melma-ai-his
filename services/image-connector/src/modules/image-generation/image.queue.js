import { Queue, Worker, UnrecoverableError } from "bullmq";
import { config } from "../../config/env.js";
import { createRedisClient } from "../../config/redis.js";

const QUEUE_NAME = "image-generation";

let queueInstance = null;
let workerInstance = null;
const abortControllers = new Map();

export function getImageQueue() {
  if (!queueInstance) {
    queueInstance = new Queue(QUEUE_NAME, {
      connection: createRedisClient("queue"),
      prefix: config.queuePrefix,
      defaultJobOptions: {
        attempts: 2,
        backoff: { type: "exponential", delay: 2000 },
        removeOnComplete: { age: 3600, count: 500 },
        removeOnFail: { age: 86400, count: 500 },
      },
    });
  }
  return queueInstance;
}

export function registerAbortController(jobId, controller) {
  abortControllers.set(jobId, controller);
}

export function clearAbortController(jobId) {
  abortControllers.delete(jobId);
}

export function abortRunningJob(jobId) {
  const ctrl = abortControllers.get(jobId);
  if (ctrl) {
    ctrl.abort();
    abortControllers.delete(jobId);
    return true;
  }
  return false;
}

export function startImageWorker(processor) {
  if (workerInstance) return workerInstance;
  workerInstance = new Worker(
    QUEUE_NAME,
    async (bullJob) => {
      const { jobId } = bullJob.data;
      try {
        await processor(jobId, bullJob.attemptsMade + 1);
      } catch (err) {
        // Never retry authentication, disabled-provider, cancellation, or validation errors indefinitely.
        if (err && err.retryable === false) {
          throw new UnrecoverableError(err.message || "Non-retryable image generation error.");
        }
        throw err;
      }
    },
    {
      connection: createRedisClient("worker"),
      prefix: config.queuePrefix,
      concurrency: 2,
    }
  );
  workerInstance.on("error", (err) => {
    console.error("[image-queue] worker error:", err.message);
  });
  return workerInstance;
}

export async function closeQueue() {
  if (workerInstance) {
    await workerInstance.close().catch(() => {});
    workerInstance = null;
  }
  if (queueInstance) {
    await queueInstance.close().catch(() => {});
    queueInstance = null;
  }
}
