import fs from "node:fs/promises";
import path from "node:path";
import { config } from "../../config/env.js";
import { BrowserSession, ensureDir, isAllowedFlowUrl } from "./browser.session.js";

/**
 * Manages a single isolated persistent Playwright Chromium context.
 * Security invariants:
 *  - No remote debugging ports exposed.
 *  - No cookie reading/extraction (`context.cookies()` is never called).
 *  - No password collection or anti-bot / CAPTCHA bypasses.
 *  - Strict main-frame HTTPS host allowlist.
 */
export class BrowserManager {
  constructor() {
    this.context = null;
    this.page = null;
    this.session = new BrowserSession();
    this.opening = null;
  }

  isOpen() {
    return Boolean(this.context && !this.context.isClosed?.());
  }

  async open({ userId = null } = {}) {
    if (this.isOpen() && this.page && !this.page.isClosed()) {
      return this.page;
    }
    if (this.opening) {
      return this.opening;
    }

    this.opening = (async () => {
      this.session.update({ status: "starting", ownerUserId: userId, lastError: null });
      const { chromium } = await import("playwright");
      const profileDir = await ensureDir(config.flowProfileDir);
      const downloadDir = await ensureDir(config.flowDownloadDir);

      // Dedicated isolated persistent browser profile; visible window when FLOW_HEADLESS=false
      // so the user signs in manually to their Google account via the authorized browser UI.
      const context = await chromium.launchPersistentContext(profileDir, {
        headless: config.flowHeadless,
        acceptDownloads: true,
        downloadsPath: downloadDir,
        viewport: { width: 1280, height: 820 },
        args: [
          "--disable-dev-shm-usage",
          "--no-first-run",
          "--no-default-browser-check",
          "--disable-gpu-sandbox",
        ],
      });

      // Enforce main-frame navigation allowlist so arbitrary URLs cannot be opened.
      await context.route("**/*", async (route) => {
        const req = route.request();
        if (req.isNavigationRequest() && req.frame() === req.frame()?.page()?.mainFrame()) {
          const url = req.url();
          if (url === "about:blank" || isAllowedFlowUrl(url)) {
            return route.continue();
          }
          return route.abort("blockedbyclient");
        }
        return route.continue();
      });

      const page = context.pages()[0] || (await context.newPage());
      page.setDefaultTimeout(25_000);

      context.on("close", () => {
        this.context = null;
        this.page = null;
        this.session.update({
          status: "disconnected",
          currentOrigin: null,
          activeJobId: null,
        });
      });

      this.context = context;
      this.page = page;
      return page;
    })();

    try {
      return await this.opening;
    } catch (err) {
      this.session.update({ status: "error", lastError: err.message });
      throw err;
    } finally {
      this.opening = null;
    }
  }

  async close({ clearProfile = false } = {}) {
    const ctx = this.context;
    this.context = null;
    this.page = null;
    if (ctx) {
      await ctx.close().catch(() => {});
    }
    let clearedProfile = false;
    if (clearProfile) {
      const target = path.resolve(config.flowProfileDir);
      // Guard against accidental wipe of root/parent folders.
      if (target.length > 8 && target.includes("flow-profile")) {
        await fs.rm(target, { recursive: true, force: true }).catch(() => {});
        await ensureDir(target).catch(() => {});
        clearedProfile = true;
      }
    }
    this.session.update({
      status: "disconnected",
      currentOrigin: null,
      activeJobId: null,
      lastError: null,
      connectedAt: null,
    });
    return { ...this.session.snapshot(), cleared_profile: clearedProfile };
  }
}
