// Run with SHIFU_TEST_CONNECTOR. The task record (#359): a task's record button and its "Show Record" menu item open a
// popover listing what its conversations told, asked, answered and signed, newest first, with the sidebar's names.
// The real main.ts in the browser, against a small backend. SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0task-record-unused-crypto";
  return createServer({
    configFile: false, cacheDir: process.env.SHIFU_TEST_VITE_CACHE_DIR, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "task-record-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const agentView = (name, title, status = "running", kind = "claude", mark) => ({ name, kind, cwd: "/w/mine", dir_name: "w", branch: null, title,
  status, status_since: 1, last_message: null, exited: status === "exited", mark });
const task = (id, name, created, agents) => ({ id, project: "/w/mine", name, auto_name: false, created_at: created, agents });
const clis = { agents: ["claude", "codex", "kimi", "qwen"].map((kind) => ({ kind, name: kind, path: "/bin/" + kind, install_url: "https://example.com" })), tmux: "/bin/tmux", shell_read: true };

/** Loads main.ts with a backend that keeps `state` like the native one: tasks, agents, saved layouts. A resume
 *  starts the conversation's process (it is no longer exited), or fails while `state.resumeFails`; one asked for a
 *  conversation that is running is refused, as the native one does. `__hold("agent_resume")` makes later resumes
 *  wait until `__unhold`; `__parked` counts the ones waiting. */
async function start(browser, server, state) {
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1200, height: 700 });
  await page.route("**/task-record-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "task-record-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ layouts: {}, resumeFails: false, ...state })};
    window.__state = state;
    window.__calls = {};
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const held = {};
    window.__hold = (cmd) => { held[cmd] ??= []; };
    window.__parked = (cmd) => held[cmd]?.length ?? 0;
    window.__unhold = (cmd) => { const waiting = held[cmd] ?? []; delete held[cmd]; waiting.forEach((go) => go()); };
    let seq = 0;
    const listed = () => ({ seq: ++seq, agents: copy(state.agents) });
    const work = (cmd, args) => {
      switch (cmd) {
        case "agents_list": return listed();
        case "tasks_load": return copy(state.file);
        case "layout_load": return state.layouts[args.taskId] ?? null;
        case "layout_save": state.layouts[args.taskId] = args.json; return null;
        case "agent_resume": case "agent_retry": {
          const agent = state.agents.find((a) => a.name === args.name);
          if (!agent) throw "no agent named " + args.name;
          if (!agent.exited) throw args.name + " is still running";
          if (state.resumeFails) throw "could not start " + args.name;
          Object.assign(agent, { exited: false, status: "running", status_since: agent.status_since + 1 });
          return null;
        }
        case "agent_launch_failure": return state.launchFailure ?? null;
        case "task_delete": {
          const gone = state.file.tasks.find((t) => t.id === args.id);
          if (!gone) throw "no task " + args.id;
          state.file.tasks = state.file.tasks.filter((t) => t !== gone);
          state.agents = state.agents.filter((a) => !gone.agents.includes(a.name));
          delete state.layouts[args.id];
          if (state.file.current === args.id) state.file.current = state.file.tasks.at(-1)?.id ?? null;
          return copy(state.file);
        }
        case "task_set_current": state.file.current = args.id; return copy(state.file);
        case "task_record": return copy(state.records[args.id] ?? []);
        case "agent_reorder": case "task_make_lead": (state.file.agent_order ??= {})[args.task] = args.names; return copy(state.file);
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "bots_dir": return "/h/bots";
        case "roles_get": return { shown: [], present: [] };
        case "recent_dirs": return [];
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "permissions_chosen": return true;
        case "clis_detect": return ${JSON.stringify(clis)};
        case "language_get": return "en";
        case "ui_chinese": return false;
        case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": return {};
        case "search_conversations": case "bot_list": case "models_list": return [];
        default: return null;
      }
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      if (held[cmd]) await new Promise((go) => held[cmd].push(go));
      return work(cmd, args);
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ timeout: 5000 });
  return page;
}

