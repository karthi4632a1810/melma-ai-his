import { EventEmitter } from "node:events";

/**
 * Process-local event hub for SSE clients subscribed to job/browser status updates.
 * (Single API instance; Redis pub/sub can fan out cleanly if scaled horizontally.)
 */
class ImageEventBus extends EventEmitter {
  constructor() {
    super();
    this.setMaxListeners(200);
  }

  emitJobUpdate(job) {
    if (!job || !job.id) return;
    this.emit(`job:${job.id}`, job);
    this.emit(`user:${job.user_id}`, { type: "job", job });
  }

  emitBrowserStatus(status) {
    this.emit("browser:status", { type: "browser_status", ...status });
  }
}

export const imageEvents = new ImageEventBus();
