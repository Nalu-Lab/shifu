// Run with SHIFU_TEST_CONNECTOR. Sleep (#361): Process Monitor puts a finished conversation that has waited past the
// setting to sleep, an asleep one reads Asleep, and Never turns it off. The real main.ts in the browser, against a
// small backend. SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0sleep-idle-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "sleep-idle-unused-crypto",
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
  await page.route("**/sleep-idle-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "sleep-idle-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ layouts: {}, resumeFails: false, ...state })};
    window.__state = state;
    window.__calls = {};
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const held = state.holdAtStart ? { [state.holdAtStart]: [] } : {};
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
        case "resources_get": return copy(state.resources);
        case "agent_close_idle": { const a = state.agents.find((x) => x.name === args.seen.name); Object.assign(a, { status: "exited", exited: true, asleep: true }); state.resources.agents = state.resources.agents.filter((x) => x.name !== a.name); return null; }
        case "on_screen_set": return null;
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
const now = Math.floor(Date.now() / 1000);
const GB = 1024 ** 3;
const waiting = (name, title, since) => ({ ...agentView(name, title, "needs_reply", "codex"), status_since: since, turn_done: true, session_id: `s-${name}`, rev: 3, last_message: "Done, see the PR." });
const resources = (names) => ({
  agents: names.map((name) => ({ name, bytes: GB / 2, processes: 3, cpu: 0, resumable: true })),
  shifu: { app: 80e6, web: 200e6, tmux: 5e6, cpu: 1 }, strays: [], host_total: 24 * GB, host_used_percent: 70,
  pressure: 1, swap_used: 0, swap_total: 0, warn: false,
});
const state = () => ({
  agents: [
    agentView("claude-s", "Login bug"),
    waiting("codex-old", "Review docs", now - 5 * 3600),
    waiting("codex-new", "Check CI", now - 600),
    { ...agentView("claude-z", "Old research", "exited"), asleep: true, session_id: "s-z" },
  ],
  file: { current: "t-solo", tasks: [task("t-solo", "Fix the login bug", 3, ["claude-s"]), task("t-docs", "Docs", 2, ["codex-old", "codex-new"]), task("t-research", "Research", 1, ["claude-z"])] },
  resources: resources(["claude-s", "codex-old", "codex-new"]),
});
const closes = (page) => page.evaluate("(window.__calls.agent_close_idle ?? []).map((c) => c.seen)");

scene("a finished conversation that waited past the setting is put to sleep, and shows as Asleep", async (open) => {
  const page = await open(state());
  await expect.poll(() => closes(page)).toEqual([{ name: "codex-old", session_id: "s-codex-old", rev: 3, sleep: true }]);
  // The one put to sleep earlier reads Asleep, with how it comes back.
  const row = page.locator('.task[data-task-id="t-research"]');
  await expect.poll(() => row.textContent()).toContain("Asleep");
  expect(await row.locator(".dot.s-asleep").count()).toBeGreaterThan(0);
  // The setting is in Process Monitor; Never stops it.
  await page.locator(".membar-line").click();
  const select = page.locator(".membar-sleep-after");
  expect(await select.inputValue()).toBe("4");
  await shot(page, "5-sleep");
  await select.selectOption("0");
  expect(await page.evaluate("localStorage.getItem('shifu.sleepAfterHours')")).toBe("0");
  // Another conversation finishes and waits 5 hours: Never and 24 hours leave it, 1 hour puts it to sleep.
  await page.evaluate(`(() => {
    const s = window.__state;
    s.agents.push({ ...s.agents.find((a) => a.name === "codex-new"), name: "codex-later", session_id: "s-codex-later", status_since: ${now - 5 * 3600} });
    s.resources.agents.push({ name: "codex-later", bytes: ${GB / 2}, processes: 3, cpu: 0, resumable: true });
    s.file.tasks[1].agents.push("codex-later");
  })()`);
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: 1000, agents: window.__state.agents }))`);
  await page.waitForTimeout(5500);
  await page.locator(".membar-sleep-after").selectOption("24");
  await page.waitForTimeout(500);
  expect((await closes(page)).map((c) => c.name)).toEqual(["codex-old"]);
  await page.locator(".membar-sleep-after").selectOption("1");
  await expect.poll(() => closes(page).then((c) => c.map((x) => x.name))).toEqual(["codex-old", "codex-later"]);
});

scene("an asleep conversation with a message waiting for it is woken once", async (open) => {
  const s = state();
  s.agents.find((a) => a.name === "claude-z").held = { count: 1, since: now - 90, reason: "the conversation has ended" };
  const page = await open(s);
  await expect.poll(() => page.evaluate("(window.__calls.agent_resume ?? []).map((c) => c.name)")).toEqual(["claude-z"]);
  // An asleep one with nothing waiting stays asleep.
  await page.waitForTimeout(500);
  expect(await page.evaluate("(window.__calls.agent_resume ?? []).length")).toBe(1);
});

scene("nothing sleeps before the saved task is back on screen, and what it shows stays awake", async (open) => {
  const s = state();
  // The saved current task is the one whose conversation waited five hours.
  s.file.current = "t-docs";
  s.file.tasks[1].agents = ["codex-old"];
  s.file.tasks[2].agents.push("codex-new");
  s.holdAtStart = "layout_load";
  const p = await open(s);
  await p.waitForTimeout(1500);
  expect(await p.evaluate("window.__parked('layout_load')")).toBeGreaterThan(0);
  expect(await closes(p)).toEqual([]);
  await p.evaluate("window.__unhold('layout_load')");
  await p.waitForTimeout(1500);
  expect((await closes(p)).map((c) => c.name)).not.toContain("codex-old");
});

scene("a wake that fails is not repeated by itself for the same waiting message", async (open) => {
  const s = state();
  s.resumeFails = true;
  s.agents.find((a) => a.name === "claude-z").held = { count: 1, since: now - 90, reason: "the conversation has ended" };
  const page = await open(s);
  const resumes = () => page.evaluate("(window.__calls.agent_resume ?? []).length");
  await expect.poll(resumes).toBe(1);
  // The pane can briefly exist while the agent is still loading its saved conversation.
  await page.evaluate(`(() => { const agents = structuredClone(window.__state.agents);
    Object.assign(agents.find((a) => a.name === "claude-z"), { status: "starting", exited: false, asleep: false });
    return import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: ${now}, agents })); })()`);
  // The failed launch writes the record again (a new status_since); the page hears of it twice.
  for (const since of [now + 1, now + 2]) {
    await page.evaluate(`(() => { const z = window.__state.agents.find((a) => a.name === "claude-z"); z.status_since = ${since};
      return import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: ${since}, agents: window.__state.agents })); })()`);
  }
  await page.waitForTimeout(800);
  expect(await resumes()).toBe(1);
});