/** Runs `body` in the shared browser; `open(state)` starts the app on a new page with that backend state. */
function scene(name, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    const pages = [];
    try {
      await server.listen();
      await body(async (state) => {
        const page = await start(browser, server, state);
        pages.push(page);
        return page;
      });
    } finally {
      for (const page of pages) await page.close();
      await browser.close();
      await server.close();
    }
  }, 30000);
}

const shots = process.env.SHIFU_SHOTS;
const shot = async (page, name) => { if (shots) await page.screenshot({ path: `${shots}/${name}.png` }); };
const taskEl = (page, id) => page.locator(`.task[data-task-id="${id}"]`);

const release = task("t-release", "Ship the release", 1, ["claude-r", "codex-r"]);
const solo = task("t-solo", "Fix the login bug", 3, ["claude-s"]);
const now = Math.floor(Date.now() / 1000);
const records = {
  "t-release": [
    { at: now - 3600, kind: "told", from: "claude-r", to: "codex-r", text: "Release branch is cut; please review PR #12" },
    { at: now - 1800, kind: "asked", from: "codex-r", to: "claude-r", text: "Should the changelog list the config rename?" },
    { at: now - 1700, kind: "answered", from: "claude-r", to: "codex-r", text: "Yes, under Changed" },
    { at: now - 600, kind: "sent_back", from: "codex-r", to: null, text: "PR #12: two blocking issues", commit: "abc1234" },
    { at: now - 60, kind: "signed", from: "codex-r", to: null, text: "PR #12 fixed, CI green", commit: "def5678" },
    { at: now - 30, kind: "told", from: "gone-agent", to: "claude-r", text: "an old helper's note" },
    { at: now - 20, kind: "reported", from: "codex-r", to: "claude-r", text: "Merged #12" },
  ],
};
const state = () => ({
  agents: [agentView("claude-r", "Release plan"), agentView("codex-r", "Review release PR", "idle", "codex"), agentView("claude-s", "Login bug")],
  file: { current: "t-solo", tasks: [release, solo] }, records,
});

scene("the record button opens the task's record, newest first, with the sidebar's names", async (open) => {
  const page = await open(state());
  await taskEl(page, "t-release").locator(".task-row").hover();
  await taskEl(page, "t-release").locator(".task-record-button").click();
  const items = page.locator(".task-record .task-record-item");
  await expect.poll(() => items.count()).toBe(7);
  const heads = await page.locator(".task-record .task-record-who").allTextContents();
  expect(heads).toEqual(["Review release PR reported to Release plan", "gone-agent → Release plan", "✓ Review release PR signed", "✗ Review release PR sent back",
    "Release plan answered Review release PR", "Review release PR asked Release plan", "Release plan → Review release PR"]);
  expect(await items.nth(2).locator(".task-record-text").textContent()).toBe("PR #12 fixed, CI green @def5678");
  expect(await page.locator(".task-record-head").textContent()).toBe("Record · Ship the release");
  // Opening it neither switches the task nor unfolds it.
  expect(await taskEl(page, "t-release").locator(".task-disclosure").getAttribute("aria-expanded")).toBe("false");
  await shot(page, "4-record");
  await page.keyboard.press("Escape");
  expect(await page.locator(".task-record").count()).toBe(0);
});

scene("Show Record on a task of one conversation says when there is nothing yet", async (open) => {
  const page = await open(state());
  await taskEl(page, "t-solo").locator(".row-task").click({ button: "right" });
  await page.locator(".ctx-menu .popup-item", { hasText: "Show Record" }).click();
  await expect.poll(() => page.locator(".task-record .task-record-note").textContent()).toContain("Nothing yet");
  expect(await page.locator(".task-record .task-record-item").count()).toBe(0);
  // A click elsewhere closes it.
  await page.mouse.click(700, 400);
  expect(await page.locator(".task-record").count()).toBe(0);
});
