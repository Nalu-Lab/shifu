import { createRequire } from "node:module";
import { createServer } from "vite";
import { expect, it } from "vitest";

const connector = process.env.SHIFU_TEST_CONNECTOR;
it.skipIf(!connector)("inspects local metadata on demand and cancels on dialog dismissal", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({ configFile: false, optimizeDeps: { entries: ["tests/fixtures/inspect-storage.ts"] }, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error" });
  try {
    await server.listen();
    const page = await browser.newPage();
    await page.goto(server.resolvedUrls.local[0] + "tests/fixtures/inspect-storage.html");
    const evidence = await page.evaluate('import("/tests/fixtures/inspect-storage.ts").then(scene => scene.runStorageScene())');
    expect(evidence).toContain("60 storage UI assertions");
    await page.keyboard.press("Escape");
    await page.waitForFunction(() => !document.querySelector(".storage-dialog"));
  } finally { await browser.close(); await server.close(); }
}, 30000);
