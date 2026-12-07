// Run with SHIFU_TEST_CONNECTOR. One door per task (#355): a task of several conversations folds to one line, opens on
// its lead (or first on one that needs you), and "Make Lead" moves a conversation to the top of its task's order.
// The real main.ts in the browser, against a small backend that keeps the task file. SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0task-lead-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "task-lead-unused-crypto",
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
  await page.route("**/task-lead-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "task-lead-fixture");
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
const activeTab = (page) => page.evaluate("document.querySelector('.dv-groupview.dv-active-group .dv-tab.dv-active-tab')?.textContent ?? null");
const frontIs = (page, title) => expect.poll(() => activeTab(page), { timeout: 5000 }).toBe(title);
const taskEl = (page, id) => page.locator(`.task[data-task-id="${id}"]`);

const release = task("t-release", "Ship the release", 1, ["claude-r", "codex-r", "kimi-r", "qwen-r"]);
const docs = task("t-docs", "Rewrite the docs", 2, ["claude-d", "codex-d"]);
const solo = task("t-solo", "Fix the login bug", 3, ["claude-s"]);
const agents = () => [
  agentView("claude-r", "Release plan"), agentView("codex-r", "Review release PR", "needs_approval", "codex"),
  agentView("kimi-r", "Changelog", "needs_reply", "kimi", "new"), { ...agentView("qwen-r", "Smoke tests", "idle", "qwen"), held: { count: 2, since: 1, reason: "the terminal is scrolled back" } },
  agentView("claude-d", "Docs outline", "idle"), agentView("codex-d", "Docs examples", "running", "codex"),
  agentView("claude-s", "Login bug"),
];
const state = () => ({ agents: agents(), file: { current: "t-solo", tasks: [release, docs, solo] } });

scene("a task of several folds to one line naming the lead's state and the others'", async (open) => {
  const page = await open(state());
  const fold = taskEl(page, "t-release").locator(".task-fold");
  await expect.poll(() => fold.getAttribute("aria-label")).toBe("Lead Release plan: Running  +3: 1 needs your approval, 1 idle, 1 stopped. Click to open the lead, or first a conversation that needs you.");
  expect(await fold.locator(".task-fold-counts .dot").evaluateAll((dots) => dots.map((d) => d.className))).toEqual(["dot s-needs_approval", "dot s-idle", "dot s-parked"]);
  expect(await taskEl(page, "t-docs").locator(".task-fold").textContent()).toBe("Idle+11");
  // Folded: none of its conversation rows are shown, and a task of one has no folded line.
  expect(await taskEl(page, "t-release").locator(".task-agents .row").count()).toBe(0);
  expect(await taskEl(page, "t-solo").locator(".task-fold").isHidden()).toBe(true);
  // Messages held for a folded conversation still show on the task's row, naming it (#328).
  const envelope = taskEl(page, "t-release").locator(".task-row .row-held");
  expect(await envelope.isVisible()).toBe(true);
  expect(await envelope.getAttribute("title")).toContain("Smoke tests: 2 messages waiting");
  expect(await taskEl(page, "t-release").locator(".task-disclosure").getAttribute("aria-expanded")).toBe("false");
  await shot(page, "1-folded");
});

scene("opening a task lands on its lead, one tab, and what another conversation waits for shows in its window", async (open) => {
  const page = await open(state());
  await taskEl(page, "t-docs").locator(".task-row").click();
  await frontIs(page, "Docs outline");
  // It stays folded when opened; clicking the open task's row unfolds it, lead first with its tag.
  expect(await taskEl(page, "t-docs").locator(".task-agents").isHidden()).toBe(true);
  // One window per task (#369): the lead's tab alone, even while another conversation needs the person; that one
  // is named in the lead's window instead.
  await taskEl(page, "t-release").locator(".task-fold").click();
  await frontIs(page, "Release plan");
  expect(await page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)")).toEqual(["Release plan"]);
  await expect.poll(() => page.locator(".team-asks").isVisible()).toBe(true);
  expect(await page.locator(".team-ask-text").textContent()).toMatch(/^Review release PR: /);
  await taskEl(page, "t-release").locator(".task-row").click();
  const rows = taskEl(page, "t-release").locator(".task-agents .row");
  await expect.poll(() => rows.count()).toBe(4);
  expect(await rows.first().locator(".row-name").textContent()).toBe("Release plan");
  expect(await rows.first().locator(".row-lead").isVisible()).toBe(true);
  expect(await rows.nth(1).locator(".row-lead").isVisible()).toBe(false);
  await shot(page, "2-unfolded");
});

scene("Make Lead moves a conversation to the top of its task's order", async (open) => {
  const page = await open(state());
  await taskEl(page, "t-release").locator(".task-row").click();
  await taskEl(page, "t-release").locator(".task-row").click();
  const row = taskEl(page, "t-release").locator('.task-agents .row[data-agent="qwen-r"]');
  await row.click({ button: "right" });
  await page.locator(".ctx-menu .popup-item", { hasText: "Make Lead" }).click();
  await expect.poll(() => page.evaluate("window.__state.file.agent_order?.['t-release']")).toEqual(["qwen-r", "claude-r", "codex-r", "kimi-r"]);
  // Through the command that also tells the task's conversations.
  expect(await page.evaluate("window.__calls.task_make_lead?.length")).toBe(1);
  const first = taskEl(page, "t-release").locator(".task-agents .row").first();
  await expect.poll(() => first.getAttribute("data-agent")).toBe("qwen-r");
  // The lead itself is not offered Make Lead.
  await first.click({ button: "right" });
  expect(await page.locator(".ctx-menu .popup-item", { hasText: "Make Lead" }).count()).toBe(0);
  await page.keyboard.press("Escape");
  await shot(page, "3-new-lead");
});
