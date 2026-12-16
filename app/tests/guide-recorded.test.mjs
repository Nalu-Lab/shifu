// Run with SHIFU_TEST_CONNECTOR. The first-run guide lists the folders the person's agent CLIs recorded
// (projectscan.rs `known_folders`): one in Desktop is listed as recorded, marked with the CLI that used it, and is
// checked only after the tap that searches Desktop. The real main.ts in the browser, against a small backend.
// SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;
const shots = process.env.SHIFU_SHOTS;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0guide-recorded-unused-crypto";
  return createServer({
    configFile: false, cacheDir: process.env.SHIFU_TEST_VITE_CACHE_DIR, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "guide-recorded-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const clis = { agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com" }], tmux: "/bin/tmux", shell_read: true };

/** Loads main.ts on a fresh start; `scans.open` answers the first scan, `scans.guarded` the one after the tap. */
async function start(browser, server, scans) {
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1100, height: 760 });
  await page.route("**/guide-recorded-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "guide-recorded-fixture");
  await page.evaluate(`(async () => {
    const scans = ${JSON.stringify(scans)};
    window.__calls = {};
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      switch (cmd) {
        case "agents_list": return [];
        case "tasks_load": return { current: null, tasks: [] };
        case "roles_get": return { shown: [], present: [] };
        case "recent_dirs": return [];
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "bots_dir": return "/h/bots";
        case "projects_scan": return args.protected ? scans.guarded : scans.open;
        case "permissions_get": return "own";
        case "permissions_chosen": return true;
        case "clis_detect": return ${JSON.stringify(clis)};
        case "language_get": return "en";
        case "ui_chinese": return false;
        case "guide_done_get": return false;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "bot_list": case "models_list": case "task_goals_get": case "search_conversations": return [];
        default: return null;
      }
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  return page;
}

const desk = { path: "/Users/me/Desktop/Workspace/shifu", name: "shifu", git: false, modified: 2000, from: "claude", unverified: true };
const docs = { path: "/Users/me/Documents/old-site", name: "old-site", git: false, modified: 1500, from: "codex", unverified: true };
const code = { path: "/Users/me/code/tool", name: "tool", git: true, modified: 1000 };

/** Each listed project: its name, whether it is ticked, and its recorded mark (null when it has none). */
const rows = (guide) => guide.locator(".guide-project").evaluateAll((all) => all.map((row) => ({
  name: row.querySelector(".guide-project-name")?.textContent,
  ticked: row.querySelector("input")?.checked,
  mark: row.querySelector(".guide-recorded")?.textContent ?? null,
})));

it.skipIf(!connector)("lists the CLIs' recorded folders, marks the guarded ones, and checks them only after the tap", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server, {
      open: { projects: [desk, docs, code], protected_left: ["Desktop", "Documents"], partial: false },
      // The tap's scan: Desktop's folder is there (checked), Documents' is gone.
      guarded: { projects: [{ ...desk, unverified: undefined, git: true, modified: 2100 }, code], protected_left: [], partial: false },
    });
    try {
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await expect.poll(() => rows(guide), { timeout: 5000 }).toEqual([
        { name: "shifu", ticked: false, mark: "used in Claude Code" },
        { name: "old-site", ticked: false, mark: "used in Codex" },
        // The checked folder is ticked before a recorded one that may be gone.
        { name: "tool", ticked: true, mark: null },
      ]);
      expect(await page.evaluate("window.__calls.projects_scan")).toEqual([{ protected: false }]);
      if (shots) await guide.locator(".guide-card").screenshot({ path: `${shots}/guide-recorded-before.png` });

      await guide.getByRole("button", { name: "Search Desktop & Documents" }).click();
      await expect.poll(() => rows(guide), { timeout: 5000 }).toEqual([
        // Checked now, and the newest: nothing was touched, so the tick moves to it.
        { name: "shifu", ticked: true, mark: null },
        { name: "tool", ticked: false, mark: null },
      ]);
      expect(await page.evaluate("window.__calls.projects_scan")).toEqual([{ protected: false }, { protected: true }]);
      if (shots) await guide.locator(".guide-card").screenshot({ path: `${shots}/guide-recorded-after.png` });
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("ticks a Desktop workspace when the CLIs' record is all there is, so Start can go", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server, {
      open: { projects: [desk], protected_left: ["Desktop"], partial: false },
      guarded: { projects: [], protected_left: [], partial: false },
    });
    try {
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await expect.poll(() => rows(guide), { timeout: 5000 }).toEqual([{ name: "shifu", ticked: true, mark: "used in Claude Code" }]);
      await expect.poll(() => guide.getByRole("button", { name: "Start" }).isEnabled(), { timeout: 5000 }).toBe(true);
      if (shots) await guide.locator(".guide-card").screenshot({ path: `${shots}/guide-recorded-only-desktop.png` });
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("unticks a recorded folder the search found gone, so Start does not count it", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server, {
      open: { projects: [docs, code], protected_left: ["Documents"], partial: false },
      guarded: { projects: [code], protected_left: [], partial: false },
    });
    try {
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await expect.poll(() => rows(guide), { timeout: 5000 }).toHaveLength(2);
      // The person ticks only the recorded Documents folder.
      await guide.locator(".guide-project", { hasText: "tool" }).locator("input").uncheck();
      await guide.locator(".guide-project", { hasText: "old-site" }).locator("input").check();
      await guide.getByRole("button", { name: "Search Documents" }).click();
      await expect.poll(() => rows(guide), { timeout: 5000 }).toEqual([{ name: "tool", ticked: false, mark: null }]);
      expect(await guide.getByRole("button", { name: "Start" }).isEnabled()).toBe(false);
      expect(await guide.locator(".guide-why").textContent()).toBe("Tick a project first");
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("keeps the ticked row in sight below many recorded ones, and keeps a tick a search that ran out of time did not list", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  const many = Array.from({ length: 15 }, (_, n) => ({ ...desk, path: `/Users/me/Desktop/w/p${n}`, name: `p${n}`, modified: 3000 - n }));
  try {
    await server.listen();
    const page = await start(browser, server, {
      open: { projects: [...many, code], protected_left: ["Desktop"], partial: false },
      guarded: { projects: [code], protected_left: [], partial: true },
    });
    try {
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await expect.poll(() => rows(guide), { timeout: 5000 }).toHaveLength(16);
      const inSight = () => page.evaluate(`(() => {
        const list = document.querySelector(".guide-projects").getBoundingClientRect();
        const row = document.querySelector(".guide-project:has(input:checked)").getBoundingClientRect();
        return row.top >= list.top - 1 && row.bottom <= list.bottom + 1;
      })()`);
      await expect.poll(inSight, { timeout: 5000 }).toBe(true);
      // The person ticks a recorded one too; the search stops early without listing it: it stays, ticked.
      await guide.locator(".guide-project", { hasText: "p0" }).first().locator("input").check();
      await guide.getByRole("button", { name: "Search Desktop" }).click();
      await expect.poll(() => page.evaluate("window.__calls.projects_scan.length"), { timeout: 5000 }).toBe(2);
      await expect.poll(async () => (await rows(guide)).find((r) => r.name === "p0"), { timeout: 5000 }).toEqual({ name: "p0", ticked: true, mark: "used in Claude Code" });
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);
