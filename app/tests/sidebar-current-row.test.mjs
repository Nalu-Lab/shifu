// Run with SHIFU_TEST_CONNECTOR. The sidebar's current task (#423): its row comes into view when the current task
// changes from outside the sidebar, but not on a refresh, while the person scrolls, or when they clicked it in the
// sidebar (#491); a task's name keeps the first line, with only the age beside it, and the state word starts the
// second line; a Waiting for you row's title has its first line to itself (#495). The real main.ts in the browser,
// against a small backend.
// SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0current-row-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "current-row-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const LONG = "Upgrade React Native to 0.76 and fix the iOS build";
/** Many tasks of one conversation each (the newest first, so t20 on top and t0 at the bottom), one long name, a conversation titled as its task, and a team of four. */
function backend(current) {
  const names = ["Ship the beta", "Fix the login bug", "Write the release notes", "Dark mode for settings", "Flaky upload test",
    "Translate onboarding", "Clean up old branches", "Speed up cold start", "Crash on empty folder", "Audit the logs",
    "Docs for the CLI", "Retry on network loss", "Pin the toolchain", "Shrink the bundle", "Fix tab order",
    "Sort the inbox", "Rename the settings", "Check the license", "Tidy the sidebar", "Cache the avatars",
    LONG];
  const titles = ["Bump RN", "Login bug", "Release notes", "Settings colours", "Upload test"];
  const statuses = ["needs_reply", "running", "idle", "exited", "running"];
  const agents = names.map((_, i) => ({
    name: `a${i}`, kind: "claude", cwd: "/w/mine", dir_name: "w", branch: null, title: titles[i % titles.length],
    status: statuses[i % statuses.length], mark: statuses[i % statuses.length] === "needs_reply" ? "parked" : undefined,
    status_since: -420, last_message: null, exited: statuses[i % statuses.length] === "exited",
  }));
  const team = ["lead", "m1", "m2", "m3"].map((name, i) => ({ name, kind: "claude", cwd: "/w/mine", dir_name: "w",
    branch: null, title: ["Plan", "Build", "Test", "Docs"][i], status: "running", status_since: -120, last_message: null, exited: false }));
  const tasks = names.map((name, i) => ({ id: `t${i}`, project: "/w/mine", name, auto_name: false, created_at: i + 1, agents: [`a${i}`] }));
  tasks.splice(3, 0, { id: "team", project: "/w/mine", name: "Release team", auto_name: false, created_at: 99, agents: team.map((a) => a.name), mode: "team" });
  return { agents: [...agents, ...team], file: { current, tasks } };
}

