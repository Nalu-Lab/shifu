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

/** The app's own page (main.ts) over a small backend, with a hundred past tasks (#636): what typing and another task's
 *  events ask of the backend, where one look at a past task reads its records and can probe its processes. */
it.skipIf(!connector)("typing and another task's events look at no past task, one member's change or a click in its terminal at its own", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "past-unused-crypto",
      resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0past-unused-crypto" : undefined),
      load: (id) => (id === "\0past-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
    }],
  });
  const page = await browser.newPage();
  try {
    await server.listen();
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.route("**/past-fixture", (route) => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
    await page.goto(server.resolvedUrls.local[0] + "past-fixture");
    await page.evaluate(`(async () => {
      const ids = Array.from({ length: 101 }, (_, n) => n);
      const file = { current: "t-0", project_order: ["/w"], tasks: ids.map((n) => ({ id: "t-" + n, project: "/w", name: "Task " + n, auto_name: false, created_at: 1, agents: ["m-" + n] })) };
      const state = window.__state = { checks: [], writes: 0, box: "", agents: ids.map((n) => ({ name: "m-" + n, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title: "Member " + n,
        status: n ? "exited" : "idle", status_since: 1, last_message: null, exited: n > 0, asleep: n > 0, session_id: "s-" + n, pane_id: "%" + n, rev: 1, turn_done: false })) };
      localStorage.setItem("shifu.past-tasks.v1", JSON.stringify({ version: 1, entries: ids.slice(1).map((n) => ({ id: "t-" + n, fingerprint: "mark" })) }));
      let seq = 0;
      const listed = () => ({ seq: ++seq, agents: JSON.parse(JSON.stringify(state.agents)) });
      const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
      const output = await import("/tests/pty-output.mjs");
      // The program in the terminal takes the mouse. It draws the line that Up recalls, and the empty box after Down, a
      // moment after the key, as an agent does.
      const draw = (box) => setTimeout(() => { state.box = box; void output.send(1, "\\r\\x1b[K> " + box); }, 100);
      window.__emit = emit;
      window.__push = () => emit("agents", listed());
      mockIPC(async (cmd, args) => {
        switch (cmd) {
          case "pasttasks_check": state.checks.push(args); return { fingerprint: "mark", reasons: [], unclear: args.taskId === "t-0" && state.box ? ["m-0: the input box has a draft"] : [] };
          case "pty_write":
            state.writes++;
            if (/^\x1b[[O]A$/.test(args.data)) draw("an earlier prompt"); else if (/^\x1b[[O]B$/.test(args.data)) draw("");
            return null;
          case "pty_read": return output.read(args.id);
          case "app_name": return "Shifu";
          case "agents_list": return listed();
          case "seen_load": case "task_goals_get": case "task_record_new": return {};
          case "tasks_load": return JSON.parse(JSON.stringify(file));
          case "term_attach": void output.send(1, "\\x1b[?1000h\\x1b[?1006h> "); return 1;
          case "pm_dir": return "/h/pm";
          case "daily_dir": return "/h/daily";
          case "bots_dir": return "/h/bots";
          case "roles_get": return { shown: [], present: [] };
          case "show_team_daily_get": case "permissions_chosen": case "guide_done_get": return true;
          case "projects_scan": return { projects: [], protected_left: [], partial: false };
          case "permissions_get": return "own";
          case "clis_detect": return { agents: [{ kind: "claude", name: "claude", path: "/bin/claude", install_url: "https://example.com" }], tmux: "/bin/tmux", shell_read: true };
          case "language_get": return "en";
          case "ui_chinese": return false;
          case "fullscreen_inset": return { fullscreen: false, top: 0 };
          case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
          case "goals_get": return { files: [], agents: {} };
          case "task_record_unread": return { total: 0, events: [] };
          case "bot_list": case "signoffs_awaiting": case "recent_dirs": case "search_conversations": case "models_list": case "remote_macs_load": return [];
          case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
          default: return null;
        }
      }, { shouldMockEvents: true });
      await import("/src/main.ts");
    })()`);
    const state = () => page.evaluate(() => ({ checks: window.__state.checks.map((asked) => asked.taskId), writes: window.__state.writes }));
    const forget = () => page.evaluate(() => { window.__state.checks = []; });
    const settle = async () => { await page.waitForTimeout(400); };
    // Every past task is looked at once as the window opens.
    await expect.poll(async () => new Set((await state()).checks).size, { timeout: 15000 }).toBe(100);
    await page.locator(".past-tasks").first().waitFor({ state: "attached", timeout: 5000 });
    const opening = (await state()).checks.length;
    await settle();
    await forget();
    await page.locator(".xterm-helper-textarea").first().focus();
    for (let key = 0; key < 60; key++) await page.keyboard.press("a");
    await expect.poll(async () => (await state()).writes).toBeGreaterThanOrEqual(60);
    await settle();
    const typing = (await state()).checks.length;
    await forget();
    const event = async (run) => { await page.evaluate(run); await settle(); const { checks } = await state(); await forget(); return checks; };
    const other = await event(() => { Object.assign(window.__state.agents[0], { status: "running", status_since: 2, rev: 2 }); return window.__push(); });
    const inbox = await event(() => window.__emit("pasttasks-state-changed", ["m-0"]));
    const computer = await event(() => window.__emit("computer", { actions: [], skipped: 0, control: {}, controlError: null, hotkey: { registered: true, error: null }, requests: [] }));
    const signed = await event(() => window.__emit("signoffs-changed", ["t-0"]));
    const own = await event(() => { Object.assign(window.__state.agents[7], { asleep: false, rev: 2 }); return window.__push(); });
    const message = await event(() => window.__emit("pasttasks-state-changed", ["m-9"]));
    console.info(`Past Tasks, 100 of them: ${opening} checks as the window opens, ${typing} for 60 keys, ${other.length} for another task's change, ${own.length} for a member's`);
    expect({ opening, typing, other, inbox, computer, signed, own, message })
      .toEqual({ opening: 100, typing: 0, other: [], inbox: [], computer: [], signed: [], own: ["t-7"], message: ["t-9"] });

    // The task of that terminal goes to Past Tasks too, and the terminal stays open.
    await page.locator('[data-task-id="t-0"] .task-solo').click({ button: "right" });
    await page.getByRole("menuitem", { name: "Move to Past Tasks" }).click();
    const terminal = page.locator(".xterm-screen").first();
    const now = async () => { const { checks } = await state(); await forget(); return { looks: checks.length, at: [...new Set(checks)], ...await page.evaluate(() => ({
      listed: !!document.querySelector('[data-task-id="t-0"]'), kept: JSON.parse(localStorage.getItem("shifu.past-tasks.v1")).entries.some((entry) => entry.id === "t-0") })) }; };
    await settle();
    expect(await now()).toEqual({ looks: 1, at: ["t-0"], listed: false, kept: true });
    const before = (await state()).writes;
    for (let click = 0; click < 3; click++) await terminal.click();
    await settle();
    const clicks = await now();
    expect((await state()).writes - before, "each click reports a press and a release").toBe(6);
    expect(clicks).toEqual({ looks: clicks.looks, at: ["t-0"], listed: false, kept: true });
    expect(clicks.looks).toBeLessThanOrEqual(6);
    // A recalled line is an unsent draft, which only the box tells of, and only once the agent has drawn it.
    await page.keyboard.press("ArrowUp");
    await settle();
    const up = await now();
    expect(up).toEqual({ looks: up.looks, at: ["t-0"], listed: true, kept: true });
    expect(up.looks).toBeLessThanOrEqual(2);
    await page.keyboard.press("ArrowDown");
    await settle();
    const down = await now();
    expect(down).toEqual({ looks: down.looks, at: ["t-0"], listed: false, kept: true });
    console.info(`Past Tasks, in a past task's own terminal: ${clicks.looks} checks for three clicks, ${up.looks} for Up, ${down.looks} for Down`);
    // Typing there makes the task the person's again, and looks at none.
    await page.keyboard.press("a");
    await settle();
    expect(await now()).toEqual({ looks: 0, at: [], listed: true, kept: false });
  } finally { await page.context().close(); await browser.close(); await server.close(); }
}, 60000);
