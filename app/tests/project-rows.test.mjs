// Run with SHIFU_TEST_CONNECTOR. The rows under the projects: a row is bold exactly while its conversation is on the
// waiting list, and how tall it is depends only on how long ago it last changed, so a press in the sidebar never moves
// another row. The real main.ts in the browser, against a small backend.
// SHIFU_SHOTS=<dir> saves pictures; ROWS_SEED=<n> walks the random walk another way.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";
import { openBell, openProjects } from "./open-bell.mjs";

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

async function start(browser, server, state, { width = 1440, height = 900, scale = 1 } = {}) {
  const page = await browser.newPage({ deviceScaleFactor: scale });
  await page.setViewportSize({ width, height });
  // It runs on from now, and a scene moves it on: a reply counts as read a moment after it is in front.
  await page.clock.install({ time: Date.now() });
  await page.route("**/rows-fixture", (route) => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  return boot(page, server, state);
}

/** Shifu quits and starts again: what the window and the backend had saved is there. */
const restart = async (page, server) => boot(page, server, { ...await page.evaluate("window.__state"), storage: {} });

/** Loads main.ts with a backend that keeps `state` like the native one. */
async function boot(page, server, state) {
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
        case "seen_load": return state.seen ?? {};
        case "seen_save": state.seen = args.seen; return null;
        case "layout_load": return state.layouts?.[args.taskId] ?? null;
        case "layout_save": (state.layouts ??= {})[args.taskId] = args.json; return null;
        case "task_make_lead": (state.file.agent_order ??= {})[args.task] = args.names; return copy(state.file);
        case "tasks_load": return copy(state.file);
        case "task_set_current": state.file.current = args.id; return copy(state.file);
        case "task_rename": state.file.tasks.find((t) => t.id === args.id).name = args.name; return copy(state.file);
        case "snooze_wait": state.agents.find((a) => a.name === args.name).snoozed_until = args.until; return null;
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
  // It reads the list again once it hears of changes.
  await expect.poll(() => page.evaluate("window.__calls.agents_list.length"), { timeout: 5000 }).toBeGreaterThan(1);
  return page;
}

function scene(name, body, seconds = 30) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    try {
      await server.listen();
      await body((state, size) => start(browser, server, state, size), (page) => restart(page, server));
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
    expect(list).toEqual({ rows: 15, room: list.room, scrolled: 0, wide: 0 });
    expect(list.room).toBeGreaterThan(0);
    await page.close();
  }
});

/** The rows as they are drawn, from top to bottom: whose each one is, where, how tall, and what it says. */
const ROWS = `(() => {
  const drawn = (e) => !!e && e.getClientRects().length > 0;
  return [...document.querySelectorAll(".projects .project-row, .projects .task-row, .projects .row")].filter(drawn).map((e) => {
    const [box, words, number] = [e.getBoundingClientRect(), e.querySelector(".row-words"), e.querySelector(".wait-count")];
    const name = e.querySelector(".project-name, .task-name, .row-name, input");
    return { key: e.dataset.agent ?? e.closest(".task")?.dataset.taskId ?? e.closest(".project").dataset.projectPath, top: box.top, height: box.height,
      name: name.value ?? name.textContent, bold: Number(getComputedStyle(name).fontWeight) >= 600, words: drawn(words) ? words.innerText : "",
      number: drawn(number) ? number.textContent + (number.classList.contains("approval") ? " amber" : "") : "", title: e.title, label: e.getAttribute("aria-label") };
  });
})()`;
const rows = (page) => page.evaluate(ROWS);
const rowOf = async (page, key) => (await rows(page)).find((r) => r.key === key);
/** Where each row is, for what must not move. */
const places = (all) => Object.fromEntries(all.map(({ key, top, height }) => [key, [top, height]]));
const open = (page, name) => page.locator(`.projects .row[data-agent="${name}"]`).click();
const taskRow = (page, id) => page.locator(`.projects .task[data-task-id="${id}"] > .task-row`);
/** What is in front counts as read after a second and a half. */
const read = (page) => page.clock.runFor(1600);
/** The backend's conversation `name` becomes `over`, by the page's clock, and the window hears of it. */
const becomes = (page, name, over) => page.evaluate(`(() => {
  const agent = window.__state.agents.find((a) => a.name === ${JSON.stringify(name)});
  Object.assign(agent, ${JSON.stringify(over)}, ${"status" in over} ? { status_since: Math.floor(Date.now() / 1000) } : {});
  return window.__push();
})()`);

const REPLY = "## **Done.** See `notes.md`\n\nThe queue survives a restart.\n41 tests pass.";
/** One task of its own for each of `agents`, under its name. */
const alone = (agents) => agents.map((a) => [`t-${a.name}`, a.title, [a.name], { auto_name: true }]);