/** Loads main.ts; `chinese` picks the page's language, `width` the sidebar's; `state` replaces `backend(current)`. */
async function start(browser, server, { current, chinese = false, width = 248, height = 700, state = backend(current) }) {
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1200, height });
  await page.route("**/current-row-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "current-row-fixture");
  await page.evaluate(`(async () => {
    localStorage.setItem("shifu.fontSizes", JSON.stringify({ terminal: 14, sidebar: 100, sidebarWidth: ${width} }));
    const state = ${JSON.stringify(state)};
    if (state.keepRead) localStorage.setItem("shifu.keepReadQuestions", "1");
    if (state.signoffs) localStorage.setItem("shifu.showSignoffs", "1");
    if (state.pmKind) localStorage.setItem("shifu.pmKind", state.pmKind);
    const now = Math.floor(Date.now() / 1000);
    state.agents.forEach((a) => { a.status_since += now; });
    window.__state = state;
    let seq = 0;
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      switch (cmd) {
        case "agents_list": return { seq: ++seq, agents: copy(state.agents) };
        case "tasks_load": return copy(state.file);
        case "task_set_current": state.file.current = args.id; return copy(state.file);
        case "task_record": return [];
        case "task_record_unread": return { total: 0, events: [] };
        case "task_record_new": return {};
        case "signoffs_awaiting": return copy(state.signoffs ?? []);
        case "reply_to_wait": (state.replies ??= []).push(args); return "queued";
        case "wait_reply_status": return "queued";
        case "term_attach": return 1;
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "bots_dir": return "/h/bots";
        case "roles_get": return { shown: state.roles ?? [], present: [] };
        case "role_refresh": await new Promise((done) => setTimeout(done, 20)); return null;
        // The Project Manager started again in its own task, as tasks.rs open_pinned_via does.
        case "pm_open": {
          const task = state.file.tasks.find((t) => t.project === "/h/pm");
          if (!state.agents.some((a) => a.name === "pm-a")) state.agents.push({ ...state.pmAgent, status_since: Math.floor(Date.now() / 1000) });
          if (!task.agents.includes("pm-a")) task.agents.push("pm-a");
          state.file.current = task.id;
          return { file: copy(state.file), agent: "pm-a" };
        }
        case "recent_dirs": return [];
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "permissions_chosen": return true;
        case "clis_detect": return { agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com" }], tmux: "/bin/tmux", shell_read: true };
        case "language_get": return ${chinese ? '"zh"' : '"en"'};
        case "ui_chinese": return ${chinese};
        case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": return {};
        case "search_conversations": case "bot_list": case "models_list": case "remote_macs_load": return [];
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        default: return null;
      }
    }, { shouldMockEvents: true });
    // How the sidebar's list is scrolled, each time.
    window.__scrolls = [];
    const scrollTo = Element.prototype.scrollTo;
    Element.prototype.scrollTo = function (...args) {
      if (this.classList.contains("side-scroll")) window.__scrolls.push(args[0]?.behavior ?? "auto");
      return scrollTo.apply(this, args);
    };
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ timeout: 5000 });
  await page.locator('.task[data-task-id="t0"]').waitFor({ state: "attached", timeout: 5000 });
  return page;
}

function scene(name, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    const pages = [];
    try {
      await server.listen();
      await body(async (options) => {
        const page = await start(browser, server, options);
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
const emit = (page, event, payload) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit(${JSON.stringify(event)}, ${JSON.stringify(payload)}))`);
const scrollTop = (page) => page.locator(".sidebar .side-scroll").evaluate((el) => Math.round(el.scrollTop));
/** Whether the task's own line is wholly inside the sidebar's scrolled area. */
const inView = (page, id) => page.evaluate((id) => {
  const box = document.querySelector(".sidebar .side-scroll").getBoundingClientRect();
  const task = document.querySelector(`.task[data-task-id="${id}"]`);
  const line = [...task.children].find((el) => el.matches(".task-solo, .task-row") && el.getBoundingClientRect().height > 0);
  const r = line.getBoundingClientRect();
  return r.top >= box.top - 0.5 && r.bottom <= box.bottom + 0.5;
}, id);

scene("the current task's row comes into view when the current task changes, not on a refresh or while scrolling", async (open) => {
  // Started on the bottom task, in a window too short for the list: its row is on screen.
  const page = await open({ current: "t0" });
  await expect.poll(() => inView(page, "t0"), { timeout: 5000 }).toBe(true);
  expect(await scrollTop(page)).toBeGreaterThan(0);
  expect(await inView(page, "t20")).toBe(false);
  // At once, not gliding: the window has just opened.
  expect(await page.evaluate("window.__scrolls")).toEqual(["auto"]);
  await shot(page, "current-row-start");

  // A notification for the top task: the list moves up to it.
  await emit(page, "notify-jump", { agent: "a20" });
  await expect.poll(() => inView(page, "t20"), { timeout: 5000 }).toBe(true);

  // A click on a row already in view moves nothing.
  await page.waitForTimeout(1200);
  const before = await scrollTop(page);
  await page.locator('.task[data-task-id="t19"] .row-task').click();
  await expect.poll(() => page.locator('.task[data-task-id="t19"] .row-task').getAttribute("class")).toContain("active");
  await page.waitForTimeout(600);
  expect(await scrollTop(page)).toBe(before);

  // The person scrolls to the bottom; a change of task right after leaves the list where they put it.
  const side = await page.locator(".sidebar .side-scroll").boundingBox();
  await page.mouse.move(side.x + 60, side.y + 200);
  await page.mouse.wheel(0, 3000);
  await expect.poll(() => inView(page, "t0")).toBe(true);
  const bottom = await scrollTop(page);
  await emit(page, "notify-jump", { agent: "a20" });
  await expect.poll(() => page.locator('.task[data-task-id="t20"] .row-task').getAttribute("class")).toContain("active");
  await page.waitForTimeout(600);
  expect(await scrollTop(page)).toBe(bottom);
  expect(await inView(page, "t20")).toBe(false);

  // Later refreshes do not bring it back: the current task did not change.
  await page.waitForTimeout(2200);
  await emit(page, "tasks-changed", null);
  await emit(page, "agents", { seq: 1000, agents: await page.evaluate("window.__state.agents") });
  await page.waitForTimeout(800);
  expect(await scrollTop(page)).toBe(bottom);

  // The next change, once the person has stopped scrolling, does.
  await emit(page, "notify-jump", { agent: "a18" });
  await expect.poll(() => inView(page, "t18"), { timeout: 5000 }).toBe(true);
});

scene("a quick switch away and back leaves the current row in view", async (open) => {
  const page = await open({ current: "t0" });
  await expect.poll(() => inView(page, "t0"), { timeout: 5000 }).toBe(true);
  await page.waitForTimeout(300);
  await emit(page, "notify-jump", { agent: "a20" });
  await expect.poll(() => page.locator('.task[data-task-id="t20"] .row-task').getAttribute("class")).toContain("active");
  await emit(page, "notify-jump", { agent: "a0" });
  await expect.poll(() => page.locator('.task[data-task-id="t0"] .row-task').getAttribute("class")).toContain("active");
  await page.waitForTimeout(1200);
  await expect.poll(() => inView(page, "t0"), { timeout: 3000 }).toBe(true);
});

scene("a change while the sidebar is hidden comes into view when it is shown again", async (open) => {
  const page = await open({ current: "t20" });
  await expect.poll(() => inView(page, "t20"), { timeout: 5000 }).toBe(true);
  await page.getByRole("button", { name: "Hide Sidebar" }).click();
  await emit(page, "notify-jump", { agent: "a0" });
  await page.waitForTimeout(3500);
  await page.getByRole("button", { name: "Show Sidebar" }).click();
  await expect.poll(() => inView(page, "t0"), { timeout: 3000 }).toBe(true);
});

scene("keys scroll the list as the person's own scrolling; keys typed into a task's name do not", async (open) => {
  const page = await open({ current: "t20" });
  await expect.poll(() => inView(page, "t20"), { timeout: 5000 }).toBe(true);
  await page.waitForTimeout(300);
  // Typing a new name with spaces in it, then a notification for a task out of sight: it comes into view.
  await page.locator('.task[data-task-id="t20"] .row-task .row-name').dblclick();
  const name = page.locator(".sidebar .task-edit");
  await name.waitFor();
  await name.pressSequentially("Upgrade it now", { delay: 10 });
  await name.press("Escape");
  expect(await scrollTop(page)).toBe(0);
  await emit(page, "notify-jump", { agent: "a0" });
  await expect.poll(() => inView(page, "t0"), { timeout: 3000 }).toBe(true);

  // Page Up from a row's handle scrolls the list; a change right after leaves it where the person put it.
  await page.waitForTimeout(2200);
  await page.locator('.task[data-task-id="t1"] .task-reorder-handle').focus();
  const before = await scrollTop(page);
  for (let i = 0; i < 4; i++) await page.keyboard.press("PageUp");
  await expect.poll(() => scrollTop(page)).toBeLessThan(before);
  await expect.poll(() => inView(page, "t0")).toBe(false);
  await page.waitForTimeout(500);
  const moved = await scrollTop(page);
  await emit(page, "notify-jump", { agent: "a1" });
  await expect.poll(() => page.locator('.task[data-task-id="t1"] .row-task').getAttribute("class")).toContain("active");
  await page.waitForTimeout(600);
  expect(await scrollTop(page)).toBe(moved);
});

scene("a change while a task is being dragged in the list, even held still, does not scroll it under the pointer", async (open) => {
  const page = await open({ current: "t20" });
  await expect.poll(() => inView(page, "t20"), { timeout: 5000 }).toBe(true);
  await page.waitForTimeout(300);
  const handle = await page.locator('.task[data-task-id="t19"] .task-reorder-handle').boundingBox();
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x + handle.width / 2, handle.y + 40, { steps: 5 });
  // Held still for longer than the quiet after scrolling: still the person's.
  await page.waitForTimeout(2300);
  await emit(page, "notify-jump", { agent: "a0" });
  await expect.poll(() => page.locator('.task[data-task-id="t0"] .row-task').getAttribute("class")).toContain("active");
  await page.waitForTimeout(600);
  expect(await page.evaluate("window.__scrolls")).toEqual([]);
  await page.keyboard.press("Escape");
  await page.mouse.up();
});

