// Run with SHIFU_TEST_CONNECTOR. The rows under the projects: a row is bold exactly while its conversation is on the
// waiting list, and how tall it is depends only on how long ago it last changed, so a press in the sidebar never moves
// another row. The real main.ts in the browser, against a small backend.
// SHIFU_SHOTS=<dir> saves pictures; ROWS_SEED=<n> walks the random walk another way.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
const appServer = () => createServer({
  configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
  plugins: [{
    name: "rows-unused-crypto",
    resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0rows-unused-crypto" : undefined),
    load: (id) => (id === "\0rows-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
  }],
});

const MIN = 60;
const HOUR = 3600;
const DAY = 24 * HOUR;
const ago = (secs) => Math.floor(Date.now() / 1000) - secs;

/** A conversation `secs` into what it does. */
const agent = (name, title, secs, over) => ({ name, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title, status: "idle",
  status_since: ago(secs), last_message: null, exited: false, session_id: `s-${name}`, pane_id: `%${name}`, ...over });
const turn = (name, title, secs, kind, said, over) => agent(name, title, secs, { status: "needs_reply", wait_id: `w-${name}`,
  wait_kind: kind, turn_done: true, waiting_for: said, last_message: said, ...over });
const asks = (name, title, secs, said, over) => turn(name, title, secs, "turn_question", said, over);
const done = (name, title, secs, said, over) => turn(name, title, secs, "turn_done", said, over);
const approval = (name, title, secs, command, over) => agent(name, title, secs, { kind: "codex", status: "needs_approval",
  wait_id: `w-${name}`, wait_kind: "approval", waiting_for: `Bash：${command}`, ...over });
const running = (name, title, secs, over) => agent(name, title, secs, { status: "running", last_message: "The turn before this one.", ...over });

/** Projects from top to bottom, each with its tasks: `[id, name, conversations, more]`. */
const file = (current, projects) => ({
  current, project_order: Object.keys(projects).map((name) => `/w/${name}`),
  tasks: Object.entries(projects).flatMap(([folder, tasks]) => tasks.map(([id, name, agents, over], i) => ({ id, project: `/w/${folder}`,
    name, auto_name: false, created_at: 100 - i, agents, ...over }))),
});

/** The mock-up's Mac: fifteen conversations in five projects, seven of them waiting. */
const sample = (over) => ({
  agents: [
    agent("refund", "Refund analysis", DAY), agent("orders", "October orders", DAY, { kind: "codex" }),
    agent("rivals", "Competitor notes", DAY, { kind: "codex" }),
    done("vector", "Vector database", 9 * MIN, "Start with pgvector; notes in research/vector-db.md."),
    done("images", "Speed up images", HOUR, "Pages are 38% lighter; three images need a new crop."),
    running("pricing", "Comparison table", 9 * MIN),
    agent("crash", "Crash on launch", 15 * HOUR, { kind: "codex" }),
    asks("push", "Push notifications", 3 * HOUR, "Do you want a sound for finished tasks too?"),
    done("sync", "Sync queue", 26 * MIN, "The queue survives a restart now. 41 tests pass."),
    agent("rules", "Conflict rules", 5 * HOUR, { kind: "codex" }),
    done("invoice", "Invoice PDF export", 48 * MIN, "PDF export works for all three templates; tests pass."),
    asks("login", "Fix login redirect", 12 * MIN, "Should the session cookie use SameSite=Lax or Strict?"),
    approval("deps", "Upgrade dependencies", MIN, "git push origin chore/upgrade-deps"),
    running("limiter", "Sliding-window limiter", 5 * MIN), running("load", "Load test", 2 * MIN, { kind: "codex" }),
  ],
  file: file("t-limit", {
    "data-reports": [["t-refund", "Refund analysis", ["refund"]], ["t-orders", "October orders", ["orders"]]],
    research: [["t-rivals", "Competitor notes", ["rivals"]], ["t-vector", "Vector database", ["vector"]]],
    website: [["t-images", "Speed up images", ["images"]], ["t-pricing", "New pricing page", ["pricing"]]],
    "mobile-app": [["t-crash", "Crash on launch", ["crash"]], ["t-push", "Push notifications", ["push"]], ["t-sync", "Offline mode", ["sync", "rules"]]],
    "billing-service": [["t-invoice", "Invoice PDF export", ["invoice"]], ["t-login", "Fix login redirect", ["login"]],
      ["t-deps", "Upgrade dependencies", ["deps"]], ["t-limit", "Add API rate limiting", ["limiter", "load"]]],
  }),
  ...over,
});

/** Loads main.ts with a backend that keeps `state` like the native one. */
async function start(browser, server, state, { width = 1440, height = 900, scale = 1 } = {}) {
  const page = await browser.newPage({ deviceScaleFactor: scale });
  await page.setViewportSize({ width, height });
  await page.route("**/rows-fixture", (route) => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "rows-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify(state)};
    window.__state = state;
    window.__calls = {};
    for (const [key, value] of Object.entries(state.storage ?? {})) localStorage.setItem(key, value);
    const copy = (v) => JSON.parse(JSON.stringify(v));
    let seq = 0;
    const listed = () => ({ seq: ++seq, agents: copy(state.agents) });
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
    window.__emit = emit;
    window.__push = () => emit("agents", listed());
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      switch (cmd) {
        case "app_name": return "Shifu";
        case "agents_list": return listed();
        // No finished turn was looked at yet (a first start takes them all for seen).
        case "seen_load": return {};
        case "tasks_load": return copy(state.file);
        case "task_set_current": state.file.current = args.id; return copy(state.file);
        case "task_rename": state.file.tasks.find((t) => t.id === args.id).name = args.name; return copy(state.file);
        case "reply_to_wait": case "answer_ask": case "wait_reply_status": case "ask_answer_status": return "queued";
        case "term_attach": return 1;
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "bots_dir": return "/h/bots";
        case "roles_get": return { shown: [], present: [] };
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "clis_detect": return { agents: ["claude", "codex"].map((kind) => ({ kind, name: kind, path: "/bin/" + kind, install_url: "https://example.com" })), tmux: "/bin/tmux", shell_read: true };
        case "language_get": return state.chinese ? "zh" : "en";
        case "ui_chinese": return !!state.chinese;
        case "permissions_chosen": case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": return {};
        case "task_record_new": return state.fresh ?? {};
        case "task_record_unread": return { total: 0, events: [] };
        case "bot_list": case "signoffs_awaiting": case "recent_dirs": case "search_conversations": case "models_list": case "remote_macs_load": return [];
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        default: return null;
      }
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .project").first().waitFor({ state: "attached", timeout: 5000 });
  return page;
}

function scene(name, body, seconds = 30) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    try {
      await server.listen();
      await body((state, size) => start(browser, server, state, size));
    } finally {
      await browser.close();
      await server.close();
    }
  }, seconds * 1000);
}