scene("a row says what its conversation waits for or said last; the folder, the branch and the state are on hover and read out", async (open_) => {
  const agents = [
    approval("deps", "Upgrade dependencies", MIN, "git push origin chore/upgrade-deps"),
    asks("login", "Login redirect", 12 * MIN, "Lax or Strict?", { last_message: "Both work here.\nLax or Strict?", cwd: "/w/shop/login", branch: "fix/login" }),
    done("sync", "Sync queue", 26 * MIN, "41 tests pass.", { last_message: REPLY, label: "Offline sync" }),
    running("busy", "Pricing page", 9 * MIN), running("asker", "Rate limits", 9 * MIN, { ask: { id: "q1", question: "Ten or twenty a second?", options: [], at: ago(MIN) } }),
    running("codex", "Load test", 2 * MIN, { kind: "codex", pending_questions: ["Which region?"], pending_question_ids: ["c1"] }),
    agent("asleep", "Old notes", 2 * HOUR, { status: "exited", exited: true, asleep: true, last_message: REPLY }),
    done("old", "Refund analysis", 13 * HOUR, "Refunds are down 4%."), agent("late", "Crash on launch", 11.9 * HOUR, { last_message: REPLY, held: { count: 2, since: ago(5 * MIN), reason: "it is working" } }),
    // A question that is not worded as one, and a turn that was cut short: neither shows the reply of the turn before.
    turn("menu", "Pick a region", 3 * MIN, "question_tool", "Pick a region:", { last_message: "The turn before this one.", turn_done: false, silent: true }),
    turn("cut", "Cut short", 4 * MIN, "turn_done", null, { last_message: "The turn before this one.", turn_done: false, silent: true }),
    agent("front", "In front", MIN),
  ];
  const page = await open_({ agents, file: file("t-front", { shop: alone(agents) }), storage: storage() });
  const said = async () => Object.fromEntries((await rows(page)).filter((r) => r.key !== "/w/shop").map((r) => [r.key, `${r.bold ? "bold" : "normal"}: ${r.words}`]));
  const all = {
    deps: "bold: Run: git push origin chore/upgrade-deps", login: "bold: Lax or Strict?", sync: "bold: 41 tests pass.", busy: "normal: Running",
    asker: "bold: Ten or twenty a second?", codex: "bold: Which region?", asleep: "normal: Asleep", old: "bold: ", late: "normal: Idle", front: "normal: Idle",
    menu: "bold: Pick a region:", cut: "bold: Done",
  };
  await expect.poll(said).toEqual(all);
  // One line after 12 hours; what it said is still on hover.
  const heights = async () => Object.fromEntries((await rows(page)).map((r) => [r.key, r.height]));
  expect(await heights()).toEqual({ "/w/shop": 25, ...Object.fromEntries(agents.map((a) => [a.name, a.name === "old" ? 25 : 38])) });
  const { title, label } = await rowOf(page, "login");
  expect(title.split("\n")).toEqual(["Login redirect", "Waiting for you", "Lax or Strict?", "Needs reply: Open the conversation to answer the follow-up question.", "/w/shop/login  fix/login", "login"]);
  expect(label).toBe(title.replaceAll("\n", ", "));
  expect((await rowOf(page, "old")).title).toContain("Refunds are down 4%.");
  expect((await rowOf(page, "late")).title).toContain("2 messages waiting 5m: it is working");
  // Opened, a question and a finished turn leave the list, and an approval stays: its agent is stopped. Read, a row says
  // how its reply begins; no row moved.
  const before = places(await rows(page));
  for (const name of ["login", "sync", "deps", "asker"]) {
    await open(page, name);
    await read(page);
  }
  await expect.poll(said).toEqual({ ...all, login: "normal: Both work here.", sync: "normal: Done. See notes.md", asker: "normal: Running" });
  expect(places(await rows(page))).toEqual(before);
  // It asks again.
  await becomes(page, "login", { wait_id: "w-login-2", status: "needs_reply" });
  expect((await said()).login).toBe("bold: Lax or Strict?");
  // Bold is read out, and on hover.
  expect(Object.fromEntries((await rows(page)).map((r) => [r.key, /^[^,]+, Waiting for you, /.test(r.label)])))
    .toEqual({ "/w/shop": false, ...Object.fromEntries((await rows(page)).slice(1).map((r) => [r.key, r.bold])) });
});

const LONG = "Rewrite the whole onboarding so that a person who has never opened a terminal can start in under a minute";
scene("a row is as tall as the rule says whatever it holds, in the narrowest and the widest sidebar, and nothing runs over its edge", async (open_) => {
  const agents = [
    asks("long", LONG, MIN, `${LONG}?`), done("unbroken", "w".repeat(140), HOUR, "x".repeat(280)),
    asks("chinese", "把支付回调改成幂等，并给对账脚本补上回归测试", 2 * HOUR, "对账脚本跑完了，有 3 笔对不上，要我先发邮件给财务，再把差额记到新表里吗？"),
    running("emoji", "🚀 Launch 👩‍👩‍👧‍👦 \u0e17\u0e35\u0e48\u0e19\u0e35\u0e48", 9 * MIN, { held: { count: 3, since: ago(HOUR), reason: "it is working" } }), agent("old", LONG, 3 * DAY, { kind: "codex" }),
    approval("lead", LONG, 0, `rm -r build && ${"y".repeat(200)}`), running("mate", LONG, 0), approval("busy", LONG, MIN, "make", { held: { count: 12, since: ago(HOUR), reason: "it waits" } }),
    done("folded", LONG, 50 * MIN, LONG), agent("other", "Idle one", DAY),
  ];
  const projects = { shop: [...alone(agents.slice(0, 5)), ["t-team", LONG, ["lead", "mate", "busy"], { mode: "team" }]], [`far-${"folder-".repeat(20)}`]: [["t-pair", LONG, ["folded", "other"]]] };
  const expected = { long: 38, unbroken: 38, chinese: 38, emoji: 38, old: 25, "t-team": 25, lead: 38, mate: 38, busy: 38, "t-pair": 38 };
  for (const [sidebar, width, colours] of [[100, 180, {}], [100, 520, LIGHT], [120, 180, LIGHT], [120, 520, {}], [150, 180, {}], [150, 248, {}]]) {
    const page = await open_({ agents, file: file("t-team", projects), fresh: { "t-emoji": 12, "t-pair": 3 }, storage: storage({ sidebar, width, ...colours }) }, { scale: 2 });
    await page.locator(".task-new:visible").first().waitFor();
    await taskRow(page, "t-team").locator(".task-disclosure").click();
    // To a tenth of a pixel: the engines lay out in 64ths.
    const drawn = Object.entries({ ...expected, "/w/shop": 25, [`/w/${Object.keys(projects)[1]}`]: 25 }).map(([key, height]) => [key, (height * sidebar / 100).toFixed(1)]);
    expect(Object.fromEntries((await rows(page)).map((r) => [r.key, r.height.toFixed(1)])), `${sidebar}% ${width}px`).toEqual(Object.fromEntries(drawn));
    // "Lead" is beside a name that keeps 3em, or not there: the name then has as much room as a teammate's.
    const heads = Object.fromEntries(await page.locator(".projects .row:visible").evaluateAll((all) => all.map((row) => {
      const [name, lead] = [".row-name", ".row-lead"].map((part) => row.querySelector(part).getBoundingClientRect());
      return [row.dataset.agent, { room: name.width, tagged: lead.width > 0 && lead.top < name.bottom }];
    })));
    expect(Object.keys(heads).filter((name) => heads[name].tagged), `${sidebar}% ${width}px`).toEqual(width === 520 ? ["lead"] : []);
    if (heads.lead.tagged) expect(heads.lead.room).toBeGreaterThanOrEqual(39 * sidebar / 100);
    else expect(Math.abs(heads.lead.room - heads.mate.room), `${sidebar}% ${width}px: ${JSON.stringify(heads)}`).toBeLessThan(1);
    // What else does not fit is cut in the name; the age, the counts and the arrow stay whole inside the row.
    expect(await page.locator(".sidebar .projects").evaluate((list) => {
      const edge = list.getBoundingClientRect().right;
      const out = [...list.querySelectorAll("*")].filter((e) => e.getClientRects().length && getComputedStyle(e).opacity !== "0" && e.getBoundingClientRect().right > edge + 0.5);
      const cut = [...list.querySelectorAll(".row-age, .row-held, .task-new, .task-disclosure")].filter((e) => e.getClientRects().length && e.scrollWidth > e.clientWidth + 1);
      return [...out, ...cut].map((e) => e.className);
    }), `${sidebar}% ${width}px`).toEqual([]);
    // Renamed in place: no row moves, and the field is all there, taller than the line it is in.
    const before = places(await rows(page));
    await page.locator('.projects .row[data-agent="long"]').dblclick();
    await page.locator(".projects .task-edit").waitFor();
    await read(page);
    expect(places(await rows(page))).toEqual(before);
    expect(await page.locator(".projects .task-edit").evaluate((field) => {
      const { left, width, top, bottom } = field.getBoundingClientRect();
      return [top + 1, bottom - 1].map((y) => document.elementsFromPoint(left + width / 2, y).includes(field));
    }), `${sidebar}% ${width}px`).toEqual([true, true]);
    await shot(page, `rows-${sidebar}-${width}`);
    await page.keyboard.press("Escape");
    expect(places(await rows(page))).toEqual(before);
    await page.locator('.projects .row[data-agent="lead"]').click({ button: "right" });
    await page.getByRole("menuitem", { name: "Rename" }).click();
    expect(await page.locator(".projects .task-edit").evaluate((field) => field.getBoundingClientRect().width), `${sidebar}% ${width}px`).toBeGreaterThanOrEqual(heads.mate.room - 1);
    await shot(page, `rename-${sidebar}-${width}`);
    await page.keyboard.press("Escape");
    expect(places(await rows(page))).toEqual(before);
    await page.close();
  }
}, 60);