scene("at the narrowest sidebar a long name keeps its room: the age on the right, the state word below", async (open) => {
  for (const chinese of [false, true]) {
    if (shots) await shot(await open({ current: "t20", chinese }), `wide-${chinese ? "zh" : "en"}`);
    const page = await open({ current: "t20", chinese, width: 180 });
    const row = page.locator('.task[data-task-id="t20"] .row-task');
    await shot(page, `narrow-${chinese ? "zh" : "en"}`);
    // The first line's right side is the age alone.
    await expect.poll(() => row.locator(".row-head .row-state").textContent()).toBe(chinese ? "7 分钟" : "7m");
    // The name shows several words, not "U…".
    const shown = await row.locator(".row-name").evaluate((el) => el.getBoundingClientRect().width);
    expect(shown).toBeGreaterThan(45);
    // The state word starts the second line, then the title.
    expect(await row.locator(".row-session").textContent()).toBe(chinese ? "停着 · Bump RN" : "Stopped · Bump RN");
    // A title that nearly repeats the name is left out; the state word stays.
    expect(await page.locator('.task[data-task-id="t1"] .row-session').textContent()).toBe(chinese ? "运行中" : "Running");
    // A team keeps its "+3" line.
    expect(await page.locator('.task[data-task-id="team"] .task-fold-plus').textContent()).toBe("+3");
  }
});

