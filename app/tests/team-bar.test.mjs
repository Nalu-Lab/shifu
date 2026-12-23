// Run with SHIFU_TEST_CONNECTOR. Glass walls (#364): over a task of several conversations, a bar with one chip each,
// the lead first; hovering a chip shows that conversation's last lines read-only (refreshed while open), a click
// brings its tab to the front, and "Only the lead" closes the task's other tabs while their conversations run on.
// The real main.ts in the browser, against a small backend. SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0team-bar-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "team-bar-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const agentView = (name, title, status = "running", kind = "claude", mark) => ({ name, kind, cwd: "/w/mine", dir_name: "w", branch: null, title,
  status, status_since: 1, last_message: null, exited: status === "exited", mark });
/** Team tasks (`isTeam`): these scenes are about the lead, the team bar and the drawer, as on main before Simple. */
const task = (id, name, created, agents) => ({ id, project: "/w/mine", name, auto_name: false, created_at: created, agents, mode: "team" });
const clis = { agents: ["claude", "codex", "kimi", "qwen"].map((kind) => ({ kind, name: kind, path: "/bin/" + kind, install_url: "https://example.com" })), tmux: "/bin/tmux", shell_read: true };

/** Loads main.ts with a backend that keeps `state` like the native one: tasks, agents, saved layouts. A resume
 *  starts the conversation's process (it is no longer exited), or fails while `state.resumeFails`; one asked for a
 *  conversation that is running is refused, as the native one does. `__hold("agent_resume")` makes later resumes
 *  wait until `__unhold`; `__parked` counts the ones waiting. `cmd + ":return"` holds back only the answer. */
async function start(browser, server, state) {
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1200, height: 700 });
  // A scene can set the page's clock (it runs on from there, and can be moved on): the daily nudge goes by the time
  // of day, and is first checked a minute after start.
  if (state.clock) await page.clock.install({ time: state.clock });
  await page.route("**/team-bar-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "team-bar-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ layouts: {}, resumeFails: false, ...state })};
    // Scenes that exercise the sign-off rows start opted in. The startup regression uses an empty profile.
    if (state.signoffs && !state.freshProfile) localStorage.setItem("shifu.showSignoffs", "1");
    if (state.keepRead) localStorage.setItem("shifu.keepReadQuestions", "1");
    if (state.opened) localStorage.setItem("shifu.waiting-seen", JSON.stringify(state.opened));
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
        case "reply_to_wait": {
          if (state.replyError) throw state.replyError;
          const agent = state.agents.find((a) => a.name === args.name);
          if (!agent || agent.wait_id !== args.waitId || agent.session_id !== args.sessionId || agent.pane_id !== args.paneId || agent.rested) throw "stale_wait";
          if (state.replies?.[args.waitId]) throw "already_answered";
          if (state.replyStatus !== "cancelled") (state.replies ??= {})[args.waitId] = args;
          return state.replyStatus ?? "queued";
        }
        // A shifu ask --you answer (step 4): bound to the question and the wait the press began on; first answer wins.
        case "answer_ask": {
          if (state.answerError) throw state.answerError;
          const agent = state.agents.find((a) => a.name === args.name);
          if ((state.answers ??= {})[args.askId]) throw "already_answered";
          if (!agent || agent.ask?.id !== args.askId || agent.wait_id !== args.waitId || agent.session_id !== args.sessionId || agent.pane_id !== args.paneId) throw "stale_wait";
          state.answers[args.askId] = args;
          return { phase: "queued", input: "answer-" + args.askId + "-1" };
        }
        case "ask_answer_status": {
          if (state.answerStatus === "cancelled") state.answers = {};
          return state.answerStatus ?? "queued";
        }
        // "Not now" (step 5): kept per wait, refused once the wait the row showed is gone, as src/snooze.rs does.
        case "snooze_wait": {
          if (state.snoozeError) throw state.snoozeError;
          const agent = state.agents.find((a) => a.name === args.name);
          if (!agent || agent.wait_id !== args.waitId) throw "stale_wait";
          agent.snoozed_until = args.until;
          return null;
        }
        // "Done, let it rest" (#542): only the finished turn the row showed, as src/rest.rs does.
        case "rest_wait": {
          if (state.restError) throw state.restError;
          const agent = state.agents.find((a) => a.name === args.name);
          if (!agent || agent.wait_id !== args.waitId || agent.wait_kind !== "turn_done" || agent.ask) throw "stale_wait";
          agent.rested = true;
          return null;
        }
        case "signoffs_awaiting": return copy(state.signoffs ?? []);
        // The daily nudge (step 6): the home's last nudge day, as nudge.rs keeps it; off unless a scene gives one.
        case "nudge_claim": {
          if (!state.nudgeHome || state.nudgeHome.day >= args.day) return false;
          state.nudgeHome.day = args.day;
          return true;
        }
        case "wait_reply_status": {
          if (state.replyStatus === "cancelled") state.replies = {};
          return state.replyStatus ?? "queued";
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
        // Each conversation's terminal gets its own PTY id, so a test can tell who receives a key.
        case "term_attach": return { "claude-r": 1, "codex-r": 2, "kimi-r": 3, "qwen-r": 4 }[args.name] ?? 9;
        case "agent_peek": {
          state.peeks = (state.peeks ?? 0) + 1;
          state.reading = (state.reading ?? 0) + 1;
          state.mostReading = Math.max(state.mostReading ?? 0, state.reading);
          const text = state.screens?.[args.name] ?? null;
          return new Promise((done) => setTimeout(() => { state.reading -= 1; done(text); }, state.peekDelayMs ?? 0));
        }
        case "task_set_quiet_reports": { const t = state.file.tasks.find((x) => x.id === args.task); t.quiet_reports = args.quiet; return copy(state.file); }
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
        case "task_goals_get": case "task_record_new": return {};
        case "search_conversations": case "bot_list": case "models_list": return [];
        case "remote_macs_load": return state.remoteMacs ?? [];
        // The memory meter reads warn from this every few seconds: an answer with nothing to warn about.
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        default: return null;
      }
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      if (held[cmd]) await new Promise((go) => held[cmd].push(go));
      // Done now, and its answer held back: what the list says of it can come first.
      const late = held[cmd + ":return"];
      if (!late) return work(cmd, args);
      let result;
      try { result = { ok: work(cmd, args) }; } catch (error) { result = { error }; }
      await new Promise((go) => late.push(go));
      if ("error" in result) throw result.error;
      return result.ok;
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
const solo = task("t-solo", "Fix the login bug", 3, ["claude-s"]);
const agents = () => [
  agentView("claude-r", "Release plan"), agentView("codex-r", "Review release PR", "needs_approval", "codex"),
  { ...agentView("kimi-r", "Changelog", "needs_reply", "kimi", "new"), last_message: "Changelog drafted under Changed." },
  agentView("qwen-r", "Smoke tests", "idle", "qwen"), agentView("claude-s", "Login bug"),
];
const screens = { "codex-r": "Reviewing PR #12\n  ✓ tests pass\nAllow running `npm publish --dry-run`? (y/n)" };
const state = () => ({ agents: agents(), screens, file: { current: "t-release", tasks: [release, solo] } });
const bar = (page) => page.locator(".team-bar");
const tab = (page, title) => page.locator(".dv-tabs-container .dv-tab", { hasText: title });
const everyTitle = ["Release plan", "Review release PR", "Changelog", "Smoke tests"];
const chip = (page, title) => page.locator(".team-chip", { hasText: title });
const tabTitles = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)");
// One window per task (#369): the task's other conversations open in the drawer over the lead's window.
const drawerShows = (page) => page.evaluate("document.querySelector('.agent-drawer:not([hidden]) .agent-drawer-name')?.textContent ?? null");
const inDrawer = (page, title) => expect.poll(() => drawerShows(page), { timeout: 5000 }).toBe(title);
/** Opens `title` from its chip and moves it to a tab of its own. */
const asTab = async (page, title) => {
  await chip(page, title).click();
  await inDrawer(page, title);
  await page.locator(".agent-drawer-tab").click();
  await frontIs(page, title);
};

scene("a task of several shows its team over the tabs, the lead first; a task of one shows none", async (open) => {
  const page = await open(state());
  // The lead has its tab, so the bar lists the others (#386); a lead without a tab is its first chip, marked.
  await expect.poll(() => page.locator(".team-chip .team-chip-name").allTextContents()).toEqual(["Review release PR", "Changelog", "Smoke tests"]);
  expect(await page.locator(".agent-tab.lead").count()).toBe(1);
  expect(await page.locator(".agent-tab.lead .dv-default-tab-content").textContent()).toBe("Release plan");
  expect(await chip(page, "Changelog").locator(".row-lead").isVisible()).toBe(false);
  expect(await chip(page, "Review release PR").getAttribute("class")).toContain("needs-you");
  expect(await chip(page, "Review release PR").locator(".dot").getAttribute("class")).toBe("dot s-needs_approval");
  expect(await chip(page, "Smoke tests").getAttribute("title")).toContain("Idle");
  await shot(page, "1-team-bar");
  // A click opens that conversation in the drawer over the lead's window, not a tab, and the chip says it is on
  // screen.
  await chip(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  expect(await tabTitles(page)).toEqual(["Release plan"]);
  await expect.poll(() => chip(page, "Changelog").getAttribute("aria-pressed")).toBe("true");
  await shot(page, "1b-drawer");
  // Collapsed, the lead's tab goes, and its chip comes first in the bar with the mark.
  await page.locator(".agent-drawer-close").click();
  await tab(page, "Release plan").locator(".dv-default-tab-action").click();
  await page.getByRole("menuitem", { name: /Collapse, Keep Running/ }).click();
  await expect.poll(() => page.locator(".team-chip .team-chip-name").allTextContents()).toEqual(everyTitle);
  expect(await chip(page, "Release plan").locator(".row-lead").isVisible()).toBe(true);
  // The task of one conversation is its own door: no bar.
  await taskEl(page, "t-solo").locator(".row-task").click();
  await expect.poll(() => bar(page).isHidden()).toBe(true);
});

scene("hovering a chip shows its last lines, read again while open, and nothing is read once it closes", async (open) => {
  const page = await open(state());
  await chip(page, "Review release PR").waitFor();
  await chip(page, "Review release PR").hover();
  const peek = page.locator(".team-peek");
  await expect.poll(() => peek.locator(".team-peek-screen").textContent()).toContain("Allow running `npm publish --dry-run`?");
  expect(await peek.locator(".team-peek-name").textContent()).toBe("Review release PR");
  await shot(page, "2-peek");
  // It reads the screen again while open.
  await page.evaluate(`window.__state.screens = { "codex-r": "Published the dry run.\\nDone." }`);
  await expect.poll(() => peek.locator(".team-peek-screen").textContent(), { timeout: 5000 }).toBe("Published the dry run.\nDone.");
  // A conversation with no pane to read shows its last message instead.
  await chip(page, "Changelog").hover();
  await expect.poll(() => peek.locator(".team-peek-screen").textContent()).toBe("Changelog drafted under Changed.");
  // Leaving closes it, and the reading stops.
  await page.mouse.move(600, 600);
  await expect.poll(() => peek.count()).toBe(0);
  const reads = await page.evaluate("window.__state.peeks");
  await page.waitForTimeout(2000);
  expect(await page.evaluate("window.__state.peeks")).toBe(reads);
  // Open in a peek opens it in the drawer.
  await chip(page, "Smoke tests").hover();
  await peek.locator(".team-peek-open").click();
  await inDrawer(page, "Smoke tests");
  expect(await peek.count()).toBe(0);
});

scene("Only the lead closes the task's other tabs; the conversations keep running and reopen from the bar", async (open) => {
  const page = await open(state());
  for (const title of ["Review release PR", "Changelog", "Smoke tests"]) await asTab(page, title);
  await expect.poll(async () => (await tabTitles(page)).length).toBeGreaterThan(1);
  await page.locator(".team-only-lead").click();
  await expect.poll(() => tabTitles(page)).toEqual(["Release plan"]);
  await frontIs(page, "Release plan");
  expect(await page.locator(".team-only-lead").isDisabled()).toBe(true);
  expect(await page.locator(".team-chip .team-chip-name").allTextContents()).toEqual(["Review release PR", "Changelog", "Smoke tests"]);
  expect(await page.evaluate("window.__calls.agent_kill ?? []")).toEqual([]);
  await shot(page, "3-only-lead");
  // One Undo brings all of them back.
  await page.locator(".undo-close button", { hasText: "Undo" }).click();
  await expect.poll(async () => (await tabTitles(page)).sort()).toEqual(["Changelog", "Release plan", "Review release PR", "Smoke tests"]);
  await page.locator(".team-only-lead").click();
  await expect.poll(() => tabTitles(page)).toEqual(["Release plan"]);
  await asTab(page, "Smoke tests");
  await expect.poll(() => page.locator(".team-only-lead").isDisabled()).toBe(false);
});

scene("× on a working conversation requires confirmation and ends only that agent", async (open) => {
  const page = await open(state());
  await tab(page, "Release plan").locator(".dv-default-tab-action").click();
  await page.getByRole("menuitem", { name: /^End / }).click();
  expect(await page.locator(".end-notices .undo-close").count()).toBe(0);
  await page.getByRole("menuitem", { name: /Confirm End/ }).click();
  expect(await page.evaluate("window.__calls.agent_kill ?? []")).toEqual([]);
  await expect.poll(() => page.evaluate("window.__calls.agent_kill ?? []"), { timeout: 9000 }).toEqual([{ name: "claude-r" }]);
});

scene("× offers End with a grace period and Collapse with Undo on the chosen tab", async (open) => {
  const page = await open(state());
  await asTab(page, "Smoke tests");
  await expect.poll(async () => (await tabTitles(page)).sort()).toEqual(["Release plan", "Smoke tests"]);
  const close = tab(page, "Smoke tests").locator(".dv-default-tab-action");
  expect(await close.getAttribute("title")).toBe("Close Conversation…");
  await close.click();
  await page.keyboard.press("Escape");
  expect(await tabTitles(page)).toContain("Smoke tests");
  await close.click();
  await page.getByRole("menuitem", { name: /^End / }).click();
  const ending = page.locator(".end-notices .undo-close");
  expect(await ending.textContent()).toContain("Ending Smoke tests");
  await ending.getByRole("button", { name: "Undo" }).click();
  expect(await tabTitles(page)).toContain("Smoke tests");
  await close.click();
  await page.getByRole("menuitem", { name: /Collapse, Keep Running/ }).click();
  await expect.poll(() => tabTitles(page)).toEqual(["Release plan"]);
  expect(await page.locator(".ctx-menu").count()).toBe(0);
  const undo = page.locator(".undo-notices > .undo-close");
  await expect.poll(() => undo.isVisible()).toBe(true);
  expect(await undo.locator("[role=status]").textContent()).toBe("Collapsed Smoke tests");
  await expect.poll(() => page.locator(".team-chip .team-chip-name").allTextContents()).toEqual(["Review release PR", "Changelog", "Smoke tests"]);
  expect(await page.locator(".end-notices .undo-close").count()).toBe(0);
  await shot(page, "10-collapsed-undo");
  // Undo brings the tab back.
  await undo.locator("button", { hasText: "Undo" }).click();
  await expect.poll(async () => (await tabTitles(page)).sort()).toEqual(["Release plan", "Smoke tests"]);
  expect(await page.evaluate("window.__calls.agent_kill ?? []")).toEqual([]);
  // End, and Collapse, stay on the tab's right-click menu.
  await tab(page, "Smoke tests").click({ button: "right" });
  const items = await page.locator(".ctx-menu .popup-item").allTextContents();
  expect(items.some((t) => t.startsWith("Collapse, Keep Running"))).toBe(true);
  expect(items.some((t) => /^End \S/.test(t))).toBe(true);
  await page.keyboard.press("Escape");
  expect(await page.evaluate("window.__calls.agent_kill ?? []")).toEqual([]);
});

scene("one Undo brings back every tab Only the lead closed, even more than the history keeps", async (open) => {
  const names = Array.from({ length: 23 }, (_, i) => `claude-${i}`);
  const big = task("t-big", "Big team", 1, names);
  const page = await open({ agents: names.map((n, i) => agentView(n, `Helper ${i}`)), screens: {}, file: { current: "t-big", tasks: [big] } });
  await page.locator(`.team-chip[data-agent="claude-1"]`).waitFor();
  for (let i = 1; i < 23; i++) {
    await page.locator(`.team-chip[data-agent="claude-${i}"]`).click();
    await inDrawer(page, `Helper ${i}`);
    await page.locator(".agent-drawer-tab").click();
  }
  await expect.poll(async () => (await tabTitles(page)).length).toBe(23);
  const before = (await tabTitles(page)).sort();
  await page.locator(".team-only-lead").click();
  await expect.poll(() => tabTitles(page)).toEqual(["Helper 0"]);
  await page.locator(".undo-close button", { hasText: "Undo" }).click();
  await expect.poll(async () => (await tabTitles(page)).sort(), { timeout: 8000 }).toEqual(before);
});

scene("a peek whose reads are slower than its refresh still shows them, one read at a time", async (open) => {
  const page = await open({ ...state(), peekDelayMs: 1800 });
  await chip(page, "Review release PR").hover();
  await expect.poll(() => page.locator(".team-peek .team-peek-screen").textContent(), { timeout: 6000 }).toContain("Allow running");
  await page.waitForTimeout(2500);
  expect(await page.evaluate("window.__state.mostReading")).toBe(1);
});

scene("with the sidebar hidden, the team bar leaves the window buttons' corner free", async (open) => {
  const page = await open({ ...state(), agents: [{ ...agentView("claude-r", "A") }, ...agents().slice(1)] });
  await chip(page, "Review release PR").waitFor();
  await page.locator('[aria-label="Hide Sidebar"]').click();
  await expect.poll(() => page.evaluate("document.body.classList.contains('side-hidden')")).toBe(true);
  const hit = await page.evaluate(`(() => {
    const label = document.querySelector(".team-chip .team-chip-name");
    const r = label.getBoundingClientRect();
    return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)?.closest(".team-chip") === label.closest(".team-chip");
  })()`);
  expect(hit).toBe(true);
  await shot(page, "4-side-hidden");
});

scene("a new task's Reports back starts off and the person turns it on from the team bar (#393)", async (open) => {
  const quiet = state();
  quiet.file.tasks = quiet.file.tasks.map((t) => t.id === "t-release" ? { ...t, quiet_reports: true } : t);
  const page = await open(quiet);
  const reports = page.locator(".team-reports");
  await expect.poll(() => reports.textContent()).toBe("Reports back: off");
  expect(await reports.getAttribute("aria-pressed")).toBe("false");
  await reports.click();
  await expect.poll(() => reports.textContent()).toBe("Reports back: on");
  expect(await page.evaluate("window.__calls.task_set_quiet_reports")).toEqual([{ task: "t-release", quiet: false }]);
  expect(await page.evaluate("window.__state.file.tasks.find((t) => t.id === 't-release').quiet_reports")).toBe(false);
});

scene("a task stored before #393 (no switch) keeps Reports back on, and the switch saves the choice", async (open) => {
  const page = await open(state());
  const reports = page.locator(".team-reports");
  await expect.poll(() => reports.textContent()).toBe("Reports back: on");
  expect(await reports.getAttribute("aria-pressed")).toBe("true");
  await reports.click();
  await expect.poll(() => reports.textContent()).toBe("Reports back: off");
  expect(await page.evaluate("window.__calls.task_set_quiet_reports")).toEqual([{ task: "t-release", quiet: true }]);
  expect(await page.evaluate("window.__state.file.tasks.find((t) => t.id === 't-release').quiet_reports")).toBe(true);
  await reports.click();
  await expect.poll(() => reports.textContent()).toBe("Reports back: on");
  await shot(page, "5-reports");
});

scene("what another conversation waits for shows in the lead's window; Answer opens it in the drawer, which closes once answered", async (open) => {
  const waits = state();
  waits.agents = waits.agents.map((a) => a.name === "codex-r" ? { ...a, waiting_for: "npm publish --dry-run" } : a);
  const page = await open(waits);
  await chip(page, "Smoke tests").waitFor();
  expect(await tabTitles(page)).toEqual(["Release plan"]);
  const asks = page.locator(".team-asks");
  await expect.poll(() => asks.isVisible()).toBe(true);
  expect(await page.locator(".team-ask-text").textContent()).toBe("Review release PR: npm publish --dry-run");
  await shot(page, "7-asks");
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  expect(await tabTitles(page)).toEqual(["Release plan"]);
  // While it is in front of the person the line is not needed.
  await expect.poll(() => asks.isHidden()).toBe(true);
  await shot(page, "8-answering");
  // Approved from the drawer: it goes back to work, and the drawer closes by itself.
  await typeInDrawer(page, "y");
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "codex-r" ? { ...a, status: "running", waiting_for: null } : a); import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: 1000, agents: window.__state.agents }))`);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
  // A conversation with a tab of its own opens there; another task closes the drawer.
  await asTab(page, "Smoke tests");
  await tab(page, "Release plan").click();
  await frontIs(page, "Release plan");
  await tab(page, "Smoke tests").click();
  await frontIs(page, "Smoke tests");
  expect(await drawerShows(page)).toBe(null);
  await chip(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  await taskEl(page, "t-solo").locator(".row-task").click();
  await expect.poll(() => drawerShows(page)).toBe(null);
});

const lastKeyTo = (page) => page.evaluate("(window.__calls.pty_write ?? []).at(-1)?.id ?? null");
/** Types into the drawer's terminal once it has the keyboard (it takes it on the next animation frame after opening),
 *  and waits for the keys to reach the program. */
const typeInDrawer = async (page, text) => {
  await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .term-panel, .agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
  const sent = () => page.evaluate("(window.__calls.pty_write ?? []).length");
  const before = await sent();
  await page.keyboard.type(text);
  await expect.poll(sent, { timeout: 5000 }).toBeGreaterThan(before);
};
const emitAgents = (page, change) => page.evaluate(`window.__state.agents = window.__state.agents.map(${change}); import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: Date.now(), agents: window.__state.agents }))`);

/** The parts whose nodes one update of `name` alone replaces (its age changes): a press that began on one of those is
 *  lost in WebKit, the app's engine, though Chromium still sends some of the clicks (#552). A timer's redraw can fall in
 *  it, so callers poll. */
const replacedByUpdate = (page, name) => page.evaluate(`(async () => {
  const replaced = new Set();
  const watch = new MutationObserver((list) => {
    for (const { target, removedNodes } of list) if (removedNodes.length) replaced.add(target.tagName.toLowerCase() + "." + target.className);
  });
  const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
  window.__state.agents = window.__state.agents.map((a) => a.name === "${name}" ? { ...a, status_since: a.status_since - 3600 } : a);
  watch.observe(document.body, { childList: true, subtree: true });
  await emit("agents", { seq: Date.now(), agents: window.__state.agents });
  await new Promise((done) => setTimeout(done, 100));
  watch.disconnect();
  return [...replaced].sort();
})()`);

scene("an update replaces nothing on screen, so a press it lands in keeps its target (#552)", async (open) => {
  const sample = state();
  const asking = askState().agents.find((a) => a.name === "codex-r");
  sample.agents = sample.agents.map((a) => a.name === "codex-r" ? asking : a.name === "claude-s" ? { ...a, status_since: nowSecs() - 60 } : a);
  sample.signoffs = [{ task_id: "t-release", task: "Ship the release", at: nowSecs() - 7200, by: "claude-r", checked: "Built it" }];
  sample.file.tasks.push(task("t-empty", "Plan the trip", 4, []));
  const page = await open(sample);
  // The question's row, a sign-off, the tabs, the team bar with its Answer line, a drawer and the usage meter.
  await expect.poll(() => page.locator(".waiting .ask-option:visible").count()).toBe(3);
  await expect.poll(() => page.locator(".signoff-row").count()).toBe(1);
  await chip(page, "Smoke tests").click();
  await inDrawer(page, "Smoke tests");
  await expect.poll(() => page.locator(".team-asks").isVisible()).toBe(true);
  expect(await page.locator(".limits").isVisible()).toBe(true);
  const age = taskEl(page, "t-solo").locator(".row-state:visible").first();
  const before = await age.textContent();
  await expect.poll(() => replacedByUpdate(page, "claude-s")).toEqual([]);
  // The one thing that changed is drawn all the same.
  expect(await age.textContent()).not.toBe(before);
  // The question read in a tab of its own: the line under its terminal.
  await asTab(page, "Review release PR");
  await expect.poll(() => page.locator(".tab-ask").isVisible(), { timeout: 5000 }).toBe(true);
  await expect.poll(() => replacedByUpdate(page, "codex-r")).toEqual([]);
  // A task with nothing open yet: its buttons stay too.
  await taskEl(page, "t-empty").locator(".task-row").click();
  await expect.poll(() => page.locator(".empty-buttons").isVisible()).toBe(true);
  await expect.poll(() => replacedByUpdate(page, "claude-s")).toEqual([]);
  // Two agents of one's own that trade names look the same as before: the buttons are drawn anew all the same, and
  // open the agent that has the name now.
  const own = async (first, second) => {
    const agents = [[first, "Reviewer"], [second, "Writer"]].map(([kind, name]) => ({ kind, name, path: `/bin/${kind}`, install_url: "" }));
    await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("clis", ${JSON.stringify({ ...clis, agents: [...clis.agents, ...agents] })}))`);
    await expect.poll(() => page.locator(".empty-buttons button", { hasText: "Reviewer" }).getAttribute("data-kind")).toBe(first);
  };
  await own("mine-a", "mine-b");
  await own("mine-b", "mine-a");
  await page.locator(".empty-buttons button", { hasText: "Reviewer" }).click();
  await expect.poll(() => page.evaluate(() => (window.__calls.task_add_agent ?? []).map((c) => c.kind))).toEqual(["mine-b"]);
});

