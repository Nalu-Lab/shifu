// CI uses its existing shared browser connector; local macOS acceptance uses offscreen WebKit.
import { createRequire } from "node:module";
import { createServer } from "vite";
import { expect, it } from "vitest";
const connector = process.env.SHIFU_TEST_CONNECTOR;
it.skipIf(!connector)("Past Tasks actual sidebar keeps records read-only and resumes only the exact member", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({ configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error" });
  const page = await browser.newPage();
  try {
    await server.listen();
    await page.addInitScript(() => {
      window.__pastTasksResult = null;
      window.webkit = { messageHandlers: { result: { postMessage: text => { window.__pastTasksResult = text; } } } };
    });
    await page.goto(server.resolvedUrls.local[0] + "tests/past-tasks-offscreen.html");
    await expect.poll(() => page.evaluate(() => window.__pastTasksResult), { timeout: 20000 }).toMatch(/^PASS /);
  } finally { await page.context().close(); await browser.close(); await server.close(); }
}, 30000);