/** Three conversations at the bottom of the list ask the person something (the one in t0 offers the one-tap
 *  answers), and t2 awaits a sign-off: their rows in Waiting for you are at the top of the list, their tasks far
 *  below it. The other conversations wait for nothing. */
function waitingBackend() {
  const state = backend("t20");
  for (const agent of state.agents) if (agent.status === "needs_reply") Object.assign(agent, { status: "idle", mark: undefined });
  const ask = (name, title, extra = {}) => Object.assign(state.agents.find((a) => a.name === name),
    { title, status: "needs_reply", mark: undefined, exited: false, last_message: `${title}, shall I go on?`, ...extra });
  ask("a0", "Beta question", { wait_kind: "turn_question", turn_done: true, wait_id: "w-a0", session_id: "s-a0", pane_id: "%10" });
  ask("a1", "Login question");
  ask("a3", "Colour question");
  state.signoffs = [{ task_id: "t2", task: "Write the release notes", at: Math.floor(Date.now() / 1000) - 7200, by: "a2", checked: "Read it through" }];
  return state;
}

const waitRow = (page, title) => page.locator(".sidebar .wait-row", { has: page.locator(".wait-task", { hasText: title }) });
/** The task the sidebar marks current. */
const currentTask = (page) => page.evaluate(() => document.querySelector(".sidebar .task .row-task.active")?.closest(".task")?.dataset.taskId ?? null);
/** A real click at the middle of what `locator` shows inside the list, without Playwright scrolling it into view first. */
async function press(page, locator) {
  const r = await locator.evaluate((el) => {
    const box = el.closest(".side-scroll").getBoundingClientRect();
    const own = el.getBoundingClientRect();
    const top = Math.max(own.top, box.top);
    const bottom = Math.min(own.bottom, box.bottom);
    return { x: own.left + own.width / 2, y: (top + bottom) / 2, shown: bottom - top };
  });
  expect(r.shown).toBeGreaterThan(4);
  await page.mouse.click(r.x, r.y);
}

