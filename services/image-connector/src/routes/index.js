import { requireAuth, requireRole, requireInternalWorkerKey } from "../middleware/auth.middleware.js";
import * as ctrl from "../modules/image-generation/image.controller.js";

export async function registerImageRoutes(app) {
  // Public liveness / readiness (internal or nginx /health check).
  app.get("/health", async () => ({
    status: "ok",
    service: "melma-image-connector",
    timestamp: new Date().toISOString(),
  }));

  // Image generation & job lifecycle (all authenticated Melma AI staff).
  app.post("/api/images/generate", { preHandler: [requireAuth] }, ctrl.handleGenerateImage);
  app.get("/api/images/history", { preHandler: [requireAuth] }, ctrl.handleHistory);
  app.get("/api/images/:imageId", { preHandler: [requireAuth] }, ctrl.handleGetImage);
  app.get("/api/images/jobs/:jobId", { preHandler: [requireAuth] }, ctrl.handleGetJob);
  app.get("/api/images/jobs/:jobId/events", { preHandler: [requireAuth] }, ctrl.handleJobEventsSse);
  app.post("/api/images/jobs/:jobId/cancel", { preHandler: [requireAuth] }, ctrl.handleCancelJob);
  app.post("/api/images/jobs/:jobId/import", { preHandler: [requireAuth] }, ctrl.handleImportJobImage);

  // Provider listing & health status.
  app.get("/api/providers", { preHandler: [requireAuth] }, ctrl.handleListProviders);
  app.get("/api/providers/status", { preHandler: [requireAuth] }, ctrl.handleProviderStatus);

  // Google Flow browser connector controls (strictly admin RBAC for connect/disconnect).
  app.get("/api/browser/flow/status", { preHandler: [requireAuth] }, ctrl.handleFlowStatus);
  app.post(
    "/api/browser/flow/connect",
    { preHandler: [requireAuth, requireRole(["admin"])] },
    ctrl.handleFlowConnect
  );
  app.post(
    "/api/browser/flow/disconnect",
    { preHandler: [requireAuth, requireRole(["admin"])] },
    ctrl.handleFlowDisconnect
  );

  // Internal worker callbacks (never routed through nginx publicly).
  app.post(
    "/internal/flow/jobs/:jobId/complete",
    { preHandler: [requireInternalWorkerKey] },
    ctrl.handleInternalFlowComplete
  );
  app.post(
    "/internal/flow/status",
    { preHandler: [requireInternalWorkerKey] },
    ctrl.handleInternalFlowStatusPush
  );
}
