// Run with SHIFU_TEST_CONNECTOR. Since you looked (#373): a task row counts what its record got since the task was last on
// screen, and opening it (or coming back to the window) shows the newest few under the team bar.
// The real main.ts in the browser, against a small backend. SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0since-looked-unused-crypto";
  return createServer({
    configFile: false, cacheDir: process.env.SHIFU_TEST_VITE_CACHE_DIR, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "since-looked-unused-crypto",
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
  await page.route("**/since-looked-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "since-looked-fixture");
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
        case "task_record_unread": {
          if (state.unreadFails) throw "the record could not be read";
          const weight = { sent_back: 0, reported: 1, signed: 2, answered: 3, asked: 4, told: 5 };
          const fresh = (state.records[args.id] ?? []).filter((e) => e.at > args.after);
          const ranked = [...fresh].sort((a, b) => weight[a.kind] - weight[b.kind] || b.at - a.at);
          return { total: fresh.length, events: copy(ranked.slice(0, args.shown)) };
        }
        case "task_record_new": return Object.fromEntries(Object.entries(args.since)
          .filter(([id]) => state.file.tasks.some((t) => t.id === id))
          .map(([id, after]) => [id, (state.records[id] ?? []).filter((e) => e.at > after).length]));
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
    if (state.seen) localStorage.setItem("shifu.seenTasks", JSON.stringify(state.seen));
    else localStorage.removeItem("shifu.seenTasks");
    // Whether the window is in front is the test's to say.
    window.__focused = true;
    document.hasFocus = () => window.__focused;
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
const releaseRecord = () => [
  { at: now - 3600, kind: "told", from: "claude-r", to: "codex-r", text: "Release branch is cut; please review PR #12" },
  { at: now - 600, kind: "sent_back", from: "codex-r", to: null, text: "PR #12: two blocking issues", commit: "abc1234" },
  { at: now - 300, kind: "told", from: "claude-r", to: "codex-r", text: "Fixed both, please look again" },
  { at: now - 60, kind: "signed", from: "codex-r", to: null, text: "PR #12 fixed, CI green", commit: "def5678" },
  { at: now - 20, kind: "reported", from: "codex-r", to: "claude-r", text: "Merged #12" },
];
const state = (extra = {}) => ({
  agents: [agentView("claude-r", "Release plan"), agentView("codex-r", "Review release PR", "idle", "codex"), agentView("claude-s", "Login bug")],
  file: { current: "t-solo", tasks: [release, solo] },
  records: { "t-release": releaseRecord(), "t-solo": [] },
  ...extra,
});
const badge = (page, id) => taskEl(page, id).locator(".task-new:visible");
const strip = (page) => page.locator(".since-looked:visible");
/** Opens task `id` from its row and waits until it has been looked at (its line was asked for). */
const openTask = async (page, id) => {
  const reads = () => page.evaluate((id) => (window.__calls.task_record_unread ?? []).filter((c) => c.id === id).length, id);
  const before = await reads();
  await taskEl(page, id).locator(".task-row").click();
  await expect.poll(reads, { timeout: 5000 }).toBeGreaterThan(before);
};
const marks = (page) => page.evaluate(() => JSON.parse(localStorage.getItem("shifu.seenTasks") ?? "{}"));

scene("a task with news since it was last looked at shows a count, and opening it shows the news under the team bar", async (open) => {
  const page = await open(state({ seen: { "t-release": now - 1000, "t-solo": now - 10 } }));
  await expect.poll(() => badge(page, "t-release").textContent(), { timeout: 5000 }).toBe("4");
  expect(await badge(page, "t-solo").count()).toBe(0);
  await shot(page, "since-badge");

  await taskEl(page, "t-release").locator(".task-row").click();
  await strip(page).waitFor();
  expect(await strip(page).locator(".since-looked-title").textContent()).toBe("Since you looked · 4 new");
  // Where work ended comes first: sent back, reported, signed; the plain note is counted, behind the Record button.
  expect(await strip(page).locator(".since-looked-who").allTextContents()).toEqual(["✗ Review release PR sent back", "Review release PR reported to Release plan", "✓ Review release PR signed"]);
  expect(await strip(page).locator(".since-looked-record").textContent()).toBe("Record (1 more)");
  await expect.poll(() => badge(page, "t-release").count(), { timeout: 5000 }).toBe(0);
  await shot(page, "since-strip");

  await strip(page).locator(".since-looked-record").click();
  await page.locator(".task-record").waitFor();
  expect(await page.locator(".task-record-item").count()).toBe(5);
  await page.keyboard.press("Escape");

  await strip(page).locator(".since-looked-close").click();
  expect(await strip(page).count()).toBe(0);
  expect((await marks(page))["t-release"]).toBeGreaterThanOrEqual(now);
  // Seen: leaving and coming back shows nothing again.
  await page.locator('.row[data-agent="claude-s"]').click();
  await taskEl(page, "t-release").locator(".task-row").click();
  await page.waitForTimeout(300);
  expect(await strip(page).count()).toBe(0);
});

scene("a task never looked at before is not news, and a task on its own row shows its count there", async (open) => {
  const page = await open(state({ records: { "t-release": releaseRecord(), "t-solo": [{ at: now - 5, kind: "told", from: "claude-r", to: "claude-s", text: "Can you check login on staging?" }] } }));
  // The first look sets every mark to now: old history is not flagged.
  await expect.poll(async () => Object.keys(await marks(page)).sort(), { timeout: 5000 }).toEqual(["t-release", "t-solo"]);
  await taskEl(page, "t-release").locator(".task-row").click();
  await page.waitForTimeout(300);
  expect(await strip(page).count()).toBe(0);
  expect(await badge(page, "t-release").count()).toBe(0);

  const page2 = await open(state({ seen: { "t-release": now, "t-solo": now - 100 }, file: { current: "t-release", tasks: [release, solo] },
    records: { "t-release": releaseRecord(), "t-solo": [{ at: now - 5, kind: "told", from: "claude-r", to: "claude-s", text: "Can you check login on staging?" }] } }));
  await expect.poll(() => taskEl(page2, "t-solo").locator('.row[data-agent="claude-s"] .task-new:visible').textContent(), { timeout: 5000 }).toBe("1");
});

scene("coming back to the window shows what the task on screen got meanwhile", async (open) => {
  const page = await open(state({ seen: { "t-release": now, "t-solo": now }, file: { current: "t-release", tasks: [release, solo] } }));
  // The first look at the task on screen has been read (a Simple task has no team bar to wait for, #392).
  await expect.poll(() => page.evaluate(() => (window.__calls.task_record_unread ?? []).filter((c) => c.id === "t-release").length), { timeout: 5000 }).toBe(1);
  await page.waitForTimeout(300);
  expect(await strip(page).count()).toBe(0);
  await page.evaluate(() => { window.__focused = false; window.dispatchEvent(new Event("blur")); });
  const away = (await marks(page))["t-release"];
  await page.evaluate((at) => { window.__state.records["t-release"].push({ at, kind: "reported", from: "codex-r", to: "claude-r", text: "Release notes drafted" }); }, away + 1);
  await page.evaluate(() => { window.__focused = true; window.dispatchEvent(new Event("focus")); });
  await strip(page).waitFor();
  expect(await strip(page).locator(".since-looked-text").allTextContents()).toEqual(["Release notes drafted"]);
  // Another task closes it: what was on screen counts as seen.
  await page.locator('.row[data-agent="claude-s"]').click();
  await expect.poll(() => strip(page).count(), { timeout: 5000 }).toBe(0);
});

scene("a look whose read is slow or fails keeps the news, and a closed line's count does not come back", async (open) => {
  const page = await open(state({ seen: { "t-release": now - 1000, "t-solo": now - 10 } }));
  await expect.poll(() => badge(page, "t-release").textContent(), { timeout: 5000 }).toBe("4");
  // Opened while its read is held, and the window comes back to the front meanwhile: one read, from the old mark.
  await page.evaluate(() => window.__hold("task_record_unread"));
  await taskEl(page, "t-release").locator(".task-row").click();
  await expect.poll(() => page.evaluate(() => window.__parked("task_record_unread")), { timeout: 5000 }).toBe(1);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  expect((await marks(page))["t-release"]).toBe(now - 1000);
  await page.evaluate(() => window.__unhold("task_record_unread"));
  await strip(page).waitFor();
  expect(await strip(page).locator(".since-looked-title").textContent()).toBe("Since you looked · 4 new");
  expect((await page.evaluate(() => window.__calls.task_record_unread)).filter((c) => c.id === "t-release").map((c) => c.after)).toEqual([now - 1000]);

  // Closed while a newer read (the window came back to the front) is still on its way: the line stays closed.
  await page.evaluate(() => { window.__focused = false; window.dispatchEvent(new Event("blur")); window.__hold("task_record_unread"); });
  await page.evaluate(() => { window.__focused = true; window.dispatchEvent(new Event("focus")); });
  await expect.poll(() => page.evaluate(() => window.__parked("task_record_unread")), { timeout: 5000 }).toBe(1);
  await strip(page).locator(".since-looked-close").click();
  await page.evaluate(() => window.__unhold("task_record_unread"));
  await page.waitForTimeout(300);
  expect(await strip(page).count()).toBe(0);
  // Then another task: the count is not shown again.
  await page.locator('.row[data-agent="claude-s"]').click();
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await page.waitForTimeout(400);
  expect(await badge(page, "t-release").count()).toBe(0);

  // A read that fails leaves the mark where it was; the next look shows the news.
  await openTask(page, "t-release");
  await page.evaluate(() => { window.__state.unreadFails = true; window.__state.records["t-solo"].push({ at: Math.floor(Date.now() / 1000) + 5, kind: "reported", from: "claude-r", to: "claude-s", text: "Staging login works" }); });
  const before = (await marks(page))["t-solo"];
  await page.locator('.row[data-agent="claude-s"]').click();
  await page.waitForTimeout(300);
  expect(await strip(page).count()).toBe(0);
  expect((await marks(page))["t-solo"]).toBe(before);
  // Leaving it after the failed read does not count it as seen either.
  await openTask(page, "t-release");
  expect((await marks(page))["t-solo"]).toBe(before);
  await page.evaluate(() => { window.__state.unreadFails = false; });
  await page.locator('.row[data-agent="claude-s"]').click();
  await strip(page).waitFor();
  expect(await strip(page).locator(".since-looked-text").allTextContents()).toEqual(["Staging login works"]);
});