scene("a click in the sidebar never scrolls it: Waiting for you's rows and buttons, a task row at the edge (#491)", async (open) => {
  const page = await open({ current: "t20", state: waitingBackend() });
  await waitRow(page, "Colour question").waitFor();
  // Where the person works: Waiting for you, at the top of the list, after their own scrolling has settled.
  const side = await page.locator(".sidebar .side-scroll").boundingBox();
  await page.mouse.move(side.x + 60, side.y + 200);
  await page.mouse.wheel(0, -3000);
  await expect.poll(() => scrollTop(page)).toBe(0);
  await page.waitForTimeout(2200);
  expect(await inView(page, "t3")).toBe(false);
  const scrolls = await page.evaluate("window.__scrolls.length");
  await shot(page, "waiting-before");

  // A waiting row of a task far down the list: the task becomes current, and the list stays where it is.
  await press(page, waitRow(page, "Colour question").locator(".wait-task"));
  await expect.poll(() => currentTask(page)).toBe("t3");
  await page.waitForTimeout(1200);
  expect(await scrollTop(page)).toBe(0);
  expect(await inView(page, "t3")).toBe(false);

  // An answer button on another task's row: the answer goes, and the list stays.
  await page.waitForTimeout(700);
  await press(page, waitRow(page, "Beta question").getByRole("button", { name: "Continue", exact: true }));
  await expect.poll(() => page.evaluate("window.__state.replies?.length ?? 0")).toBe(1);
  await page.waitForTimeout(1200);
  expect(await scrollTop(page)).toBe(0);
  // An answer does not open its conversation: the task picked before stays current.
  expect(await currentTask(page)).toBe("t3");

  // A sign-off row's Open: its task becomes current, and the list stays.
  await press(page, page.locator(".sidebar .signoff-row .signoff-open"));
  await expect.poll(() => currentTask(page)).toBe("t2");
  await page.waitForTimeout(1200);
  expect(await scrollTop(page)).toBe(0);

  // A task row cut by the list's bottom edge (the window made just short enough to cut 15 px off t18's line):
  // current, and not pulled up into full view.
  const cut = await page.evaluate(() => {
    const box = document.querySelector(".sidebar .side-scroll").getBoundingClientRect();
    const line = document.querySelector('.task[data-task-id="t18"] .row-task').getBoundingClientRect();
    return { below: line.bottom - 15 - box.bottom, height: line.height };
  });
  expect(cut.height).toBeGreaterThan(30);
  await page.setViewportSize({ width: 1200, height: Math.round(700 + cut.below) });
  await expect.poll(() => page.evaluate(() => document.querySelector('.task[data-task-id="t18"] .row-task').getBoundingClientRect().bottom
    - document.querySelector(".sidebar .side-scroll").getBoundingClientRect().bottom)).toBeGreaterThan(10);
  await page.waitForTimeout(300);
  await press(page, page.locator('.task[data-task-id="t18"] .row-task'));
  await expect.poll(() => currentTask(page)).toBe("t18");
  await page.waitForTimeout(1200);
  expect(await scrollTop(page)).toBe(0);
  expect(await page.evaluate("window.__scrolls.length")).toBe(scrolls);
  await shot(page, "waiting-after");
});