const shots = process.env.SHIFU_SHOTS;
const shot = async (page, name) => { if (shots) await page.waitForTimeout(300).then(() => page.screenshot({ path: `${shots}/${name}.png` })); };
const storage = ({ sidebar = 100, width = 248, ...more } = {}) => ({ "shifu.fontSizes": JSON.stringify({ terminal: 14, sidebar, sidebarWidth: width }), ...more });
const LIGHT = { "shifu.theme": JSON.stringify({ bg: "#f6f5f2", text: "#26272b", accent: "#2f6fd6" }) };

scene("the fifteen conversations of the agreed picture fit a window of 1440x900 at 120% text without scrolling", async (open) => {
  for (const [theme, colours] of [["dark", {}], ["light", LIGHT]]) {
    const page = await open(sample({ storage: storage({ sidebar: 120, ...colours }) }), { scale: 2 });
    await page.locator(".bell-count:visible").waitFor();
    await shot(page, `picture-${theme}`);
    const list = await page.locator(".sidebar .projects").evaluate((e) => {
      const rows = [...e.querySelectorAll(".row, .task-row")].filter((r) => r.getClientRects().length);
      const last = rows.at(-1).getBoundingClientRect().bottom;
      e.scrollTop = 9999;
      return { rows: rows.length, room: e.getBoundingClientRect().bottom - last, scrolled: e.scrollTop, wide: e.scrollWidth - e.clientWidth };
    });
    console.log(theme, list);
    expect(list).toEqual({ rows: 15, room: list.room, scrolled: 0, wide: 0 });
    expect(list.room).toBeGreaterThan(0);
    await page.close();
  }
});