scene("choosing a tab over an open drawer closes it and types into that tab; closing the drawer gives the keyboard back", async (open) => {
  const page = await open(state());
  // The tab in front, chosen with the keyboard elsewhere: the keys go to its terminal, not its header (#386).
  await chip(page, "Smoke tests").waitFor();
  await page.locator(".team-reports").focus();
  await tab(page, "Release plan").click();
  await page.waitForTimeout(300);
  await page.keyboard.type("z");
  await expect.poll(() => lastKeyTo(page)).toBe(1);
  await asTab(page, "Smoke tests");
  await chip(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  await page.waitForTimeout(300);
  await page.keyboard.type("a");
  await expect.poll(() => lastKeyTo(page)).toBe(3);
  // The tab of Smoke tests chosen while Changelog is in the drawer: the drawer goes, the keys go to Smoke tests.
  await tab(page, "Smoke tests").click();
  await expect.poll(() => drawerShows(page)).toBe(null);
  await frontIs(page, "Smoke tests");
  await page.waitForTimeout(300);
  await page.keyboard.type("b");
  await expect.poll(() => lastKeyTo(page)).toBe(4);
  // The tab header itself, clicked while Changelog is in the drawer.
  await chip(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  await tab(page, "Release plan").click();
  await expect.poll(() => drawerShows(page)).toBe(null);
  await frontIs(page, "Release plan");
  await page.waitForTimeout(300);
  await page.keyboard.type("d");
  await expect.poll(() => lastKeyTo(page)).toBe(1);
  expect(await page.evaluate(`import("/src/store.ts").then((m) => m.getActiveAgent())`)).toBe("claude-r");
  // The visible part of the terminal in front, clicked while Changelog is in the drawer: no tab changes.
  await chip(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  // Left of the drawer and below the tab row: the lead's terminal.
  const box = await page.locator(".dock-area").boundingBox();
  expect(await page.evaluate(([x, y]) => !!document.elementFromPoint(x, y)?.closest(".term-panel") && !document.elementFromPoint(x, y)?.closest(".agent-drawer"), [box.x + 100, box.y + 200])).toBe(true);
  await page.mouse.click(box.x + 100, box.y + 200);
  await expect.poll(() => drawerShows(page)).toBe(null);
  await page.waitForTimeout(300);
  await page.keyboard.type("e");
  await expect.poll(() => lastKeyTo(page)).toBe(1);
  expect(await page.evaluate(`import("/src/store.ts").then((m) => m.getActiveAgent())`)).toBe("claude-r");
  await tab(page, "Smoke tests").click();
  await frontIs(page, "Smoke tests");
  // Closed with its button: the keyboard is back in the tab in front, without a click. A press on a button takes it
  // out of the terminal in WebKit, the app's engine; done here in Chromium too.
  await page.evaluate(() => document.addEventListener("mousedown", (e) => {
    if (e.defaultPrevented || !e.target.closest("button")) return;
    document.activeElement.blur();
    e.preventDefault();
  }));
  await chip(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  await page.waitForTimeout(300);
  await page.keyboard.type("x");
  await expect.poll(() => lastKeyTo(page)).toBe(3);
  await page.locator(".agent-drawer-close").click();
  await expect.poll(() => drawerShows(page)).toBe(null);
  await page.waitForTimeout(300);
  await page.keyboard.type("c");
  await expect.poll(() => lastKeyTo(page)).toBe(4);
});

scene("Answer on a question keeps the drawer open until the conversation goes back to work (#412)", async (open) => {
  const quiet = state();
  quiet.agents = quiet.agents.map((a) => a.name === "codex-r" ? { ...a, status: "running", waiting_for: null }
    : a.name === "kimi-r" ? { ...a, mark: "parked" } : a);
  const page = await open(quiet);
  await chip(page, "Smoke tests").waitFor();
  await page.waitForTimeout(500);
  // After the window settled, another conversation finishes on a question.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "needs_reply", status_since: Math.floor(Date.now() / 1000), last_message: "Tests pass. Should I publish now?" } : a`);
  const asks = page.locator(".team-asks");
  await expect.poll(() => asks.isVisible()).toBe(true);
  expect(await page.locator(".team-ask-text").textContent()).toBe("Review release PR: Tests pass. Should I publish now?");
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  // Read (seen after VIEW_SETTLE_MS) and past ANSWERED_CLOSE_MS: it stays open for the answer.
  await page.waitForTimeout(4000);
  expect(await drawerShows(page)).toBe("Review release PR");
  // Answered from the drawer: it goes back to work, and the drawer closes by itself.
  await typeInDrawer(page, "yes\r");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), last_message: null } : a`);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
});

scene("a message Shifu delivers to the conversation being answered (a report or shifu tell) leaves the drawer, the active conversation and the keyboard where they are (#393)", async (open) => {
  const quiet = state();
  quiet.agents = quiet.agents.map((a) => a.name === "codex-r" ? { ...a, status: "needs_reply", mark: "new", waiting_for: null, last_message: "Tests pass. Should I publish now?" }
    : a.name === "kimi-r" ? { ...a, mark: "parked" } : a);
  const page = await open(quiet);
  await chip(page, "Smoke tests").waitFor();
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  await page.waitForTimeout(300);
  // tmux and the program ask the drawer's terminal about itself as it attaches; xterm.js answers by itself (device
  // attributes, cursor position, a colour). Those answers go out to the program but are not the person answering.
  const writes = () => page.evaluate("(window.__calls.pty_write ?? []).filter((w) => w.id === 2).length");
  const before = await writes();
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("pty-data", { id: 2, seq: 900, data: "\x1b[c\x1b[>c\x1b[6n\x1b]11;?\x07" }))`);
  await expect.poll(writes).toBeGreaterThan(before);
  // The person has not typed yet when the lead's shifu tell is pasted into the empty input box and starts a turn.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), last_message: null } : a`);
  // Well past ANSWERED_CLOSE_MS: nothing moved.
  await page.waitForTimeout(3000);
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await page.evaluate(`import("/src/store.ts").then((m) => m.getActiveAgent())`)).toBe("codex-r");
  await typeInDrawer(page, "y");
  await expect.poll(() => lastKeyTo(page)).toBe(2);
  // Typing into it once it is already working does not answer it after the fact, whatever changes next.
  await emitAgents(page, `(a) => a.name === "qwen-r" ? { ...a, status_since: 3000 } : a`);
  await page.waitForTimeout(2500);
  expect(await drawerShows(page)).toBe("Review release PR");
  await typeInDrawer(page, "z");
  await expect.poll(() => lastKeyTo(page)).toBe(2);
  // The person's own answer, once it asks again, still closes it by itself.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "needs_reply", status_since: Math.floor(Date.now() / 1000) + 1, last_message: "Publish?" } : a`);
  await page.waitForTimeout(300);
  await typeInDrawer(page, "yes\r");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000) + 2, last_message: null } : a`);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
});

scene("going back to the latest output, or typing or pasting a draft and erasing it, does not answer a question: a delivered message leaves the drawer and the keyboard (#393)", async (open) => {
  for (const step of ["latest", "draft", "paste"]) {
    const asking = state();
    asking.agents = asking.agents.map((a) => a.name === "codex-r" ? { ...a, status: "needs_reply", mark: "new", wait_id: "q-1", waiting_for: null, last_message: "Which branch?" }
      : a.name === "kimi-r" ? { ...a, mark: "parked" } : a);
    const page = await open(asking);
    await chip(page, "Smoke tests").waitFor();
    await page.locator(".team-ask-answer").click();
    await inDrawer(page, "Review release PR");
    if (step === "latest") {
      // Codex's "Back to latest" sends it Ctrl+End.
      const sent = () => page.evaluate("(window.__calls.pty_write ?? []).filter((w) => w.id === 2).length");
      const before = await sent();
      await page.locator(".agent-drawer .term-scroll-latest").click();
      await expect.poll(sent).toBeGreaterThan(before);
    } else if (step === "draft") {
      await typeInDrawer(page, "main");
      for (let i = 0; i < 4; i++) await page.keyboard.press("Backspace");
    } else {
      // The program asked for bracketed paste; two lines pasted (xterm.js sends their new line as CR inside the
      // brackets), then erased.
      await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("pty-data", { id: 2, seq: 901, data: "\\x1b[?2004h" }))`);
      await typeInDrawer(page, "x");
      await page.keyboard.press("Backspace");
      const sent = () => page.evaluate("(window.__calls.pty_write ?? []).filter((w) => w.id === 2).map((w) => w.data).join('')");
      await page.keyboard.press("Shift");
      await page.evaluate(`(() => {
        const data = new DataTransfer();
        data.setData("text/plain", "one\\ntwo");
        document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
      })()`);
      await expect.poll(sent).toContain("\x1b[200~one\rtwo\x1b[201~");
      for (let i = 0; i < 7; i++) await page.keyboard.press("Backspace");
    }
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), wait_id: undefined, last_message: null } : a`);
    await page.waitForTimeout(3000);
    expect(await drawerShows(page), step).toBe("Review release PR");
    await typeInDrawer(page, "k");
    expect(await lastKeyTo(page), step).toBe(2);
    await page.close();
  }
});

scene("a new question in place of the answered one (another wait id, the same second) waits for its own answer (#393)", async (open) => {
  const asking = state();
  asking.agents = asking.agents.map((a) => a.name === "codex-r" ? { ...a, status: "needs_reply", status_since: 1500, mark: "new", wait_id: "q-1", waiting_for: null, last_message: "Which branch?" }
    : a.name === "kimi-r" ? { ...a, mark: "parked" } : a);
  const page = await open(asking);
  await chip(page, "Smoke tests").waitFor();
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  await typeInDrawer(page, "main\r");
  // Before it went to work on that answer, another question took its place within the same second.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "q-2", last_message: "Push it too?" } : a`);
  await page.waitForTimeout(300);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: 1600, wait_id: undefined, last_message: null } : a`);
  await page.waitForTimeout(3000);
  expect(await drawerShows(page)).toBe("Review release PR");
  await typeInDrawer(page, "k");
  expect(await lastKeyTo(page)).toBe(2);
});

scene("a report reaching the lead runs in the background: the task, the conversation looked at and the keyboard stay (#393)", async (open) => {
  const page = await open(state());
  await chip(page, "Smoke tests").waitFor();
  const active = () => page.evaluate(`import("/src/store.ts").then((m) => m.getActiveAgent())`);
  const current = () => page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`);
  // Looking at a teammate in the drawer when the lead's report comes in and its turn runs and ends.
  await chip(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  await page.waitForTimeout(300);
  const lead = (status, since) => emitAgents(page, `(a) => a.name === "claude-r" ? { ...a, status: "${status}", status_since: ${since}, last_message: "Got it." } : a`);
  await lead("running", 2000);
  await page.waitForTimeout(1500);
  await lead("idle", 2001);
  await page.waitForTimeout(1500);
  expect(await drawerShows(page)).toBe("Changelog");
  expect(await active()).toBe("kimi-r");
  await typeInDrawer(page, "k");
  await expect.poll(() => lastKeyTo(page)).toBe(3);
  // In another task when it comes: that task stays on screen.
  await taskEl(page, "t-solo").locator(".row-task").click();
  await expect.poll(current).toBe("t-solo");
  await expect.poll(active).toBe("claude-s");
  await page.waitForTimeout(500);
  await lead("running", 2002);
  await page.waitForTimeout(1500);
  await lead("idle", 2003);
  await page.waitForTimeout(1500);
  expect(await current()).toBe("t-solo");
  expect(await active()).toBe("claude-s");
  expect(await drawerShows(page)).toBe(null);
  await page.keyboard.type("s");
  await expect.poll(() => lastKeyTo(page)).toBe(9);
});

scene("an approval answered and then a reply within moments: the drawer stays for the reply (#412)", async (open) => {
  const quiet = state();
  quiet.agents = quiet.agents.map((a) => a.name === "kimi-r" ? { ...a, mark: "parked" } : a);
  const page = await open(quiet);
  await chip(page, "Smoke tests").waitFor();
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  // On screen past VIEW_SETTLE_MS, so the reply below counts as seen the moment it arrives.
  await page.waitForTimeout(2500);
  // Approved, and before the drawer's close is due a reply comes in.
  await typeInDrawer(page, "y");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), waiting_for: null } : a`);
  await page.waitForTimeout(300);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "needs_reply", status_since: Math.floor(Date.now() / 1000) + 1, last_message: "Published the dry run. Tag it now?" } : a`);
  // Read, and well past the close delay: still open for the answer.
  await page.waitForTimeout(4500);
  expect(await drawerShows(page)).toBe("Review release PR");
  await typeInDrawer(page, "tag it\r");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000) + 2, last_message: null } : a`);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
});

scene("a reply read in the drawer is seen; the tab in front is the one looked at again once it closes", async (open) => {
  const page = await open(state());
  await chip(page, "Smoke tests").waitFor();
  await emitAgents(page, `(a) => a.name === "kimi-r" ? { ...a, status_since: 1000, last_message: "New changelog." } : a`);
  const seenAt = () => page.evaluate("(window.__calls.seen_save ?? []).at(-1)?.seen?.['kimi-r'] ?? null");
  await page.waitForTimeout(2000);
  expect(await seenAt()).not.toBe(1000);
  await chip(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  expect(await page.evaluate(`import("/src/store.ts").then((m) => m.getActiveAgent())`)).toBe("kimi-r");
  await expect.poll(seenAt, { timeout: 5000 }).toBe(1000);
  await page.locator(".agent-drawer-close").click();
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((m) => m.getActiveAgent())`)).toBe("claude-r");
});

scene("choosing the conversation again while its answered drawer is about to close still lets it close", async (open) => {
  const waits = state();
  waits.agents = waits.agents.map((a) => a.name === "codex-r" ? { ...a, waiting_for: "npm publish --dry-run" } : a);
  const page = await open(waits);
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  await page.waitForTimeout(300);
  await typeInDrawer(page, "y");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", waiting_for: null } : a`);
  await page.waitForTimeout(300);
  await chip(page, "Review release PR").click();
  await expect.poll(() => drawerShows(page), { timeout: 5000 }).toBe(null);
});

/** A saved layout: `names` as tabs of one group, `active` in front. */
const tabsLayout = (names, active = names[0]) => JSON.stringify({
  grid: { root: { type: "branch", data: [{ type: "leaf", data: { views: names, activeView: active, id: "1" }, size: 1000 }], size: 800 },
    width: 1000, height: 800, orientation: "HORIZONTAL" },
  panels: Object.fromEntries(names.map((n) => [n, { id: n, contentComponent: "terminal", tabComponent: "agent", params: { agent: n }, title: n, renderer: "always" }])),
  activeGroup: "1",
});
const chipTitles = (page) => page.locator(".team-chip .team-chip-name").allTextContents();
/** Every place in the window that switches to a conversation: the bar's chips and the tabs. */
const doors = async (page) => [...await chipTitles(page), ...await tabTitles(page)];
const leadTab = (page) => page.locator(".dv-tab .agent-tab.lead .dv-default-tab-content").allTextContents();

scene("each conversation has one place to switch to it: its tab when it has one, else its chip (#386)", async (open) => {
  // The lead-only layout a task opens on (#369): the lead's tab, the others in the bar.
  const page = await open(state());
  await frontIs(page, "Release plan");
  await page.locator(".team-reports").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "9a-lead-only");
  expect(await tabTitles(page)).toEqual(["Release plan"]);
  await expect.poll(() => chipTitles(page)).toEqual(["Review release PR", "Changelog", "Smoke tests"]);
  expect((await doors(page)).sort()).toEqual([...everyTitle].sort());
  // Who leads is on the lead's tab; who needs the person is still marked on its chip.
  expect(await leadTab(page)).toEqual(["Release plan"]);
  expect(await chip(page, "Review release PR").getAttribute("class")).toContain("needs-you");
  // Opened as a tab, a conversation leaves the bar; collapsed again, it comes back in its place.
  await asTab(page, "Changelog");
  await expect.poll(() => chipTitles(page)).toEqual(["Review release PR", "Smoke tests"]);
  expect((await doors(page)).sort()).toEqual([...everyTitle].sort());
  await page.locator(".team-only-lead").click();
  await expect.poll(() => chipTitles(page)).toEqual(["Review release PR", "Changelog", "Smoke tests"]);

  // A saved layout with every conversation as a tab, in an order of the person's own: the tabs are the only row of
  // titles, and the bar keeps its switches.
  const saved = await open({ ...state(), layouts: { "t-release": tabsLayout(["claude-r", "qwen-r", "kimi-r", "codex-r"]) } });
  await frontIs(saved, "Release plan");
  await saved.locator(".team-reports").waitFor();
  await expect.poll(() => tabTitles(saved)).toEqual(["Release plan", "Smoke tests", "Changelog", "Review release PR"]);
  await saved.waitForTimeout(300);
  await shot(saved, "9b-saved-tabs");
  expect(await chipTitles(saved)).toEqual([]);
  expect((await doors(saved)).sort()).toEqual([...everyTitle].sort());
  expect(await leadTab(saved)).toEqual(["Release plan"]);
  // A screen reader hears on each tab what its chip said: the name, the lead, the state.
  await expect.poll(() => tab(saved, "Release plan").getAttribute("aria-label")).toBe("Release plan, lead, Running");
  expect(await tab(saved, "Review release PR").getAttribute("aria-label")).toBe("Review release PR, Needs your approval");
  // Its tooltip says its state and for how long, as the chip's did.
  expect(await saved.locator(".agent-tab.lead").getAttribute("title")).toMatch(/^claude-r \(lead\)\nRunning \S+/);
  expect(await saved.locator(".team-reports").isVisible()).toBe(true);
  expect(await saved.locator(".team-only-lead").isDisabled()).toBe(false);
  // A tab behind still says who waits on the person, and its last lines show on a hover, as a chip's do.
  await expect.poll(() => saved.locator(".team-ask-text").textContent()).toContain("Review release PR");
  await tab(saved, "Review release PR").hover();
  await expect.poll(() => saved.locator(".team-peek .team-peek-screen").textContent()).toContain("Allow running `npm publish --dry-run`?");
  await shot(saved, "9c-tab-peek");
  // The tab in front shows its own screen: no peek over it.
  await saved.mouse.move(600, 600);
  await expect.poll(() => saved.locator(".team-peek").count()).toBe(0);
  await tab(saved, "Release plan").hover();
  await saved.waitForTimeout(700);
  expect(await saved.locator(".team-peek").count()).toBe(0);
  // Only the lead: the others leave the tab strip for the bar, the lead first in both.
  await saved.locator(".team-only-lead").click();
  await expect.poll(() => tabTitles(saved)).toEqual(["Release plan"]);
  await expect.poll(() => chipTitles(saved)).toEqual(["Review release PR", "Changelog", "Smoke tests"]);
});

scene("a tab behind shows its peek from the keyboard too, and a tab low in a split opens it above, inside the window", async (open) => {
  const split = JSON.stringify({
    grid: { root: { type: "branch", data: [
      { type: "leaf", data: { views: ["claude-r"], activeView: "claude-r", id: "1" }, size: 520 },
      { type: "leaf", data: { views: ["kimi-r", "codex-r"], activeView: "kimi-r", id: "2" }, size: 140 },
    ], size: 900 }, width: 900, height: 660, orientation: "VERTICAL" },
    panels: Object.fromEntries(["claude-r", "kimi-r", "codex-r"].map((n) => [n, { id: n, contentComponent: "terminal", tabComponent: "agent", params: { agent: n }, title: n, renderer: "always" }])),
    activeGroup: "1",
  });
  const page = await open({ ...state(), layouts: { "t-release": split } });
  await frontIs(page, "Release plan");
  await expect.poll(() => chipTitles(page)).toEqual(["Smoke tests"]);
  // The keyboard: from the front tab of the lower group to the tab behind it (the tab list's arrow keys).
  await tab(page, "Changelog").click();
  // Clicking its group brings that group's terminal the keyboard on the next frame; then the header is focused itself.
  await page.waitForTimeout(300);
  await tab(page, "Changelog").focus();
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => page.evaluate("document.activeElement?.closest('.dv-tab')?.textContent ?? null")).toBe("Review release PR");
  const peek = page.locator(".team-peek");
  await expect.poll(() => peek.locator(".team-peek-name").textContent()).toBe("Review release PR");
  // That tab sits low in the window: the peek opens above it and stays inside, its Open button reachable.
  const box = await peek.boundingBox();
  const at = await tab(page, "Review release PR").boundingBox();
  expect(box.y + box.height).toBeLessThanOrEqual(at.y);
  expect(box.y).toBeGreaterThanOrEqual(0);
  const openButton = await peek.locator(".team-peek-open").boundingBox();
  expect(openButton.y + openButton.height).toBeLessThanOrEqual(700);
  await shot(page, "9d-split-peek");
  // The keyboard moves on: the peek goes.
  await page.keyboard.press("ArrowLeft");
  await expect.poll(() => peek.count(), { timeout: 3000 }).toBe(0);
});

// #386 made choosing a tab count as opening it, and an opened approval left Waiting for you. Since #422 (Eddie,
// 2026-12-12) an approval or a question stays listed, dimmed, until it is answered; a finished reply still leaves. A
// question leaves too once it was also on screen in front of the person (Eddie, 2026-12-22), unless "Keep read questions
// in Waiting for you" is on in Appearance.
const waitRow = (page, title) => page.locator(".wait-row", { has: page.locator(".wait-task", { hasText: title }) });
const waitRows = (page) => page.evaluate("[...document.querySelectorAll('.wait-row')].map((r) => [r.querySelector('.wait-task').textContent, r.classList.contains('seen')])");
/** The pointer out of the sidebar, over the terminal: while it is over the sidebar's list, a read question keeps its row. */
const away = (page) => page.mouse.move(700, 400);
const badge = (page) => page.evaluate("(window.__calls.set_attention ?? []).at(-1)?.count ?? null");
/** The badge and the list agree, row for row. */
const badgeMatches = (page) => expect.poll(async () => (await badge(page)) === (await waitRows(page)).length).toBe(true);

scene("choosing a tab counts as opening it: its approval stays in Waiting for you, dimmed, until approved (#386, #422)", async (open) => {
  const page = await open({ ...state(), layouts: { "t-release": tabsLayout(["claude-r", "codex-r"]) } });
  await frontIs(page, "Release plan");
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => row.count()).toBe(1);
  // Restoring the layout alone opens nothing.
  await page.waitForTimeout(500);
  expect(await row.getAttribute("class")).not.toContain("seen");
  await tab(page, "Review release PR").click();
  await frontIs(page, "Review release PR");
  await expect.poll(() => row.getAttribute("class")).toContain("seen");
  expect(await waitRows(page)).toEqual([["Review release PR", true]]);
  expect(Number(await row.evaluate((r) => getComputedStyle(r).opacity))).toBeLessThan(1);
  await badgeMatches(page);
  // Approved: it leaves the list and the badge.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: 2, waiting_for: null } : a`);
  await expect.poll(() => row.count()).toBe(0);
  await badgeMatches(page);
  expect(await badge(page)).toBe(0);
});