scene("after clicks in the sidebar, ⌘J, a notification and a search still bring the row into view (#491)", async (open) => {
  const page = await open({ current: "t20", state: waitingBackend() });
  await waitRow(page, "Colour question").waitFor();
  const side = await page.locator(".sidebar .side-scroll").boundingBox();
  const toTop = async () => {
    await page.mouse.move(side.x + 60, side.y + 200);
    // Not while a glide of ours still runs, which may outlast the row coming into view: Chromium drops the turn of the
    // wheel then, and WebKit's glide goes on after it.
    await page.waitForTimeout(1000);
    await page.mouse.wheel(0, -3000);
    await expect.poll(() => scrollTop(page)).toBe(0);
    await page.waitForTimeout(2200);
  };
  await toTop();
  await press(page, waitRow(page, "Colour question").locator(".wait-task"));
  await expect.poll(() => currentTask(page)).toBe("t3");
  await page.waitForTimeout(300);

  // ⌘J: the next conversation waiting, in a task down the list, comes into view.
  await emit(page, "menu", "jump");
  await expect.poll(() => currentTask(page)).not.toBe("t3");
  const jumped = await currentTask(page);
  await expect.poll(() => inView(page, jumped), { timeout: 5000 }).toBe(true);
  expect(await scrollTop(page)).toBeGreaterThan(0);

  // A notification right after the person went back up and clicked a row there: the click's change does not
  // carry over to it.
  await toTop();
  await press(page, page.locator(".sidebar .signoff-row .signoff-open"));
  await emit(page, "notify-jump", { agent: "a1" });
  await expect.poll(() => currentTask(page)).toBe("t1");
  await expect.poll(() => inView(page, "t1"), { timeout: 5000 }).toBe(true);

  // A conversation opened from search: its row comes into view when the search is closed.
  await toTop();
  const search = page.locator(".sidebar .side-search-input");
  await search.fill("Colour question");
  await press(page, page.locator(".sidebar .search-row").first());
  await expect.poll(() => page.evaluate("window.__state.file.current")).toBe("t3");
  await search.press("Escape");
  await expect.poll(() => currentTask(page)).toBe("t3");
  await expect.poll(() => inView(page, "t3"), { timeout: 5000 }).toBe(true);
});

scene("a click on a pinned role's row cut by the top edge, whose task opens after a lookup, does not scroll either (#491)", async (open) => {
  // Its conversation running, then ended (started again in the same task).
  for (const ended of [false, true]) {
    const state = backend("t20");
    state.roles = ["pm"];
    state.pmKind = "claude";
    state.pmAgent = { name: "pm-a", kind: "claude", cwd: "/h/pm", dir_name: "pm", branch: null, title: "Assistant", status: "idle",
      status_since: -60, last_message: null, exited: false };
    if (!ended) state.agents.push(state.pmAgent);
    state.file.tasks.push({ id: "pm", project: "/h/pm", name: "Project Manager", auto_name: false, created_at: 100, agents: ended ? [] : ["pm-a"] });
    const page = await open({ current: "t20", state });
    const row = page.locator(".sidebar .pm-row:not(.resident-row)").first();
    await row.waitFor();
    // The list moved down so that the row's top 10 px are above its top edge.
    await row.evaluate((el) => {
      const list = el.closest(".side-scroll");
      list.scrollTop += el.getBoundingClientRect().top - list.getBoundingClientRect().top + 10;
    });
    await page.waitForTimeout(1200);
    const before = await scrollTop(page);
    expect(before).toBeGreaterThan(0);
    await press(page, row);
    await expect.poll(() => row.getAttribute("class")).toContain("active");
    if (ended) expect(await page.evaluate("window.__state.agents.some((a) => a.name === 'pm-a')")).toBe(true);
    await page.waitForTimeout(1200);
    expect(await scrollTop(page)).toBe(before);
  }
});

scene("a click on the task a glide of ours is heading for stops the glide where it is (#491)", async (open) => {
  // Its row in Waiting for you stays once the notification opened it.
  const page = await open({ current: "t20", state: { ...waitingBackend(), keepRead: true } });
  await waitRow(page, "Beta question").waitFor();
  const side = await page.locator(".sidebar .side-scroll").boundingBox();
  await page.mouse.move(side.x + 60, side.y + 200);
  await page.mouse.wheel(0, -3000);
  await expect.poll(() => scrollTop(page)).toBe(0);
  await page.waitForTimeout(2200);
  // A notification for the bottom task: the list starts gliding down to it.
  await emit(page, "notify-jump", { agent: "a0" });
  await expect.poll(() => scrollTop(page), { intervals: [5] }).toBeGreaterThan(0);
  // A click on that task's row in Waiting for you, still in view, as soon as the glide has started (dispatched on
  // the row, as the list moves under a pointer).
  await waitRow(page, "Beta question").locator(".wait-task")
    .evaluate((el) => el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 })));
  const stopped = await scrollTop(page);
  await page.waitForTimeout(1200);
  expect(await inView(page, "t0")).toBe(false);
  expect(Math.abs(await scrollTop(page) - stopped)).toBeLessThan(40);
});