scene("the drag handle shows under the pointer and with the keyboard on it, a pin always, and the name has its room", async (open_) => {
  const agents = [agent("a", LONG, MIN), agent("b", LONG, MIN), agent("c", "Third", MIN)];
  const page = await open_({ agents, file: file("t-c", { shop: alone(agents) }), storage: storage({ "shifu.pinnedTasks": '["t-b"]' }) });
  const handle = (id) => page.locator(`.projects .task[data-task-id="${id}"] .task-reorder-handle`);
  const seen = () => Promise.all(["t-a", "t-b", "t-c"].map((id) => handle(id).evaluate((e) => getComputedStyle(e).opacity)));
  const name = () => page.locator('.projects .row[data-agent="a"] .row-name').evaluate((e) => { const { left, width } = e.getBoundingClientRect(); return [left, width]; });
  await page.mouse.move(800, 500);
  await expect.poll(seen).toEqual(["0", "1", "0"]);
  const before = await name();
  // It is in the row's margin: the name starts where the dot and the mark leave it, and does not move.
  expect(before[0] - await page.locator(".projects").evaluate((e) => e.getBoundingClientRect().left)).toBe(12 + 8 + 6 + 12 + 6);
  await page.locator('.projects .row[data-agent="a"]').hover();
  await expect.poll(seen).toEqual(["1", "1", "0"]);
  expect(await name()).toEqual(before);
  await page.mouse.move(800, 500);
  await expect.poll(seen).toEqual(["0", "1", "0"]);
  // With the keyboard on it, it shows, and the arrow keys move the task as before.
  await handle("t-a").focus();
  await expect.poll(seen).toEqual(["1", "1", "0"]);
  expect(await name()).toEqual(before);
  await page.keyboard.press("ArrowDown");
  await expect.poll(() => page.evaluate("window.__calls.task_reorder?.at(-1).ids")).toEqual(["t-b", "t-c", "t-a"]);
});

scene("a folded task names who needs the person most, a folded project says how many wait; opening one task folds no other", async (open_) => {
  const page = await open_({ storage: storage(), agents: [
    running("lead", "Limiter", 5 * MIN), done("fin", "Docs", 3 * MIN, "The guide is ready."), approval("ok", "Load test", MIN, "npm run load"),
    running("one", "Writer", 2 * MIN), agent("two", "Reader", 20 * HOUR), agent("three", "Third", 3 * MIN), agent("solo", "Alone", MIN),
  ], file: file("t-solo", { shop: [["t-team", "Rate limiting", ["lead", "fin", "ok"], { mode: "team" }], ["t-pair", "Essay", ["one", "two", "three"]]], desk: [["t-solo", "Alone", ["solo"]]] }) });
  await page.locator(".bell-count:visible").waitFor();
  const task = async (id) => { const { bold, words } = await rowOf(page, id); return [bold, words.replace(/\s+/g, " ")]; };
  expect(await task("t-team")).toEqual([true, "Load test: Run: npm run load"]);
  expect(await task("t-pair")).toEqual([false, expect.stringMatching(/^Running \+2 ?2$/)]);
  // Unfolded, its heading is one line, and its rows say so themselves.
  await taskRow(page, "t-team").locator(".task-disclosure").click();
  expect(await rows(page)).toEqual(expect.arrayContaining([expect.objectContaining({ key: "t-team", bold: true, words: "", height: 25 }),
    expect.objectContaining({ key: "ok", bold: true, words: "Run: npm run load" }), expect.objectContaining({ key: "lead", bold: false, words: "Running" })]));
  // The approval was answered: the next one is named.
  await taskRow(page, "t-team").locator(".task-disclosure").click();
  await becomes(page, "ok", { status: "running", wait_id: null, wait_kind: null, waiting_for: null });
  expect(await task("t-team")).toEqual([true, "Docs: The guide is ready."]);
  // The project: nothing while it is unfolded.
  const project = async () => (await rowOf(page, "/w/shop")).number;
  expect(await project()).toBe("");
  await page.locator(".projects .project-name", { hasText: "shop" }).click();
  expect(await project()).toBe("1");
  await becomes(page, "ok", { status: "needs_approval", wait_id: "w-ok-2", wait_kind: "approval", waiting_for: "Bash：npm publish" });
  expect(await project()).toBe("2 amber");
  await page.locator(".projects .project-name", { hasText: "shop" }).click();
  expect(await project()).toBe("");
  // A Simple task unfolds as it is opened, and stays so when another is: that press moves none of its rows.
  await taskRow(page, "t-pair").locator(".task-fold").click();
  await expect.poll(async () => (await rows(page)).map((r) => r.key)).toContain("three");
  await read(page);
  const before = places(await rows(page));
  for (const name of ["solo", "three", "solo"]) {
    await open(page, name);
    await read(page);
    expect(places(await rows(page))).toEqual(before);
  }
});