scene("with read questions kept, Waiting for you keeps an opened question dimmed and drops an opened finished reply; the badge counts the list (#422)", async (open) => {
  const page = await open({ ...state(), keepRead: true });
  await chip(page, "Smoke tests").waitFor();
  // A finished reply waiting at start-up counts as seen on a first run; these two arrive afterwards.
  await emitAgents(page, `(a) => a.name === "qwen-r" ? { ...a, status: "needs_reply", status_since: 1001, last_message: "Smoke tests pass on macOS. Should I run them on Linux too?" }
    : a.name === "kimi-r" ? { ...a, status_since: 1002 } : a`);
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", false], ["Changelog", false]]);
  await badgeMatches(page);
  expect(await badge(page)).toBe(3);
  // The question, opened from its row: it stays, dimmed.
  await waitRow(page, "Smoke tests").click();
  await inDrawer(page, "Smoke tests");
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", true], ["Changelog", false]]);
  await badgeMatches(page);
  expect(await badge(page)).toBe(3);
  await shot(page, "9g-waiting-dimmed");
  // The finished reply, opened from its row: it leaves, and the badge follows.
  await waitRow(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", true]]);
  await badgeMatches(page);
  expect(await badge(page)).toBe(2);
  // ⌘J from here goes to the row not looked at yet, then on to the dimmed one.
  const jump = () => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "jump"))`);
  await jump();
  await inDrawer(page, "Review release PR");
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", true], ["Smoke tests", true]]);
  await jump();
  await inDrawer(page, "Smoke tests");
  // Answered: the question leaves too.
  await emitAgents(page, `(a) => a.name === "qwen-r" ? { ...a, status: "running", status_since: 3, last_message: null } : a`);
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", true]]);
  await badgeMatches(page);
});

scene("a question already waiting when Shifu first starts is not dimmed: nobody has opened it yet (#422)", async (open) => {
  // No saved seen state (`seen_load` answers null): the first-run baseline.
  const asks = state();
  asks.agents = asks.agents.map((a) => a.name === "qwen-r"
    ? { ...a, status: "needs_reply", status_since: 2, last_message: "Smoke tests pass on macOS. Should I run them on Linux too?" } : a);
  const page = await open(asks);
  await chip(page, "Smoke tests").waitFor();
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", false]]);
  await badgeMatches(page);
  // Opened: now it is dimmed. Read a moment later, it counts no more, and its row goes when the pointer leaves the list.
  await waitRow(page, "Smoke tests").click();
  await inDrawer(page, "Smoke tests");
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", true]]);
  await expect.poll(() => badge(page), { timeout: 5000 }).toBe(1);
  await page.waitForTimeout(300);
  expect(await waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", true]]);
  await away(page);
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false]]);
});

const openAppearance = (page) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "appearance"))`);
const keepSwitch = (page) => page.getByRole("checkbox", { name: "Keep read questions in Waiting for you" });

scene("a read question leaves Waiting for you, the badge and ⌘J; its own row and its card in the drawer still have it, and Appearance keeps it", async (open) => {
  const sample = askState();
  sample.agents = sample.agents.map((a) => ({ ...a, status_since: nowSecs() - 600 }));
  sample.agents.push({ ...agentView("kimi-r", "Changelog", "needs_approval", "kimi"), status_since: nowSecs() - 900, waiting_for: "Bash：git push" });
  sample.file.tasks = [{ ...release, agents: ["claude-r", "codex-r", "kimi-r"] }];
  const page = await open(sample);
  await expect.poll(() => waitRows(page)).toEqual([["Changelog", false], ["Review release PR", false]]);
  await taskEl(page, "t-release").locator(".task-disclosure").click();
  const own = taskEl(page, "t-release").locator('[data-agent="codex-r"]');
  await shot(page, "read-1-before");
  for (const title of ["Changelog", "Review release PR"]) {
    await waitRow(page, title).locator(".wait-task").click();
    await inDrawer(page, title);
  }
  // The approval stays, dimmed; the question is gone from the list and the badge a moment later.
  await away(page);
  await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([["Changelog", true]]);
  await badgeMatches(page);
  expect(await badge(page)).toBe(1);
  // Its own row says that it asks.
  expect(await own.locator(".dot").getAttribute("class")).toContain("s-asked");
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "jump"))`);
  await inDrawer(page, "Changelog");
  // Opened again from that row, it is answered above the drawer.
  await own.click();
  await inDrawer(page, "Review release PR");
  const card = page.locator(".agent-drawer-top .ask-reply");
  await expect.poll(() => card.isVisible()).toBe(true);
  await shot(page, "read-2-after");
  // The switch brings it back at once, dimmed, and is off by default.
  await openAppearance(page);
  expect(await keepSwitch(page).isChecked()).toBe(false);
  await keepSwitch(page).check();
  await expect.poll(() => waitRows(page)).toEqual([["Changelog", true], ["Review release PR", true]]);
  await badgeMatches(page);
  await page.waitForTimeout(300);
  await shot(page, "read-3-kept");
  expect(await page.evaluate("localStorage.getItem('shifu.keepReadQuestions')")).toBe("1");
  await keepSwitch(page).uncheck();
  await expect.poll(() => waitRows(page)).toEqual([["Changelog", true]]);
  await badgeMatches(page);
  await page.keyboard.press("Escape");
  await settle(page);
  await card.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answers(page)).toEqual(["ask-you-7"]);
  // Its next question shows as usual.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B", ask: { id: "ask-you-8", question: "And the notes?", options: [] } } : a`);
  await page.evaluate("window.dispatchEvent(new Event('blur'))");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-C", ask: { id: "ask-you-9", question: "And the date?", options: [] } } : a`);
  await expect.poll(() => waitRows(page)).toEqual([["Changelog", true], ["Review release PR", false]]);
});

/** Opens with the conversation that asks in front, the window behind another app: looked at from `look` on, it counts
 *  as read a moment later (store.ts VIEW_SETTLE_MS). */
const askedInFront = async (open, overrides) => {
  const sample = guardedState(overrides);
  sample.file.tasks[0].agents = ["codex-r", "claude-r"];
  const page = await open(sample);
  await frontIs(page, "Review release PR");
  await page.evaluate("window.dispatchEvent(new Event('blur'))");
  // Left before it was read, or read already: either way a new question now is not.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B"${overrides?.ask ? ', ask: { ...a.ask, id: "ask-you-8" }' : ""} } : a`);
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false]]);
  await settle(page);
  return { page, row: waitRow(page, "Review release PR"), look: () => page.evaluate("window.dispatchEvent(new Event('focus'))") };
};
const SETTLED = 2200;

scene("a question read while its reply is typed keeps its row; the text goes to its own wait, and once it is sent or cancelled the row leaves", async (open) => {
  for (const [name, over, calls] of [["Reply text", undefined, replyCalls], ["Other answer", { turn_done: true, wait_kind: "turn_done", ask: asked }, answerCalls]]) {
    const { page, row, look } = await askedInFront(open, over);
    const box = row.getByRole("textbox", { name });
    const begin = async () => {
      if (name === "Reply text") await row.locator(".wait-reply-open").click();
      else await box.click();
      await away(page);
      await look();
      await page.waitForTimeout(SETTLED);
      // Read by now, with nothing typed yet: it waits no more, and the row is as it was, with the box and the keyboard,
      // also while another window is in front.
      await expect.poll(() => badge(page), name).toBe(0);
      for (const event of ["blur", "focus"]) {
        await page.evaluate(`window.dispatchEvent(new Event("${event}"))`);
        await page.waitForTimeout(100);
        expect(await waitRows(page), name).toEqual([["Review release PR", false]]);
      }
      await page.keyboard.type("Build the");
    };
    await begin();
    // The keyboard elsewhere, the text stays.
    await page.locator(".sidebar .new-task").focus();
    await emitAgents(page, "(a) => a");
    await expect.poll(() => waitRows(page), name).toEqual([["Review release PR", true]]);
    expect(await box.inputValue(), name).toBe("Build the");
    expect(await badge(page), name).toBe(0);
    await box.evaluate((e) => { e.focus(); e.setSelectionRange(e.value.length, e.value.length); });
    await page.keyboard.type(" beta");
    await page.keyboard.press("Enter");
    await expect.poll(() => calls(page), name).toHaveLength(1);
    expect((await calls(page))[0]).toMatchObject({ name: "codex-r", waitId: "wait-B", text: "Build the beta" });
    await expect.poll(() => waitRows(page), name).toEqual([]);
    // The next one, cancelled (Other… has no Cancel: left empty).
    await page.evaluate("window.dispatchEvent(new Event('blur'))");
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-C", ask: a.ask && { ...a.ask, id: "ask-you-9" } } : a`);
    await expect.poll(() => waitRows(page), name).toEqual([["Review release PR", false]]);
    await settle(page);
    await begin();
    if (name === "Reply text") {
      await box.press("Escape");
      // The keyboard is on Reply… now, still in the list.
      await expect.poll(() => row.locator(".wait-reply-open").evaluate((e) => e === document.activeElement)).toBe(true);
      await emitAgents(page, "(a) => a");
      expect(await waitRows(page)).toHaveLength(1);
    } else await box.fill("");
    await page.locator(".sidebar .new-task").focus();
    await expect.poll(() => waitRows(page), name).toEqual([]);
    expect(await calls(page), name).toHaveLength(1);
  }
});

scene("reading a question moves nothing under the pointer: a press on its reply's Cancel leaves the next rows' drafts, and its row goes once the pointer has left", async (open) => {
  const sample = guardedState({ status_since: 1 });
  const asks = (name, title, since) => ({ ...agentView(name, title, "needs_reply"), status_since: since, wait_kind: "turn_question", wait_id: `wait-${name}`,
    session_id: `session-${name}`, pane_id: `%${since}`, last_message: "Which release should I build?" });
  sample.agents.push(asks("claude-s", "Fix the login bug", 5), asks("claude-t", "Write the changes", 6));
  sample.file.tasks[0].agents = ["codex-r", "claude-r"];
  sample.file.tasks.push(solo, task("t-notes", "Write the changes", 4, ["claude-t"]));
  const page = await open(sample);
  await frontIs(page, "Review release PR");
  await page.evaluate("window.dispatchEvent(new Event('blur'))");
  await page.setViewportSize({ width: 1200, height: 1000 });
  const titles = ["Review release PR", "Fix the login bug", "Write the changes"];
  await expect.poll(() => waitRows(page)).toEqual(titles.map((title) => [title, false]));
  const rows = titles.map((title) => waitRow(page, title));
  const cancel = (row) => row.getByRole("button", { name: "Cancel", exact: true });
  for (const row of rows) await row.locator(".wait-reply-open").click();
  for (const row of rows.slice(1)) await row.getByRole("textbox").fill("half a thought");
  await page.locator(".sidebar .new-task").focus();
  const [x, y] = centre(await cancel(rows[0]).boundingBox());
  await page.mouse.move(x, y);
  // Without the first row, the second's Cancel would be exactly there, and the third's in its place.
  const tops = await Promise.all(rows.map(async (row) => (await row.boundingBox()).y));
  const next = centre(await cancel(rows[1]).boundingBox());
  expect(Math.abs(next[1] - (tops[1] - tops[0]) - y)).toBeLessThan(2);
  // Read, 30 ms before the press.
  await page.evaluate("window.dispatchEvent(new Event('focus'))");
  await expect.poll(() => badge(page), { timeout: 5000 }).toBe(2);
  await page.waitForTimeout(30);
  await page.mouse.click(x, y);
  const drafts = () => page.evaluate(`[...document.querySelectorAll(".wait-row")].map((row) => row.querySelector(".wait-reply-form input")?.value ?? null)`);
  await expect.poll(drafts).toEqual([null, "half a thought", "half a thought"]);
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await waitRows(page)).toEqual(titles.map((title) => [title, false]));
  await away(page);
  await expect.poll(() => listed(page)).toEqual(titles.slice(1));
  expect(await drafts()).toEqual(["half a thought", "half a thought"]);
});

scene("a question read under a resting pointer keeps its row, also on the pointer's way to a task below, until it leaves the sidebar or another window comes in front", async (open) => {
  const { page, look } = await askedInFront(open);
  // A row that stays, so the pointer does not leave the list with the first.
  await emitAgents(page, `(a) => a.name === "claude-r" ? { ...a, status: "needs_reply", status_since: 500, wait_id: "wait-X", last_message: "Which branch?" } : a`);
  const both = [["Review release PR", false], ["Release plan", false]];
  await expect.poll(() => waitRows(page)).toEqual(both);
  await page.mouse.move(...centre(await waitRow(page, "Review release PR").locator(".wait-task").boundingBox()));
  const read = async () => {
    await look();
    await expect.poll(() => badge(page), { timeout: 5000 }).toBe(1);
    await page.waitForTimeout(300);
    expect(await waitRows(page)).toEqual(both);
  };
  await read();
  await page.evaluate("window.dispatchEvent(new Event('blur'))");
  await expect.poll(() => waitRows(page)).toEqual(both.slice(1));
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-C" } : a`);
  await expect.poll(() => waitRows(page)).toEqual(both);
  // The pointer has not moved since.
  await read();
  // On its way to a task below, which would move up under it.
  const below = taskEl(page, "t-release").locator(".task-row");
  const at = centre(await below.boundingBox());
  await page.mouse.move(...at);
  await page.waitForTimeout(300);
  expect(await waitRows(page)).toEqual(both);
  expect(centre(await below.boundingBox())).toEqual(at);
  await away(page);
  await expect.poll(() => waitRows(page)).toEqual(both.slice(1));
  expect(centre(await below.boundingBox())[1]).toBeLessThan(at[1]);
});

scene("a question opened by 0.4.34, or from a notification with the window behind, stays, dimmed, until it was on screen in front of the person", async (open) => {
  const sample = guardedState({ status_since: 1 });
  sample.agents.push({ ...agentView("claude-s", "Login bug", "needs_reply"), status_since: 5, wait_kind: "turn_question", wait_id: "wait-S", session_id: "session-S", last_message: "Which branch?" });
  sample.file.tasks.push(solo);
  const page = await open({ ...sample, opened: { "codex-r": { session: "session-A", keys: ["needs_reply:wait:wait-A"] } } });
  await page.waitForTimeout(SETTLED);
  expect(await waitRows(page)).toEqual([["Login bug", false], ["Review release PR", true]]);
  await badgeMatches(page);
  await waitRow(page, "Review release PR").locator(".wait-task").click();
  await inDrawer(page, "Review release PR");
  await away(page);
  await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([["Login bug", false]]);
  await badgeMatches(page);
  await page.evaluate("window.dispatchEvent(new Event('blur'))");
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "claude-s" }))`);
  await frontIs(page, "Login bug");
  await page.waitForTimeout(SETTLED);
  expect(await waitRows(page)).toEqual([["Login bug", true]]);
  await badgeMatches(page);
  await page.evaluate("window.dispatchEvent(new Event('focus'))");
  await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([]);
  await badgeMatches(page);
});

scene("a Simple task's tabs are plain, as before 0.4.17: no lead mark, no bold, no peek; a Team task's tabs still have them", async (open) => {
  const layouts = { "t-release": tabsLayout(["claude-r", "qwen-r", "kimi-r", "codex-r"]) };
  const simple = state();
  simple.file.tasks = simple.file.tasks.map(({ mode, ...t }) => t);
  const page = await open({ ...simple, layouts });
  await frontIs(page, "Release plan");
  await expect.poll(() => tabTitles(page)).toEqual(["Release plan", "Smoke tests", "Changelog", "Review release PR"]);
  await page.waitForTimeout(300);
  expect(await leadTab(page)).toEqual([]);
  expect(await page.locator(".agent-tab.needs-you").count()).toBe(0);
  expect(await page.locator(".agent-tab[title*='(lead)']").count()).toBe(0);
  await expect.poll(() => tab(page, "Release plan").getAttribute("aria-label")).toBe("Release plan, Running");
  // Its dot still says it waits on the person.
  expect(await tab(page, "Review release PR").locator(".dot").getAttribute("class")).toContain("s-needs_approval");
  expect(await page.locator(".team-bar").isVisible()).toBe(false);
  await tab(page, "Review release PR").hover();
  await page.waitForTimeout(700);
  expect(await page.locator(".team-peek").count()).toBe(0);
  expect(await page.evaluate("window.__state.peeks ?? 0")).toBe(0);
  await shot(page, "9e-simple-tabs");

  // The same tabs in a Team task: the lead's mark, the bold of one that waits, and its peek.
  const team = await open({ ...state(), layouts });
  await frontIs(team, "Release plan");
  await expect.poll(() => leadTab(team)).toEqual(["Release plan"]);
  expect(await team.locator(".agent-tab.needs-you .dv-default-tab-content").allTextContents()).toContain("Review release PR");
  await tab(team, "Review release PR").hover();
  await expect.poll(() => team.locator(".team-peek .team-peek-name").textContent()).toBe("Review release PR");
});

scene("the Remote Mac popover opens whole above the status bar, and stays whole as it fills in (#413)", async (open) => {
  const page = await open(state());
  await chip(page, "Smoke tests").waitFor();
  await page.locator(".remote-button").click();
  const pop = page.locator(".remote-control-pop");
  await pop.waitFor();
  await page.waitForTimeout(300);
  const anchor = await page.locator(".remote-button").boundingBox();
  const box = await pop.boundingBox();
  // Its form can be reached: taller than the title alone, and above the button, inside the window.
  expect(box.height).toBeGreaterThan(150);
  expect(box.y).toBeGreaterThanOrEqual(4);
  expect(box.y + box.height).toBeLessThanOrEqual(anchor.y);
  expect(await pop.locator(".remote-form button[type=submit]").isVisible()).toBe(true);
  await shot(page, "9-remote-pop");
  // Placed by one function: a resize places it again without squeezing it.
  await page.setViewportSize({ width: 1000, height: 640 });
  await page.waitForTimeout(300);
  const after = await pop.boundingBox();
  expect(after.height).toBeCloseTo(box.height, 0);
});

scene("a conversation an agent moved into a Team task never opened before gets its tab there, next to the lead", async (open) => {
  const placed = state();
  placed.file = { ...placed.file, current: "t-solo", pending_cli_tabs: { "kimi-r": "t-release" } };
  const page = await open(placed);
  await taskEl(page, "t-release").locator(".task-row").click();
  await expect.poll(() => tabTitles(page), { timeout: 8000 }).toEqual(["Release plan", "Changelog"]);
});

const guardedState = (overrides = {}) => {
  const sample = state();
  sample.agents = sample.agents.filter((a) => ["claude-r", "codex-r"].includes(a.name)).map((a) => a.name !== "codex-r" ? a : {
    ...a, status: "needs_reply", wait_kind: "turn_question", wait_id: "wait-A", session_id: "session-A", pane_id: "%2",
    last_message: "Which release should I build?", ...overrides,
  });
  sample.file.tasks = [{ ...release, agents: ["claude-r", "codex-r"] }];
  return sample;
};
const replyCalls = (page) => page.evaluate("window.__calls.reply_to_wait ?? []");
/** The errors told in the sidebar's footer, oldest first. */
const notices = (page) => page.locator(".sidebar-errors .sidebar-error > span").allTextContents();
const listed = (page) => waitRows(page).then((rows) => rows.map(([title]) => title));
/** One-tap buttons take no press that begins within onetap.ts SETTLE_MS of their rows moving (#457): a scene that has
 *  just drawn or changed them waits past it before pressing. */
const settle = (page) => page.waitForTimeout(700);
const centre = (box) => [box.x + box.width / 2, box.y + box.height / 2];

scene("guarded reply sends the typed answer to the exact live wait once, even while delivery is pending", async (open) => {
  const page = await open(guardedState());
  const row = waitRow(page, "Review release PR");
  await row.locator(".wait-reply-open").click();
  await row.getByRole("textbox", { name: "Reply text" }).fill("Cancelled draft");
  await page.evaluate("window.__cancelledReplyForm = document.querySelector('.wait-reply-form')");
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await row.locator(".wait-reply-open").click();
  await row.getByRole("textbox", { name: "Reply text" }).fill("Build the stable release.");
  await page.evaluate("window.__cancelledReplyForm.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))");
  expect(await replyCalls(page)).toHaveLength(0);
  await page.evaluate("window.__hold('reply_to_wait'); window.__replyForm = document.querySelector('.wait-reply-form')");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  const [sent] = await replyCalls(page);
  expect(sent).toMatchObject({ name: "codex-r", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Build the stable release." });
  expect(sent.requestId).toEqual(expect.any(String));
  // A second form submission cannot race the first invoke.
  await page.evaluate("window.__replyForm.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))");
  expect(await replyCalls(page)).toHaveLength(1);
  await page.evaluate("window.__unhold('reply_to_wait')");
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/queued|sending/i);
  await shot(page, "guarded-reply-queued");
});

scene("a replacement wait with the same timestamp cannot receive the old draft", async (open) => {
  const page = await open(guardedState());
  const row = waitRow(page, "Review release PR");
  await row.locator(".wait-reply-open").click();
  await row.getByRole("textbox", { name: "Reply text" }).fill("Answer for wait A");
  await page.evaluate("window.__oldReplyForm = document.querySelector('.wait-reply-form')");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B", last_message: "A different question?" } : a`);
  // The text stays, for the person to send elsewhere or cancel; it goes to no other wait.
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/moved on\. your draft is kept/i);
  expect(await row.getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("Answer for wait A");
  expect(await row.getByRole("button", { name: "Send", exact: true }).isDisabled()).toBe(true);
  await page.evaluate("window.__oldReplyForm.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))");
  expect(await replyCalls(page)).toHaveLength(0);
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await row.locator(".wait-reply-open").click();
  expect(await row.getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("");
  await row.getByRole("textbox", { name: "Reply text" }).fill("Answer for wait B");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ waitId: "wait-B", text: "Answer for wait B" });
});

scene("Reply is limited to identified Claude and Codex turn waits, excluding native tools and old waits", async (open) => {
  for (const overrides of [
    { status: "needs_approval", wait_kind: "approval" },
    { wait_kind: "question_tool", pending_questions: ["Which option?"], pending_question_ids: ["tool-1"] },
    { wait_kind: undefined, wait_id: undefined }, { session_id: null }, { pane_id: undefined },
    { kind: "kimi" }, { exited: true },
  ]) {
    const page = await open(guardedState(overrides));
    await chip(page, "Review release PR").waitFor();
    expect(await page.locator(".wait-reply:not([hidden]) .wait-reply-open").count()).toBe(0);
  }
  for (const kind of ["claude", "codex"]) {
    const page = await open(guardedState({ kind, wait_kind: "turn_done", turn_done: true }));
    await expect.poll(() => page.locator(".wait-reply:not([hidden]) .wait-reply-open").count()).toBe(1);
  }
});

scene("confirmed cancellation and stale rejection permit retry; unknown stays reserved", async (open) => {
  const page = await open({ ...guardedState(), replyStatus: "cancelled" });
  const row = waitRow(page, "Review release PR");
  const send = async (text) => {
    await row.locator(".wait-reply-open").click();
    await row.getByRole("textbox", { name: "Reply text" }).fill(text);
    await row.getByRole("button", { name: "Send", exact: true }).click();
  };
  await send("First attempt");
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/cancelled/i);
  await expect.poll(() => row.locator(".wait-reply-open").isDisabled()).toBe(false);
  expect(await notices(page)).toEqual(["Your reply “First attempt” to “codex-r” was cancelled. Open the original conversation to check."]);
  await page.evaluate("window.__state.replyError = 'stale_wait'");
  await send("Explicit retry");
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/waiting turn changed/i);
  const draft = row.getByRole("textbox", { name: "Reply text" });
  expect(await draft.inputValue()).toBe("Explicit retry");
  expect(await draft.isDisabled()).toBe(false);
  await page.evaluate("window.__state.replyError = null; window.__state.replyStatus = 'unknown'");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/unconfirmed/i);
  expect(await row.locator(".wait-reply-open").isDisabled()).toBe(true);
  expect(await replyCalls(page)).toHaveLength(3);
});

scene("a cancelled queued reply still warns for its original conversation after the wait changes", async (open) => {
  const page = await open(guardedState());
  const row = waitRow(page, "Review release PR");
  await page.evaluate("window.__hold('wait_reply_status')");
  await row.locator(".wait-reply-open").click();
  await row.getByRole("textbox", { name: "Reply text" }).fill("Reply to A");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => page.evaluate("window.__parked('wait_reply_status')")).toBe(1);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a`);
  await page.evaluate("window.__state.replyStatus = 'cancelled'; window.__unhold('wait_reply_status')");
  await expect.poll(() => notices(page)).toEqual(["Your reply “Reply to A” to “codex-r” was cancelled. Open the original conversation to check."]);
  expect(await replyCalls(page)).toHaveLength(1);
  // Not back in a field: B gets a reply of its own.
  expect(await row.locator(".wait-reply-form").count()).toBe(0);
  expect(await row.locator(".wait-reply-open").isDisabled()).toBe(false);
});

scene("a notice that quotes the person's own words outlives the time of an error and four later errors, and goes with its ×", async (open) => {
  const page = await open({ ...guardedState(), replyStatus: "cancelled", clock: Date.now() });
  const row = waitRow(page, "Review release PR");
  await row.locator(".wait-reply-open").click();
  await row.getByRole("textbox", { name: "Reply text" }).fill("Build the beta first");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  const kept = "Your reply “Build the beta first” to “codex-r” was cancelled. Open the original conversation to check.";
  await expect.poll(() => notices(page)).toEqual([kept]);
  await page.clock.fastForward(60_000);
  expect(await notices(page)).toEqual([kept]);
  await page.evaluate(`import("/src/store.ts").then((s) => { for (const e of ["one", "two", "three", "four", "five"]) s.reportError(e); })`);
  expect(await notices(page)).toEqual([kept, "two", "three", "four", "five"]);
  await shot(page, "kept-notice");
  await page.clock.fastForward(60_000);
  expect(await notices(page)).toEqual([kept]);
  await page.locator(".sidebar-errors").getByRole("button", { name: "Close", exact: true }).click();
  expect(await notices(page)).toEqual([]);
  expect(await page.locator(".sidebar-errors").isVisible()).toBe(false);
});

scene("an inline reply editor keeps its conversation on screen until cancelled or its wait is replaced", async (open) => {
  const page = await open(guardedState());
  const row = waitRow(page, "Review release PR");
  const names = () => page.evaluate("(window.__calls.on_screen_set ?? []).at(-1)?.names ?? []");
  await expect.poll(names).not.toContain("codex-r");
  await row.locator(".wait-reply-open").click();
  await expect.poll(names).toContain("codex-r");
  await row.getByRole("textbox", { name: "Reply text" }).fill("Keep this draft");
  await page.evaluate("document.body.classList.add('side-hidden')");
  await emitAgents(page, "(a) => a");
  expect(await names()).toContain("codex-r");
  await page.evaluate("document.body.classList.remove('side-hidden')");
  expect(await row.getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("Keep this draft");
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect.poll(names).not.toContain("codex-r");
  await row.locator(".wait-reply-open").click();
  await expect.poll(names).toContain("codex-r");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a`);
  await expect.poll(names).not.toContain("codex-r");
});