/** Waiting for you's rows of each kind (#495): an approval (Not now alone), the one-tap answers with Reply…, a
 *  question with options, and a conversation with nothing to press in the row. Ages of a few minutes. */
function titleBackend() {
  const state = backend("t20");
  for (const agent of state.agents) if (agent.status === "needs_reply") Object.assign(agent, { status: "idle", mark: undefined });
  const wait = (name, title, extra) => Object.assign(state.agents.find((a) => a.name === name),
    { title, mark: undefined, exited: false, status: "needs_reply", last_message: `${title}, shall I go on?`, ...extra });
  const turn = (name) => ({ wait_kind: "turn_question", turn_done: true, wait_id: `w-${name}`, session_id: `s-${name}`, pane_id: `%${name}` });
  wait("a0", "Deploy the site to prod", { status: "needs_approval", wait_id: "w-a0", waiting_for: "Run: git push origin main" });
  wait("a1", "Sidebar search ranking", turn("a1"));
  wait("a2", "Onboarding guide draft", { ...turn("a2"), ask: { id: "ask-a2", question: "Which audience first?", options: ["New users", "Team admins"] } });
  wait("a3", "Login bug: session expiry", {});
  return state;
}

/** A Waiting row's mark and age: where they are ("head", beside the title, or "end", before Not now), and the row's
 *  height as it is and with them beside the title, where they were before (#495). The second is read at once, before
 *  the row can put them back. */
const meta = (row) => row.evaluate((r) => {
  const meta = r.querySelector(".wait-meta");
  const visible = [...r.querySelectorAll(".wait-age, .row-mark-box")].filter((e) => e.getClientRects().length > 0).length;
  const place = meta.closest(".wait-head") ? "head" : "end";
  const height = r.getBoundingClientRect().height;
  const back = meta.parentElement;
  r.querySelector(".wait-head").append(meta);
  const before = r.getBoundingClientRect().height;
  if (back !== meta.parentElement) back.prepend(meta);
  const m = meta.getBoundingClientRect(), n = r.querySelector(".wait-snooze").getBoundingClientRect();
  const line = r.querySelector(".wait-actions").getBoundingClientRect();
  return { visible, place, height, before, next: n.left - m.right, middle: Math.abs((m.top + m.bottom) / 2 - (n.top + n.bottom) / 2),
    notNowEnd: line.right - n.right };
});

const ACTING = ["Deploy the site to prod", "Sidebar search ranking", "Onboarding guide draft"];

