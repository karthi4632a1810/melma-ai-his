import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import pg from "pg";
import { config } from "./env.js";

const { Pool } = pg;

export const pool = new Pool({
  connectionString: config.databaseUrl,
  max: 10,
  idleTimeoutMillis: 30_000,
  connectionTimeoutMillis: 10_000,
});

export async function runMigrations() {
  const dir = path.dirname(fileURLToPath(import.meta.url));
  const migPath = path.resolve(dir, "../../migrations/0008_image_generation.sql");
  const sql = await fs.readFile(migPath, "utf8");
  await pool.query(sql);
}

export async function writeAuditLog({
  userId = null,
  userRole = null,
  action,
  resourceType,
  resourceId = null,
  outcome = "success",
  detail = {},
  ipAddress = null,
}) {
  try {
    await pool.query(
      `INSERT INTO image_audit_logs
         (user_id, user_role, action, resource_type, resource_id, outcome, detail_json, ip_address)
       VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb, $8)`,
      [
        userId,
        userRole,
        String(action),
        String(resourceType),
        resourceId ? String(resourceId) : null,
        outcome,
        JSON.stringify(detail || {}),
        ipAddress ? String(ipAddress).slice(0, 64) : null,
      ]
    );
  } catch (err) {
    // Audit write failure should not crash the process, but log cleanly without secrets.
    console.error("[image-connector] audit write failed:", err.message);
  }
}