// Decision queue step 2 (Eddie, 2026-12-16): one tap for "Yes, go ahead" and "Continue" on a finished turn; "No" and
// "Stop" open the Reply box so a refusal carries a reason.
const quickShown = (page) => page.locator(".wait-reply-quick button:visible").count();

scene("one tap sends Yes or Continue at once to the wait the row shows", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(4);
  await settle(page);
  await shot(page, "one-tap-row");
  await row.getByRole("button", { name: "Continue", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ name: "codex-r", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Continue" });
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/queued|sending/i);
  // Taken: the other answers wait for the outcome, so a second tap cannot answer the same wait twice.
  expect(await row.getByRole("button", { name: "Yes, go ahead", exact: true }).isDisabled()).toBe(true);
  await row.getByRole("button", { name: "Yes, go ahead", exact: true }).click({ force: true });
  expect(await replyCalls(page)).toHaveLength(1);
});

scene("a tap whose wait changed only by its id sends nothing, and the row says so", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(4);
  await settle(page);
  // The backend already has the next wait (same session, pane, timestamp and text); the window has not heard yet.
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a)`);
  await row.getByRole("button", { name: "Yes, go ahead", exact: true }).click();
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/changed/i);
  expect(await page.evaluate("Object.keys(window.__state.replies ?? {})")).toEqual([]);
  // Once the window hears of wait B, its buttons answer B, and the row still says the earlier tap was not sent.
  await emitAgents(page, "(a) => a");
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/nothing was sent/i);
  await settle(page);
  await row.getByRole("button", { name: "Continue", exact: true }).click();
  await expect.poll(() => page.evaluate("Object.keys(window.__state.replies ?? {})")).toEqual(["wait-B"]);
  expect((await replyCalls(page)).map((c) => c.waitId)).toEqual(["wait-A", "wait-B"]);
});

scene("a new wait that replaces the old one between pressing and releasing a button gets nothing", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(4);
  await settle(page);
  for (const label of ["Yes, go ahead", "No…"]) {
    const box = await row.getByRole("button", { name: label, exact: true }).boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    const next = label === "No…" ? "wait-C" : "wait-B";
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "${next}", last_message: "Question ${next}?" } : a`);
    await expect.poll(() => row.textContent()).toContain(`Question ${next}?`);
    // The same button, now drawn for the new wait, is released: the click lands on it.
    await page.mouse.up();
    await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/wait changed\. nothing was sent/i);
    expect(await row.locator(".wait-reply-form").count()).toBe(0);
  }
  expect(await replyCalls(page)).toHaveLength(0);
  // A press and release on the same wait answers it.
  await settle(page);
  await row.getByRole("button", { name: "Continue", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ waitId: "wait-C", text: "Continue" });
});

scene("Stop or «No» typed over the No start is still no reason", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(4);
  await settle(page);
  await row.getByRole("button", { name: "No…", exact: true }).click();
  const box = row.getByRole("textbox", { name: "Reply text" });
  const send = row.getByRole("button", { name: "Send", exact: true });
  for (const bare of ["Stop", "«No»", "no!"]) {
    await box.fill("");
    await box.pressSequentially(bare);
    expect(await send.isDisabled()).toBe(true);
  }
  await box.pressSequentially(" the notes are wrong");
  expect(await send.isDisabled()).toBe(false);
  await send.click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ waitId: "wait-A", text: "no! the notes are wrong" });
});

scene("No and Stop open the Reply box with their start filled in, and send only with a reason", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(4);
  for (const [label, start] of [["No…", "No, "], ["Stop…", "Stop, "]]) {
    await settle(page);
    await row.getByRole("button", { name: label, exact: true }).click();
    const box = row.getByRole("textbox", { name: "Reply text" });
    expect(await box.inputValue()).toBe(start);
    expect(await quickShown(page)).toBe(0);
    expect(await row.getByRole("button", { name: "Send", exact: true }).isDisabled()).toBe(true);
    expect(await replyCalls(page)).toHaveLength(0);
    if (label === "No…") {
      await row.getByRole("button", { name: "Cancel", exact: true }).click();
      continue;
    }
    await box.pressSequentially("the release notes are wrong");
    await shot(page, "one-tap-stop-reason");
    await row.getByRole("button", { name: "Send", exact: true }).click();
  }
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ waitId: "wait-A", text: "Stop, the release notes are wrong" });
});

scene("no one-tap answers for Antigravity, approvals, question tools, interrupted turns, shifu ask --you questions or waits without an id", async (open) => {
  for (const overrides of [
    { kind: "antigravity", turn_done: true },
    { status: "needs_approval", wait_kind: "approval", turn_done: true },
    { wait_kind: "question_tool", pending_questions: ["Which option?"], pending_question_ids: ["tool-1"], turn_done: true },
    { turn_done: false },
    { wait_kind: undefined, wait_id: undefined, turn_done: true },
    { turn_done: true, ask: { id: "ask-1", question: "Merge it?", options: ["Yes", "No"] } },
  ]) {
    const page = await open(guardedState(overrides));
    await chip(page, "Review release PR").waitFor();
    expect(await quickShown(page)).toBe(0);
    await page.close();
  }
  // Esc on a finished turn keeps its wait id but leaves the turn unfinished: the buttons go at once.
  const page = await open(guardedState({ turn_done: true }));
  await expect.poll(() => quickShown(page)).toBe(4);
  await settle(page);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, turn_done: false } : a`);
  await expect.poll(() => quickShown(page)).toBe(0);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a structured question read in the tab in front has one line under its terminal, which brings its row back unread", async (open) => {
  const sample = askState({ status: "running", wait_id: undefined, ask: null });
  sample.file = { current: "t-one", tasks: [{ ...task("t-one", "Review", 1, ["codex-r"]), mode: undefined }] };
  sample.agents = sample.agents.filter((a) => a.name === "codex-r");
  const page = await open(sample);
  await frontIs(page, "Review release PR");
  const line = page.locator(".tab-ask");
  await page.waitForTimeout(SETTLED);
  expect(await line.isVisible()).toBe(false);
  // Read as it arrives.
  await emitAgents(page, `(a) => ({ ...a, status: "needs_reply", status_since: 50, wait_id: "wait-A", ask: ${JSON.stringify(asked)} })`);
  await expect.poll(() => line.isVisible()).toBe(true);
  expect(await waitRows(page)).toEqual([]);
  expect(await line.locator("span").textContent()).toBe(asked.question);
  expect(await line.locator("button").allTextContents()).toEqual(["Show in Waiting for you"]);
  expect(await line.locator("input").count()).toBe(0);
  await page.waitForTimeout(300);
  await shot(page, "read-4-tab");
  // Behind what a search found, in a sidebar that is hidden, the list is shown again.
  await page.locator(".side-search input").fill("release");
  await expect.poll(() => page.locator(".search-row").count()).toBe(1);
  await page.locator(".side-toggle").click();
  await line.getByRole("button").click();
  await expect.poll(() => waitRow(page, "Review release PR").isVisible()).toBe(true);
  expect(await waitRows(page)).toEqual([["Review release PR", false]]);
  await badgeMatches(page);
  expect(await line.isVisible()).toBe(false);
  expect(await page.locator(".side-search input").inputValue()).toBe("");
  // In front all the while, also as the window goes and comes back, it is not read again.
  await page.evaluate("window.dispatchEvent(new Event('blur')); window.dispatchEvent(new Event('focus'))");
  await page.waitForTimeout(SETTLED);
  expect(await waitRows(page)).toEqual([["Review release PR", false]]);
  await settle(page);
  await waitRow(page, "Review release PR").getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answers(page)).toEqual(["ask-you-7"]);
  await emitAgents(page, working);
  await expect.poll(() => waitRows(page)).toEqual([]);
  expect(await line.isVisible()).toBe(false);
});

scene("a press begun on one question's line under the tab does nothing once another question's line is there", async (open) => {
  const sample = askState();
  sample.agents.push({ ...agentView("claude-s", "Login bug", "needs_reply"), wait_kind: "turn_done", wait_id: "wait-S", session_id: "session-S", ask: { ...asked, id: "ask-you-9" } });
  sample.file = { current: "t-one", tasks: [{ ...task("t-one", "Review", 1, ["codex-r"]), mode: undefined }, solo] };
  const page = await open(sample);
  await frontIs(page, "Review release PR");
  await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([["Login bug", false]]);
  await page.mouse.move(...centre(await page.locator(".tab-ask button").boundingBox()));
  await page.mouse.down();
  await menuItem(page, "jump");
  await frontIs(page, "Login bug");
  await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([]);
  await expect.poll(() => page.locator(".tab-ask").isVisible()).toBe(true);
  await page.mouse.up();
  await page.waitForTimeout(300);
  expect(await waitRows(page)).toEqual([]);
});

scene("a Simple task's row that shows a question read before opens the conversation that asks it, its tab collapsed", async (open) => {
  const sample = guardedState();
  const simple = { ...task("t-one", "Review", 1, ["claude-r", "codex-r"]), mode: undefined };
  sample.agents = sample.agents.map((a) => a.name === "claude-r" ? { ...a, status: "needs_reply", mark: "parked", last_message: "Merged." } : a);
  sample.agents.push(agents().find((a) => a.name === "claude-s"));
  for (const members of [["codex-r"], ["claude-r", "codex-r"]]) {
    const page = await open({ ...sample, file: { current: "t-one", tasks: [{ ...simple, agents: members }, solo] }, layouts: {} });
    await waitRow(page, "Review release PR").click();
    await frontIs(page, "Review release PR");
    await away(page);
    await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([]);
    for (let left = (await tabTitles(page)).length; left > 0; left--) await menuItem(page, "close");
    await expect.poll(() => tabTitles(page)).toEqual([]);
    // Of several, from another task: a click on the open one only folds it.
    if (members.length > 1) {
      await taskEl(page, "t-solo").locator(".task-solo > *").first().click();
      await frontIs(page, "Login bug");
    }
    await taskEl(page, "t-one").locator(members.length > 1 ? ".task-row" : ".task-solo > *").first().click();
    await frontIs(page, "Review release PR");
    expect(await tabTitles(page)).toEqual(["Review release PR"]);
  }
});

const menuItem = (page, item) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "${item}"))`);
// Nothing tells the store of any of these: it asks what is on top of the terminal (`setInView`). In front under one, a
// question counts as opened, as it always did, and so is dimmed.
for (const [what, cover, show, hide] of [
  ["the progress page", ".progress-page", (page) => page.locator(".sidebar .nav-row", { hasText: "Progress" }).click(), (page) => taskEl(page, "t-release").locator(".task-fold").click()],
  ["the Setup Checklist", ".setup-overlay", (page) => menuItem(page, "setup-check"), (page) => page.keyboard.press("Escape")],
  ["the Welcome Guide", ".welcome-guide", (page) => menuItem(page, "welcome-guide"), (page) => page.locator(".welcome-guide").getByRole("button", { name: "Skip", exact: true }).click()],
]) {
  scene(`a question that arrives behind ${what} is dimmed, and leaves once that is gone`, async (open) => {
    const { page, look } = await askedInFront(open);
    await show(page);
    await expect.poll(() => page.locator(cover).isVisible()).toBe(true);
    await look();
    await page.waitForTimeout(SETTLED);
    expect(await waitRows(page)).toEqual([["Review release PR", true]]);
    // The next one, as the window has long been in front.
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-C" } : a`);
    await page.waitForTimeout(SETTLED);
    expect(await waitRows(page)).toEqual([["Review release PR", true]]);
    expect(await badge(page)).toBe(1);
    await hide(page);
    await away(page);
    await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([]);
  });
}

scene("a question the lead asks under a teammate's drawer is dimmed, not gone, by a click on the task's folded line, which leaves the drawer there", async (open) => {
  const page = await open(state());
  await chip(page, "Smoke tests").click();
  await inDrawer(page, "Smoke tests");
  await emitAgents(page, `(a) => a.name === "claude-r" ? { ...a, status: "needs_reply", status_since: 500, wait_kind: "turn_done", wait_id: "wait-L", ask: ${JSON.stringify(asked)} } : a`);
  const both = [["Review release PR", false], ["Release plan", false]];
  await expect.poll(() => waitRows(page)).toEqual(both);
  await taskEl(page, "t-release").locator(".task-fold").click();
  await page.waitForTimeout(SETTLED);
  expect(await drawerShows(page)).toBe("Smoke tests");
  expect(await waitRows(page)).toEqual([both[0], ["Release plan", true]]);
  await badgeMatches(page);
  // The drawer closed, it is the one looked at: read a moment later, and the line under its terminal says it waits.
  await page.locator(".agent-drawer-close").click();
  await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual(both.slice(0, 1));
  expect(await page.locator(".tab-ask span").textContent()).toBe(asked.question);
});

scene("a question that arrives behind a remote Mac is dimmed, and leaves once that is collapsed or disconnected", async (open) => {
  const { page, look } = await askedInFront(open);
  await page.evaluate(`window.confirm = () => true; window.__state.remoteMacs = [{ name: "Far Mac", relay: "http://127.0.0.1:9", host: "${"a".repeat(32)}", credential: { id: "${"b".repeat(32)}", key: "${"c".repeat(64)}" } }]`);
  const button = page.getByRole("button", { name: "Remote Connection" });
  const covered = async () => {
    await page.waitForTimeout(SETTLED);
    expect(await page.locator(".remote-control-workspace").isVisible()).toBe(true);
    expect(await waitRows(page)).toEqual([["Review release PR", true]]);
  };
  await button.click();
  await page.locator(".remote-control-enter").click();
  await look();
  await covered();
  await page.getByRole("button", { name: "Collapse, Use This Mac" }).click();
  await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([]);
  await page.locator(".remote-control[data-minimized], [data-minimized]").first().click();
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-R" } : a`);
  await covered();
  await page.getByRole("button", { name: "Disconnect and return to this Mac" }).click();
  await expect.poll(() => waitRows(page), { timeout: 5000 }).toEqual([]);
});

scene("a question read while the keyboard is on one of its row's buttons keeps the row until the keyboard leaves the list", async (open) => {
  const { page, row, look } = await askedInFront(open);
  await row.getByRole("button", { name: "Not now" }).press("Enter");
  await look();
  await expect.poll(() => badge(page), { timeout: 5000 }).toBe(0);
  await page.waitForTimeout(300);
  expect(await waitRows(page)).toEqual([["Review release PR", false]]);
  expect(await row.getByRole("menu").isVisible()).toBe(true);
  await page.locator(".sidebar .new-task").focus();
  await expect.poll(() => waitRows(page)).toEqual([]);
});

scene("a question read under the press that answers it keeps its row; an answer that fails once the pointer has left is told in a notice, and Mark as Unread lists the question again", async (open) => {
  const { page, row, look } = await askedInFront(open, { turn_done: true, wait_kind: "turn_done", ask: asked });
  await page.evaluate("window.__hold('answer_ask'); window.__state.answerError = 'no luck'");
  await page.mouse.move(...centre(await row.getByRole("button", { name: "Stable", exact: true }).boundingBox()));
  await page.mouse.down();
  await look();
  await expect.poll(() => badge(page), { timeout: 5000 }).toBe(0);
  await page.waitForTimeout(300);
  await page.mouse.up();
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  expect(await listed(page)).toEqual(["Review release PR"]);
  await away(page);
  await expect.poll(() => waitRows(page)).toEqual([]);
  await page.evaluate("window.__unhold('answer_ask')");
  await expect.poll(() => notices(page)).toEqual([expect.stringMatching(/^Your answer to “codex-r” was not sent \(no luck\)/)]);
  expect(await waitRows(page)).toEqual([]);
  await tab(page, "Review release PR").click({ button: "right" });
  await page.getByText("Mark as Unread").click();
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false]]);
  await badgeMatches(page);
  await page.evaluate("delete window.__state.answerError");
  await settle(page);
  await row.getByRole("button", { name: "Beta", exact: true }).click();
  await expect.poll(() => answers(page)).toEqual(["ask-you-8"]);
});

// Decision queue step 4 (Eddie, 2026-12-16): a turn that ended on a `shifu ask --you` question shows it with one button
// per option, a free-text answer and Open, on its Waiting row and above the Answer drawer.
const asked = { id: "ask-you-7", question: "Which release should I build?", options: ["Stable", "Beta", "Both, stable first and the beta a day after it for the testers who asked"] };
const askState = (overrides = {}) => guardedState({ turn_done: true, wait_kind: "turn_done", ask: asked, ...overrides });
const answerCalls = (page) => page.evaluate("window.__calls.answer_ask ?? []");
const answers = (page) => page.evaluate("Object.keys(window.__state.answers ?? {})");

scene("a shifu ask --you question is answered in one tap from its Waiting row", async (open) => {
  const page = await open(askState());
  const row = waitRow(page, "Review release PR");
  const panel = row.locator(".ask-reply");
  await expect.poll(() => panel.isVisible()).toBe(true);
  await settle(page);
  // The row's line is the question; the plain Reply and the step-2 answers give way to its own buttons.
  expect(await row.locator(".wait-what").textContent()).toBe("Which release should I build?");
  expect(await row.locator(".wait-reply").isVisible()).toBe(false);
  expect(await panel.locator(".ask-option").allTextContents()).toEqual(asked.options);
  // A long label is cut on screen, whole in its tooltip.
  const long = panel.locator(".ask-option").nth(2);
  expect(await long.getAttribute("title")).toBe(asked.options[2]);
  expect(await long.evaluate((b) => b.scrollWidth > b.clientWidth)).toBe(true);
  expect(await panel.getByRole("textbox", { name: "Other answer" }).isVisible()).toBe(true);
  expect(await panel.getByRole("button", { name: "Open", exact: true }).isVisible()).toBe(true);
  await shot(page, "ask-row");
  await panel.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  expect((await answerCalls(page))[0]).toEqual({ name: "codex-r", askId: "ask-you-7", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Stable" });
  await expect.poll(() => panel.locator(".ask-status").textContent()).toMatch(/answer queued/i);
  // Taken: a second tap sends nothing more; nothing went the plain reply way.
  await panel.getByRole("button", { name: "Beta", exact: true }).click({ force: true });
  expect(await answerCalls(page)).toHaveLength(1);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a shifu ask --you question is answered in free text above the Answer drawer", async (open) => {
  const page = await open(askState({ waiting_for: "Which release should I build?" }));
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  await expect.poll(() => top.isVisible()).toBe(true);
  expect(await top.locator(".ask-question").textContent()).toBe("Which release should I build?");
  expect(await top.locator(".ask-option").count()).toBe(3);
  await shot(page, "ask-drawer");
  const other = top.getByRole("textbox", { name: "Other answer" });
  await other.fill("Neither yet: wait for the fix in #12");
  await other.press("Enter");
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  expect((await answerCalls(page))[0]).toMatchObject({ askId: "ask-you-7", waitId: "wait-A", text: "Neither yet: wait for the fix in #12" });
  await expect.poll(() => top.locator(".ask-status").textContent()).toMatch(/answer queued/i);
  // Open, from the drawer, gives the keyboard to its terminal.
  await top.getByRole("button", { name: "Open", exact: true }).click();
  expect(await drawerShows(page)).toBe("Review release PR");
});

scene("a stale or already answered question sends nothing, says so, and stays on the list", async (open) => {
  const page = await open(askState());
  const row = waitRow(page, "Review release PR");
  const panel = row.locator(".ask-reply");
  await expect.poll(() => panel.isVisible()).toBe(true);
  await settle(page);
  // The backend already has the next wait; the window has not heard yet.
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a)`);
  await panel.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => panel.locator(".ask-status").textContent()).toMatch(/wait changed\. nothing was sent/i);
  expect(await answers(page)).toEqual([]);
  // Once the window hears of wait B the row is still listed, still says the tap was not sent, and answers B.
  await emitAgents(page, "(a) => a");
  await expect.poll(() => panel.locator(".ask-status").textContent()).toMatch(/nothing was sent/i);
  expect((await waitRows(page)).map(([title]) => title)).toContain("Review release PR");
  // A press that a new wait replaced before its release gets nothing either.
  const box = await panel.getByRole("button", { name: "Beta", exact: true }).boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-C" } : a`);
  await page.waitForTimeout(300);
  await page.mouse.up();
  await expect.poll(() => panel.locator(".ask-status").textContent()).toMatch(/wait changed\. nothing was sent/i);
  expect(await answers(page)).toEqual([]);
  // Answered meanwhile somewhere else (shifu reply, or the drawer): nothing sent, said, and the row stays.
  await page.evaluate(`window.__state.answers = { "ask-you-7": { text: "from the terminal" } }`);
  await settle(page);
  await panel.getByRole("button", { name: "Beta", exact: true }).click();
  await expect.poll(() => panel.locator(".ask-status").textContent()).toMatch(/already answered\. nothing was sent/i);
  expect(await page.evaluate(`window.__state.answers["ask-you-7"].text`)).toBe("from the terminal");
  expect((await waitRows(page)).map(([title]) => title)).toContain("Review release PR");
  await shot(page, "ask-stale");
});

scene("a question from a kind Shifu cannot answer shows the question and Open only", async (open) => {
  const page = await open(askState({ kind: "kimi" }));
  const row = waitRow(page, "Review release PR");
  const panel = row.locator(".ask-reply");
  await expect.poll(() => panel.isVisible()).toBe(true);
  await settle(page);
  expect(await panel.locator(".ask-option:visible").count()).toBe(0);
  expect(await panel.getByRole("textbox", { name: "Other answer" }).isVisible()).toBe(false);
  await panel.getByRole("button", { name: "Open", exact: true }).click();
  await inDrawer(page, "Review release PR");
  expect(await answerCalls(page)).toHaveLength(0);
});

// Answers by button count for the Answer drawer as an answer typed in its terminal (#393): once the conversation goes
// to work on one, the drawer closes by itself; a report delivered meanwhile does not wipe a draft in Other.
const working = `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), wait_id: undefined, ask: null, turn_done: false } : a`;

scene("an ask's option or Other above the drawer answers it: the drawer closes once it goes to work (#393)", async (open) => {
  for (const how of ["option", "other"]) {
    const page = await open(askState({ waiting_for: "Which release should I build?" }));
    await page.locator(".team-ask-answer").click();
    await inDrawer(page, "Review release PR");
    const top = page.locator(".agent-drawer-top .ask-reply");
    await expect.poll(() => top.isVisible()).toBe(true);
    await settle(page);
    if (how === "option") await top.getByRole("button", { name: "Stable", exact: true }).click();
    else {
      const other = top.getByRole("textbox", { name: "Other answer" });
      await other.fill("Neither yet");
      await other.press("Enter");
    }
    await expect.poll(() => answerCalls(page)).toHaveLength(1);
    await emitAgents(page, working);
    await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
    await page.close();
  }
});