const inFront = (page) => page.evaluate(`import("/src/store.ts").then((s) => s.getActiveAgent())`);
const waiting = (page) => page.evaluate(`import("/src/store.ts").then((s) => s.getWaitingList().map((w) => w.agent.name))`);

scene("a folded Simple task opens the conversation its second line names, once for a double click; a Team task opens its lead and says so", async (open_) => {
  const state = () => ({ storage: storage(), agents: [
    running("one", "Writer", 2 * MIN), asks("late", "Reader", 3 * MIN, "Which chapter?"), asks("early", "Editor", 20 * MIN, "British spelling?"),
    running("lead", "Limiter", 5 * MIN), approval("ok", "Load test", MIN, "npm run load"), running("w1", "Night", 4 * MIN), agent("w2", "Day", MIN), agent("solo", "Alone", MIN),
  ], file: file("t-solo", { shop: [["t-essay", "Essay", ["one", "late", "early"]], ["t-team", "Rate limiting", ["lead", "ok"], { mode: "team" }], ["t-quiet", "Shifts", ["w1", "w2"]]], desk: [["t-solo", "Alone", ["solo"]]] }) });
  // Dragged so that a double click's second press lands on another one's row.
  const dragged = () => { const all = state(); all.file.agent_order = { "t-essay": ["late", "one", "early"] }; return all; };
  for (const press of ["click", "dblclick"]) for (const part of [".task-fold", ".task-name"]) {
    const page = await open_(dragged());
    await page.locator(".bell-count:visible").waitFor();
    // The one that has waited longest, not the one that works or the newest question.
    expect(await rowOf(page, "t-essay")).toMatchObject({ words: "Editor: British spelling?", label: expect.stringMatching(/^Essay, Waiting for you, Editor: British spelling\?/) });
    expect((await rowOf(page, "t-quiet")).label).not.toContain("Waiting for you");
    const { x, y, width, height } = await taskRow(page, "t-essay").locator(part).boundingBox();
    const click = async (clickCount) => { await page.mouse.down({ clickCount }); await page.mouse.up({ clickCount }); };
    await page.mouse.move(x + width / 2, y + height / 2);
    await click(1);
    await expect.poll(() => inFront(page)).toBe("early");
    // A hand's second click comes once the rows are there, under the pointer.
    await expect.poll(async () => (await rows(page)).map((r) => r.key)).toContain("late");
    if (press === "dblclick") await click(2);
    await page.waitForTimeout(200);
    await read(page);
    expect([await inFront(page), await waiting(page)], `${press} ${part}`).toEqual(["early", ["ok", "late"]]);
    if (press === "dblclick") { await page.close(); continue; }
    // Nobody of it waits: the one that works.
    await taskRow(page, "t-quiet").locator(part).click();
    await expect.poll(() => inFront(page)).toBe("w1");
    // Team: the approval is named, the lead opens, and the row says so.
    expect(await rowOf(page, "t-team")).toMatchObject({ words: "Load test: Run: npm run load", bold: true });
    expect(await taskRow(page, "t-team").locator(".task-fold").getAttribute("title")).toBe("Load test: Run: npm run load. Click to open the lead.");
    await taskRow(page, "t-team").locator(part).click();
    await expect.poll(() => inFront(page)).toBe("lead");
    // No drawer comes over it a moment later.
    await page.waitForTimeout(300);
    expect([await inFront(page), await page.locator(".agent-drawer:visible").count(), await waiting(page)]).toEqual(["lead", 0, ["ok", "late"]]);
    await page.close();
  }
  // Folded by hand it stays so as it opens, and by the second click its line names the next one.
  const page = await open_(dragged());
  await page.locator(".bell-count:visible").waitFor();
  for (let i = 0; i < 2; i++) await taskRow(page, "t-essay").locator(".task-disclosure").click();
  const line = taskRow(page, "t-essay").locator(".task-fold");
  const { x, y, width, height } = await line.boundingBox();
  await page.mouse.move(x + width / 2, y + height / 2);
  await page.mouse.down(); await page.mouse.up();
  await expect.poll(() => line.textContent()).toContain("Reader: Which chapter?");
  await page.mouse.down({ clickCount: 2 }); await page.mouse.up({ clickCount: 2 });
  await page.waitForTimeout(200);
  await read(page);
  expect([await inFront(page), await waiting(page)]).toEqual(["early", ["ok", "late"]]);
}, 60);

scene("when nobody of a folded Simple task waits, its line names who asked, else who works, and opens that one; else nobody, and it opens as it was left", async (open_) => {
  const page = await open_({ storage: storage(), agents: [asks("read", "Reader", 9 * MIN, "British spelling?"), running("busy", "Writer", 2 * MIN), agent("solo", "Alone", MIN)],
    file: file("t-pair", { shop: [["t-pair", "Essay", ["read", "busy"]], ["t-solo", "Alone", ["solo"]]] }) });
  await expect.poll(() => inFront(page)).toBe("busy");
  const line = taskRow(page, "t-pair").locator(".task-fold"), fold = taskRow(page, "t-pair").locator(".task-disclosure");
  /** With `last` left in front and the task folded: what the line says on hover, and what a click on it opens. */
  const opens = async (last) => {
    await open(page, last);
    await expect.poll(() => inFront(page)).toBe(last);
    await read(page);
    await fold.click();
    await open(page, "solo");
    await expect.poll(() => inFront(page)).toBe("solo");
    const title = await line.getAttribute("title");
    await line.click();
    await expect.poll(() => inFront(page)).not.toBe("solo");
    await page.waitForTimeout(200);
    const got = [title, await inFront(page)];
    await fold.click();
    return got;
  };
  await open(page, "read");
  await read(page);
  expect(await opens("busy")).toEqual(["Reader: Needs reply  +1: 1 running", "read"]);
  await becomes(page, "read", { status: "idle", wait_id: null, wait_kind: null, waiting_for: null });
  expect(await opens("read")).toEqual(["Writer: Running  +1: 1 idle", "busy"]);
  await becomes(page, "busy", { status: "idle" });
  expect(await opens("busy")).toEqual(["Idle  +1: 1 idle", "busy"]);
  expect(await opens("read")).toEqual(["Idle  +1: 1 idle", "read"]);
});

