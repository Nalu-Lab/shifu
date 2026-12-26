// Run with SHIFU_TEST_CONNECTOR. One door per task (#355): a Team task of several conversations folds to one line,
// opens on its lead, and "Make Lead" moves a conversation to the top of its task's order. A task with no mode
// recorded is Simple, Shifu as before; the "New: Team mode" pop-up turns Team back on with the stored lead.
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
  status, status_since: Math.floor(Date.now() / 1000) - 600, last_message: null, exited: status === "exited", mark });
const task = (id, name, created, agents, mode = "team") => ({ id, project: "/w/mine", name, auto_name: false, created_at: created, agents, ...(mode ? { mode } : {}) });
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
        // These scenes are about what Team mode does, so it is offered (team-daily-switch.test.mjs has the switch).
        case "show_team_daily_get": return true;
        case "team_intro_seen_get": return state.introSeen ?? null;
        case "team_intro_seen_set": state.introSeen = true; return null;
        case "team_default_set": state.teamDefault = args.team; return null;
        case "team_default_get": return state.teamDefault ?? false;
        case "task_set_team": {
          const t = state.file.tasks.find((t) => t.id === args.task);
          if (!t) throw "no such task";
          t.mode = args.team ? "team" : "simple";
          return copy(state.file);
        }
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": return {};
        case "search_conversations": case "bot_list": case "models_list": return [];
        // The memory meter reads warn from this every few seconds: an answer with nothing to warn about.
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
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