scene("Continue on the same wait in Waiting for you answers the drawer's question: it closes once it goes to work (#393)", async (open) => {
  // Its row is still there to press while read questions are kept.
  const page = await open({ ...guardedState({ turn_done: true, wait_kind: "turn_done" }), keepRead: true });
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const row = waitRow(page, "Review release PR");
  await settle(page);
  await row.getByRole("button", { name: "Continue", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect(await drawerShows(page)).toBe("Review release PR");
  await emitAgents(page, working);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
});

scene("a report delivered while someone types in Other above the drawer keeps the drawer, the draft and the keyboard (#393)", async (open) => {
  const page = await open(askState({ waiting_for: "Which release should I build?" }));
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  const other = top.getByRole("textbox", { name: "Other answer" });
  await other.click();
  await page.keyboard.type("Neither yet: wait");
  // The terminal's input box is empty, so the inbox delivers a report: it goes to work, with no question.
  await emitAgents(page, working);
  await page.waitForTimeout(3000);
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await other.inputValue()).toBe("Neither yet: wait");
  expect(await page.evaluate("document.activeElement?.getAttribute('aria-label')")).toBe("Other answer");
  await page.keyboard.type(" for the fix");
  expect(await other.inputValue()).toBe("Neither yet: wait for the fix");
  expect(await top.getByRole("button", { name: "Send", exact: true }).isDisabled()).toBe(true);
  expect(await top.locator(".ask-status").textContent()).toMatch(/draft is kept/i);
  // It is not sent to a wait that is gone.
  await other.press("Enter");
  await page.waitForTimeout(300);
  expect(await answerCalls(page)).toHaveLength(0);
});

for (const how of ["Other", "an option"]) scene(`an answer by ${how} that did not go in does not close the drawer on what is typed next in its terminal, whether the list or the poll says so first (#393)`, async (open) => {
  for (const listFirst of [true, false]) {
    const label = listFirst ? "list first" : "poll first";
    const page = await open(askState({ waiting_for: "Which release should I build?" }));
    await page.locator(".team-ask-answer").click();
    await inDrawer(page, "Review release PR");
    const top = page.locator(".agent-drawer-top .ask-reply");
    const other = top.getByRole("textbox", { name: "Other answer" });
    await settle(page);
    await page.evaluate(`window.__hold("ask_answer_status")`);
    if (how === "Other") { await other.fill("Neither yet"); await other.press("Enter"); }
    else await top.getByRole("button", { name: "Stable", exact: true }).click();
    await expect.poll(() => page.evaluate(`window.__parked("ask_answer_status")`)).toBe(1);
    const question = (on) => emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ask: ${on ? JSON.stringify(asked) : null} } : a`);
    const cancelled = async () => {
      await page.evaluate(`window.__state.answerStatus = "cancelled"; window.__unhold("ask_answer_status")`);
      if (how === "Other") await expect.poll(() => notices(page), label).toEqual(["Your answer “Neither yet” to “codex-r” did not go in. Open the conversation to check."]);
      else await page.waitForTimeout(100);
    };
    await question(false);
    if (!listFirst) await cancelled();
    await question(true);
    await expect.poll(() => other.isDisabled(), label).toBe(false);
    // Not in Other…, whose text keeps the drawer by itself.
    await page.locator(".agent-drawer-body").click();
    await typeInDrawer(page, "Wait");
    // It goes to work on something else: a report, or a message in its terminal.
    await emitAgents(page, working);
    await page.waitForTimeout(2000);
    if (listFirst) await cancelled();
    expect(await drawerShows(page), label).toBe("Review release PR");
    await page.keyboard.type("k");
    await expect.poll(() => lastKeyTo(page), label).toBe(2);
    expect(await answerCalls(page), label).toHaveLength(1);
  }
});

scene("an unsent Other draft does not follow the drawer to another conversation (#393)", async (open) => {
  const sample = askState({ waiting_for: "Which release should I build?" });
  // A third member with nothing asked, to open in the drawer next.
  sample.agents.push(agentView("qwen-r", "Smoke tests", "idle", "qwen"));
  sample.file.tasks = [{ ...release, agents: ["claude-r", "codex-r", "qwen-r"] }];
  const page = await open(sample);
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  const other = top.getByRole("textbox", { name: "Other answer" });
  await other.click();
  await page.keyboard.type("Half an answer");
  await emitAgents(page, working);
  await page.waitForTimeout(500);
  expect(await other.inputValue()).toBe("Half an answer");
  await chip(page, "Smoke tests").click();
  await inDrawer(page, "Smoke tests");
  await page.waitForTimeout(300);
  expect(await top.isVisible()).toBe(false);
  // The field (hidden now, so found by its tag) holds nothing of the other conversation's draft: a notice has it.
  expect(await top.locator("input").inputValue()).toBe("");
  expect(await notices(page)).toEqual(["Your draft “Half an answer” for “codex-r” was not sent."]);
});

scene("the Answer drawer does not close by itself over text left in Other when an option was chosen: it stays with the draft, and closes once that is emptied", async (open) => {
  const page = await open(askState({ waiting_for: "Which release should I build?" }));
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  const other = top.getByRole("textbox", { name: "Other answer" });
  await settle(page);
  await other.fill("Wait for the fix in #12");
  await top.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  await emitAgents(page, working);
  // Well past the moment it closes after an answer (drawer.ts ANSWERED_CLOSE_MS).
  await page.waitForTimeout(2500);
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await other.inputValue()).toBe("Wait for the fix in #12");
  expect(await top.locator(".ask-status").textContent()).toBe("The conversation moved on. Your draft is kept and will not be sent.");
  // Emptied, and typed in again before it closes: it stays.
  await other.fill("");
  await page.waitForTimeout(500);
  await other.fill("After #12");
  await page.waitForTimeout(1800);
  expect(await drawerShows(page)).toBe("Review release PR");
  // Left empty, it closes as usual. Nothing is said of text the person cleared.
  await other.fill("");
  await expect.poll(() => drawerShows(page), { timeout: 5000 }).toBe(null);
  expect(await notices(page)).toEqual([]);
  expect((await answerCalls(page)).map(({ text }) => text)).toEqual(["Stable"]);
});

// #457: a one-tap answer goes only to the conversation and the wait that were under the pointer when the press began.
/** Two finished turns in two tasks: codex-r (older, so listed first) and claude-s right under it. */
const twoFinished = (overrides = {}) => {
  const { lower, ...upper } = overrides;
  const sample = guardedState({ turn_done: true, wait_kind: "turn_done", status_since: 10, ...upper });
  sample.agents.push({
    ...agentView("claude-s", "Login bug", "needs_reply"), status_since: 20, turn_done: true, wait_kind: "turn_done",
    wait_id: "wait-S", session_id: "session-S", pane_id: "%5", last_message: "Should I also fix the logout?", ...lower,
  });
  sample.file.tasks.push(solo);
  return sample;
};
const leaves = (name) => `(a) => a.name === "${name}" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), wait_id: undefined, ask: null, turn_done: false } : a`;


scene("pending sign-offs stay hidden until enabled in Appearance without hiding replies or approvals", async (open) => {
  const sample = twoFinished({ turn_done: false, status: "needs_approval", wait_kind: "approval", lower: { turn_done: false, wait_kind: "turn_question" } });
  sample.freshProfile = true;
  sample.signoffs = [{ task_id: "t-solo", task: "Fix the login bug", at: nowSecs() - 7200, by: "claude-s", checked: "Logged in" }];
  const page = await open(sample);
  const rows = page.locator(".signoff-row");
  const changed = () => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await page.setViewportSize({ width: 720, height: 480 }); // The smallest desktop window.
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "appearance"))`);
  const toggle = page.getByRole("checkbox", { name: "Show sign-offs in the sidebar" });
  expect(await toggle.isChecked()).toBe(false);
  const pop = page.locator(".theme-pop");
  expect(await pop.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight)).toBe(true);
  await pop.locator(".pop-foot button").scrollIntoViewIfNeeded();
  expect(await pop.locator(".pop-foot button").evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight)).toBe(true);
  await changed();
  expect(await page.evaluate("window.__calls.signoffs_awaiting ?? []")).toHaveLength(0);
  expect(await rows.count()).toBe(0);
  await toggle.check();
  await expect.poll(() => rows.count()).toBe(1);
  await toggle.uncheck();
  await changed();
  await expect.poll(() => rows.count()).toBe(0);
  expect(await page.evaluate("window.__calls.signoffs_awaiting")).toHaveLength(1);
  expect(await listed(page)).toEqual(["Review release PR", "Login bug"]);
  await badgeMatches(page);
});

scene("a row that slides under the pointer gets nothing from a press aimed at the row before it (#457)", async (open) => {
  // The regression hunt's scene: the upper row leaves the list, the lower one slides into its place, and a click at the
  // same point went to the lower one, in another task.
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  const [x, y] = centre(await waitRow(page, "Review release PR").getByRole("button", { name: "Yes, go ahead", exact: true }).boundingBox());
  await emitAgents(page, leaves("codex-r"));
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  const lower = waitRow(page, "Login bug");
  await page.mouse.click(x, y);
  await expect.poll(() => lower.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);

  // Pressed on the upper row; it left and the lower one slid in before the release. A browser that sends that click to
  // the button now under the pointer (the press began on a row that is gone) still sends nothing.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "needs_reply", status_since: 10, wait_id: "wait-A2", turn_done: true } : a`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  await page.mouse.move(x, y);
  await page.mouse.down();
  await emitAgents(page, leaves("codex-r"));
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await lower.locator(".wait-reply-status").evaluate((s) => { s.textContent = ""; });
  await page.evaluate(`document.elementFromPoint(${x}, ${y}).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1, clientX: ${x}, clientY: ${y} }))`);
  await page.mouse.up();
  await expect.poll(() => lower.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);

  // Once the list has been still for a moment, a press on the row there answers that row.
  await settle(page);
  await page.mouse.click(x, y);
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ name: "claude-s", waitId: "wait-S", text: "Yes, go ahead" });
});

scene("a question tool's picker answered with a number or Space closes the Answer drawer; arrows and an erased draft, even with a number in it, do not (#457)", async (open) => {
  for (const step of ["1", " ", "arrows", "draft", "numbered draft"]) {
    const asking = state();
    // Claude's AskUserQuestion (or Codex's question tool): a picker, answered with an option's number or Space.
    asking.agents = asking.agents.map((a) => a.name === "codex-r" ? { ...a, status: "needs_reply", mark: "new", wait_id: "q-1", wait_kind: "question_tool", waiting_for: null, last_message: "Which branch?" }
      : a.name === "kimi-r" ? { ...a, mark: "parked" } : a);
    const page = await open(asking);
    await chip(page, "Smoke tests").waitFor();
    await page.locator(".team-ask-answer").click();
    await inDrawer(page, "Review release PR");
    if (step === "arrows") {
      await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
      const writes = () => page.evaluate("(window.__calls.pty_write ?? []).filter((w) => w.id === 2).map((w) => w.data).join('')");
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("ArrowUp");
      await expect.poll(writes).toMatch(/\x1b(\[|O)B.*\x1b(\[|O)A/s);
    } else if (step === "draft") {
      await typeInDrawer(page, "main");
      for (let i = 0; i < 4; i++) await page.keyboard.press("Backspace");
    } else if (step === "numbered draft") {
      // Typed into the picker's free-text field: its space and number are text, not a choice.
      await typeInDrawer(page, "release 2");
      for (let i = 0; i < 9; i++) await page.keyboard.press("Backspace");
    } else {
      await typeInDrawer(page, step);
    }
    await page.waitForTimeout(200);
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), wait_id: undefined, wait_kind: "none", last_message: null } : a`);
    if (step === "1" || step === " ") {
      await expect.poll(() => drawerShows(page), { timeout: 8000, message: JSON.stringify(step) }).toBe(null);
    } else {
      await page.waitForTimeout(3000);
      expect(await drawerShows(page), step).toBe("Review release PR");
    }
    await page.close();
  }
});

// Decision queue step 5 (Eddie, 2026-12-16): "Not now" puts a wait aside until 1 hour, this evening or tomorrow morning;
// it leaves Waiting for you and the Dock badge, and comes back unseen when its time comes. Tasks awaiting the master's
// sign-off are listed read-only: Open shows the task, and the row says to sign in a terminal of one's own.
const snoozeCalls = (page) => page.evaluate("window.__calls.snooze_wait ?? []");
const nowSecs = () => Math.floor(Date.now() / 1000);

scene("Not now snoozes a wait for an hour: it leaves the list and the badge, and comes back unseen when the time passes", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await expect.poll(() => badge(page)).toBe(2);
  await settle(page);
  const row = waitRow(page, "Review release PR");
  await row.getByRole("button", { name: "Not now", exact: true }).click();
  const choices = row.locator(".wait-snooze-menu [role=menuitem]");
  await shot(page, "snooze-menu");
  // Before 17:00 "This evening" is offered too; the hour and the morning always are.
  expect(await choices.allTextContents()).toEqual(expect.arrayContaining(["In an hour", "Tomorrow morning"]));
  // Opening the times does not move the rows (the menu lies over them), so the press on a time is not refused.
  await settle(page);
  const before = nowSecs();
  await row.getByRole("menuitem", { name: "In an hour" }).click();
  await expect.poll(() => snoozeCalls(page)).toHaveLength(1);
  const [call] = await snoozeCalls(page);
  expect(call).toMatchObject({ name: "codex-r", waitId: "wait-A" });
  expect(call.until).toBeGreaterThanOrEqual(before + 3600 - 2);
  expect(call.until).toBeLessThanOrEqual(nowSecs() + 3600 + 2);
  // The list is read again at once: the row leaves, and the badge counts one.
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await expect.poll(() => badge(page)).toBe(1);
  // ⌘J does not take it either: the next wait it would go to, from anywhere, is the other one.
  const nextJump = () => page.evaluate(`Promise.all([import("/src/store.ts"), import("/src/tasks.ts")]).then(([s, t]) => t.nextWaiting(s.getWaitingList(), "codex-r")?.agent.name ?? null)`);
  expect(await nextJump()).toBe("claude-s");
  await shot(page, "snoozed");

  // Time passes: the snooze's time is behind the clock (the backend has not dropped it yet), and the list is sent again.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, snoozed_until: ${nowSecs()} - 1 } : a`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await expect.poll(() => badge(page)).toBe(2);
  expect(await nextJump()).toBe("claude-s");
  // It comes back unseen, with its buttons; nothing was sent to it.
  expect((await waitRows(page))[0]).toEqual(["Review release PR", false]);
  await expect.poll(() => row.getByRole("button", { name: "Yes, go ahead", exact: true }).isVisible()).toBe(true);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a Not now press goes through the one-tap binding: a list change under it, or a wait that changed, snoozes nothing", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  // The upper row leaves just before the press: the lower one's Not now slid under the pointer.
  const [x, y] = centre(await waitRow(page, "Review release PR").getByRole("button", { name: "Not now", exact: true }).boundingBox());
  await emitAgents(page, leaves("codex-r"));
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  const lower = waitRow(page, "Login bug");
  await page.mouse.click(x, y);
  await expect.poll(() => lower.locator(".wait-snooze-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await lower.locator(".wait-snooze-menu").isVisible()).toBe(false);

  // The times open; a new wait replaces the one shown before a time is pressed: the backend refuses, and the row says so.
  await settle(page);
  await lower.getByRole("button", { name: "Not now", exact: true }).click();
  await settle(page);
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S2" } : a)`);
  await lower.getByRole("menuitem", { name: "Tomorrow morning" }).click();
  await expect.poll(() => lower.locator(".wait-snooze-status").textContent()).toMatch(/the wait changed\. nothing was snoozed/i);
  expect(await page.evaluate("window.__state.agents.find((a) => a.name === 'claude-s').snoozed_until")).toBe(undefined);
  expect(await listed(page)).toEqual(["Login bug"]);
});

scene("a times menu that closes because the wait changed lets no click through to the answer buttons it covered", async (open) => {
  // At 10:00 three times are offered (This evening too): the menu reaches down over the next row's answers.
  const page = await open({ ...twoFinished(), clock: new Date(2026, 11, 16, 10, 0).getTime() });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  const upper = waitRow(page, "Review release PR");
  await upper.getByRole("button", { name: "Not now", exact: true }).click();
  await settle(page);
  // Aimed at a time that lies over the rows' answer buttons; the wait is replaced just before the click, which closes
  // the menu and shows what was under it. Not now ends its row, so its times lie over the next row's answers: the
  // point is on one of them, under the menu.
  const menu = await upper.locator(".wait-snooze-menu").boundingBox();
  const inside = ([x, y]) => x > menu.x && x < menu.x + menu.width && y > menu.y && y < menu.y + menu.height;
  const lower = waitRow(page, "Login bug");
  const covered = [];
  for (const name of ["Yes, go ahead", "Continue", "No…", "Stop…"]) {
    const at = centre(await lower.getByRole("button", { name, exact: true }).boundingBox());
    if (inside(at)) covered.push([name, at]);
  }
  expect(covered.length).toBeGreaterThan(0);
  const [label, [x, y]] = covered[0];
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.getAttribute("role")`)).toBe("menuitem");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-A2", status_since: 11 } : a`);
  await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(false);
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe(label);
  await page.mouse.click(x, y);
  await page.waitForTimeout(300);
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await snoozeCalls(page)).toHaveLength(0);
});

scene("Not now keeps a reply typed and not sent: the row is not snoozed until it is sent or cancelled", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  await row.getByRole("button", { name: "Reply…", exact: true }).click();
  await row.getByRole("textbox", { name: "Reply text" }).fill("Build the beta first");
  await settle(page);
  await row.getByRole("button", { name: "Not now", exact: true }).click();
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toMatch(/send or cancel the reply you started first/i);
  expect(await row.locator(".wait-snooze-menu").isVisible()).toBe(false);
  expect(await snoozeCalls(page)).toHaveLength(0);
  expect(await row.getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("Build the beta first");
  // Cancelled: Not now works again.
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await settle(page);
  await row.getByRole("button", { name: "Not now", exact: true }).click();
  await settle(page);
  await row.getByRole("menuitem", { name: "Tomorrow morning" }).click();
  await expect.poll(() => snoozeCalls(page)).toHaveLength(1);
});

// "Done, let it rest" (#542, Eddie 2026-12-16): ends the wait of a finished turn that asks nothing, from the row's own
// Not now menu, so the row is as tall as before.
const restCalls = (page) => page.evaluate("window.__calls.rest_wait ?? []");
const REST = "Done, let it rest";
/** `twoFinished` with turns that ask nothing; `lower` changes Login bug's. */
const finishedAnd = (lower = {}) => twoFinished({ last_message: "The beta is built and checked.", lower: { last_message: "Fixed, with a test.", ...lower } });
/** Opened on `finishedAnd`, with both turns ended just now: what had finished before the app's first start counts as
 *  read (attention.ts `baselineSeen`) and is not listed. */
const openFinished = async (open, lower) => {
  const page = await open(finishedAnd(lower));
  await emitAgents(page, `(a) => a.name === "claude-r" ? a : { ...a, status_since: a.status_since + ${nowSecs() - 600} }`);
  await expect.poll(() => listed(page).then((l) => l.toSorted())).toEqual(["Login bug", "Review release PR"]);
  return page;
};

scene("Done, let it rest ends a finished turn's wait: the row leaves the list and the badge, its next wait shows, and the list does not jump", async (open) => {
  const page = await openFinished(open);
  await page.setViewportSize({ width: 1200, height: 420 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  const top = () => page.evaluate(`document.querySelector(".side-scroll").scrollTop`);
  await scrollTo(page, 10);
  await settle(page);
  const [height, scrolled] = [(await row.boundingBox()).height, await top()];
  // By keyboard alone: Not now, then on past the times.
  await row.getByRole("button", { name: "Not now", exact: true }).focus();
  await page.keyboard.press("Enter");
  const items = row.locator(".wait-snooze-menu [role=menuitem]");
  expect((await items.allTextContents()).at(-1)).toBe(REST);
  expect((await row.boundingBox()).height).toBe(height);
  for (let i = await items.count(); i > 0; i--) await page.keyboard.press("Tab");
  expect(await page.evaluate("document.activeElement?.textContent")).toBe(REST);
  await shot(page, "rest-menu");
  const at = await top();
  await page.keyboard.press("Enter");
  await expect.poll(() => restCalls(page)).toEqual([{ name: "codex-r", waitId: "wait-A" }]);
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await expect.poll(() => badge(page)).toBe(1);
  // Opening the menu may bring it into view; the row leaving moves nothing but what the shorter list has to.
  const most = await page.evaluate(`(() => { const s = document.querySelector(".side-scroll"); return s.scrollHeight - s.clientHeight; })()`);
  expect(scrolled).toBeGreaterThan(0);
  expect(await top()).toBe(Math.min(at, most));
  await shot(page, "rested");
  // Nothing was sent to it or put off.
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await snoozeCalls(page)).toHaveLength(0);
  // Its next turn ends: a new wait, with its own Done, let it rest.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, rested: undefined, wait_id: "wait-A2", status_since: a.status_since + 5 } : a`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await expect.poll(() => badge(page)).toBe(2);
});

scene("Done, let it rest is not offered on a question, an approval or a shifu ask --you, and a wait replaced under the press stays", async (open) => {
  for (const other of [
    { wait_kind: "turn_question", waiting_for: "Ship it?", last_message: "Ship it?" },
    { wait_kind: "approval", status: "needs_approval", waiting_for: "Bash：git push" },
    { ask: { id: "ask-you-1", question: "Ship it", options: ["Yes"] } },
  ]) {
    const page = await openFinished(open, other);
    const row = waitRow(page, "Login bug");
    await row.waitFor();
    await settle(page);
    await row.getByRole("button", { name: "Not now", exact: true }).click();
    await expect.poll(() => row.getByRole("menuitem", { name: "In an hour" }).isVisible()).toBe(true);
    expect(await row.getByRole("menuitem", { name: REST }).count(), JSON.stringify(other)).toBe(0);
    await page.close();
  }
  const page = await openFinished(open);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  await settle(page);
  await row.getByRole("button", { name: "Not now", exact: true }).click();
  await settle(page);
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S2" } : a)`);
  await row.getByRole("menuitem", { name: REST }).click();
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toBe("The wait changed. It was not let rest.");
  // The list with the new wait follows at once in the app: the row still says so.
  await emitAgents(page, "(a) => a");
  await page.waitForTimeout(100);
  expect(await row.locator(".wait-snooze-status").textContent()).toBe("The wait changed. It was not let rest.");
  expect(await page.evaluate("window.__state.agents.some((a) => a.rested)")).toBe(false);
  expect(await listed(page)).toEqual(["Review release PR", "Login bug"]);
  // The new list can also come before the refusal does.
  await settle(page);
  await row.getByRole("button", { name: "Not now", exact: true }).click();
  await settle(page);
  await page.evaluate(`window.__hold("rest_wait")`);
  await row.getByRole("menuitem", { name: REST }).click();
  await emitAgents(page, `(a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S3" } : a`);
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toBe("");
  await page.evaluate(`window.__unhold("rest_wait")`);
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toBe("The wait changed. It was not let rest.");
  expect(await page.evaluate("window.__state.agents.some((a) => a.rested)")).toBe(false);
});

scene("a reply being typed outlives its wait being let rest or snoozed, here or in another window: kept, not sent to a rested turn, gone once cancelled", async (open) => {
  const text = "Build the beta first";
  const box = (row) => row.getByRole("textbox", { name: "Reply text" });
  const status = (row) => row.locator(".wait-reply-status").textContent();
  const refused = async (page, row) => {
    await expect.poll(() => status(row)).toMatch(/let rest\. your draft is kept/i);
    await box(row).press("End");
    await box(row).pressSequentially("!");
    await box(row).press("Enter");
    await expect.poll(() => status(row)).toMatch(/let rest\. your draft is kept/i);
    expect(await box(row).inputValue()).toBe(text + "!");
    expect(await replyCalls(page)).toHaveLength(0);
    // The draft holds the row, which is not waiting: the badge does not count it.
    await expect.poll(() => badge(page)).toBe(1);
    expect(await listed(page)).toHaveLength(2);
    await settle(page);
    await row.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.poll(() => listed(page)).toEqual(["Login bug"]);
    await expect.poll(() => badge(page)).toBe(1);
  };
  // Let rest in another window while the reply is typed here.
  const page = await openFinished(open);
  const row = waitRow(page, "Review release PR");
  await row.getByRole("button", { name: "Reply…", exact: true }).click();
  await box(row).fill(text);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, rested: true } : a`);
  await refused(page, row);

  // The reply is started here while this window's own rest is on its way.
  const own = await openFinished(open);
  const ownRow = waitRow(own, "Review release PR");
  await settle(own);
  await ownRow.getByRole("button", { name: "Not now", exact: true }).click();
  await settle(own);
  await own.evaluate(`window.__hold("rest_wait")`);
  await ownRow.getByRole("menuitem", { name: REST }).click();
  await expect.poll(() => own.evaluate(`window.__parked("rest_wait")`)).toBe(1);
  await ownRow.getByRole("button", { name: "Reply…", exact: true }).click();
  await box(ownRow).fill(text);
  await own.evaluate(`window.__unhold("rest_wait")`);
  await expect.poll(() => own.evaluate(`window.__state.agents.some((a) => a.rested)`)).toBe(true);
  // The watcher's next list (`emitAgents` numbers its lists past the ones the fake `agents_list` answers with).
  await emitAgents(own, "(a) => a");
  await refused(own, ownRow);

  // The rest is in the home, but this window has not heard: the backend refuses, and the text stays.
  const late = await openFinished(open);
  const lateRow = waitRow(late, "Review release PR");
  await lateRow.getByRole("button", { name: "Reply…", exact: true }).click();
  await box(lateRow).fill(text);
  await late.evaluate(`window.__state.agents.find((a) => a.name === "codex-r").rested = true`);
  await box(lateRow).press("Enter");
  await expect.poll(() => status(lateRow)).toMatch(/the waiting turn changed/i);
  expect(await box(lateRow).inputValue()).toBe(text);

  // Snoozed in another window: the wait is still on, so the reply can go to it.
  const snoozed = await openFinished(open);
  const snoozedRow = waitRow(snoozed, "Review release PR");
  await snoozedRow.getByRole("button", { name: "Reply…", exact: true }).click();
  await box(snoozedRow).fill(text);
  await emitAgents(snoozed, `(a) => a.name === "codex-r" ? { ...a, snoozed_until: ${nowSecs() + 3600} } : a`);
  await snoozed.waitForTimeout(100);
  expect(await box(snoozedRow).inputValue()).toBe(text);
  await box(snoozedRow).press("Enter");
  await expect.poll(() => replyCalls(snoozed)).toHaveLength(1);
  expect((await replyCalls(snoozed))[0]).toMatchObject({ name: "codex-r", waitId: "wait-A", text });
});

scene("a typed reply stays with its row whatever takes the row off the list, says why it cannot go, and goes to its own wait once it can", async (open) => {
  const text = "Build the beta first";
  const start = async (lower) => {
    const page = await openFinished(open, lower);
    const row = waitRow(page, "Review release PR");
    await row.getByRole("button", { name: "Reply…", exact: true }).click();
    await row.getByRole("textbox", { name: "Reply text" }).fill(text);
    return { page, row, box: row.getByRole("textbox", { name: "Reply text" }), send: row.getByRole("button", { name: "Send", exact: true }),
      says: () => row.locator(".wait-reply-status").textContent(),
      become: (change) => emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ...${JSON.stringify(change)} } : a`) };
  };

  // Snoozed elsewhere with its conversation in front, then its time comes: looked at, it counts as read and is off the
  // list, but not its text.
  const back = await start();
  await back.page.evaluate("document.querySelector('.wait-reply-form input').dataset.same = 'yes'");
  const until = nowSecs() + 8;
  await back.become({ snoozed_until: until });
  await expect.poll(() => badge(back.page)).toBe(1);
  await asTab(back.page, "Review release PR");
  expect(nowSecs()).toBeLessThan(until);
  // Past its time, and the moment a conversation in front takes to count as read.
  await back.page.waitForTimeout((until - nowSecs()) * 1000 + 3000);
  await emitAgents(back.page, "(a) => a");
  expect(await badge(back.page)).toBe(1);
  expect(await back.box.inputValue()).toBe(text);
  expect(await back.box.getAttribute("data-same")).toBe("yes");
  expect(await back.send.isDisabled()).toBe(false);
  await back.box.press("Enter");
  await expect.poll(() => replyCalls(back.page)).toHaveLength(1);
  expect((await replyCalls(back.page))[0]).toMatchObject({ waitId: "wait-A", text });
  await expect.poll(() => listed(back.page)).toEqual(["Login bug"]);

  // A question Codex asked is read from its transcript after the reply was begun, and answered; then its pane cannot
  // be read, it is in no list at all, and it is back.
  const { page, row, box, send, says, become } = await start();
  await box.focus();
  for (const [change, why] of [
    [{ pending_questions: ["Which branch?"], pending_question_ids: ["q-1"] }, /asks a question.*draft is kept/i],
    [{ pending_questions: [], pending_question_ids: [], exited: true }, /cannot be reached.*draft is kept/i],
  ]) {
    await become(change);
    await expect.poll(says).toMatch(why);
    expect(await box.inputValue()).toBe(text);
    expect(await send.isDisabled()).toBe(true);
    await page.evaluate("document.querySelector('.wait-reply-form').dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))");
    // It goes on being typed, with the keyboard where it was.
    expect(await box.evaluate((e) => e === document.activeElement)).toBe(true);
  }
  await page.evaluate(`window.__gone = window.__state.agents.find((a) => a.name === "codex-r"); window.__state.agents = window.__state.agents.filter((a) => a !== window.__gone)`);
  await emitAgents(page, "(a) => a");
  await page.waitForTimeout(100);
  expect(await box.inputValue()).toBe(text);
  expect(await send.isDisabled()).toBe(true);
  await page.evaluate("window.__state.agents.push({ ...window.__gone, exited: false })");
  await emitAgents(page, "(a) => a");
  await expect.poll(() => send.isDisabled()).toBe(false);
  expect(await says()).toBe("");
  expect(await replyCalls(page)).toHaveLength(0);
  // It went back to work: never sent, and gone from the sidebar once cancelled.
  await become({ status: "running", wait_id: undefined, wait_kind: "none" });
  await expect.poll(says).toMatch(/moved on\. your draft is kept/i);
  await expect.poll(() => badge(page)).toBe(1);
  await settle(page);
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a kept editor emptied and typed in again, with new lists in between, is still for its own wait; left empty, its row goes", async (open) => {
  const ask = { id: "ask-you-1", question: "Merge PR 12?", options: ["Yes, merge", "Not yet"] };
  for (const [label, over] of [["Reply text", {}], ["Other answer", { ask }]]) {
    const page = await openFinished(open);
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ...${JSON.stringify(over)} } : a`);
    const row = waitRow(page, "Review release PR");
    const box = row.getByRole("textbox", { name: label });
    if (label === "Reply text") await row.getByRole("button", { name: "Reply…", exact: true }).click();
    await box.fill("Yes");
    const away = (on) => emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, exited: ${on}, status: "${on ? "exited" : "needs_reply"}" } : a`);
    const again = async () => { await emitAgents(page, "(a) => a"); await page.waitForTimeout(100); };
    await away(true);
    await expect.poll(() => badge(page)).toBe(1);
    // Emptied, and a new list comes before the next key.
    await box.press("ControlOrMeta+a");
    await page.keyboard.press("Backspace");
    await again();
    await page.keyboard.type("No, wait");
    await again();
    expect(await box.inputValue(), label).toBe("No, wait");
    // Emptied as its wait comes back.
    await box.press("ControlOrMeta+a");
    await page.keyboard.press("Backspace");
    await away(false);
    await expect.poll(() => badge(page)).toBe(2);
    await page.keyboard.type("No, wait for CI");
    await again();
    expect(await box.inputValue(), label).toBe("No, wait for CI");
    expect(await row.getByRole("button", { name: "Send", exact: true }).isDisabled(), label).toBe(false);
    // Left empty while away, it holds nothing.
    await away(true);
    await expect.poll(() => badge(page)).toBe(1);
    await box.press("ControlOrMeta+a");
    await page.keyboard.press("Backspace");
    await box.evaluate((e) => e.blur());
    await expect.poll(() => listed(page), label).toEqual(["Login bug"]);
    expect(await page.evaluate("[window.__calls.reply_to_wait, window.__calls.answer_ask].flatMap((c) => c ?? [])")).toEqual([]);
  }
});