scene("the line of a folded Team task and the team bar of its lead start with the same conversation", async (open_) => {
  const page = await open_({ storage: storage(), agents: [running("lead", "Limiter", 5 * MIN), done("fin", "Docs", 30 * MIN, "The guide is ready."),
    asks("ask", "Reader", 20 * MIN, "British spelling?"), approval("ok", "Load test", MIN, "npm run load"), agent("solo", "Alone", MIN),
  ], file: file("t-solo", { shop: [["t-team", "Rate limiting", ["lead", "fin", "ask", "ok"], { mode: "team" }]], desk: [["t-solo", "Alone", ["solo"]]] }) });
  await page.locator(".bell-count:visible").waitFor();
  const both = async () => [(await rowOf(page, "t-team")).words, (await page.locator(".team-ask-text").textContent()).split(":")[0]];
  await taskRow(page, "t-team").locator(".task-fold").click();
  await expect.poll(() => inFront(page)).toBe("lead");
  await expect.poll(both).toEqual(["Load test: Run: npm run load", "Load test"]);
  await becomes(page, "ok", { status: "running", wait_id: null, wait_kind: null, waiting_for: null });
  await expect.poll(both).toEqual(["Reader: British spelling?", "Reader"]);
  // With the questions one has read still listed, both go on naming it; and one asked while its conversation works.
  await page.evaluate('import("/src/store.ts").then((store) => store.setHideRead(false))');
  await page.locator(".team-ask-answer").click();
  await read(page);
  await page.locator(".agent-drawer-close").click();
  await expect.poll(both).toEqual(["Reader: British spelling?", "Reader"]);
  await becomes(page, "ask", { status: "running", wait_id: null, wait_kind: null, waiting_for: null, ask: { id: "q1", question: "Ten or twenty a second?", options: [], at: ago(MIN) } });
  await expect.poll(both).toEqual(["Reader: Ten or twenty a second?", "Reader"]);
  expect(await page.locator(".team-ask-text").textContent()).toBe("Reader: Ten or twenty a second? (+1 more)");
});

scene("a click on a task's row brings what the row speaks of in front, whatever is over it", async (open_) => {
  const page = await open_({ storage: storage(), agents: [running("lead", "Limiter", 5 * MIN), asks("ask", "Reader", 20 * MIN, "British spelling?"),
    asks("one", "Login bug", 3 * MIN, "Lax or Strict?"), running("two", "Load test", MIN), agent("three", "Docs", HOUR)],
  file: file("t-one", { shop: [["t-team", "Rate limiting", ["lead", "ask"], { mode: "team" }]], desk: [["t-one", "Login bug", ["one"], { auto_name: true }], ["t-pair", "Pair", ["two", "three"]]] }) });
  const file_ = () => page.evaluate('import("/src/preview.ts").then((preview) => preview.openFile("/w/notes.md"))');
  await expect.poll(() => inFront(page)).toBe("one");
  await read(page);
  // One conversation, behind a file, asks again.
  await file_();
  await expect.poll(() => inFront(page)).toBe(null);
  await becomes(page, "one", { wait_id: "w-one-2", waiting_for: "Merge it?" });
  await expect.poll(() => waiting(page)).toEqual(["ask", "one"]);
  await open(page, "one");
  await expect.poll(() => inFront(page)).toBe("one");
  await expect.poll(() => waiting(page)).toEqual(["ask"]);
  // A Team task: the drawer of a teammate is over its lead, then a file.
  await taskRow(page, "t-team").click();
  await expect.poll(() => inFront(page)).toBe("lead");
  await page.locator(".team-chip").click();
  await page.locator(".agent-drawer:visible").waitFor();
  await read(page);
  const line = taskRow(page, "t-team").locator(".task-fold");
  await line.click();
  await expect.poll(() => page.locator(".agent-drawer:visible").count()).toBe(0);
  expect(await inFront(page)).toBe("lead");
  await expect.poll(() => page.evaluate('document.activeElement?.closest(".term-panel") !== null')).toBe(true);
  await file_();
  await expect.poll(() => inFront(page)).toBe(null);
  await line.click();
  await expect.poll(() => inFront(page)).toBe("lead");
  // Several without a lead, none waiting: the task opens as it was left.
  await taskRow(page, "t-pair").click();
  await expect.poll(() => inFront(page)).toBe("two");
});

scene("a question marked unread where the person is stays so through a restart, and leaves once they open it again", async (open_, restart_) => {
  let page = await open_({ storage: storage(), agents: [running("side", "Load test", 2 * MIN), asks("ask", "Login bug", 3 * MIN, "Lax or Strict?"), agent("solo", "Alone", MIN)],
    file: file("t-pair", { shop: [["t-pair", "Pair", ["side", "ask"]], ["t-solo", "Alone", ["solo"]]] }) });
  await expect.poll(() => inFront(page)).toBe("ask");
  await open(page, "side");
  await expect.poll(() => inFront(page)).toBe("side");
  await open(page, "ask");
  await expect.poll(() => waiting(page)).toEqual([]);
  await read(page);
  await page.locator('.projects .row[data-agent="ask"]').click({ button: "right" });
  await page.getByText("Mark as Unread", { exact: true }).click();
  await expect.poll(() => waiting(page)).toEqual(["ask"]);
  await expect.poll(() => page.evaluate(`JSON.parse(window.__state.layouts?.["t-pair"] ?? "{}").panels`)).toMatchObject({ side: {}, ask: {} });
  // Its tab is in front again, behind another on the way there; they look at it, and go elsewhere.
  page = await restart_(page);
  await expect.poll(() => inFront(page)).toBe("ask");
  await read(page);
  await open(page, "solo");
  await read(page);
  expect(await waiting(page)).toEqual(["ask"]);
  // Going elsewhere ended the mark, and it still waits, also after the next start. Opened then, from its folded task, it
  // leaves for good.
  page = await restart_(page);
  await taskRow(page, "t-pair").click();
  await expect.poll(() => inFront(page)).toBe("ask");
  await expect.poll(() => waiting(page)).toEqual([]);
  await read(page);
  page = await restart_(page);
  await expect.poll(() => inFront(page)).toBe("ask");
  await read(page);
  expect(await waiting(page)).toEqual([]);
});

