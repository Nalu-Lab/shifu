// What the scenes of the team bar and of Waiting for you share (team-bar, waiting-answers, waiting-later and
// asked-earlier.test.mjs):
// the real main.ts in the browser, against a small backend that keeps its state like the native one, and the parts of
// the page those scenes look at. A test file that takes `scene` from here is a scene file (scene-parts.mjs).
// waiting-rows.test.mjs has a backend of its own. SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";
import { openBell } from "./open-bell.mjs";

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

export const agentView = (name, title, status = "running", kind = "claude", mark) => ({ name, kind, cwd: "/w/mine", dir_name: "w", branch: null, title,
  status, status_since: 1, last_message: null, exited: status === "exited", mark });
/** Team tasks (`isTeam`): these scenes are about the lead, the team bar and the drawer, as on main before Simple. */
export const task = (id, name, created, agents) => ({ id, project: "/w/mine", name, auto_name: false, created_at: created, agents, mode: "team" });
export const clis = { agents: ["claude", "codex", "kimi", "qwen"].map((kind) => ({ kind, name: kind, path: "/bin/" + kind, install_url: "https://example.com" })), tmux: "/bin/tmux", shell_read: true };

/** Loads main.ts with a backend that keeps `state` like the native one: tasks, agents, saved layouts. A resume
 *  starts the conversation's process (it is no longer exited), or fails while `state.resumeFails`; one asked for a
 *  conversation that is running is refused, as the native one does. `__hold("agent_resume")` makes later resumes
 *  wait until `__unhold`; `__parked` counts the ones waiting. `cmd + ":return"` holds back only the answer.
 *  `again`: a page the app ran on, for its next start (a scene's `open(state, page)`), with what it kept in local
 *  storage. The sidebar shows Waiting for you, which most scenes read: one that presses a project's row goes to the
 *  projects first (`openProjects`). */
