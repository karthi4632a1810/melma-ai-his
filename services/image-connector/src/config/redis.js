import Redis from "ioredis";
import { config } from "./env.js";

export function createRedisClient(label = "main") {
  const client = new Redis(config.redisUrl, {
    maxRetriesPerRequest: null,
    enableReadyCheck: true,
    lazyConnect: false,
    retryStrategy(times) {
      return Math.min(times * 250, 3000);
    },
  });
  client.on("error", (err) => {
    console.error(`[image-connector] redis(${label}) error:`, err.message);
  });
  return client;
}