const drafts = (page) => page.evaluate(`import("/src/store.ts").then((s) => [...s.conversationsWithDrafts()])`);
/** The three fields a text is typed in, each with its call, and how its panel looks when it holds nothing. */
const typedFields = {
  "the sidebar's Reply": { cmd: "reply_to_wait", poll: "wait_reply_status", error: "replyError", status: "replyStatus", over: {}, name: "Reply text",
    at: (page) => waitRow(page, "Review release PR").locator(".wait-reply") },
  "the sidebar's Other": { cmd: "answer_ask", poll: "ask_answer_status", error: "answerError", status: "answerStatus", over: { ask: { id: "ask-you-1", question: "Merge PR 12?", options: ["Yes, merge"] } }, name: "Other answer",
    at: (page) => waitRow(page, "Review release PR").locator(".ask-reply") },
  "the drawer's Other": { cmd: "answer_ask", poll: "ask_answer_status", error: "answerError", status: "answerStatus", over: { ask: { id: "ask-you-1", question: "Merge PR 12?", options: ["Yes, merge"] } }, name: "Other answer", drawer: true,
    at: (page) => page.locator(".agent-drawer-top .ask-reply") },
};
/** Opens `field` on codex-r's finished turn, and sends `text` from it (`send`) while the call's return or its poll is held back. */
const openField = async (open, field) => {
  const page = await openFinished(open);
  const become = async (change) => { await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ask: null, ...${JSON.stringify(change)} } : a`); await page.waitForTimeout(100); };
  const waits = { status: "needs_reply", wait_id: "wait-A", wait_kind: "turn_done", turn_done: true, ...field.over };
  await become(waits);
  const row = waitRow(page, "Review release PR");
  if (field.drawer) {
    await chip(page, "Review release PR").click();
    // It gives the keyboard to its terminal as it opens: typed in the field after that.
    await expect.poll(() => page.evaluate(`!!document.activeElement?.closest(".agent-drawer-body")`)).toBe(true);
  } else if (field.cmd === "reply_to_wait") await row.getByRole("button", { name: "Reply…", exact: true }).click();
  const panel = field.at(page);
  const box = panel.getByRole("textbox", { name: field.name });
  return { page, row, panel, box, become, waits,
    send: async (text, held = field.poll) => {
      await box.fill(text);
      expect(await drafts(page)).toEqual(["codex-r"]);
      await page.evaluate(`window.__hold("${field.poll}"); window.__hold("${held}")`);
      await box.press("Enter");
      await expect.poll(() => page.evaluate(`window.__parked("${held}")`)).toBe(1);
    },
    works: () => become({ status: "running", wait_id: null, wait_kind: "none", turn_done: false }),
    another: () => become({ ...waits, ...field.over.ask ? { ask: { ...field.over.ask, id: "ask-you-2", question: "Merge PR 13?" } } : { wait_id: "wait-B" } }),
    calls: () => page.evaluate(`(window.__calls.${field.cmd} ?? []).length`),
    shown: () => field.drawer ? panel.isVisible() : listed(page).then((l) => l.includes("Review release PR")),
    sendOff: () => panel.getByRole("button", { name: "Send", exact: true }).isDisabled() };
};
for (const [where, field] of Object.entries(typedFields)) scene(`text sent from ${where} is no draft whichever comes first, the list or the call's return, and is one again when it was refused`, async (open) => {
  const text = "Build the beta first";
  for (const taken of [true, false]) for (const listFirst of [true, false]) {
    const label = `${taken ? "taken" : "refused"}, ${listFirst ? "list" : "return"} first`;
    const { page, panel, box, become, waits, send, works, calls, shown, sendOff } = await openField(open, field);
    if (!taken) await page.evaluate(`window.__state.${field.error} = "stale_wait"`);
    await send(text, field.cmd + ":return");
    // On its way: no draft, and not to be sent twice.
    if (listFirst) await works();
    expect(await drafts(page), label).toEqual([]);
    expect([await box.inputValue(), await box.isDisabled()], label).toEqual([text, true]);
    await box.evaluate((e) => e.form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
    expect(await calls(), label).toBe(1);
    await page.evaluate(`window.__unhold("${field.cmd}:return")`);
    if (!listFirst) { await page.waitForTimeout(100); await works(); }
    await expect.poll(() => badge(page)).toBe(1);
    await expect.poll(shown, label).toBe(!taken);
    expect(await drafts(page), label).toEqual(taken ? [] : ["codex-r"]);
    if (taken) continue;
    expect(await box.inputValue(), label).toBe(text);
    expect(await panel.locator(".wait-reply-status, .ask-status").textContent(), label).toMatch(/draft is kept/i);
    expect(await sendOff(), label).toBe(true);
    // Its wait is back: it can be sent, once more.
    await page.evaluate(`window.__state.${field.error} = null`);
    await become(waits);
    await expect.poll(sendOff, label).toBe(false);
    expect(await box.inputValue(), label).toBe(text);
    await box.press("Enter");
    await expect.poll(calls, label).toBe(2);
    await expect.poll(() => drafts(page), label).toEqual([]);
  }
});
/** What the screen may show by the time the backend says what became of a text sent from there. */
const byThen = {
  "its panel as it was": async () => {},
  "another question in its place": ({ another }) => another(),
  "its row or panel gone": ({ works }) => works(),
  "a sidebar search on, and another question": async ({ page, another }) => { await page.locator(".side-search-input").fill("Login"); await another(); },
};
for (const [where, field] of Object.entries(typedFields)) scene(`text sent from ${where}, queued and then cancelled is quoted in a notice whatever the screen shows by then, and never comes back into a field`, async (open) => {
  const text = "Build the beta first";
  for (const [label, change] of Object.entries(byThen)) {
    const on = await openField(open, field);
    const { page, row, box, become, waits, send } = on;
    await send(text);
    await change(on);
    expect(await notices(page), label).toEqual([]);
    await page.evaluate(`window.__state.${field.status} = "cancelled"; window.__unhold("${field.poll}")`);
    await expect.poll(() => notices(page), label).toEqual([expect.stringContaining(`“${text}” to “codex-r”`)]);
    expect(await drafts(page), label).toEqual([]);
    await page.locator(".side-search-input").fill("");
    // Asked again: answered with an empty field, as on a new wait.
    await become(waits);
    if (field.cmd === "reply_to_wait") {
      expect(await row.locator(".wait-reply-form").count(), label).toBe(0);
      await row.getByRole("button", { name: "Reply…", exact: true }).click();
    }
    expect([await box.inputValue(), await box.isDisabled()], label).toEqual(["", false]);
    expect(await notices(page), label).toHaveLength(1);
  }
});

scene("a queued reply whose row left and came back is quoted all the same when the new row hears that it was cancelled", async (open) => {
  const { page, row, box, become, waits, works } = await openField(open, typedFields["the sidebar's Reply"]);
  await box.fill("Build the beta first");
  await box.press("Enter");
  // Its row has asked once, and would ask again in ten seconds.
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/queued/i);
  await works();
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await page.evaluate(`window.__state.replyStatus = "cancelled"`);
  await become(waits);
  await expect.poll(() => notices(page)).toEqual([expect.stringContaining("“Build the beta first” to “codex-r”")]);
  await expect.poll(() => row.locator(".wait-reply-open").isDisabled()).toBe(false);
});

for (const where of ["the sidebar's Other", "the drawer's Other"]) scene(`text sent from ${where} whose field another question took before the call failed is quoted in a notice`, async (open) => {
  const text = "Build the beta first";
  for (const [label, change] of Object.entries({
    "another question, then its row or panel gone": async ({ another, works }) => { await another(); await works(); },
    "a sidebar search on, and another question": byThen["a sidebar search on, and another question"],
  })) {
    const on = await openField(open, typedFields[where]);
    const { page, send, become, waits, box } = on;
    await page.evaluate(`window.__state.answerError = "no route"`);
    await send(text, "answer_ask:return");
    await change(on);
    await page.evaluate(`window.__unhold("answer_ask:return")`);
    await expect.poll(() => notices(page), label).toEqual([`Your answer “${text}” to “codex-r” was not sent (no route). Open the conversation to check.`]);
    await page.locator(".side-search-input").fill("");
    await become(waits);
    expect([await box.inputValue(), await box.isDisabled()], label).toEqual(["", false]);
  }
});

const draftQuoted = (text) => `Your draft “${text}” for “codex-r” was not sent.`;
for (const where of ["the sidebar's Other", "the drawer's Other"]) scene(`text in ${where} is quoted in a notice, once, when a new question takes the field: never sent, refused before, or refused after`, async (open) => {
  const text = "Build the beta first";
  const refused = async ({ page, send }) => { await page.evaluate(`window.__state.answerError = "stale_wait"`); await send(text, "answer_ask:return"); };
  const returns = (page) => page.evaluate(`window.__unhold("answer_ask:return")`);
  for (const [label, run, said] of [
    ["never sent", async ({ box, another }) => { await box.fill(text); await another(); }, draftQuoted(text)],
    ["refused, then the question", async (on) => {
      await refused(on);
      await returns(on.page);
      await expect.poll(() => drafts(on.page)).toEqual(["codex-r"]);
      expect(await notices(on.page)).toEqual([]);
      await on.another();
    }, draftQuoted(text)],
    ["the question, then refused", async (on) => {
      await refused(on);
      await on.another();
      expect(await notices(on.page)).toEqual([]);
      await returns(on.page);
    }, `Your answer “${text}” to “codex-r” was not sent (stale_wait). Open the conversation to check.`],
  ]) {
    const on = await openField(open, typedFields[where]);
    const { page, box, become, waits, calls } = on;
    await run(on);
    await expect.poll(() => notices(page), label).toEqual([said]);
    // The new question has the field, empty; its own question again brings nothing back, and nothing more is said.
    expect([await box.inputValue(), await box.isDisabled(), await drafts(page)], label).toEqual(["", false, []]);
    await become(waits);
    expect([await box.inputValue(), await notices(page), await calls()], label).toEqual(["", [said], label === "never sent" ? 0 : 1]);
  }
});

/** What makes the drawer go, by the person's hand or not; only its × is a cancel. */
const drawerGoes = {
  "its ×": ({ page }) => page.locator(".agent-drawer-close").click(),
  "Open as tab": ({ page }) => page.locator(".agent-drawer-tab").click(),
  "another task on screen": ({ page }) => taskEl(page, "t-solo").locator(".row-task").click(),
  "the tab under it chosen": ({ page }) => tab(page, "Release plan").click(),
  "its conversation gone": ({ page }) => page.evaluate(`window.__state.agents = window.__state.agents.filter((a) => a.name !== "codex-r"); import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: Date.now(), agents: window.__state.agents }))`),
};
scene("text not sent in the drawer's Other is quoted in a notice when the drawer goes, but its × drops it without a word", async (open) => {
  for (const [label, goes] of Object.entries(drawerGoes)) {
    const on = await openField(open, typedFields["the drawer's Other"]);
    await on.box.fill("Build the beta first");
    await goes(on);
    await expect.poll(() => drawerShows(on.page), label).toBe(null);
    expect(await notices(on.page), label).toEqual(label === "its ×" ? [] : [draftQuoted("Build the beta first")]);
    expect(await drafts(on.page), label).toEqual([]);
  }
});

for (const [where, meanwhile] of Object.entries({
  "the sidebar's Other": { "another question": byThen["another question in its place"], "a search on, and another question": byThen["a sidebar search on, and another question"] },
  "the drawer's Other": { "another question": byThen["another question in its place"], "its ×": drawerGoes["its ×"], "another task on screen": drawerGoes["another task on screen"] },
})) scene(`text sent from ${where} that goes in gives no notice, whatever took its field before the call returned`, async (open) => {
  for (const [label, change] of Object.entries(meanwhile)) {
    const on = await openField(open, typedFields[where]);
    const { page, become, waits, send } = on;
    await send("Build the beta first", "answer_ask:return");
    await change(on);
    await page.evaluate(`window.__state.answerStatus = "received"; window.__unhold("answer_ask:return")`);
    // Taken: its outcome is asked for.
    await expect.poll(() => page.evaluate(`window.__parked("ask_answer_status")`), label).toBe(1);
    await page.evaluate(`window.__unhold("ask_answer_status")`);
    await page.locator(".side-search-input").fill("");
    await become(waits);
    expect(await notices(page), label).toEqual([]);
  }
});

scene("a reply whose editor was closed before its call failed is quoted in a notice", async (open) => {
  for (const [error, said] of [["stale_wait", "was cancelled"], ["already_answered", "was cancelled"], ["no route", "is unconfirmed"]]) {
    const { page, row, send, another } = await openField(open, typedFields["the sidebar's Reply"]);
    await page.evaluate(`window.__state.replyError = "${error}"`);
    await send("Build the beta first", "reply_to_wait:return");
    // Escape in the instant before the field, now off, loses the keyboard.
    await page.evaluate(`document.querySelector(".wait-reply-form").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
    await another();
    await page.evaluate(`window.__unhold("reply_to_wait:return")`);
    await expect.poll(() => notices(page), error).toEqual([expect.stringMatching(new RegExp(`your reply “Build the beta first” to “codex-r” ${said}`, "i"))]);
    // Nothing of it under the next wait.
    expect([await row.locator(".wait-reply-status").textContent(), await row.locator(".wait-reply-form").count()], error).toEqual(["", 0]);
    expect(await row.locator(".wait-reply-open").isDisabled(), error).toBe(false);
  }
});

scene("a task awaiting the master's sign-off is listed read-only: Open shows the task, signing is in one's own terminal", async (open) => {
  const sample = twoFinished();
  sample.signoffs = [{ task_id: "t-solo", task: "Fix the login bug", at: nowSecs() - 7200, by: "claude-s", checked: "Logged in and out twice", commit: "abc1234" }];
  sample.file.current = "t-release";
  const page = await open(sample);
  const signoff = page.locator(".signoff-row");
  await expect.poll(() => signoff.count()).toBe(1);
  expect(await signoff.locator(".wait-task").textContent()).toBe("Fix the login bug");
  expect(await signoff.locator(".signoff-what").textContent()).toBe("claude-s signed: Logged in and out twice");
  // Where to sign is said once over the rows; the row's tooltip has its own command.
  expect(await page.locator(".waiting .signoff-how").allTextContents()).toEqual(["Sign in your own terminal: shifu sign --master --task TASK-ID WHAT-YOU-CHECKED"]);
  expect(await signoff.getAttribute("title")).toContain("shifu sign --master --task t-solo WHAT-YOU-CHECKED");
  // Read-only: Open is its one button, and nothing signs from the window.
  expect(await signoff.getByRole("button").allTextContents()).toEqual(["Open"]);
  expect(await page.evaluate("Object.keys(window.__calls).filter((c) => /sign/.test(c) && c !== 'signoffs_awaiting')")).toEqual([]);
  // After the waits that can be answered here, and not counted in the badge.
  const order = await page.evaluate("[...document.querySelectorAll('.waiting > *')].map((e) => e.classList.contains('signoff-row') ? 'signoff' : e.classList.contains('wait-row') ? 'wait' : 'label')");
  expect(order.lastIndexOf("wait")).toBeLessThan(order.indexOf("signoff"));
  await expect.poll(() => badge(page)).toBe(2);
  // In a narrow sidebar or with large sidebar text the task and who signed both keep room, and Open stays on the
  // first line: one line where they fit, two where they do not.
  const detail = () => signoff.evaluate((r) => {
    const box = (sel) => r.querySelector(sel).getBoundingClientRect();
    const mid = (sel) => box(sel).top + box(sel).height / 2;
    // Which line each part is on: the parts whose middles lie within a few pixels share one.
    const rows = [];
    const line = (sel) => { const y = mid(sel); let i = rows.findIndex((m) => Math.abs(m - y) < 4); if (i < 0) i = rows.push(y) - 1; return i; };
    const on = [".wait-task", ".signoff-open", ".signoff-what", ".wait-age"].map(line);
    return { task: box(".wait-task").width, what: box(".signoff-what").width, open: box(".signoff-open").top - r.getBoundingClientRect().top, height: r.getBoundingClientRect().height, on };
  });
  const line = (await detail()).height;
  for (const [sidebarWidth, sidebar, lines] of [[248, 100, 1], [220, 100, 1], [180, 100, 2], [200, 130, 2], [248, 150, 2], [180, 150, 2]]) {
    await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: ${sidebarWidth}, sidebar: ${sidebar} }))`);
    const got = await detail();
    const zoom = sidebar / 100;
    const at = JSON.stringify([sidebarWidth, sidebar]);
    expect(got.task, at).toBeGreaterThanOrEqual(30);
    expect(got.what, at).toBeGreaterThanOrEqual(30);
    expect(got.open, at).toBeLessThan(line * zoom * 0.6);
    // Task, Open, who signed, age: all on one line, or the first two on the first and the others on the second.
    expect(got.on, at).toEqual(lines === 1 ? [0, 0, 0, 0] : [0, 0, 1, 1]);
    // The sign line above: nothing past the sidebar's edge, and no option broken across lines.
    const hint = await page.locator(".waiting .signoff-how").evaluate((h) => ({
      right: Math.max(...[...h.querySelectorAll("span")].map((w) => w.getBoundingClientRect().right)) - document.querySelector(".side-scroll").getBoundingClientRect().right,
      flags: [...h.querySelectorAll(".signoff-flag")].map((f) => f.getClientRects().length),
    }));
    expect(hint.right, at).toBeLessThanOrEqual(1);
    expect(hint.flags, at).toEqual([1, 1]);
  }
  // A fresh one says "just now", the longest age: still two lines at the narrowest size with the largest text.
  await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: 180, sidebar: 150 }))`);
  await page.evaluate(`window.__state.signoffs[0].at = Math.floor(Date.now() / 1000); import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await expect.poll(() => signoff.locator(".wait-age").textContent()).toBe("just now");
  expect((await detail()).on).toEqual([0, 0, 1, 1]);
  await page.evaluate(`window.__state.signoffs[0].at = Math.floor(Date.now() / 1000) - 7200; import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await expect.poll(() => signoff.locator(".wait-age").textContent()).toBe("2h");
  await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: 248, sidebar: 100 }))`);
  await shot(page, "signoff");
  await signoff.getByRole("button", { name: "Open task Fix the login bug" }).click();
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`)).toBe("t-solo");
  // The master signed in their own terminal: the row leaves when the backend says the sign-offs changed.
  await page.evaluate(`window.__state.signoffs = []; import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await expect.poll(() => signoff.count()).toBe(0);
});

// Found by the headless check of 0.4.30 (Eddie asked for these fixes directly, 2026-12-16).
const scrollBy = (page, dy) => page.evaluate(`new Promise((done) => { const s = document.querySelector(".side-scroll"); s.addEventListener("scroll", () => requestAnimationFrame(() => done(s.scrollTop)), { once: true }); s.scrollTop += ${dy}; })`);
const scrollTo = (page, top) => page.evaluate(`document.querySelector(".side-scroll").scrollTop = ${top}`);