scene("a folded task keeps its name and held messages on one line, with waiting and status details on hover", async (open) => {
  const page = await open(state());
  const heading = taskEl(page, "t-release").locator(".task-row");
  const needs = "Review release PR: Needs your approval for an action";
  await expect.poll(() => heading.getAttribute("aria-label")).toContain(needs);
  expect(await heading.getAttribute("title")).toContain("Click to open the lead");
  expect((await heading.boundingBox()).height).toBe(25);
  expect(await heading.innerText()).not.toContain(needs);
  // Approved: it goes back to work.
  await page.evaluate(`(() => {
    window.__state.agents.find((a) => a.name === "codex-r").status = "running";
    return import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: 1e6, agents: window.__state.agents }));
  })()`);
  await expect.poll(() => heading.getAttribute("aria-label")).toContain("Release plan: Running  +3: 1 running, 1 idle, 1 stopped");
  expect((await heading.boundingBox()).height).toBe(25);
  expect(await heading.innerText()).not.toContain("+3");
  const docs = taskEl(page, "t-docs").locator(".task-row");
  expect(await docs.getAttribute("title")).toContain("Idle  +1");
  expect(await docs.innerText()).not.toContain("+1");
  expect(await taskEl(page, "t-release").locator(".task-agents .row").count()).toBe(0);
  expect(await taskEl(page, "t-solo").locator(".row-task").isVisible()).toBe(true);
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
  await taskEl(page, "t-release").locator(".task-row").click();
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

const emitMenu = (page, item) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "${item}"))`);
/** The same tasks as before Team mode existed: no mode recorded, so Simple. The release's lead was moved to Kimi. */
const simple = () => {
  const s = state();
  s.file.tasks = s.file.tasks.map(({ mode, ...t }) => t);
  s.file.agent_order = { "t-release": ["kimi-r", "claude-r", "codex-r", "qwen-r"] };
  return s;
};
const tabTitles = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)");

scene("a task with no mode recorded is Simple: no lead, team bar or drawer, every conversation a tab", async (open) => {
  const page = await open(simple());
  // A Simple task names the working conversation on hover. Opening it unfolds its rows without a Lead tag.
  expect(await taskEl(page, "t-docs").locator(".task-row").getAttribute("aria-label")).toContain("Docs examples: Running  +1: 1 idle");
  await taskEl(page, "t-release").locator(".task-row").click();
  const rows = taskEl(page, "t-release").locator(".task-agents .row");
  await expect.poll(() => rows.count()).toBe(4);
  expect(await taskEl(page, "t-release").locator(".task-disclosure").getAttribute("aria-expanded")).toBe("true");
  expect(await taskEl(page, "t-release").locator(".row-lead:visible").count()).toBe(0);
  // Every conversation opens as a tab, as before #369, and there is no team bar or line about who waits.
  await expect.poll(() => tabTitles(page), { timeout: 5000 }).toHaveLength(4);
  expect(await page.locator(".team-chip").count()).toBe(0);
  expect(await page.locator(".team-asks").isVisible()).toBe(false);
  // No Make Lead on a conversation, no Choose Lead… on the task; the task menu offers Team mode instead.
  await rows.nth(1).click({ button: "right" });
  await page.locator(".ctx-menu .popup-item").first().waitFor({ timeout: 5000 });
  expect(await page.locator(".ctx-menu .popup-item", { hasText: "Make Lead" }).count()).toBe(0);
  await page.keyboard.press("Escape");
  await taskEl(page, "t-release").locator(".task-row").click({ button: "right" });
  expect(await page.locator(".ctx-menu .popup-item", { hasText: "Choose Lead…" }).count()).toBe(0);
  await shot(page, "4-simple-task");
  await page.locator(".ctx-menu .popup-item", { hasText: "Turn On Team Mode" }).click();
  await expect.poll(() => page.evaluate("window.__state.file.tasks.find((t) => t.id === 't-release').mode")).toBe("team");
  // Team now: the stored lead leads again, its tag and the team bar are back. The task folds to one line, as a
  // Team task does; clicking it unfolds it, the lead first.
  // Every conversation has a tab, so the bar lists none of them (#386) and the stored lead's tab carries the mark.
  await expect.poll(() => page.locator(".team-reports").isVisible(), { timeout: 5000 }).toBe(true);
  expect(await page.locator(".team-chip").count()).toBe(0);
  await expect.poll(() => page.locator(".dv-tab .agent-tab.lead .dv-default-tab-content").allTextContents()).toEqual(["Changelog"]);
  await expect.poll(() => taskEl(page, "t-release").locator(".task-disclosure").getAttribute("aria-expanded"), { timeout: 5000 }).toBe("false");
  await taskEl(page, "t-release").locator(".task-row").click();
  await expect.poll(() => rows.first().getAttribute("data-agent", { timeout: 1000 }).catch(() => null), { timeout: 5000 }).toBe("kimi-r");
  expect(await rows.first().locator(".row-lead").isVisible()).toBe(true);
});

scene("a Simple task unfolds as it is opened, and opening another folds nothing", async (open) => {
  const page = await open(simple());
  const agentsOf = (id) => taskEl(page, id).locator(".task-agents");
  await taskEl(page, "t-release").locator(".task-row").click();
  await expect.poll(() => agentsOf("t-release").isVisible()).toBe(true);
  await taskEl(page, "t-docs").locator(".task-row").click();
  await expect.poll(() => agentsOf("t-docs").isVisible()).toBe(true);
  expect(await agentsOf("t-release").isVisible()).toBe(true);
});

scene("turning Team mode off moves a teammate open in the drawer to a tab of its own", async (open) => {
  const page = await open(state());
  await taskEl(page, "t-release").locator(".task-row").click();
  await frontIs(page, "Release plan");
  await taskEl(page, "t-release").locator(".task-row").click();
  await taskEl(page, "t-release").locator('.task-agents .row[data-agent="codex-r"]').click();
  const drawer = () => page.evaluate("document.querySelector('.agent-drawer:not([hidden]) .agent-drawer-name')?.textContent ?? null");
  await expect.poll(drawer, { timeout: 5000 }).not.toBeNull();
  await taskEl(page, "t-release").locator(".task-row").click({ button: "right" });
  await page.locator(".ctx-menu .popup-item", { hasText: "Turn Off Team Mode" }).click();
  await expect.poll(drawer, { timeout: 5000 }).toBeNull();
  await frontIs(page, "Review release PR");
  expect(await page.locator(".team-chip").count()).toBe(0);
});

scene("once after updating, the Team mode pop-up turns Team back on with the stored lead and order, without taking focus", async (open) => {
  const page = await open({ ...simple(), introSeen: false });
  const card = page.locator(".team-intro");
  await card.waitFor({ timeout: 5000 });
  expect(await card.getAttribute("aria-label")).toBe("New: Team mode");
  // Seen is saved as soon as it is shown: it comes once by itself.
  await expect.poll(() => page.evaluate("window.__state.introSeen")).toBe(true);
  expect(await page.evaluate("document.querySelector('.team-intro')?.contains(document.activeElement)")).toBe(false);
  // The tasks of several conversations, ticked, each with its stored lead; a task of one is not listed.
  expect(await card.locator(".team-intro-row").count()).toBe(2);
  const release = card.getByLabel("Lead of Ship the release");
  expect(await release.inputValue()).toBe("kimi-r");
  expect(await release.locator("option").allTextContents()).toEqual(["Changelog · Kimi", "Release plan · Claude", "Review release PR · Codex", "Smoke tests · Qwen Code"]);
  expect(await card.getByLabel("Team mode for Ship the release").isChecked()).toBe(true);
  // Another lead for the docs.
  await card.getByLabel("Lead of Rewrite the docs").selectOption("codex-d");
  // Each task's name is shown whole, beside a picker that leaves it the room.
  const cut = await card.locator(".team-intro-row .lead-card-task").evaluateAll((names) =>
    names.filter((n) => n.scrollWidth > n.clientWidth || n.scrollHeight > n.clientHeight).map((n) => n.textContent));
  expect(cut).toEqual([]);
  expect(await page.evaluate("document.body.innerText.includes('Cannot read properties')")).toBe(false);
  await shot(page, "5-team-intro");
  await card.getByRole("button", { name: "Turn On Team Mode" }).click();
  await card.waitFor({ state: "detached", timeout: 5000 });
  const modes = () => page.evaluate("Object.fromEntries(window.__state.file.tasks.map((t) => [t.id, t.mode ?? null]))");
  await expect.poll(modes).toEqual({ "t-release": "team", "t-docs": "team", "t-solo": null });
  // The release keeps its stored order untouched; the docs' pick went first without Make Lead's own message.
  expect(await page.evaluate("window.__state.file.agent_order")).toEqual({ "t-release": ["kimi-r", "claude-r", "codex-r", "qwen-r"], "t-docs": ["codex-d", "claude-d"] });
  expect(await page.evaluate("window.__calls.task_make_lead?.length ?? 0")).toBe(0);
  expect(await page.evaluate("window.__state.teamDefault")).toBeUndefined();
  // Folded: the docs name their new lead, the release the one that needs the person.
  await expect.poll(() => taskEl(page, "t-docs").locator(".task-row").getAttribute("aria-label")).toContain("Docs examples: Running");
  expect(await taskEl(page, "t-release").locator(".task-row").getAttribute("aria-label")).toContain("Review release PR: ");
  // Next start: not again by itself.
  const again = await open({ ...simple(), introSeen: true });
  await expect.poll(() => again.evaluate("window.__calls.team_intro_seen_get?.length")).toBe(1);
  expect(await again.locator(".team-intro").count()).toBe(0);
});

scene("Not now leaves every task Simple; Shifu → Team Mode… brings the pop-up back, and All tasks turns on every one and new ones", async (open) => {
  const page = await open({ ...simple(), introSeen: false });
  const card = page.locator(".team-intro");
  await card.waitFor({ timeout: 5000 });
  await card.getByRole("button", { name: "Not now" }).click();
  await card.waitFor({ state: "detached" });
  expect(await page.evaluate("window.__calls.task_set_team?.length ?? 0")).toBe(0);
  await emitMenu(page, "team-mode");
  await card.waitFor({ timeout: 5000 });
  // Asked for from the menu: its first control has the keyboard.
  await expect.poll(() => page.evaluate("document.querySelector('.team-intro')?.contains(document.activeElement)")).toBe(true);
  await card.getByLabel("All tasks, and new tasks from now on").check();
  await card.getByRole("button", { name: "Turn On Team Mode" }).click();
  await card.waitFor({ state: "detached", timeout: 5000 });
  expect(await page.evaluate("window.__state.file.tasks.map((t) => t.mode)")).toEqual(["team", "team", "team"]);
  expect(await page.evaluate("window.__state.teamDefault")).toBe(true);
});

scene("All tasks leaves the Project Manager's and a resident bot's tasks alone; every task it turns on can be turned off", async (open) => {
  const s = simple();
  // Shifu's own folders (pm_dir, bots_dir): rows of their own with no mode switch.
  s.file.tasks.push({ ...task("t-pm", "Project Manager", 4, ["claude-pm", "codex-pm"], null), project: "/h/pm" },
    { ...task("t-cat", "Cat", 5, ["claude-cat"], null), project: "/h/bots/cat" });
  s.agents.push({ ...agentView("claude-pm", "Plan the week", "idle"), cwd: "/h/pm" }, { ...agentView("codex-pm", "Sort issues", "idle", "codex"), cwd: "/h/pm" },
    { ...agentView("claude-cat", "Chat", "idle"), cwd: "/h/bots/cat" });
  const page = await open({ ...s, introSeen: false });
  const card = page.locator(".team-intro");
  await card.waitFor({ timeout: 5000 });
  // The Project Manager's task has two conversations, but it is not the person's to put in Team mode.
  expect(await card.locator(".team-intro-row").count()).toBe(2);
  await card.getByLabel("All tasks, and new tasks from now on").check();
  await card.getByRole("button", { name: "Turn On Team Mode" }).click();
  await card.waitFor({ state: "detached", timeout: 5000 });
  const modes = await page.evaluate("Object.fromEntries(window.__state.file.tasks.map((t) => [t.id, t.mode ?? null]))");
  expect(modes).toEqual({ "t-release": "team", "t-docs": "team", "t-solo": "team", "t-pm": null, "t-cat": null });
  expect(await page.evaluate("window.__calls.task_set_team.map((c) => c.task).sort()")).toEqual(["t-docs", "t-release", "t-solo"]);
  // Every task that became Team has its row in the sidebar, and its menu turns Team off again.
  for (const id of Object.keys(modes).filter((id) => modes[id] === "team")) {
    // A task of one conversation shows that conversation's line, with the task's menu.
    await taskEl(page, id).locator(".task-row:visible, .task-solo .row:visible").first().click({ button: "right", timeout: 5000 });
    const off = page.locator(".ctx-menu .popup-item", { hasText: "Turn Off Team Mode" });
    expect(await off.count(), id).toBe(1);
    await page.keyboard.press("Escape");
  }
});

scene("a lead picked on the card for a task turned on meanwhile from its menu goes through Make Lead", async (open) => {
  const page = await open({ ...simple(), introSeen: false });
  const card = page.locator(".team-intro");
  await card.waitFor({ timeout: 5000 });
  await taskEl(page, "t-docs").locator(".task-row").click({ button: "right" });
  await page.locator(".ctx-menu .popup-item", { hasText: "Turn On Team Mode" }).click();
  await expect.poll(() => page.evaluate("window.__state.file.tasks.find((t) => t.id === 't-docs').mode")).toBe("team");
  await card.getByLabel("Lead of Rewrite the docs").selectOption("codex-d");
  await card.getByRole("button", { name: "Turn On Team Mode" }).click();
  await card.waitFor({ state: "detached", timeout: 5000 });
  // Told, through the command that tells the task's conversations; not reordered quietly.
  expect(await page.evaluate("window.__calls.task_make_lead?.map((c) => [c.task, c.names[0]])")).toEqual([["t-docs", "codex-d"]]);
  expect(await page.evaluate("(window.__calls.agent_reorder ?? []).filter((c) => c.task === 't-docs').length")).toBe(0);
  expect(await page.evaluate("window.__state.file.agent_order['t-docs'][0]")).toBe("codex-d");
});

scene("reopened with some tasks in Team mode, the card does not call every task Simple and shows those as on", async (open) => {
  const s = simple();
  s.file.tasks.find((t) => t.id === "t-docs").mode = "team";
  const page = await open(s);
  await emitMenu(page, "team-mode");
  const card = page.locator(".team-intro");
  await card.waitFor({ timeout: 5000 });
  expect(await card.locator(".lead-card-sub").textContent()).not.toContain("Every task is in Simple mode");
  const docs = card.getByLabel("Team mode for Rewrite the docs");
  expect(await docs.isChecked()).toBe(true);
  expect(await docs.isDisabled()).toBe(true);
  expect(await card.getByLabel("Team mode for Ship the release").isDisabled()).toBe(false);
});

scene("from the menu, with the first listed task already Team, the keyboard goes to that task's lead picker", async (open) => {
  const s = simple();
  s.file.tasks.find((t) => t.id === "t-release").mode = "team";
  const page = await open(s);
  await emitMenu(page, "team-mode");
  const card = page.locator(".team-intro");
  await card.waitFor({ timeout: 5000 });
  expect(await card.getByLabel("Team mode for Ship the release").isDisabled()).toBe(true);
  await expect.poll(() => page.evaluate("document.activeElement?.getAttribute('aria-label') ?? null")).toBe("Lead of Ship the release");
});

scene("a new person in the welcome guide, or one with no tasks, is not shown the pop-up, and it is settled", async (open) => {
  const empty = state();
  empty.file = { current: null, tasks: [] };
  const page = await open({ ...empty, agents: [], introSeen: false });
  await expect.poll(() => page.evaluate("window.__state.introSeen")).toBe(true);
  expect(await page.locator(".team-intro").count()).toBe(0);
});

scene("Choose Lead… on a task's menu picks the lead of that task", async (open) => {
  const page = await open(state());
  // A task of one conversation has nothing to choose.
  await taskEl(page, "t-solo").click({ button: "right" });
  await page.locator(".ctx-menu .popup-item", { hasText: "Show in Finder" }).waitFor({ timeout: 5000 });
  expect(await page.locator(".ctx-menu .popup-item", { hasText: "Choose Lead…" }).count()).toBe(0);
  await page.keyboard.press("Escape");
  await taskEl(page, "t-docs").locator(".task-row").click({ button: "right" });
  await page.locator(".ctx-menu .popup-item", { hasText: "Choose Lead…" }).click();
  const card = page.locator(".lead-card");
  await card.waitFor({ timeout: 5000 });
  expect(await card.getAttribute("aria-label")).toBe("Choose the lead");
  expect(await card.locator(".lead-card-row").count()).toBe(1);
  const docs = card.getByLabel("Lead of Rewrite the docs");
  // Asked for, so its picker has focus.
  await expect.poll(() => docs.evaluate((e) => e === document.activeElement)).toBe(true);
  await docs.selectOption("codex-d");
  await expect.poll(() => page.evaluate("window.__state.file.agent_order?.['t-docs']")).toEqual(["codex-d", "claude-d"]);
  await shot(page, "6-choose-lead");
  await card.getByRole("button", { name: "Done" }).click();
  await card.waitFor({ state: "detached" });
});

scene("New Task's Mode sets whether new tasks start in Team mode", async (open) => {
  const page = await open(simple());
  await page.locator(".sidebar .new-task").click();
  const mode = page.getByLabel("Mode for new tasks");
  await expect.poll(() => mode.isEnabled(), { timeout: 5000 }).toBe(true);
  expect(await mode.inputValue()).toBe("simple");
  await mode.selectOption("team");
  await expect.poll(() => page.evaluate("window.__state.teamDefault")).toBe(true);
  expect(await page.locator(".mode-picker .perm-hint").textContent()).toBe("One lead; the others report to it, and with Reports back on in the team bar, finished work comes back by itself");
  await shot(page, "7-new-task-mode");
  await page.keyboard.press("Escape");
});

scene("a task list changed outside the app shows once the backend says the file changed (#415)", async (open) => {
  const page = await open(state());
  const name = (id) => taskEl(page, id).locator(".task-name").first().textContent();
  await expect.poll(() => name("t-docs"), { timeout: 5000 }).toBe("Rewrite the docs");
  // Another Shifu command (or a conversation) merges the solo task into the docs one and renames it.
  await page.evaluate(() => {
    const file = window.__state.file;
    const docs = file.tasks.find((t) => t.id === "t-docs");
    docs.name = "Docs and login";
    docs.agents.push("claude-s");
    file.tasks = file.tasks.filter((t) => t.id !== "t-solo");
    file.current = "t-docs";
  });
  await page.waitForTimeout(400);
  expect(await name("t-docs"), "nothing told the page yet").toBe("Rewrite the docs");
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then((m) => m.emit("tasks-changed"))`);
  await expect.poll(() => name("t-docs"), { timeout: 5000 }).toBe("Docs and login");
  await expect.poll(() => taskEl(page, "t-solo").count(), { timeout: 5000 }).toBe(0);
  await shot(page, "6-changed-outside");
});