scene("a Not now that ended while the Mac slept is back in the number, the rows and the Dock badge once it is awake", async (open_) => {
  const page = await open_({ storage: storage(), agents: [asks("ask", "Login bug", 3 * MIN, "Lax or Strict?", { snoozed_until: ago(-HOUR) }), agent("solo", "Alone", MIN)],
    file: file("t-solo", { shop: [["t-ask", "Login bug", ["ask"]], ["t-solo", "Alone", ["solo"]]] }) });
  const all = async () => ({ list: await waiting(page), bold: (await rowOf(page, "ask")).bold, bell: await page.locator(".bell-count:visible").allTextContents(),
    dock: await page.evaluate("window.__calls.set_attention?.at(-1)?.count ?? 0") });
  await read(page);
  expect(await all()).toEqual({ list: [], bold: false, bell: [], dock: 0 });
  // Timers stand still while it sleeps, and the clock goes on; no conversation changes.
  await page.clock.setSystemTime(Date.now() + 2 * HOUR * 1000);
  await page.clock.runFor(16_000);
  expect(await all()).toEqual({ list: ["ask"], bold: true, bell: ["1"], dock: 1 });
});

scene("Make Lead moves that conversation to the top and no other, also when a reply was read since the rows were put in order", async (open_) => {
  const page = await open_({ storage: storage(), agents: [running("lead", "Plan", 9 * MIN), done("fin", "Docs", 3 * MIN, "The guide is ready."), agent("idle", "Index", 2 * MIN), done("new", "Tests", MIN, "All pass."), agent("solo", "Alone", MIN)],
    file: file("t-solo", { shop: [["t-crew", "Crew", ["lead", "fin", "idle", "new"], { mode: "team" }], ["t-solo", "Alone", ["solo"]]] }) });
  await taskRow(page, "t-crew").locator(".task-disclosure").click();
  const names = async () => (await rows(page)).map((r) => r.key).slice(2, 6);
  const before = await names();
  expect(before).toEqual(["lead", "fin", "new", "idle"]);
  await open(page, "fin");
  await expect.poll(() => inFront(page)).toBe("fin");
  await read(page);
  await expect.poll(async () => (await rowOf(page, "fin")).bold).toBe(false);
  expect(await names()).toEqual(before);
  await page.locator('.projects .row[data-agent="idle"]').click({ button: "right" });
  await page.getByText("Make Lead", { exact: true }).click();
  await expect.poll(names).toEqual(["idle", "lead", "fin", "new"]);
});

scene("opening a finished conversation of a task moves none of its rows, also once it counts as read", async (open_) => {
  const page = await open_({ storage: storage(), agents: [done("first", "Finished", 3 * MIN, "Done."), running("second", "Working", 2 * MIN), agent("third", "Idle", MIN), agent("solo", "Alone", MIN)],
    file: file("t-three", { shop: [["t-three", "Three", ["first", "second", "third"]], ["t-solo", "Alone", ["solo"]]] }) });
  const names = async () => (await rows(page)).map((r) => r.key).slice(2, 5);
  await expect.poll(names).toEqual(["first", "second", "third"]);
  await open(page, "solo");
  await becomes(page, "first", { status: "needs_reply", wait_id: "w-first-2" });
  const before = places(await rows(page));
  await open(page, "first");
  expect(places(await rows(page))).toEqual(before);
  await read(page);
  await expect.poll(async () => (await rowOf(page, "first")).bold).toBe(false);
  expect(places(await rows(page))).toEqual(before);
  // A conversation that changes puts them in order anew: working first, then the reply that was read.
  await becomes(page, "third", { status: "running" });
  expect(await names()).toEqual(["second", "third", "first"]);
});