scene("a scroll that leaves Not now under the pointer does not refuse the next pick in its times; one that brings another row under it does", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 420 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  // The row high in the list, with room to scroll back: its times open below it, in view.
  const lift = await notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 60);
  await scrollTo(page, lift);
  await settle(page);
  const [x, y] = centre(await notNow.boundingBox());
  await page.mouse.click(x, y);
  await expect.poll(() => row.locator(".wait-snooze-menu").isVisible()).toBe(true);
  // The list scrolls a few pixels under the still pointer, as WebKit does to bring a focused button into view: the
  // pointer is still on Not now, so the pick right after it is not refused.
  const before = await page.evaluate(`document.querySelector(".side-scroll").scrollTop`);
  expect(await scrollBy(page, -4)).toBe(before - 4);
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe("Not now");
  await row.getByRole("menuitem", { name: "In an hour" }).click();
  await expect.poll(() => snoozeCalls(page)).toHaveLength(1);
  expect((await snoozeCalls(page))[0]).toMatchObject({ name: "codex-r", waitId: "wait-A" });

  // A scroll that brings another row's button under the pointer is the rows moving: a click right after it sends
  // nothing, and one after a moment answers the row now there.
  const again = await open(twoFinished());
  await again.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(again)).toEqual(["Review release PR", "Login bug"]);
  const upperYes = waitRow(again, "Review release PR").getByRole("button", { name: "Yes, go ahead", exact: true });
  const lowerYes = waitRow(again, "Login bug").getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(again, await upperYes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 20));
  await settle(again);
  const [ux, uy] = centre(await upperYes.boundingBox());
  const gap = (await lowerYes.boundingBox()).y - (await upperYes.boundingBox()).y;
  await again.mouse.move(ux, uy);
  const from = await again.evaluate(`document.querySelector(".side-scroll").scrollTop`);
  expect(await scrollBy(again, gap)).toBeCloseTo(from + gap, 0);
  expect(await again.evaluate(`document.elementFromPoint(${ux}, ${uy})?.closest(".wait-row")?.querySelector(".wait-task")?.textContent`)).toBe("Login bug");
  await again.mouse.click(ux, uy);
  await expect.poll(() => waitRow(again, "Login bug").locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(again)).toHaveLength(0);
  await settle(again);
  await again.mouse.click(ux, uy);
  await expect.poll(() => replyCalls(again)).toHaveLength(1);
  expect((await replyCalls(again))[0]).toMatchObject({ name: "claude-s", waitId: "wait-S", text: "Yes, go ahead" });

  // The pointer rests on Login bug's Yes; a snoozed row comes back above it, so another row's button is under the
  // pointer; once that has settled, a scroll brings Login bug's Yes back under it: that scroll is the rows moving too.
  const third = await open(twoFinished({ snoozed_until: nowSecs() + 3600 }));
  await third.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(third)).toEqual(["Login bug"]);
  // As in WebKit, the list does not hold the row in place when one comes back above it.
  await third.evaluate(`document.querySelector(".side-scroll").style.overflowAnchor = "none"`);
  const loginYes = waitRow(third, "Login bug").getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(third, await loginYes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 20));
  await settle(third);
  const [lx, ly] = centre(await loginYes.boundingBox());
  await third.mouse.move(lx, ly);
  await emitAgents(third, `(a) => a.name === "codex-r" ? { ...a, snoozed_until: ${nowSecs()} - 1 } : a`);
  await expect.poll(() => listed(third)).toEqual(["Review release PR", "Login bug"]);
  await settle(third);
  const shift = (await loginYes.boundingBox()).y + (await loginYes.boundingBox()).height / 2 - ly;
  expect(shift).toBeGreaterThan(20);
  await scrollBy(third, Math.round(shift));
  expect(await third.evaluate(`document.elementFromPoint(${lx}, ${ly})?.closest(".wait-row")?.querySelector(".wait-task")?.textContent`)).toBe("Login bug");
  await third.mouse.click(lx, ly);
  await expect.poll(() => waitRow(third, "Login bug").locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(third)).toHaveLength(0);
});

scene("a press after a scroll and before the scroll's event, on the row the scroll brought under the pointer, sends nothing", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const upperYes = waitRow(page, "Review release PR").getByRole("button", { name: "Yes, go ahead", exact: true });
  const lowerYes = waitRow(page, "Login bug").getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(page, await upperYes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 20));
  await settle(page);
  const [ux, uy] = centre(await upperYes.boundingBox());
  const gap = (await lowerYes.boundingBox()).y - (await upperYes.boundingBox()).y;
  await page.mouse.move(ux, uy);
  await settle(page);
  // The scroll and the press in one go: the browser sends the scroll's event at its next frame, after the press (Codex
  // saw this in WebKit, where the reply went to Login bug).
  const pressed = await page.evaluate(`(() => {
    const s = document.querySelector(".side-scroll");
    let scrolledFirst = false;
    s.addEventListener("scroll", () => { scrolledFirst = true; }, { once: true });
    s.scrollTop += ${gap};
    const b = document.elementFromPoint(${ux}, ${uy});
    const init = { bubbles: true, cancelable: true, composed: true, clientX: ${ux}, clientY: ${uy}, button: 0, detail: 1, pointerId: 1, pointerType: "mouse", isPrimary: true };
    b.dispatchEvent(new PointerEvent("pointerdown", { ...init, buttons: 1 }));
    b.dispatchEvent(new PointerEvent("pointerup", init));
    b.dispatchEvent(new MouseEvent("click", init));
    return [b.closest(".wait-row")?.querySelector(".wait-task")?.textContent, b.textContent, scrolledFirst];
  })()`);
  expect(pressed).toEqual(["Login bug", "Yes, go ahead", false]);
  await expect.poll(() => waitRow(page, "Login bug").locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
  // Its event, when it comes, changes nothing: once settled, a press there answers Login bug.
  await settle(page);
  await page.mouse.click(ux, uy);
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ name: "claude-s", waitId: "wait-S", text: "Yes, go ahead" });
});

scene("a scroll under a pointer resting beside a row's buttons is the rows moving: a press just after, on the button it brought there, sends nothing", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const yes = row.getByRole("button", { name: "Yes, go ahead", exact: true });
  const stop = row.getByRole("button", { name: "Stop…", exact: true });
  await scrollTo(page, await stop.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 60));
  await settle(page);
  // Stop… starts the line under Yes, go ahead.
  const [s, y] = [await stop.boundingBox(), await yes.boundingBox()];
  expect(Math.abs(s.x - y.x)).toBeLessThan(2);
  const gap = Math.round(s.y - y.y);
  expect(gap).toBeGreaterThan(10);
  expect(await page.evaluate(`document.querySelector(".side-scroll").scrollTop`)).toBeGreaterThanOrEqual(gap);
  // The pointer rests just left of Stop…, on the row and on no button.
  const sy = s.y + s.height / 2;
  await page.mouse.move(s.x - 1, sy);
  expect(await page.evaluate(`!!document.elementFromPoint(${s.x - 1}, ${sy})?.closest("button")`)).toBe(false);
  await settle(page);
  // The list scrolls back a line: Yes, go ahead comes where Stop… was, a few pixels right of the pointer.
  await scrollBy(page, -gap);
  expect(await page.evaluate(`document.elementFromPoint(${s.x + 3}, ${sy})?.textContent`)).toBe("Yes, go ahead");
  await page.mouse.click(s.x + 3, sy);
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a scroll that leaves Stop… under the pointer is the rows moving: Yes, go ahead, pressed just after beside it, sends nothing", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const stop = row.getByRole("button", { name: "Stop…", exact: true });
  await scrollTo(page, await stop.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 60));
  await settle(page);
  // The pointer rests low on Stop…; the list scrolls back far enough to leave Stop… under it, and Yes, go ahead comes
  // where the top of Stop… was.
  const s = await stop.boundingBox();
  const [px, py] = [s.x + 8, s.y + s.height - 3];
  const d = Math.round(s.height - 6);
  await page.mouse.move(px, py);
  await settle(page);
  await scrollBy(page, -d);
  const at = (x, y) => page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`);
  expect(await at(px, py)).toBe("Stop…");
  expect(await at(px, py - 10)).toBe("Yes, go ahead");
  await page.mouse.click(px, py - 10);
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("an answer button spares no scroll: Yes, kept under the pointer by a small scroll and pressed at once, sends nothing", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const yes = row.getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(page, await yes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 60));
  await settle(page);
  const [x, y] = centre(await yes.boundingBox());
  await page.mouse.move(x, y);
  await settle(page);
  await scrollBy(page, -4);
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe("Yes, go ahead");
  await page.mouse.click(x, y);
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a scroll spared for Not now is not spared once its row shows another wait: Not now pressed just after says the list changed", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  await scrollTo(page, await notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 60));
  await settle(page);
  const [x, y] = centre(await notNow.boundingBox());
  await page.mouse.move(x, y);
  await settle(page);
  await scrollBy(page, -4);
  // Another wait in the same row, drawn the same, before the press.
  await emitAgents(page, `(a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S2" } : a`);
  await page.waitForTimeout(100);
  await page.mouse.click(x, y);
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await row.locator(".wait-snooze-menu").isVisible()).toBe(false);
});

scene("Not now pressed again just after a scroll that moved the rows says so and closes its times, as a second press would", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  await scrollTo(page, await notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 60));
  await settle(page);
  await page.mouse.click(...centre(await notNow.boundingBox()));
  await expect.poll(() => row.locator(".wait-snooze-menu").isVisible()).toBe(true);
  // The pointer leaves Not now and the list scrolls a little under it: the rows moved, for Not now too.
  await page.mouse.move(...centre(await row.locator(".wait-task").boundingBox()));
  await settle(page);
  await scrollBy(page, -4);
  await page.mouse.click(...centre(await notNow.boundingBox()));
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await row.locator(".wait-snooze-menu").isVisible()).toBe(false);
  expect(await snoozeCalls(page)).toHaveLength(0);
});

for (const [press, kept] of [["Send", "sends nothing"], ["Cancel", "keeps the draft"]]) {
  scene(`a press on the next row's draft ${press} just as a menu above closes (its wait replaced) or leaves with its row ${kept}`, async (open) => {
    const page = await open(twoFinished());
    await page.setViewportSize({ width: 1200, height: 600 });
    await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
    const [upper, lower] = [waitRow(page, "Review release PR"), waitRow(page, "Login bug")];
    await scrollTo(page, await upper.evaluate((r) => r.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 10));
    await lower.getByRole("button", { name: "Reply…", exact: true }).click();
    await lower.getByRole("textbox").fill("half a thought");
    const target = lower.getByRole("button", { name: press, exact: true });
    const notNow = upper.getByRole("button", { name: "Not now", exact: true });
    await notNow.scrollIntoViewIfNeeded();
    await settle(page);
    await notNow.click();
    await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(true);
    // The upper row's times open over the rows below; in a narrow sidebar, at some hours, over this button. A click
    // aimed at one of them as they close lands here: the menu closing counts as the rows moving, for Send and Cancel
    // too, wherever the times lay.
    const [x, y] = centre(await target.boundingBox());
    await page.mouse.move(x, y);
    await settle(page);
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-A2" } : a`);
    await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(false);
    await page.mouse.click(x, y);
    await expect.poll(() => lower.locator(".wait-reply-status").allTextContents()).toContainEqual(expect.stringMatching(/list just changed\. nothing was sent/i));
    expect(await replyCalls(page)).toHaveLength(0);
    expect(await lower.getByRole("textbox").inputValue()).toBe("half a thought");
    // The menu opened again, then its whole row leaves the list (snoozed elsewhere): what lay under it is uncovered
    // without the menu closing, and the rows below move up.
    await settle(page);
    await notNow.click();
    await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(true);
    await page.mouse.move(...centre(await target.boundingBox()));
    await settle(page);
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, snoozed_until: ${nowSecs()} + 3600 } : a`);
    await expect.poll(() => listed(page)).toEqual(["Login bug"]);
    await page.mouse.click(...centre(await target.boundingBox()));
    await expect.poll(() => replyCalls(page)).toHaveLength(0);
    await page.waitForTimeout(200);
    expect(await replyCalls(page)).toHaveLength(0);
    expect(await lower.getByRole("textbox").inputValue()).toBe("half a thought");
    if (press !== "Send") return;
    // Kept, the draft is sent by a press once the rows have settled.
    await settle(page);
    await page.mouse.click(...centre(await target.boundingBox()));
    await expect.poll(() => replyCalls(page)).toHaveLength(1);
    expect((await replyCalls(page))[0]).toMatchObject({ name: "claude-s", text: "half a thought" });
  });
}

scene("a menu whose row was reordered and then leaves the list is still a menu going: the next row's draft Send pressed at once sends nothing", async (open) => {
  const sample = twoFinished();
  sample.agents.push({ ...agentView("codex-m", "Middle", "needs_reply"), status_since: 15, turn_done: true, wait_kind: "turn_done",
    wait_id: "wait-M", session_id: "session-M", pane_id: "%15", last_message: "Should I keep going?" });
  sample.file.tasks = sample.file.tasks.map((t) => t.id === "t-solo" ? { ...t, agents: ["claude-s", "codex-m"] } : t);
  const page = await open(sample);
  await page.setViewportSize({ width: 1200, height: 700 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Middle", "Login bug"]);
  const [middle, lower] = [waitRow(page, "Middle"), waitRow(page, "Login bug")];
  await lower.getByRole("button", { name: "Reply…", exact: true }).click();
  await lower.getByRole("textbox").fill("half a thought");
  const notNow = middle.getByRole("button", { name: "Not now", exact: true });
  await notNow.scrollIntoViewIfNeeded();
  await settle(page);
  await notNow.click();
  await expect.poll(() => middle.locator(".wait-snooze-menu").isVisible()).toBe(true);
  // The first wait moves to the end: the rows are reordered with the menu open, and settle.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status_since: 30 } : a`);
  await expect.poll(() => listed(page)).toEqual(["Middle", "Login bug", "Review release PR"]);
  expect(await middle.locator(".wait-snooze-menu").isVisible()).toBe(true);
  await settle(page);
  const send = lower.getByRole("button", { name: "Send", exact: true });
  await page.mouse.move(...centre(await send.boundingBox()));
  await settle(page);
  // Then the menu's row leaves the list, open, and Send is pressed at once where it now is.
  await emitAgents(page, leaves("codex-m"));
  await expect.poll(() => listed(page)).toEqual(["Login bug", "Review release PR"]);
  await page.mouse.click(...centre(await send.boundingBox()));
  await page.waitForTimeout(200);
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await lower.getByRole("textbox").inputValue()).toBe("half a thought");
});

for (const width of [248, 180]) {
  scene(`at ${width} px, Tab out of the times opened from the keyboard closes them: focus never rests on the next row's answer under them`, async (open) => {
    const page = await open(twoFinished());
    await page.setViewportSize({ width: 1200, height: 700 });
    await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: ${width}, sidebar: 100 }))`);
    await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
    const upper = waitRow(page, "Review release PR");
    await upper.getByRole("button", { name: "Not now", exact: true }).focus();
    await settle(page);
    await page.keyboard.press("Enter");
    await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(true);
    // Through the times and on: once focus is past them they are closed, and what has it is in sight.
    const where = () => page.evaluate(() => {
      const a = document.activeElement;
      const b = a.getBoundingClientRect();
      const top = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
      return { row: a.closest(".wait-row")?.querySelector(".wait-task")?.textContent ?? null, inNotNow: !!a.closest(".wait-snooze"),
        button: a.tagName === "BUTTON", text: a.textContent, covered: !a.contains(top),
        open: !!document.querySelector(".wait-snooze-menu:not([hidden])") };
    });
    let at = await where();
    for (let i = 0; i < 12 && !(at.row === "Login bug" && at.button); i++) {
      await page.keyboard.press("Tab");
      at = await where();
      if (!at.inNotNow) {
        expect(at.open, `focus on ${at.text}`).toBe(false);
        expect(at.covered, `focus on ${at.text}`).toBe(false);
      }
    }
    expect(at.row).toBe("Login bug");
    // Return answers the row whose button is in sight and has the focus.
    await page.keyboard.press("Enter");
    await expect.poll(() => replyCalls(page)).toHaveLength(1);
    expect((await replyCalls(page))[0]).toMatchObject({ name: "claude-s", waitId: "wait-S", text: at.text });
  });
}

for (const [width, size] of [[180, 100], [180, 150], [248, 150]]) {
  scene(`at ${width} px and ${size} % text the reply editor fits the sidebar: opening it makes nothing scroll sideways`, async (open) => {
    const page = await open(twoFinished());
    await page.setViewportSize({ width: 1200, height: 700 });
    await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: ${width}, sidebar: ${size} }))`);
    await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
    const lower = waitRow(page, "Login bug");
    const reply = lower.getByRole("button", { name: "Reply…", exact: true });
    const side = page.locator(".side-scroll");
    const sideways = () => side.evaluate((s) => s.scrollWidth - s.clientWidth);
    // At 180 px and 150 % a task row's state already reaches 2 px past the edge, before any editor opens.
    const before = await sideways();
    if (size === 100) expect(before).toBe(0);
    await reply.scrollIntoViewIfNeeded();
    await reply.click();
    await expect.poll(() => lower.locator(".wait-reply-form").isVisible()).toBe(true);
    expect(await sideways()).toBeLessThanOrEqual(before);
    const [box, form] = [await side.boundingBox(), await lower.locator(".wait-reply-form").boundingBox()];
    expect(form.x + form.width).toBeLessThanOrEqual(box.x + box.width + 1);
  });
}

scene("Show all from the keyboard takes it to the first sign-off it shows; Show fewer stays in view", async (open) => {
  const sample = twoFinished();
  const many = Array.from({ length: 30 }, (_, n) => task(`t-many-${n}`, `Signed task ${n}`, 10 + n, []));
  sample.file.tasks.push(...many);
  sample.signoffs = many.map((t, i) => ({ task_id: t.id, task: t.name, at: nowSecs() - 3600 * (40 - i), by: `claude-${i}`, checked: "Ran the tests" }));
  const page = await open(sample);
  await page.setViewportSize({ width: 1200, height: 400 });
  const rows = page.locator(".signoff-row");
  await expect.poll(() => rows.count()).toBe(3);
  const more = page.locator(".signoff-more");
  await more.focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => rows.count()).toBe(30);
  expect(await page.evaluate(`document.activeElement?.closest(".signoff-row")?.querySelector(".wait-task")?.textContent`)).toBe("Signed task 26");
  // At the foot of all thirty, folded from the keyboard: the toggle, now under the newest three, is in view. As in
  // WebKit, the list does not hold the toggle in place when the rows above it go.
  await page.evaluate(`document.querySelector(".side-scroll").style.overflowAnchor = "none"`);
  await more.focus();
  expect(await more.textContent()).toBe("Show fewer");
  await page.keyboard.press("Enter");
  await expect.poll(() => rows.count()).toBe(3);
  await settle(page);
  const [side, toggle] = [await page.locator(".side-scroll").boundingBox(), await more.boundingBox()];
  expect(toggle.y).toBeGreaterThanOrEqual(side.y - 1);
  expect(toggle.y + toggle.height).toBeLessThanOrEqual(side.y + side.height + 1);
});

scene("in the narrowest sidebar at the largest text the times stay inside the sidebar, their labels whole", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: 180, sidebar: 150 }))`);
  const row = waitRow(page, "Review release PR");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  await notNow.scrollIntoViewIfNeeded();
  await settle(page);
  await notNow.click();
  const items = row.getByRole("menuitem");
  await expect.poll(() => items.count()).toBeGreaterThan(1);
  const side = await page.locator(".side-scroll").boundingBox();
  for (const item of await items.all()) {
    const [box, whole] = [await item.boundingBox(), await item.evaluate((i) => i.scrollWidth <= i.clientWidth)];
    expect(box.x, await item.textContent()).toBeGreaterThanOrEqual(side.x - 1);
    expect(box.x + box.width, await item.textContent()).toBeLessThanOrEqual(side.x + side.width + 1);
    expect(whole, await item.textContent()).toBe(true);
    // On top: the row below does not cover it.
    expect(await item.evaluate((i) => { const b = i.getBoundingClientRect(); return i.contains(document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2)); }), await item.textContent()).toBe(true);
  }
});

scene("a scroll that leaves Yes under the pointer after its row's wait was replaced spares nothing: the press right after sends nothing", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const yes = row.getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(page, await yes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 60));
  await settle(page);
  const [x, y] = centre(await yes.boundingBox());
  await page.mouse.move(x, y);
  await settle(page);
  // Another wait in the same row, drawn the same: the buttons stay, nothing moves.
  const button = await yes.elementHandle();
  await emitAgents(page, `(a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S2" } : a`);
  await settle(page);
  expect(await button.evaluate((b) => b.isConnected)).toBe(true);
  await scrollBy(page, -4);
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe("Yes, go ahead");
  await page.mouse.click(x, y);
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a scroll that leaves one of the times under the pointer spares nothing: the one beside it, picked just after, snoozes nothing", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  await scrollTo(page, await notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top - 20));
  await settle(page);
  await notNow.click();
  const hour = row.getByRole("menuitem", { name: "In an hour" });
  await expect.poll(() => hour.isVisible()).toBe(true);
  const h = await hour.boundingBox();
  const x = h.x + h.width / 2;
  await page.mouse.move(x, h.y + 2);
  await settle(page);
  // The list scrolls under the pointer, which stays on In an hour; where the rest of it was is now the next time.
  const d = Math.round(h.height - 4);
  const from = await page.evaluate(`document.querySelector(".side-scroll").scrollTop`);
  expect(await scrollBy(page, d)).toBe(from + d);
  const at = (y) => page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`);
  expect(await at(h.y + 2)).toBe("In an hour");
  const next = await at(h.y + h.height - 2);
  expect(next).not.toBe("In an hour");
  expect(await row.getByRole("menuitem").allTextContents()).toContain(next);
  await page.mouse.click(x, h.y + h.height - 2);
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await snoozeCalls(page)).toHaveLength(0);
});

scene("at the largest sidebar text the times open where they fit as drawn, or else downwards, brought into view", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebar: 150 }))`);
  const row = waitRow(page, "Login bug");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  const menu = row.locator(".wait-snooze-menu");
  // In view and settled first: a press right after the list scrolled is refused (onetap.ts).
  await notNow.scrollIntoViewIfNeeded();
  await settle(page);
  await notNow.click();
  await expect.poll(() => menu.isVisible()).toBe(true);
  // Drawn half as tall again as its own size says.
  const [drawn, own] = await menu.evaluate((m) => [m.getBoundingClientRect().height, m.offsetHeight]);
  expect(drawn).toBeGreaterThan(own * 1.3);
  await settle(page);
  await notNow.click();
  await expect.poll(() => menu.isVisible()).toBe(false);
  // Room above between the two, and almost none below (a short window first, so that the list can scroll that far).
  await page.setViewportSize({ width: 1200, height: 400 });
  const above = () => notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".side-scroll").getBoundingClientRect().top);
  const want = (drawn + own) / 2;
  for (let i = 0; i < 3; i++) await scrollTo(page, await page.evaluate(`document.querySelector(".side-scroll").scrollTop`) + (await above() - want) * own / drawn);
  expect(await above()).toBeGreaterThan(own + 4);
  expect(await above()).toBeLessThan(drawn - 4);
  const room = await notNow.evaluate((b) => document.querySelector(".side-scroll").getBoundingClientRect().bottom - b.getBoundingClientRect().bottom);
  await page.setViewportSize({ width: 1200, height: Math.round(400 - room + 4) });
  expect(await above()).toBeLessThan(drawn - 4);
  await settle(page);
  await notNow.click();
  await expect.poll(() => menu.isVisible()).toBe(true);
  expect(await menu.getAttribute("class")).not.toContain("up");
  const side = await page.locator(".side-scroll").boundingBox();
  await expect.poll(() => menu.getByRole("menuitem").evaluateAll((items, [top, bottom]) =>
    items.every((i) => i.getBoundingClientRect().top >= top - 1 && i.getBoundingClientRect().bottom <= bottom + 1), [side.y, side.y + side.height])).toBe(true);
});