async function start(browser, server, state, again) {
  const page = again ?? await browser.newPage();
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
    // A scene that names the setting starts with it stored; the others as someone who never touched it. The next start
    // has it as the app kept it.
    if (state.hideRead !== undefined && ${!again}) localStorage.setItem("shifu.hideReadQuestions", state.hideRead ? "1" : "0");
    // The window starts behind another app's.
    if (state.behind) document.hasFocus = () => false;
    window.__state = state;
    window.__calls = {};
    const output = await import("/tests/pty-output.mjs");
    window.__out = output.send;
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const held = {};
    window.__hold = (cmd) => { held[cmd] ??= []; };
    window.__parked = (cmd) => held[cmd]?.length ?? 0;
    window.__unhold = (cmd) => { const waiting = held[cmd] ?? []; delete held[cmd]; waiting.forEach((go) => go()); };
    let seq = 0;
    // state.listedAt numbers them past the lists a scene sent by itself (emitAgents).
    const listed = () => ({ seq: seq = Math.max(seq + 1, state.listedAt ?? 0), agents: copy(state.agents) });
    const work = (cmd, args) => {
      switch (cmd) {
        case "agents_list": return listed();
        case "tasks_load": return copy(state.file);
        case "seen_load": return state.seen ?? null;
        case "seen_save": state.seen = args.seen; return null;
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
        // A question asked earlier: only the one the row showed, as src/earlier.rs does.
        case "dismiss_question": {
          const agent = state.agents.find((a) => a.name === args.name);
          if (agent?.asked_earlier?.id !== args.id) return false;
          delete agent.asked_earlier;
          return true;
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
        case "pty_read": return output.read(args.id);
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
        case "remote_macs_load": return copy(state.remoteMacs ?? []);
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
  // What comes out with the pointer on a row is there at once, and takes a press at once: that it does not has scenes of its own
  // (waiting-rows.test.mjs).
  await page.addStyleTag({ content: ".wait-row * { transition: none !important; animation: none !important; }" });
  return openBell(page);
}

/** Runs `body` in the shared browser; `open(state)` starts the app on a new page with that backend state. */
export function scene(name, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    const pages = [];
    try {
      await server.listen();
      await body(async (state, again) => {
        const page = await start(browser, server, state, again);
        if (!again) pages.push(page);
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
export const shot = async (page, name) => { if (shots) await page.screenshot({ path: `${shots}/${name}.png` }); };
const activeTab = (page) => page.evaluate("document.querySelector('.dv-groupview.dv-active-group .dv-tab.dv-active-tab')?.textContent ?? null");
export const frontIs = (page, title) => expect.poll(() => activeTab(page), { timeout: 5000 }).toBe(title);
export const taskEl = (page, id) => page.locator(`.task[data-task-id="${id}"]`);

export const release = task("t-release", "Ship the release", 1, ["claude-r", "codex-r", "kimi-r", "qwen-r"]);
export const solo = task("t-solo", "Fix the login bug", 3, ["claude-s"]);
export const agents = () => [
  agentView("claude-r", "Release plan"), agentView("codex-r", "Review release PR", "needs_approval", "codex"),
  { ...agentView("kimi-r", "Changelog", "needs_reply", "kimi", "new"), last_message: "Changelog drafted under Changed." },
  agentView("qwen-r", "Smoke tests", "idle", "qwen"), agentView("claude-s", "Login bug"),
];
const screens = { "codex-r": "Reviewing PR #12\n  ✓ tests pass\nAllow running `npm publish --dry-run`? (y/n)" };
export const state = () => ({ agents: agents(), screens, file: { current: "t-release", tasks: [release, solo] } });
export const tab = (page, title) => page.locator(".dv-tabs-container .dv-tab", { hasText: title });
export const chip = (page, title) => page.locator(".team-chip", { hasText: title });
export const tabTitles = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)");
// One window per task (#369): the task's other conversations open in the drawer over the lead's window.
export const drawerShows = (page) => page.evaluate("document.querySelector('.agent-drawer:not([hidden]) .agent-drawer-name')?.textContent ?? null");
export const inDrawer = (page, title) => expect.poll(() => drawerShows(page), { timeout: 5000 }).toBe(title);
/** Opens `title` from its chip and moves it to a tab of its own. */
export const asTab = async (page, title) => {
  await chip(page, title).click();
  await inDrawer(page, title);
  await page.locator(".agent-drawer-tab").click();
  await frontIs(page, title);
};

export const lastKeyTo = (page) => page.evaluate("(window.__calls.pty_write ?? []).at(-1)?.id ?? null");
/** Types into the drawer's terminal once it has the keyboard (it takes it on the next animation frame after opening),
 *  and waits for the keys to reach the program. */
export const typeInDrawer = async (page, text) => {
  await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .term-panel, .agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
  const sent = () => page.evaluate("(window.__calls.pty_write ?? []).length");
  const before = await sent();
  await page.keyboard.type(text);
  await expect.poll(sent, { timeout: 5000 }).toBeGreaterThan(before);
};
export const emitAgents = (page, change) => page.evaluate(`window.__state.agents = window.__state.agents.map(${change}); import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: Date.now(), agents: window.__state.agents }))`);

/** A saved layout: `names` as tabs of one group, `active` in front. */
export const tabsLayout = (names, active = names[0]) => JSON.stringify({
  grid: { root: { type: "branch", data: [{ type: "leaf", data: { views: names, activeView: active, id: "1" }, size: 1000 }], size: 800 },
    width: 1000, height: 800, orientation: "HORIZONTAL" },
  panels: Object.fromEntries(names.map((n) => [n, { id: n, contentComponent: "terminal", tabComponent: "agent", params: { agent: n }, title: n, renderer: "always" }])),
  activeGroup: "1",
});

export const waitRow = (page, title) => page.locator(".wait-row", { has: page.locator(".wait-task", { hasText: title }) });
/** The title of each row, and whether it is drawn grey: none is, opened or not. A row that left while the pointer is over
 *  the list keeps its place, empty, and is no row. */
export const waitRows = (page) => page.evaluate("[...document.querySelectorAll('.wait-row')].filter((r) => getComputedStyle(r).visibility === 'visible').map((r) => [r.querySelector('.wait-task').textContent, getComputedStyle(r).opacity !== '1'])");
/** The pointer out of the sidebar: over its list, it holds a row that is about to be hidden. */
export const away = (page) => page.mouse.move(700, 400);
export const badge = (page) => page.evaluate("(window.__calls.set_attention ?? []).at(-1)?.count ?? null");

export const guardedState = (overrides = {}) => {
  const sample = state();
  sample.agents = sample.agents.filter((a) => ["claude-r", "codex-r"].includes(a.name)).map((a) => a.name !== "codex-r" ? a : {
    ...a, status: "needs_reply", wait_kind: "turn_question", wait_id: "wait-A", session_id: "session-A", pane_id: "%2",
    last_message: "Which release should I build?", ...overrides,
  });
  sample.file.tasks = [{ ...release, agents: ["claude-r", "codex-r"] }];
  return sample;
};
export const replyCalls = (page) => page.evaluate("window.__calls.reply_to_wait ?? []");
/** The errors told in the sidebar's footer, oldest first. */
export const notices = (page) => page.locator(".sidebar-errors .sidebar-error > span").allTextContents();
export const listed = (page) => waitRows(page).then((rows) => rows.map(([title]) => title));
/** One-tap buttons take no press that begins within onetap.ts SETTLE_MS of their rows moving (#457): a scene that has
 *  just drawn or changed them waits past it before pressing. */
export const settle = (page) => page.waitForTimeout(700);
/** Presses Not now, or Continue or Reply… of a finished turn, which come out with the pointer on their row. */
export const pressQuiet = async (row, name) => {
  const button = row.getByRole("button", { name, exact: true });
  await row.page().mouse.move(...centre(await button.boundingBox()));
  await button.click();
};
/** What opens the field where a reply is typed: Reply…, or a question's No…, which fills in its start; gone while it is open. The
 *  rows below go down for the field, which counts as the list moving: Send and Cancel take no press for 0.6 s. */
export const opener = (row) => row.locator(".wait-reply button:visible", { hasText: /^(Reply|No)…$/ });
export const openReply = async (row) => { await settle(row.page()); await pressQuiet(row, await opener(row).textContent()); await settle(row.page()); };
export const centre = (box) => [box.x + box.width / 2, box.y + box.height / 2];

export const asked = { id: "ask-you-7", question: "Which release should I build?", options: ["Stable", "Beta", "Both, stable first and the beta a day after it for the testers who asked"] };
export const askState = (overrides = {}) => guardedState({ turn_done: true, wait_kind: "turn_done", ask: asked, ...overrides });
export const answerCalls = (page) => page.evaluate("window.__calls.answer_ask ?? []");

/** Two finished turns in two tasks: codex-r (older, so listed first) and claude-s right under it. */
export const twoFinished = (overrides = {}) => {
  const { lower, ...upper } = overrides;
  const sample = guardedState({ turn_done: true, wait_kind: "turn_done", status_since: 10, ...upper });
  sample.agents.push({
    ...agentView("claude-s", "Login bug", "needs_reply"), status_since: 20, turn_done: true, wait_kind: "turn_done",
    wait_id: "wait-S", session_id: "session-S", pane_id: "%5", last_message: "Should I also fix the logout?", ...lower,
  });
  sample.file.tasks.push(solo);
  return sample;
};
export const leaves = (name) => `(a) => a.name === "${name}" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), wait_id: undefined, ask: null, turn_done: false } : a`;
export const nowSecs = () => Math.floor(Date.now() / 1000);
/** `twoFinished` with turns that ask nothing; `lower` changes Login bug's. */
const finishedAnd = (lower = {}) => twoFinished({ last_message: "The beta is built and checked.", lower: { last_message: "Fixed, with a test.", ...lower } });
/** Opened on `finishedAnd`, with both turns ended just now: what had finished before the app's first start counts as
 *  read (attention.ts `baselineSeen`) and is not listed. */
export const openFinished = async (open, lower) => {
  const page = await open(finishedAnd(lower));
  await emitAgents(page, `(a) => a.name === "claude-r" ? a : { ...a, status_since: a.status_since + ${nowSecs() - 600} }`);
  await expect.poll(() => listed(page).then((l) => l.toSorted())).toEqual(["Login bug", "Review release PR"]);
  return page;
};