/** It goes to the end of its task's own order, as when it was moved to another task and back. */
const toTheEnd = async (page, name) => {
  const order = await page.evaluate(`(async () => {
    const task = window.__state.file.tasks.find((t) => t.agents.includes("${name}"));
    task.agents = [...task.agents.filter((a) => a !== "${name}"), "${name}"];
    await window.__emit("tasks-changed");
    return task.agents.join();
  })()`);
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((s) => s.getTasks().find((t) => t.agents.includes("${name}")).agents.join())`)).toBe(order);
};
scene("the first row of a Team task is its lead's and says so, also once the task's own order is all that changed", async (open_) => {
  const page = await open_({ storage: storage(), agents: [running("first", "Plan", 3 * MIN), running("second", "Build", 2 * MIN), running("third", "Check", MIN)],
    file: file("t-crew", { shop: [["t-crew", "Crew", ["first", "second", "third"], { mode: "team" }]] }) });
  await taskRow(page, "t-crew").locator(".task-disclosure").click();
  const lead = async () => [(await rows(page))[2].key, ...await page.locator(".projects .row", { has: page.locator(".row-lead:visible") }).evaluateAll((all) => all.map((e) => e.dataset.agent))];
  expect(await lead()).toEqual(["first", "first"]);
  await toTheEnd(page, "first");
  await expect.poll(lead).toEqual(["second", "second"]);
});

/** The same numbers for the same seed (mulberry32). */
const random = (seed) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

/** The walk's Mac: tasks of one conversation and of several, Simple and Team, in three projects. `LATER` are not started
 *  yet. The project manager's own task can wait too, and has no row here. */
const WALKED = {
  alpha: [["t-one", "One", ["one"]], ["t-trio", "Trio", ["ann", "ben", "cat"]]],
  beta: [["t-two", "Two", ["two", "kit"]], ["t-crew", "Crew", ["dan", "eve", "fay", "liv"], { mode: "team" }], ["t-three", "Three", ["three"]]],
  gamma: [["t-pair", "Pair", ["gus", "hal"]], ["t-four", "Four", ["four"]]],
};
const LATER = ["kit", "liv"];

// The rule: a row is bold exactly while its conversation is in `getWaitingList`, and how tall it is depends only on how
// long ago it last changed, so a press in the sidebar never moves another row. What the agents and the person can do, in
// an order nobody chose. A fold is the one press meant to move rows, and it moves only those below it. These two seeds
// reach all 19 kinds of row between them.
for (const seed of process.env.ROWS_SEED ? process.env.ROWS_SEED.split(",").map(Number) : [14, 23]) {
  scene(`a random walk (seed ${seed}): the bold rows are the waiting list's, and no press moves another row`, async (open_) => {
    const next = random(seed);
    const pick = (all) => all[Math.floor(next() * all.length)];
    const everyone = [...Object.values(WALKED).flat().flatMap(([, , names]) => names), "pm"];
    const there = new Set(everyone.filter((name) => !LATER.includes(name)));
    /** A project's tasks, each with the conversations it has now. */
    const tasksOf = (project) => WALKED[project].map(([id, , names, over]) => ({ id, names: names.filter((name) => there.has(name)), team: over?.mode === "team" }));
    const kindOf = (name) => (["ben", "eve", "gus", "two", "pm"].includes(name) ? "codex" : "claude");
    const made = (name, i) => agent(name, `Work of ${name}`, [MIN, 5 * HOUR, 20 * HOUR][i % 3], { kind: kindOf(name) });
    const state = { storage: storage(), agents: [...there].map(made), file: file("t-one", WALKED) };
    state.file.tasks.push({ id: "t-pm", project: "/h/pm", name: "PM", auto_name: false, created_at: 1, agents: ["pm"] });
    const page = await open_(state);

    /** What the person folded and opened: a task of several is unfolded as they left it, a Simple one also once it was open. */
    const by = { projects: new Set(), tasks: {}, opened: new Set(["t-one"]), current: "t-one" };
    const unfolded = ({ id, names, team }) => names.length > 1 && (by.tasks[id] ?? (!team && by.opened.has(id)));
    const folds = () => JSON.stringify([[...by.projects], Object.keys(WALKED).flatMap(tasksOf).map(unfolded)]);
    const opened = (id) => { by.opened.add(id); by.current = id; };
    const taskWith = (name) => Object.keys(WALKED).flatMap(tasksOf).find((t) => t.names.includes(name) || t.id === name);

    /** Every row the rule asks for, from the waiting list and the conversations' ages alone. */
    const asked = ({ waits, changed }) => Object.fromEntries(Object.keys(WALKED).flatMap((project) => {
      const conversation = (name) => [name, { bold: waits.some((w) => w.name === name), height: changed[name] ? 38 : 25, number: "" }];
      const own = waits.filter((w) => tasksOf(project).some((t) => t.names.includes(w.name)));
      const heading = (number) => [`/w/${project}`, { bold: false, height: 25, number }];
      if (by.projects.has(project)) return [heading(own.length ? `${own.length}${own.some((w) => w.approval) ? " amber" : ""}` : "")];
      return [heading(""), ...tasksOf(project).flatMap((t) => t.names.length === 1 ? [conversation(t.names[0])] : [
        [t.id, { bold: own.some((w) => t.names.includes(w.name)), height: t.names.length && !unfolded(t) && t.names.some((name) => changed[name]) ? 38 : 25, number: "" }],
        ...(unfolded(t) ? t.names.map(conversation) : []),
      ])];
    }));
    /** The rows, and what they go by, at one moment. */
    const look = () => page.evaluate(`(async () => {
      const [{ getWaitingList, getAgents, getAgentOrder, getTasks, getCurrentId }, { taskAgents, taskLead }] = await Promise.all([import("/src/store.ts"), import("/src/tasks.ts")]);
      const now = Date.now() / 1000;
      return { all: ${ROWS}, current: getCurrentId(), lead: taskLead(getTasks().find((t) => t.id === "t-crew"), getAgents(), getAgentOrder()["t-crew"])?.name,
        tagged: [...document.querySelectorAll(".projects .row-lead")].filter((e) => e.getClientRects().length).map((e) => e.closest(".row").dataset.agent),
        waits: getWaitingList().map(({ agent }) => ({ name: agent.name, approval: agent.status === "needs_approval" && !(agent.snoozed_until > now) })),
        changed: Object.fromEntries(getAgents().map((a) => [a.name, now - a.status_since < 12 * 3600])),
        byState: Object.fromEntries(getTasks().map((t) => [t.id, taskAgents(t, getAgents()).map((a) => a.name).join()])) };
    })()`);

    const walked = [];
    const reached = new Set();
    const why = () => `seed ${seed}, step ${walked.length}, after: ${walked.slice(-8).join("; ")}`;
    const check = async () => {
      const at = await look();
      const { all } = at;
      const wanted = asked(at);
      expect(Object.fromEntries(all.map(({ key, bold, height, number }) => [key, { bold, height: Math.round(height), number }])), why()).toEqual(wanted);
      expect(at.tagged, `${why()} (tagged "Lead")`).toEqual(!by.projects.has("beta") && unfolded(taskWith("t-crew")) ? [at.lead] : []);
      for (const [key, { bold, height, number }] of Object.entries(wanted)) {
        const task = taskWith(key);
        const kind = !task ? (by.projects.has(key.slice(3)) ? "folded project" : "project") : key !== task.id ? (task.names.length > 1 ? "in a task" : "alone")
          : task.names.length ? (unfolded(task) ? "unfolded task" : "folded task") : "empty task";
        reached.add([kind, bold && "bold", height === 38 && "two lines", number.replace(/\d+/, "n")].filter(Boolean).join(", "));
      }
    };
    /** A press: `act` returns the key of the row it was on, or nothing when there was none to press. Its rows are looked at
     *  at once, and again when what it opened counts as read. `still`: how often the states' order changed under rows that
     *  stayed where they were. */
    let still = 0;
    const press = (act) => async () => {
      const [was, folded] = [await look(), folds()];
      const before = places(was.all);
      const key = await act();
      if (!key) return;
      let at;
      for (const later of [0, 1600]) {
        if (later) {
          await expect.poll(async () => (await look()).current, { message: why() }).toBe(by.current);
          await page.clock.runFor(later);
        }
        at = await look();
        const after = places(at.all);
        if (folds() === folded) expect(after, `${why()} (on ${key}, ${later} ms)`).toEqual(before);
        else for (const [row, [top]] of Object.entries(before)) if (top <= before[key][0]) expect(after[row]?.[0], `${why()} (${row} is above the fold of ${key})`).toBe(top);
      }
      if (Object.keys(WALKED).filter((p) => !by.projects.has(p)).flatMap(tasksOf).some((t) => unfolded(t) && at.byState[t.id] !== was.byState[t.id])) still++;
    };
    const one = async (selector) => {
      const all = page.locator(`.projects ${selector}:visible`);
      const count = await all.count();
      return count ? all.nth(Math.floor(next() * count)) : null;
    };
    const keyOf = (row) => row.evaluate((e) => e.closest(".row")?.dataset.agent ?? e.closest(".task")?.dataset.taskId ?? e.closest(".project").dataset.projectPath);

    const openOne = async (selector) => {
      const row = await one(selector);
      if (!row) return null;
      const key = await keyOf(row);
      await row.click();
      opened(taskWith(key).id);
      return key;
    };

    let waits = 0;
    const free = { wait_id: null, wait_kind: null, waiting_for: null, ask: null, pending_questions: null, pending_question_ids: null, snoozed_until: null, turn_done: false, exited: false, asleep: false };
    const changes = (over, from = () => [...there]) => async () => { const all = await from(); if (all.length) await becomes(page, pick(all), over()); };
    const waitsOn = (status, wait_kind, waiting_for) => () => ({ ...free, status, wait_kind, waiting_for, wait_id: `n-${++waits}`, turn_done: wait_kind !== "approval", last_message: "It is **done**.\nAll of it." });
    const steps = {
      "one works": [4, changes(() => ({ ...free, status: "running" }))],
      "one finishes": [6, changes(waitsOn("needs_reply", "turn_done", "All of it."))],
      "one asks": [4, changes(waitsOn("needs_reply", "turn_question", "Which one?"))],
      "one needs approval": [3, changes(waitsOn("needs_approval", "approval", "Bash：npm test"))],
      "a question tool asks": [2, changes(waitsOn("needs_reply", "question_tool", "Which region?"))],
      "Codex asks, whatever it does": [2, changes(() => ({ pending_questions: ["Which branch?"], pending_question_ids: [`c-${++waits}`] }), () => [...there].filter((name) => kindOf(name) === "codex"))],
      "one asks the person, whatever it does": [2, changes(() => ({ ask: { id: `a-${++waits}`, question: "Shall I?", options: ["Yes", "No"], at: ago(0) } }))],
      "one goes to sleep": [1, changes(() => ({ ...free, status: "exited", exited: true, asleep: true }))],
      "one ends": [1, changes(() => ({ ...free, status: "exited", exited: true }))],
      // A press on one asleep wakes it. That it starts is its own change, as any other.
      "one that was woken starts": [2, changes(() => ({ ...free, status: "starting" }),
        () => page.evaluate("window.__state.agents.filter((a) => a.exited && window.__calls.agent_resume?.some((c) => c.name === a.name)).map((a) => a.name)"))],
      "one joins a task": [2, async () => {
        const name = pick(everyone.filter((n) => !there.has(n)));
        if (!name) return;
        there.add(name);
        await page.evaluate(`window.__state.agents.push({ ...${JSON.stringify(made(name, 0))}, status: "running", status_since: Math.floor(Date.now() / 1000) }); window.__push()`);
      }],
      "one is gone": [1, async () => {
        const name = pick([...there]);
        there.delete(name);
        await page.evaluate(`window.__state.agents = window.__state.agents.filter((a) => a.name !== ${JSON.stringify(name)}); window.__push()`);
      }],
      "the team's lead goes to the end of its task": [2, async () => { const { lead } = await look(); if (lead) await toTheEnd(page, lead); }],
      "six hours pass": [3, () => page.clock.fastForward(6 * HOUR * 1000)],
      // The person.
      "a row is opened": [5, press(() => openOne(".row"))],
      "a bold row is opened": [6, press(() => openOne(".row.needs-you"))],
      "a task's name is pressed": [4, press(async () => {
        const row = await one(".task-row .task-name");
        if (!row) return null;
        const key = await keyOf(row);
        const task = taskWith(key);
        if (by.current === key) by.tasks[key] = !unfolded(task);
        else opened(key);
        await row.click();
        return key;
      })],
      "a folded task's second line is pressed": [3, press(async () => {
        const row = await one(".task-fold");
        if (!row) return null;
        const key = await keyOf(row);
        await row.click();
        opened(key);
        return key;
      })],
      "a task's arrow is pressed": [3, press(async () => {
        const row = await one(".task-disclosure");
        if (!row) return null;
        const key = await keyOf(row);
        by.tasks[key] = !unfolded(taskWith(key));
        await row.click();
        return key;
      })],
      "a project's name is pressed": [3, press(async () => {
        const row = await one(".project-name");
        const key = await keyOf(row);
        const project = key.slice(3);
        if (!by.projects.delete(project)) by.projects.add(project);
        await row.click();
        return key;
      })],
      "a menu opens, and marks one unread if it can": [3, press(async () => {
        const row = await one(":is(.row, .task-row)");
        if (!row) return null;
        const key = await keyOf(row);
        await row.click({ button: "right" });
        const unread = page.getByText("Mark as Unread", { exact: true });
        if (await unread.count()) await unread.click();
        else await page.keyboard.press("Escape");
        return key;
      })],
      "one is renamed": [1, press(async () => {
        const row = await one(".row-task");
        if (!row) return null;
        const key = await keyOf(row);
        await row.dblclick();
        opened(taskWith(key).id);
        await page.locator(".projects .task-edit").fill(`Name ${walked.length}`);
        await page.keyboard.press("Enter");
        return key;
      })],
      "Not now": [2, press(async () => {
        await openBell(page);
        const row = page.locator(".wait-row", { has: page.locator(".wait-snooze-open:visible") }).first();
        if (await row.count()) {
          // It comes out with the pointer on its row, and takes a press 0.6 s later, by the browser's own clock. Nor do its
          // buttons right after its rows moved, by the page's, which hears of that once they are drawn.
          const notNow = row.getByRole("button", { name: "Not now", exact: true });
          await row.hover();
          await expect.poll(() => notNow.evaluate((b) => { const r = b.getBoundingClientRect(); return document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2) === b; })).toBe(true);
          await page.clock.runFor(700);
          await notNow.click();
          await row.getByRole("menuitem", { name: "In an hour" }).click();
          await expect.poll(() => row.locator(".wait-snooze-menu:visible").count()).toBe(0);
        }
        await openProjects(page);
        return "Not now";
      })],
    };
    const bag = Object.entries(steps).flatMap(([name, [weight]]) => Array(weight).fill(name));
    await check();
    while (walked.length < 100) {
      walked.push(pick(bag));
      await steps[walked.at(-1)][1]();
      await check();
    }
    console.log(`seed ${seed}: ${reached.size} of 19 kinds of row, ${still} times the states' order changed under a press: ${[...reached].sort().join(" | ")}`);
    if (process.env.ROWS_SEED) return;
    expect(reached.size).toBeGreaterThanOrEqual(17);
    expect(still).toBeGreaterThan(0);
  }, 120);
}