scene("a Waiting row's title has the first line to itself, its mark and age go before Not now, no row grows (#495)", async (open) => {
  for (const chinese of [false, true]) {
    const page = await open({ current: "t20", state: titleBackend(), chinese, height: 1000 });
    await waitRow(page, "Login bug").waitFor();
    await shot(page, `wait-title-${chinese ? "zh" : "en"}`);
    for (const title of ACTING) {
      const row = waitRow(page, title);
      // The title reaches the end of its line, all of it shown (before, the mark and the age cut it to 18 letters).
      const box = await row.locator(".wait-head").evaluate((head) => {
        const task = head.querySelector(".wait-task");
        return { gap: head.getBoundingClientRect().right - task.getBoundingClientRect().right, whole: task.scrollWidth <= task.clientWidth };
      });
      expect(box.gap).toBeLessThan(1);
      expect(box.whole).toBe(true);
      expect((await meta(row)).place).toBe("end");
      expect(await row.locator(".wait-end .wait-age-now").textContent()).toBe(chinese ? "7 分钟" : "7m");
    }
    // A row with nothing to press keeps its mark and age beside the title: there is no line below to take them.
    const plain = waitRow(page, "Login bug");
    expect(await plain.locator(".wait-actions").isVisible()).toBe(false);
    expect((await meta(plain)).place).toBe("head");
    // The approval loses its wait, and with it Not now: they go back beside the title; and down again when it returns.
    const deploy = waitRow(page, "Deploy the site to prod");
    const waitOf = async (id, seq) => emit(page, "agents",
      { seq, agents: (await page.evaluate("window.__state.agents")).map((a) => a.name === "a0" ? { ...a, wait_id: id } : a) });
    await waitOf(null, 5000);
    await expect.poll(() => deploy.locator(".wait-snooze").isVisible()).toBe(false);
    expect(await deploy.locator(".wait-actions").isVisible()).toBe(false);
    expect((await meta(deploy)).place).toBe("head");
    await waitOf("w-a0", 5001);
    await expect.poll(async () => (await meta(deploy)).place).toBe("end");
  }
  // At any width and text size, in either language: one mark and one age; before Not now, on its line, only where the
  // row is no taller for it; Not now at the end of its line, inside it.
  const sizes = [180, 214, 248, 268, 300, 420].map((width) => [width, 100]).concat([[180, 150], [248, 150]]);
  for (const [width, text] of sizes) for (const chinese of [false, true]) {
    const page = await open({ current: "t20", state: titleBackend(), chinese, width, height: 1000 });
    await waitRow(page, "Login bug").waitFor();
    if (text !== 100) {
      await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: ${width}, sidebar: ${text} }))`);
      await page.waitForTimeout(100);
    }
    for (const title of ACTING) {
      const at = { width, text, chinese, title, ...await meta(waitRow(page, title)) };
      expect(at.visible, JSON.stringify(at)).toBe(2);
      expect(at.height, JSON.stringify(at)).toBeLessThanOrEqual(at.before + 0.5);
      expect(Math.abs(at.notNowEnd), JSON.stringify(at)).toBeLessThan(1);
      if (at.place === "end") {
        expect(at.next, JSON.stringify(at)).toBeGreaterThan(0);
        expect(at.next, JSON.stringify(at)).toBeLessThan(12);
        expect(at.middle, JSON.stringify(at)).toBeLessThan(2);
      }
    }
    await page.close();
  }
  // An age counting up moves nothing beside it: Other…'s Send, Open and Not now stay put under a pointer that rests
  // there, also where they share the line with the mark and the age ("just now" to "1m" once moved Send under it, and
  // a press sent a draft).
  for (const [width, chinese] of [[380, false], [440, false], [380, true], [520, true]]) {
    const page = await open({ current: "t20", state: titleBackend(), chinese, width, height: 1000 });
    const row = waitRow(page, "Onboarding guide draft");
    await row.waitFor();
    const ago = async (secs, seq) => emit(page, "agents", { seq, agents: (await page.evaluate("window.__state.agents"))
      .map((a) => a.name === "a2" ? { ...a, status_since: Math.floor(Date.now() / 1000) - secs } : a) });
    // In the row (other rows may sort above it as it ages).
    const spots = () => row.evaluate((r) => [".ask-other button", ".ask-open", ".wait-snooze"].map((sel) => {
      const [b, at] = [r.querySelector(sel).getBoundingClientRect(), r.getBoundingClientRect()];
      return [sel, Math.round(b.left - at.left), Math.round(b.top - at.top)];
    }));
    await ago(20, 6000);
    await expect.poll(() => row.locator(".wait-age-now").textContent()).toBe(chinese ? "刚刚" : "just now");
    const before = await spots();
    for (const [secs, shown] of [[90, chinese ? "1 分钟" : "1m"], [600, chinese ? "10 分钟" : "10m"], [7200, chinese ? "2 小时" : "2h"]]) {
      await ago(secs, 6000 + secs);
      await expect.poll(() => row.locator(".wait-age-now").textContent()).toBe(shown);
      expect(await spots(), `${width} ${shown}`).toEqual(before);
    }
    await page.close();
  }
});
