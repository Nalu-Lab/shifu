// Run with SHIFU_TEST_CONNECTOR. A new user's first start and a returning one's after opening the Project Manager
// (#313), on the local workspace with the backend mocked.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** Loads main.ts with `state` as the backend; `window.__calls` records the commands' arguments. */
async function start(browser, server, state) {
  const page = await browser.newPage();
  await page.route("**/fresh-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "fresh-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify(state)};
    window.__calls = {};
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC((cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      switch (cmd) {
        case "agents_list": return [];
        case "tasks_load": return state.file;
        case "layout_load": return null;
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "roles_get": return state.roles;
        case "recent_dirs": return state.recent;
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "language_get": return "en";
        case "ui_chinese": return false;
        case "guide_done_get": return false;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "bot_list": case "models_list": case "task_goals_get": return [];
        default: return null;
      }
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  return page;
}

it.skipIf(!connector)("starts a new user in their own workspace and reopens the guide from the Help menu", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({ configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error" });
  try {
    await server.listen();
    const page = await start(browser, server, { file: { current: null, tasks: [] }, roles: { shown: null, present: [] }, recent: ["/h/pm", "/w/mine"] });
    try {
      const guide = page.locator(".guide");
      await guide.waitFor({ timeout: 5000 });
      // My Bots starts empty, and that is saved.
      expect(await page.getByLabel("Project Manager", { exact: true }).isHidden()).toBe(true);
      expect(await page.evaluate("window.__calls.roles_set")).toEqual([{ roles: [] }]);
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      // New Task offers the user's own folder, never the Project Manager's.
      await page.getByRole("button", { name: "New Task" }).click();
      const project = page.getByLabel("Project", { exact: true });
      await expect.poll(() => project.inputValue()).toBe("/w/mine");
      expect(await project.locator("option").evaluateAll(options => options.map(o => o.value))).not.toContain("/h/pm");
      await page.keyboard.press("Escape");
      // Help → Welcome Guide.
      await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "welcome-guide"))`);
      await guide.waitFor({ timeout: 5000 });
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("keeps a returning user's Project Manager, but not as the folder for new work", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({ configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error" });
  try {
    await server.listen();
    const pm = { id: "pm", project: "/h/pm", name: "Project Manager", auto_name: false, created_at: 1, agents: [] };
    const page = await start(browser, server, { file: { current: "pm", tasks: [pm] }, roles: { shown: null, present: ["pm", "daily"] }, recent: ["/h/pm"] });
    try {
      // Its own tasks are none, so the guide still shows.
      const guide = page.locator(".guide");
      await guide.waitFor({ timeout: 5000 });
      await page.getByLabel("Project Manager", { exact: true }).waitFor({ timeout: 5000 });
      expect(await page.evaluate("window.__calls.roles_set")).toEqual([{ roles: ["pm", "daily"] }]);
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      // With the Project Manager's task current and no project of their own, New Task asks for a folder.
      await page.getByRole("button", { name: "New Task" }).click();
      await page.locator(".new-pop .dir-choose").waitFor({ timeout: 5000 });
      expect(await page.locator(".new-pop .dir-select").count()).toBe(0);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);
