// Run with SHIFU_TEST_CONNECTOR. With the sidebar hidden, the rail's sidebar button counts what waits for you, the
// number the Dock badge shows (#421). The real main.ts in the browser, against a small backend.
// SHIFU_SHOTS=<dir> saves pictures.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0sidebar-count-unused-crypto";
  return createServer({
    configFile: false, cacheDir: process.env.SHIFU_TEST_VITE_CACHE_DIR, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "sidebar-count-unused-crypto",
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
  await page.route("**/sidebar-count-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "sidebar-count-fixture");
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
    if (state.theme) localStorage.setItem("shifu.theme", JSON.stringify(state.theme));
    else localStorage.removeItem("shifu.theme");
    if (state.sidebarHidden) localStorage.setItem("shifu.sidebarHidden", "1");
    else localStorage.removeItem("shifu.sidebarHidden");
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
  await page.locator(".sidebar .new-task").waitFor({ state: "attached", timeout: 5000 });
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
const shot = async (page, name) => { if (shots) await page.screenshot({ path: `${shots}/${name}.png`, clip: { x: 0, y: 0, width: 360, height: 140 } }); };

const team = task("t-team", "Ship the release", 1, ["claude-a", "codex-b", "claude-c"]);
const state = (extra = {}) => ({
  agents: [
    agentView("claude-a", "Release plan", "needs_approval"),
    agentView("codex-b", "Review release PR", "needs_approval", "codex"),
    agentView("claude-c", "Changelog"),
  ],
  file: { current: "t-team", tasks: [team] },
  records: {},
  ...extra,
});
const toggle = (page) => page.locator(".tool-rail .side-toggle");
const count = (page) => page.locator(".tool-rail .side-toggle .side-toggle-count:visible");
/** The last number given to the Dock badge (`set_attention`). */
const dockBadge = (page) => page.evaluate(() => window.__calls.set_attention?.at(-1)?.count ?? null);
const emitAgents = (page, change) => page.evaluate(`window.__state.agents = window.__state.agents.map(${change}); import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: Date.now(), agents: window.__state.agents }))`);

scene("the sidebar button counts what waits only while the sidebar is hidden, the Dock badge's number", async (open) => {
  const page = await open(state());
  await expect.poll(() => dockBadge(page), { timeout: 5000 }).toBe(2);
  // The sidebar is shown: "Waiting for you" is in sight, so the button has no count.
  expect(await count(page).count()).toBe(0);
  expect(await toggle(page).getAttribute("aria-label")).toBe("Hide Sidebar");
  expect(await toggle(page).getAttribute("title")).toBe("Hide Sidebar  ⌘B");

  await toggle(page).click();
  await expect.poll(() => count(page).textContent(), { timeout: 5000 }).toBe("2");
  expect(await toggle(page).getAttribute("aria-label")).toBe("Show Sidebar — 2 waiting for you");
  expect(await toggle(page).getAttribute("title")).toBe("Show Sidebar — 2 waiting for you  ⌘B");
  // Top right of the button, inside the rail, clear of most of the icon.
  const button = await toggle(page).boundingBox();
  const pill = await count(page).boundingBox();
  const rail = await page.locator(".tool-rail").boundingBox();
  expect(pill.height).toBe(14);
  expect(pill.x + pill.width).toBeLessThanOrEqual(rail.x + rail.width);
  expect(pill.y + pill.height).toBeLessThan(button.y + button.height / 2);
  expect(pill.x).toBeGreaterThan(button.x + button.width / 2);

  // A conversation stops waiting: the count follows the Dock badge.
  await emitAgents(page, `(a) => a.name === "codex-b" ? { ...a, status: "running", status_since: 2 } : a`);
  await expect.poll(() => count(page).textContent(), { timeout: 5000 }).toBe("1");
  expect(await dockBadge(page)).toBe(1);
  expect(await toggle(page).getAttribute("aria-label")).toBe("Show Sidebar — 1 waiting for you");

  // Nothing waits: no count, and the label says only what the button does.
  await emitAgents(page, `(a) => a.name === "claude-a" ? { ...a, status: "running", status_since: 2 } : a`);
  await expect.poll(() => count(page).count(), { timeout: 5000 }).toBe(0);
  expect(await dockBadge(page)).toBe(0);
  expect(await toggle(page).getAttribute("aria-label")).toBe("Show Sidebar");

  // Something waits again, then the sidebar comes back: the count goes with it.
  await emitAgents(page, `(a) => a.name === "claude-c" ? { ...a, status: "needs_approval", status_since: 3 } : a`);
  await expect.poll(() => count(page).textContent(), { timeout: 5000 }).toBe("1");
  await toggle(page).click();
  await expect.poll(() => count(page).count(), { timeout: 5000 }).toBe(0);
  expect(await toggle(page).getAttribute("aria-label")).toBe("Hide Sidebar");
});

scene("a window that starts with the sidebar hidden shows the count at once, in dark and light themes", async (open) => {
  const dark = await open(state({ sidebarHidden: true }));
  await expect.poll(() => count(dark).textContent(), { timeout: 5000 }).toBe("2");
  expect(await toggle(dark).getAttribute("aria-label")).toBe("Show Sidebar — 2 waiting for you");
  await shot(dark, "sidebar-count-dark");

  const light = await open(state({ sidebarHidden: true, theme: { bg: "#f6f5f2", text: "#26272b", accent: "#2f6fd6" } }));
  await expect.poll(() => count(light).textContent(), { timeout: 5000 }).toBe("2");
  expect(await light.evaluate(() => document.documentElement.dataset.themeTone)).toBe("light");
  await shot(light, "sidebar-count-light");
});
