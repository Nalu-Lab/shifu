// Run with SHIFU_TEST_CONNECTOR. The fixture exercises the local workspace only.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;
it.skipIf(!connector)("opens the working member of a pinned role from its saved empty layout", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const unusedCrypto = "\0running-role-unused-crypto";
  const server = await createServer({
    configFile: false, cacheDir: process.env.SHIFU_TEST_VITE_CACHE_DIR, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "running-role-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
  try {
    await server.listen();
    const page = await browser.newPage();
    try {
      await page.route("**/role-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
      await page.goto(server.resolvedUrls.local[0] + "role-fixture");
      await page.evaluate(`(async () => {
        const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
        const agent = { name: "codex-pm", kind: "codex", cwd: "/pm", dir_name: "pm", branch: null, title: "Working conversation",
          status: "running", status_since: 1, last_message: null, exited: false };
        const task = { id: "pm", project: "/pm", name: "PM", auto_name: false, created_at: 1, agents: [agent.name] };
        mockIPC(cmd => {
          switch (cmd) {
            case "agents_list": return [agent];
            case "tasks_load": return { current: task.id, tasks: [task] };
            case "layout_load": return JSON.stringify({ grid: { root: { type: "branch", data: [], size: 800 },
              width: 1000, height: 800, orientation: "HORIZONTAL" }, panels: {} });
            case "pm_dir": return "/pm";
            case "language_get": return "en";
            case "ui_chinese": return false;
            case "guide_done_get": return true;
            case "fullscreen_inset": return { fullscreen: false, top: 0 };
            case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
            case "bot_list": case "models_list": case "task_goals_get": return [];
            default: return null;
          }
        }, { shouldMockEvents: true });
        await import("/src/main.ts");
      })()`);
      const role = page.getByLabel("Project Manager", { exact: true });
      await role.locator(".s-running").waitFor({ timeout: 5000 });
      expect(await page.locator(".dv-tab").count()).toBe(0);
      await role.click();
      await page.locator(".dv-active-tab").filter({ hasText: "Working conversation" }).waitFor({ timeout: 5000 });
      expect(await page.locator(".dv-tab").count()).toBe(1);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);