scene("a Not now pick refused because the rows moved closes the times, so the row's message is in sight", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  const row = waitRow(page, "Review release PR");
  await row.getByRole("button", { name: "Not now", exact: true }).click();
  await settle(page);
  // The other row leaves while the times are open: a pick right after it sends nothing.
  await emitAgents(page, leaves("claude-s"));
  await expect.poll(() => listed(page)).toEqual(["Review release PR"]);
  await row.getByRole("menuitem", { name: "In an hour" }).click();
  const status = row.locator(".wait-snooze-status");
  await expect.poll(() => status.textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await row.locator(".wait-snooze-menu").isVisible()).toBe(false);
  // Nothing lies over it.
  const [sx, sy] = centre(await status.boundingBox());
  expect(await page.evaluate(`!!document.elementFromPoint(${sx}, ${sy})?.closest(".wait-snooze-status")`)).toBe(true);
  expect(await snoozeCalls(page)).toHaveLength(0);

  // At the foot of a short sidebar the times open upwards; the message, under the button, is brought into view.
  const low = await open(twoFinished());
  await low.setViewportSize({ width: 1200, height: 480 });
  await expect.poll(() => listed(low)).toEqual(["Review release PR", "Login bug"]);
  const lowRow = waitRow(low, "Review release PR");
  const lowNotNow = lowRow.getByRole("button", { name: "Not now", exact: true });
  // The window just tall enough to show the button at the sidebar's foot.
  const room = await lowNotNow.evaluate((b) => document.querySelector(".side-scroll").getBoundingClientRect().bottom - b.getBoundingClientRect().bottom);
  await low.setViewportSize({ width: 1200, height: Math.round(480 - room + 4) });
  await settle(low);
  await lowNotNow.click();
  await expect.poll(() => lowRow.locator(".wait-snooze-menu").getAttribute("class")).toContain("up");
  await settle(low);
  await emitAgents(low, leaves("claude-s"));
  await expect.poll(() => listed(low)).toEqual(["Review release PR"]);
  await lowRow.getByRole("menuitem", { name: "In an hour" }).click();
  const lowStatus = lowRow.locator(".wait-snooze-status");
  await expect.poll(() => lowStatus.textContent()).toMatch(/list just changed\. nothing was sent/i);
  const side = await low.locator(".side-scroll").boundingBox();
  await expect.poll(async () => { const b = await lowStatus.boundingBox(); return b.y >= side.y && b.y + b.height <= side.y + side.height + 1; }).toBe(true);

  // So is the backend's own refusal, when the wait changed before the list heard of it.
  const late = await open({ ...twoFinished(), snoozeError: "stale_wait" });
  await late.setViewportSize({ width: 1200, height: 480 });
  await expect.poll(() => listed(late)).toEqual(["Review release PR", "Login bug"]);
  const lateRow = waitRow(late, "Review release PR");
  const lateNotNow = lateRow.getByRole("button", { name: "Not now", exact: true });
  const lateRoom = await lateNotNow.evaluate((b) => document.querySelector(".side-scroll").getBoundingClientRect().bottom - b.getBoundingClientRect().bottom);
  await late.setViewportSize({ width: 1200, height: Math.round(480 - lateRoom + 4) });
  await settle(late);
  await lateNotNow.click();
  await expect.poll(() => lateRow.locator(".wait-snooze-menu").getAttribute("class")).toContain("up");
  await settle(late);
  await lateRow.getByRole("menuitem", { name: "In an hour" }).click();
  const lateStatus = lateRow.locator(".wait-snooze-status");
  await expect.poll(() => lateStatus.textContent()).toMatch(/the wait changed\. nothing was snoozed/i);
  expect(await snoozeCalls(late)).toHaveLength(1);
  const lateSide = await late.locator(".side-scroll").boundingBox();
  await expect.poll(async () => { const b = await lateStatus.boundingBox(); return b.y >= lateSide.y && b.y + b.height <= lateSide.y + lateSide.height + 1; }).toBe(true);

  // And a failure the sidebar's footer reports: the footer takes room from the list first, the message stays in view.
  const failed = await open({ ...twoFinished(), snoozeError: "disk full" });
  await failed.setViewportSize({ width: 1200, height: 480 });
  await expect.poll(() => listed(failed)).toEqual(["Review release PR", "Login bug"]);
  const failedRow = waitRow(failed, "Login bug");
  const failedNotNow = failedRow.getByRole("button", { name: "Not now", exact: true });
  await failedNotNow.scrollIntoViewIfNeeded();
  const failedRoom = await failedNotNow.evaluate((b) => document.querySelector(".side-scroll").getBoundingClientRect().bottom - b.getBoundingClientRect().bottom);
  await failed.setViewportSize({ width: 1200, height: Math.round(480 - failedRoom + 4) });
  await settle(failed);
  await failedNotNow.click();
  await expect.poll(() => failedRow.locator(".wait-snooze-menu").isVisible()).toBe(true);
  await settle(failed);
  await failedRow.getByRole("menuitem", { name: "In an hour" }).click();
  const failedStatus = failedRow.locator(".wait-snooze-status");
  await expect.poll(() => failedStatus.textContent()).toMatch(/could not snooze it/i);
  await expect.poll(() => failed.locator(".sidebar-error", { hasText: "disk full" }).count()).toBeGreaterThan(0);
  await failed.waitForTimeout(100);
  const failedSide = await failed.locator(".side-scroll").boundingBox();
  const failedBox = await failedStatus.boundingBox();
  expect(failedBox.y).toBeGreaterThanOrEqual(failedSide.y);
  expect(failedBox.y + failedBox.height).toBeLessThanOrEqual(failedSide.y + failedSide.height + 1);

  // So is Not now's own refusal, for a reply typed and not sent.
  const drafted = await open(twoFinished());
  await drafted.setViewportSize({ width: 1200, height: 480 });
  await expect.poll(() => listed(drafted)).toEqual(["Review release PR", "Login bug"]);
  const draftRow = waitRow(drafted, "Review release PR");
  await draftRow.getByRole("button", { name: "Reply…", exact: true }).click();
  await draftRow.getByRole("textbox", { name: "Reply text" }).fill("Build the beta first");
  const draftNotNow = draftRow.getByRole("button", { name: "Not now", exact: true });
  const draftRoom = await draftNotNow.evaluate((b) => document.querySelector(".side-scroll").getBoundingClientRect().bottom - b.getBoundingClientRect().bottom);
  await drafted.setViewportSize({ width: 1200, height: Math.round(480 - draftRoom + 4) });
  await settle(drafted);
  await draftNotNow.click();
  const draftStatus = draftRow.locator(".wait-snooze-status");
  await expect.poll(() => draftStatus.textContent()).toMatch(/send or cancel the reply you started first/i);
  const draftSide = await drafted.locator(".side-scroll").boundingBox();
  await expect.poll(async () => { const b = await draftStatus.boundingBox(); return b.y >= draftSide.y && b.y + b.height <= draftSide.y + draftSide.height + 1; }).toBe(true);
  expect(await snoozeCalls(drafted)).toHaveLength(0);

  // And Not now's own refusal when the rows just moved.
  const moved = await open(twoFinished());
  await moved.setViewportSize({ width: 1200, height: 480 });
  await expect.poll(() => listed(moved)).toEqual(["Review release PR", "Login bug"]);
  const movedRow = waitRow(moved, "Review release PR");
  const movedNotNow = movedRow.getByRole("button", { name: "Not now", exact: true });
  const movedRoom = await movedNotNow.evaluate((b) => document.querySelector(".side-scroll").getBoundingClientRect().bottom - b.getBoundingClientRect().bottom);
  await moved.setViewportSize({ width: 1200, height: Math.round(480 - movedRoom + 4) });
  await settle(moved);
  await emitAgents(moved, leaves("claude-s"));
  await expect.poll(() => listed(moved)).toEqual(["Review release PR"]);
  await movedNotNow.click();
  const movedStatus = movedRow.locator(".wait-snooze-status");
  await expect.poll(() => movedStatus.textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await movedRow.locator(".wait-snooze-menu").isVisible()).toBe(false);
  const movedSide = await moved.locator(".side-scroll").boundingBox();
  await expect.poll(async () => { const b = await movedStatus.boundingBox(); return b.y >= movedSide.y && b.y + b.height <= movedSide.y + movedSide.height + 1; }).toBe(true);
});

scene("a Waiting row's title has its first line; Not now ends the action line, after the answers, also from the keyboard", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  expect(await row.locator(".wait-head").getByRole("button").count()).toBe(0);
  // Reading and Tab order: the answers, Reply…, then Not now.
  expect(await row.getByRole("button").allTextContents()).toEqual(["Yes, go ahead", "Continue", "No…", "Stop…", "Reply…", "Not now"]);
  const title = await row.locator(".wait-task").boundingBox();
  const head = await row.locator(".wait-head").boundingBox();
  const notNow = await row.getByRole("button", { name: "Not now", exact: true }).boundingBox();
  expect(notNow.y).toBeGreaterThanOrEqual(title.y + title.height);
  // Only the dot, the mark and the age share the title's line (before, Not now did too, and cut it to ten letters).
  expect(title.width).toBeGreaterThan(head.width - 100);
  expect(await row.locator(".wait-task").evaluate((t) => t.scrollWidth <= t.clientWidth)).toBe(true);
  await shot(page, "waiting-title-line");
  await row.getByRole("button", { name: "Reply…", exact: true }).focus();
  await page.keyboard.press("Tab");
  expect(await page.evaluate("document.activeElement?.textContent")).toBe("Not now");
  await settle(page);
  await page.keyboard.press("Enter");
  await expect.poll(() => row.locator(".wait-snooze-menu").isVisible()).toBe(true);
  // An approval has no answers here: its action line is Not now alone.
  const approving = state();
  approving.agents = approving.agents.map((a) => a.name === "codex-r" ? { ...a, wait_id: "wait-P" } : a);
  const approval = await open(approving);
  const asks = waitRow(approval, "Review release PR");
  await expect.poll(() => asks.getByRole("button").allTextContents()).toEqual(["Not now"]);
});

scene("tasks awaiting a sign-off take one line each, newest first, three until Show all, with where to sign said once", async (open) => {
  const sample = twoFinished();
  const old = [1, 2, 3, 4, 5].map((n) => task(`t-old-${n}`, `Old task number ${n} with a long name`, 10 + n, []));
  sample.file.tasks.push(...old);
  sample.signoffs = old.map((t, i) => ({ task_id: t.id, task: t.name, at: nowSecs() - 86400 * (9 - i), by: `claude-${i}`,
    checked: "Built the iOS target, ran the login flow on two simulators and checked the crash log stayed empty" }));
  const page = await open(sample);
  const rows = page.locator(".signoff-row");
  await expect.poll(() => rows.count()).toBe(3);
  expect(await rows.locator(".wait-task").allTextContents()).toEqual(["Old task number 5 with a long name", "Old task number 4 with a long name", "Old task number 3 with a long name"]);
  for (const box of await rows.evaluateAll((all) => all.map((r) => r.getBoundingClientRect().height))) expect(box).toBeLessThan(30);
  expect(await page.locator(".waiting .signoff-how").count()).toBe(1);
  expect(await rows.first().getAttribute("title")).toContain("shifu sign --master --task t-old-5 WHAT-YOU-CHECKED");
  // Still read-only: Open is each row's one button.
  expect(await rows.first().getByRole("button").allTextContents()).toEqual(["Open"]);
  const more = page.locator(".signoff-more");
  expect(await more.textContent()).toBe("Show all 5");
  await shot(page, "signoffs-three");
  await more.click();
  await expect.poll(() => rows.count()).toBe(5);
  expect(await rows.locator(".wait-task").last().textContent()).toBe("Old task number 1 with a long name");
  expect(await more.textContent()).toBe("Show fewer");
  expect(await more.getAttribute("aria-expanded")).toBe("true");
  await more.click();
  await expect.poll(() => rows.count()).toBe(3);
  expect(await page.evaluate("Object.keys(window.__calls).filter((c) => /sign/.test(c) && c !== 'signoffs_awaiting')")).toEqual([]);

  // Hidden again in Appearance (#471, the default) while all five show: the heading, the sign line and Show all go
  // with the rows, and a change of the sign-offs reads nothing. Shown again, the newest three come back, folded.
  await more.click();
  await expect.poll(() => rows.count()).toBe(5);
  // The heading, the sign line, five rows and Show fewer.
  const signoffParts = () => page.evaluate(`[...document.querySelectorAll(".waiting > *")]
    .filter((e) => e.matches(".signoff-row, .signoff-how, .signoff-more") || (e.matches(".wait-group") && /sign-off/.test(e.textContent))).length`);
  expect(await signoffParts()).toBe(8);
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "appearance"))`);
  const toggle = page.getByRole("checkbox", { name: "Show sign-offs in the sidebar" });
  await toggle.uncheck();
  await expect.poll(signoffParts).toBe(0);
  expect(await listed(page)).toEqual(["Review release PR", "Login bug"]);
  const reads = await page.evaluate("window.__calls.signoffs_awaiting.length");
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await settle(page);
  expect(await page.evaluate("window.__calls.signoffs_awaiting.length")).toBe(reads);
  expect(await signoffParts()).toBe(0);
  await toggle.check();
  await expect.poll(() => rows.count()).toBe(3);
  expect(await more.textContent()).toBe("Show all 5");
  expect(await page.locator(".waiting .signoff-how").count()).toBe(1);
  // The same while a search hides the list: once it is cleared, the newest three, folded.
  await more.evaluate((b) => b.click());
  await expect.poll(() => rows.count()).toBe(5);
  const search = page.locator(".side-search-input");
  await search.fill("Login");
  await expect.poll(() => page.locator(".waiting").isVisible()).toBe(false);
  await toggle.uncheck();
  await toggle.check();
  await expect.poll(() => page.evaluate("window.__calls.signoffs_awaiting.length")).toBe(reads + 2);
  await search.fill("");
  await expect.poll(() => rows.count()).toBe(3);
  expect(await more.textContent()).toBe("Show all 5");
});

scene("a question's buttons and Other… are out of use while its answer is on its way, and offered again if it fails", async (open) => {
  const page = await open(askState());
  const panel = waitRow(page, "Review release PR").locator(".ask-reply");
  await expect.poll(() => panel.isVisible()).toBe(true);
  // Focusing the empty Other… field moves nothing: leaving it for Not now must not move Not now from the pointer.
  const notNow = waitRow(page, "Review release PR").getByRole("button", { name: "Not now", exact: true });
  const still = await notNow.boundingBox();
  await panel.getByRole("textbox", { name: "Other answer" }).focus();
  expect(await notNow.boundingBox()).toEqual(still);
  await panel.getByRole("textbox", { name: "Other answer" }).blur();
  await settle(page);
  // Typing moves nothing either: the row keeps its size, so Send pressed right after is not refused.
  const typed = await open(askState());
  const typedRow = waitRow(typed, "Review release PR");
  await expect.poll(() => typedRow.locator(".ask-reply").isVisible()).toBe(true);
  await settle(typed);
  const send = typedRow.getByRole("button", { name: "Send", exact: true });
  const [rowBefore, sendBefore] = [await typedRow.boundingBox(), await send.boundingBox()];
  await typedRow.getByRole("textbox", { name: "Other answer" }).fill("OK");
  expect([await typedRow.boundingBox(), await send.boundingBox()]).toEqual([rowBefore, sendBefore]);
  await typed.waitForTimeout(200);
  await send.click();
  await expect.poll(() => answerCalls(typed)).toHaveLength(1);
  expect((await answerCalls(typed))[0]).toMatchObject({ askId: "ask-you-7", text: "OK" });

  await panel.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => panel.locator(".ask-status").textContent()).toMatch(/answer queued/i);
  const looks = () => panel.evaluate((p) => [...p.querySelectorAll(".ask-option, .ask-other input")].map((e) =>
    [e.textContent || e.placeholder, e.disabled, e.classList.contains("ask-chosen"), Number(getComputedStyle(e).opacity) < 0.5]));
  expect(await looks()).toEqual([["Stable", true, true, false], ["Beta", true, false, true], [asked.options[2], true, false, true], ["Other…", true, false, true]]);
  await shot(page, "ask-queued");

  // Another answer already won: nothing is sent, the buttons stay out of use, and this one is not ticked.
  const won = await open({ ...askState(), answers: { "ask-you-7": { text: "Beta" } } });
  const lost = waitRow(won, "Review release PR").locator(".ask-reply");
  await expect.poll(() => lost.isVisible()).toBe(true);
  await settle(won);
  await lost.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => lost.locator(".ask-status").textContent()).toMatch(/already answered/i);
  expect(await lost.locator(".ask-chosen").count()).toBe(0);
  expect(await lost.locator(".ask-option").evaluateAll((all) => all.every((b) => b.disabled))).toBe(true);

  const failing = await open({ ...askState(), answerError: "no route to the pane" });
  const again = waitRow(failing, "Review release PR").locator(".ask-reply");
  await expect.poll(() => again.isVisible()).toBe(true);
  await settle(failing);
  await again.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => again.locator(".ask-status").textContent()).toMatch(/the answer was not sent: no route to the pane/i);
  expect(await again.evaluate((p) => [p.classList.contains("ask-answered"), ...[...p.querySelectorAll(".ask-option, .ask-other input")].map((e) => e.disabled || e.classList.contains("ask-chosen"))]))
    .toEqual([false, false, false, false, false]);
});

// Decision queue step 6 (Eddie, 2026-12-16): one daily summary at 09:00 of the waits over a day old; its click opens the
// oldest. The fixtures' waits began in 1970, so both are over a day old at the fixed clock (10:00, a start after 09:00).
const nudgeSends = (page) => page.evaluate("(window.__calls.notify_send ?? []).filter((c) => c.agent === '@nudge')");
const nudgeRemoves = (page) => page.evaluate("(window.__calls.notify_remove ?? []).filter((c) => c.agents.includes('@nudge'))");
/** The first check comes a minute after start: the clock is moved on a minute at a time until it has run (the page
 *  may still be setting up when it is first moved). */
const aMinuteOn = (page) => expect.poll(async () => {
  await page.clock.fastForward(61_000);
  return page.evaluate("(window.__calls.nudge_claim ?? []).length");
}).toBeGreaterThan(0);
const nudged = (day, current = "t-solo") => {
  const sample = twoFinished();
  sample.clock = new Date(2026, 11, 16, 10, 0).getTime();
  sample.nudgeHome = { day };
  sample.file.current = current;
  return sample;
};

scene("the daily nudge: a start after 09:00 sends the day's summary, and its click opens the oldest wait listed then", async (open) => {
  const page = await open(nudged("", "t-release"));
  expect(await nudgeSends(page)).toEqual([]);
  await aMinuteOn(page);
  await expect.poll(() => nudgeSends(page)).toEqual([{ agent: "@nudge", title: "Waiting for you · Dec 16", body: "2 waits over a day old" }]);
  expect(await page.evaluate("window.__state.nudgeHome.day")).toBe("2026-12-16");
  // The oldest is answered before the click: the click goes to the oldest still waiting, in another task.
  await emitAgents(page, leaves("codex-r"));
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  expect(await nudgeRemoves(page)).toEqual([]);
  expect(await page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`)).toBe("t-release");
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "@nudge" }))`);
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((m) => [m.getCurrentId(), m.getActiveAgent()])`)).toEqual(["t-solo", "claude-s"]);
  expect(await nudgeSends(page)).toHaveLength(1);
});

scene("the daily nudge leaves Notification Center once no wait over a day old is left, and is sent once a day", async (open) => {
  const page = await open(nudged(""));
  expect(await nudgeSends(page)).toEqual([]);
  await aMinuteOn(page);
  await expect.poll(() => nudgeSends(page)).toHaveLength(1);
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "@nudge" }))`);
  // The oldest is in a team task: its task comes up and the Answer drawer is given that conversation, as ⌘J does.
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`)).toBe("t-release");
  await expect.poll(() => page.locator(".agent-drawer .agent-drawer-name").textContent()).toBe("Review release PR");
  // Sent again by a second window, or after a restart, the same day: nothing.
  const again = await open(nudged("2026-12-16"));
  await aMinuteOn(again);
  await expect.poll(() => again.evaluate("(window.__calls.nudge_claim ?? []).length")).toBe(1);
  expect(await nudgeSends(again)).toEqual([]);
  // A window that sent it: both waits are answered, and it is taken out. (The one in front is read: kept, it counts.)
  const third = await open({ ...nudged("2026-12-15"), keepRead: true });
  await aMinuteOn(third);
  await expect.poll(() => nudgeSends(third)).toHaveLength(1);
  await emitAgents(third, leaves("codex-r"));
  await expect.poll(() => listed(third)).toEqual(["Login bug"]);
  // As in WebKit, the list does not hold the row in place when one comes back above it.
  await third.evaluate(`document.querySelector(".side-scroll").style.overflowAnchor = "none"`);
  expect(await nudgeRemoves(third)).toEqual([]);
  await emitAgents(third, leaves("claude-s"));
  await expect.poll(() => nudgeRemoves(third)).toEqual([{ agents: ["@nudge"] }]);
  // Not kept, a question read counts no more than an answered one: with the other wait gone, it is taken out too.
  const fourth = await open(nudged("2026-12-15"));
  await aMinuteOn(fourth);
  await expect.poll(() => nudgeSends(fourth)).toHaveLength(1);
  await emitAgents(fourth, leaves("codex-r"));
  await expect.poll(() => listed(fourth)).toEqual([]);
  await expect.poll(() => nudgeRemoves(fourth)).toEqual([{ agents: ["@nudge"] }]);
});

// THE DECISION-QUEUE SCENE (#457). Future pull requests that touch Waiting for you, the one-tap answers (waitreply.ts,
// askreply.ts, onetap.ts) or the Answer drawer (drawer.ts) must keep this scene green: it runs the whole flow with fake
// agents. A question with buttons is open in the Answer drawer; reports arrive, one to the lead (it works in the
// background) and one to the conversation whose finished turn the pointer rests on, which leaves the list and lets
// the next row, in another task, slide under the pointer; a click there sends nothing; nothing on screen moves; an
// option button answers the drawer's question, and the drawer closes once it goes to work; the task and the window
// under the drawer stay.
scene("decision queue end to end: reports, a list change under the pointer and a button answer in the Answer drawer (#457)", async (open) => {
  const sample = askState({ status_since: 10, waiting_for: "Which release should I build?" });
  // Another task with two finished turns that end on a question, listed under the drawer's: the older first, the other
  // right under it.
  const finished = (name, title, since, wait, said) => ({ ...agentView(name, title, "needs_reply"), status_since: since, turn_done: true,
    wait_kind: "turn_done", wait_id: wait, session_id: "session-" + wait, pane_id: "%" + since, last_message: said });
  sample.agents.push(finished("codex-s", "Session refactor", 15, "wait-T", "Merge the refactor?"), finished("claude-s", "Login bug", 20, "wait-S", "Fix the logout too?"));
  sample.file.tasks.push({ ...solo, agents: ["claude-s", "codex-s"] });
  const page = await open(sample);
  // Tall enough that the sidebar does not scroll: the row under the pointer is the one that slid into its place.
  await page.setViewportSize({ width: 1200, height: 1000 });
  const active = () => page.evaluate(`import("/src/store.ts").then((m) => m.getActiveAgent())`);
  const current = () => page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`);
  const inDrawerTerminal = () => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')");
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Session refactor", "Login bug"]);

  // The question with buttons, open in the Answer drawer; the keyboard is in its terminal.
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  await expect.poll(() => top.locator(".ask-option").allTextContents()).toEqual(asked.options);
  await expect.poll(inDrawerTerminal).toBe(true);
  // Opened and on screen, its question leaves the list a moment later, and stays above the drawer.
  await expect.poll(() => listed(page), { timeout: 5000 }).toEqual(["Session refactor", "Login bug"]);
  const task = await current();
  const looked = await active();

  // A report reaches the lead: it works in the background.
  await emitAgents(page, `(a) => a.name === "claude-r" ? { ...a, status: "running", status_since: 2000, last_message: null } : a`);
  // The pointer rests on Yes, go ahead in the next row when a report reaches that conversation: its turn starts and its
  // row leaves the list; the one under it slides into its place.
  await settle(page);
  const [x, y] = centre(await waitRow(page, "Session refactor").getByRole("button", { name: "Yes, go ahead", exact: true }).boundingBox());
  await page.mouse.move(x, y);
  await emitAgents(page, `(a) => a.name === "codex-s" ? { ...a, status: "running", status_since: 2001, wait_id: undefined, turn_done: false } : a`);
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  // Nothing moved: the drawer, its question, the task, the conversation looked at, the keyboard.
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await top.locator(".ask-option").allTextContents()).toEqual(asked.options);
  expect(await current()).toBe(task);
  expect(await active()).toBe(looked);
  expect(await inDrawerTerminal()).toBe(true);
  // The click meant for the row that left lands on the one that slid in: nothing is sent, and that row says so.
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.closest(".wait-row")?.querySelector(".wait-task")?.textContent`)).toBe("Login bug");
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe("Yes, go ahead");
  await page.mouse.click(x, y);
  await expect.poll(() => waitRow(page, "Login bug").locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await current()).toBe(task);

  // An option button answers the drawer's question, exactly that question and wait.
  await top.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  expect((await answerCalls(page))[0]).toEqual({ name: "codex-r", askId: "ask-you-7", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Stable" });
  await emitAgents(page, working);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
  // The task and the lead's window stay; the other task's turn is still waiting, unanswered.
  expect(await current()).toBe(task);
  expect(await active()).toBe("claude-r");
  await frontIs(page, "Release plan");
  expect(await listed(page)).toEqual(["Login bug"]);
  expect(await replyCalls(page)).toHaveLength(0);
});
