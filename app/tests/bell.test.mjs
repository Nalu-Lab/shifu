// Run with SHIFU_TEST_CONNECTOR. The sidebar shows the projects or Waiting for you, one at a time, and only the
// person's press changes which: the bell in the icon strip, with the number of rows waiting, and the button above it.
// Progress and the bots are icons in that strip. The real main.ts in the browser, against a small backend.
// SHIFU_SHOTS=<dir> saves pictures; BELL_SEED=<n> walks the random walk another way.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
const appServer = () => createServer({
  configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
  plugins: [{
    name: "bell-unused-crypto",
    resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0bell-unused-crypto" : undefined),
    load: (id) => (id === "\0bell-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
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
const running = (name, title, secs, said, over) => agent(name, title, secs, { status: "running", last_message: said, ...over });
const task = (id, folder, name, agents, over) => ({ id, project: `/w/${folder}`, name, auto_name: false, created_at: 1, agents, ...over });

/** The mock-up's Mac: seven conversations wait, in four of five projects. */
const sample = (over) => ({
  agents: [
    agent("refund", "Refund analysis", DAY), agent("orders", "October orders", DAY, { kind: "codex" }),
    agent("rivals", "Competitor notes", DAY, { kind: "codex" }),
    done("vector", "Vector database", 9 * MIN, "Start with pgvector; notes in research/vector-db.md."),
    done("images", "Speed up images", HOUR, "Pages are 38% lighter; three images need a new crop."),
    running("pricing", "New pricing page", 9 * MIN, "Writing the comparison table"),
    agent("crash", "Crash on launch", 15 * HOUR, { kind: "codex" }),
    asks("push", "Push notifications", 3 * HOUR, "Do you want a sound for finished tasks too?"),
    done("sync", "Sync queue", 26 * MIN, "The queue survives a restart now. 41 tests pass."),
    done("invoice", "Invoice PDF export", 48 * MIN, "PDF export works for all three templates; tests pass."),
    asks("login", "Fix login redirect", 12 * MIN, "Should the session cookie use SameSite=Lax or Strict?"),
    approval("deps", "Upgrade dependencies", MIN, "git push origin chore/upgrade-deps"),
    running("limiter", "Sliding-window limiter", 5 * MIN, "Running the limiter tests"),
    running("load", "Load test", 2 * MIN, "Load running, no errors so far", { kind: "codex" }),
  ],
  file: {
    current: "t-limit",
    project_order: ["/w/data-reports", "/w/research", "/w/website", "/w/mobile-app", "/w/billing-service"],
    tasks: [
      task("t-refund", "data-reports", "Refund analysis", ["refund"]), task("t-orders", "data-reports", "October orders", ["orders"]),
      task("t-rivals", "research", "Competitor notes", ["rivals"]), task("t-vector", "research", "Vector database", ["vector"]),
      task("t-images", "website", "Speed up images", ["images"]), task("t-pricing", "website", "New pricing page", ["pricing"]),
      task("t-crash", "mobile-app", "Crash on launch", ["crash"]), task("t-push", "mobile-app", "Push notifications", ["push"]),
      task("t-sync", "mobile-app", "Offline mode", ["sync"]), task("t-invoice", "billing-service", "Invoice PDF export", ["invoice"]),
      task("t-login", "billing-service", "Fix login redirect", ["login"]), task("t-deps", "billing-service", "Upgrade dependencies", ["deps"]),
      task("t-limit", "billing-service", "Add API rate limiting", ["limiter", "load"]),
    ],
  },
  roles: ["pm"],
  ...over,
});

/** Loads main.ts with a backend that keeps `state` like the native one. */
async function start(browser, server, state, { width = 1440, height = 900, scale = 1 } = {}) {
  const page = await browser.newPage({ deviceScaleFactor: scale });
  await page.setViewportSize({ width, height });
  await page.route("**/bell-fixture", (route) => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "bell-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ bots: [], roles: [], signoffs: [], ...state })};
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
        case "reply_to_wait": case "answer_ask": return "queued";
        case "wait_reply_status": case "ask_answer_status": return "queued";
        case "term_attach": return 1;
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "bots_dir": return "/h/bots";
        case "roles_get": return { shown: state.roles, present: [] };
        case "show_team_daily_get": return true;
        case "bot_list": return copy(state.bots);
        case "bot_rename":
          if (state.renameFails) throw state.renameFails;
          state.bots = state.bots.map((b) => (b.id === args.id ? { ...b, name: args.name } : b));
          return copy(state.bots);
        case "signoffs_awaiting": return copy(state.signoffs);
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "clis_detect": return { agents: ["claude", "codex"].map((kind) => ({ kind, name: kind, path: "/bin/" + kind, install_url: "https://example.com" })), tmux: "/bin/tmux", shell_read: true };
        case "language_get": return state.chinese ? "zh" : "en";
        case "ui_chinese": return !!state.chinese;
        case "permissions_chosen": case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": case "task_record_new": return {};
        case "task_record_unread": return { total: 0, events: [] };
        case "recent_dirs": case "search_conversations": case "models_list": case "remote_macs_load": return [];
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        default: return null;
      }
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ state: "attached", timeout: 5000 });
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
/** Once a pressed button's colour has faded over. */
const shot = async (page, name) => { if (shots) await page.waitForTimeout(300).then(() => page.screenshot({ path: `${shots}/${name}.png` })); };
const storage = ({ sidebar = 100, ...more } = {}) => ({ "shifu.fontSizes": JSON.stringify({ terminal: 14, sidebar, sidebarWidth: 248 }), ...more });
const LIGHT = { "shifu.theme": JSON.stringify({ bg: "#f6f5f2", text: "#26272b", accent: "#2f6fd6" }) };

const strip = (page) => page.locator(".tool-rail");
const first = (page) => strip(page).locator(".side-toggle");
const bell = (page) => strip(page).locator(".waiting-bell");
const search = (page) => page.locator(".sidebar .side-search-input");
/** What is under the search field, as a person sees it: nothing with the sidebar hidden. */
const showing = (page) => page.evaluate(`[...document.querySelectorAll(".sidebar > .side-scroll")]
  .filter((box) => box.getClientRects().length > 0).map((box) => box.className.replace("side-scroll ", "")).join()`);
const pressed = (page) => page.evaluate(`[".side-toggle", ".waiting-bell"].filter((b) => document.querySelector(".tool-rail " + b).getAttribute("aria-pressed") === "true").join()`);
const number = (page) => bell(page).locator(".bell-count:visible").allTextContents().then((all) => all.join());
const menu = (page, item) => page.evaluate(`window.__emit("menu", ${JSON.stringify(item)})`);
/** The backend's conversation `name` becomes `over`, and the window hears of it. */
const becomes = (page, name, over) => page.evaluate(`(() => {
  window.__state.agents = window.__state.agents.map((a) => a.name === ${JSON.stringify(name)} ? { ...a, ...${JSON.stringify(over)} } : a);
  return window.__push();
})()`);
/** `name` was answered: it goes back to work. */
const works = (page, name) => page.evaluate(`(() => {
  const agent = window.__state.agents.find((a) => a.name === ${JSON.stringify(name)});
  Object.assign(agent, { status: "running", turn_done: false, status_since: Math.floor(Date.now() / 1000) });
  for (const key of ["wait_id", "wait_kind", "waiting_for", "pending_questions", "pending_question_ids"]) delete agent[key];
  return window.__push();
})()`);
const box = (locator) => locator.evaluate((e) => { const { top, bottom, left, right } = e.getBoundingClientRect(); return { top, bottom, left, right }; });
const scrollTop = (page, view) => page.evaluate(`document.querySelector(".sidebar > .${view}").scrollTop`);
/** Tab, as it goes from button to button in that engine. */
const pressTab = (page) => page.keyboard.press(page.context().browser().browserType().name() === "webkit" ? "Alt+Tab" : "Tab");
const focused = (page) => page.evaluate("document.activeElement?.getAttribute('aria-label') ?? null");
/** Buttons take no press that begins within onetap.ts SETTLE_MS of their rows moving (#457). */
const settle = (page) => page.waitForTimeout(700);

const cats = (n) => Array.from({ length: n }, (_, i) => ({ id: `cat${i}`, name: ["Kumquat", "Snowball", "Pixel"][i] ?? `Cat ${i}`, purpose: "Sorts your to-dos",
  dir: `/h/bots/cat${i}`, joined: true, appearance: { coat: ["orange", "calico", "black"][i % 3], ears: "pointed", tail: "long", eyes: "green" } }));
/** The sample with the project manager, the daily analysis and bots, each with a conversation of its own. */
const withBots = (bots = 3, over) => {
  const state = sample({ roles: ["pm", "daily"], bots: cats(bots), ...over });
  const own = (id, project, name, title, view) => {
    state.agents.push(agent(id, title, MIN, { cwd: project, ...view }));
    state.file.tasks.push({ ...task(id, "", name, [id]), project });
  };
  own("pm", "/h/pm", "Project Manager", "What is open", { status: "running", held: { count: 3, since: ago(300), reason: "it is working" } });
  own("daily", "/h/daily", "Daily Analysis", "Thursday", { status: "needs_approval", kind: "codex", wait_id: "w-daily", wait_kind: "approval", waiting_for: "Bash：npm outdated" });
  own("cat1", "/h/bots/cat1", "Snowball", "Evening list", { held: { count: 12, since: ago(300), reason: "it is working" } });
  return state;
};
const icon = (page, name) => strip(page).getByRole("button", { name: new RegExp(`^${name}`) });

scene("the projects start right under the search field, however much waits, and so does Waiting for you", async (open) => {
  for (const [theme, colours] of [["dark", {}], ["light", LIGHT]]) {
    const page = await open(sample({ roles: ["pm", "daily"], bots: cats(3), storage: storage({ sidebar: 120, ...colours }) }), { scale: 2 });
    await expect.poll(() => number(page)).toBe("7");
    // At this size, with all of these, the first project was 1,459 px down this window of 900.
    const field = await box(page.locator(".side-search"));
    const project = await box(page.locator(".sidebar .project").first());
    expect(project.top - field.bottom).toBeGreaterThanOrEqual(0);
    expect(project.top - field.bottom).toBeLessThan(12);
    expect([await showing(page), await page.locator(".sidebar .project:visible").count()]).toEqual(["projects", 5]);
    await shot(page, `projects-${theme}`);
    await bell(page).click();
    expect([await showing(page), await page.locator(".sidebar .wait-row:visible").count()]).toEqual(["waiting", 7]);
    const label = await box(page.locator(".waiting > :first-child"));
    expect(label.top - field.bottom).toBeLessThan(12);
    await shot(page, `waiting-${theme}`);
    await page.close();
  }
});

scene("the bell shows what waits and goes back; the button above it goes to the projects, or hides the sidebar, as ⌘B always does", async (open) => {
  const page = await open(sample());
  const now = async () => [await showing(page), await pressed(page), await first(page).getAttribute("title")];
  const projects = ["projects", ".side-toggle", "Hide Sidebar  ⌘B"];
  const waiting = ["waiting", ".waiting-bell", "Projects"];
  await expect.poll(() => number(page)).toBe("7");
  expect(await now()).toEqual(projects);
  expect([await first(page).getAttribute("aria-label"), await bell(page).getAttribute("aria-label")]).toEqual(["Projects", "7 waiting for you"]);
  await bell(page).click();
  expect(await now()).toEqual(waiting);
  // The one that shows looks pressed, with the pointer elsewhere too.
  await page.mouse.move(700, 400);
  const plain = "rgba(0, 0, 0, 0)";
  await expect.poll(() => strip(page).locator("button").evaluateAll((all, plain) => all.slice(0, 3).map((b) => getComputedStyle(b).backgroundColor === plain), plain)).toEqual([true, false, true]);
  await bell(page).click();
  expect(await now()).toEqual(projects);
  await bell(page).click();
  await first(page).click();
  expect(await now()).toEqual(projects);
  await first(page).click();
  expect(await now()).toEqual(["", "", "Show Sidebar  ⌘B"]);
  await first(page).click();
  expect(await now()).toEqual(projects);
  // The bell brings a hidden sidebar back with it; ⌘B hides and shows either view.
  await menu(page, "sidebar");
  await bell(page).click();
  expect(await now()).toEqual(waiting);
  await menu(page, "sidebar");
  expect(await now()).toEqual(["", "", "Projects"]);
  await menu(page, "sidebar");
  expect(await now()).toEqual(waiting);
  await menu(page, "sidebar");
  await first(page).click();
  expect(await now()).toEqual(projects);
  // Over what a search found: ⌘B and the first button hide the sidebar with the search in it, the bell ends the search.
  await search(page).fill("e");
  await expect.poll(now).toEqual(["search-results", "", "Hide Sidebar  ⌘B"]);
  await first(page).click();
  expect(await now()).toEqual(["", "", "Show Sidebar  ⌘B"]);
  await menu(page, "sidebar");
  expect(await now()).toEqual(["search-results", "", "Hide Sidebar  ⌘B"]);
  await bell(page).click();
  expect([...await now(), await search(page).inputValue()]).toEqual([...waiting, ""]);
});

scene("the bell has the Dock badge's number: amber with an approval among them, the accent colour otherwise, none at zero", async (open) => {
  for (const colours of [{}, LIGHT]) {
    // With the sidebar hidden from the start.
    const page = await open(sample({ storage: storage({ ...colours, "shifu.sidebarHidden": "1" }) }));
    const looks = () => bell(page).locator(".bell-count").evaluate((e) => {
      const paint = (css) => { const x = document.createElement("canvas").getContext("2d"); x.fillStyle = css; x.fillRect(0, 0, 1, 1); return [...x.getImageData(0, 0, 1, 1).data].slice(0, 3); };
      const light = (css) => paint(css).map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
      const { backgroundColor: back, color } = getComputedStyle(e), root = getComputedStyle(document.documentElement);
      const [low, high] = [light(back), light(color)].sort((a, b) => a - b);
      return { colour: ["--amber", "--blue"].find((name) => paint(root.getPropertyValue(name)).join() === paint(back).join()), readable: (high + 0.05) / (low + 0.05) > 4 };
    });
    const badge = () => page.evaluate("String(window.__calls.set_attention.at(-1).count)");
    await expect.poll(() => number(page)).toBe("7");
    expect([await showing(page), await badge(), await looks()]).toEqual(["", "7", { colour: "--amber", readable: true }]);
    // All of it on the strip, on the bell's own corner.
    const [on, edge] = [await box(bell(page).locator(".bell-count")), await box(strip(page))];
    expect([on.right <= edge.right, on.left > (edge.left + edge.right) / 2, on.top >= 0]).toEqual([true, true, true]);
    await works(page, "deps");
    await expect.poll(() => number(page)).toBe("6");
    expect([await badge(), await looks()]).toEqual(["6", { colour: "--blue", readable: true }]);
    await becomes(page, "crash", { status: "needs_approval", wait_id: "w-crash", wait_kind: "approval", waiting_for: "Bash：npm test", status_since: ago(1) });
    await expect.poll(async () => [await number(page), await badge(), (await looks()).colour]).toEqual(["7", "7", "--amber"]);
    // The last one answered while the person looks at the list: it stays, and says so.
    await bell(page).click();
    for (const name of ["deps", "crash", "push", "login", "images", "invoice", "sync", "vector"]) await works(page, name);
    await expect.poll(() => number(page)).toBe("");
    expect([await showing(page), await badge(), await bell(page).getAttribute("aria-label")]).toEqual(["waiting", "0", "Waiting for you"]);
    expect(await page.locator(".waiting").innerText()).toBe("Nothing is waiting for you");
    await shot(page, `nothing-${colours === LIGHT ? "light" : "dark"}`);
    await page.close();
  }
  // Codex can ask something while it is stopped at an approval: once that was opened its row shows the question, and
  // the approval is still among them. One put off is not.
  const page = await open(sample());
  const amber = () => bell(page).locator(".bell-count").evaluate((e) => e.classList.contains("approval"));
  await bell(page).click();
  await page.locator(".wait-task", { hasText: "Upgrade dependencies" }).click();
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((m) => m.getWaitingList().find((w) => w.agent.name === "deps").seen)`)).toBe(true);
  await becomes(page, "deps", { pending_questions: ["Which branch?"], pending_question_ids: ["call-1:0"] });
  await expect.poll(() => page.locator(".wait-row", { hasText: "Upgrade dependencies" }).innerText()).toContain("Which branch?");
  expect([await page.locator(".waiting .wait-group").allTextContents(), await number(page), await amber()]).toEqual([["Needs you", "FinishedMark all read"], "7", true]);
  await becomes(page, "deps", { snoozed_until: ago(-HOUR) });
  await expect.poll(amber).toBe(false);
  expect(await number(page)).toBe("7");
  const chinese = await open({ ...sample({ chinese: true }), agents: [agent("limiter", "限流", MIN)] });
  await bell(chinese).click();
  expect(await chinese.locator(".waiting").innerText()).toBe("没有事在等你");
});

scene("each view, and a search, is where it was scrolled to; a search covers both, and clearing it brings back the one that was there", async (open) => {
  const state = sample();
  state.file.current = "t-refund";
  const page = await open(state, { height: 480 });
  const wheel = async (view, to) => {
    const at = await box(page.locator(`.sidebar .${view}`));
    await page.mouse.move(at.left + 100, at.top + 150);
    await page.mouse.wheel(0, to);
    await expect.poll(() => scrollTop(page, view)).toBe(to);
  };
  const at = async (view) => [await showing(page), await scrollTop(page, view)];
  await wheel("projects", 130);
  await bell(page).click();
  expect(await at("waiting")).toEqual(["waiting", 0]);
  await wheel("waiting", 110);
  await bell(page).click();
  expect(await at("projects")).toEqual(["projects", 130]);
  await bell(page).click();
  expect(await at("waiting")).toEqual(["waiting", 110]);
  // Text half typed in a row is there after a look at the projects.
  const row = page.locator(".wait-row", { hasText: "Push notifications" });
  await row.getByRole("button", { name: "No…" }).hover();
  await settle(page);
  await row.getByRole("button", { name: "No…" }).click();
  await row.getByRole("textbox", { name: "Reply text" }).fill("Only for approvals");
  const typed = await scrollTop(page, "waiting");
  await first(page).click();
  await bell(page).click();
  expect([await row.getByRole("textbox", { name: "Reply text" }).inputValue(), ...await at("waiting")]).toEqual(["Only for approvals", "waiting", typed]);
  // Found among all conversations, waiting or not.
  await search(page).fill("e");
  await expect.poll(() => showing(page)).toBe("search-results");
  expect(await page.locator(".search-row").count()).toBeGreaterThan(8);
  await wheel("search-results", 90);
  await search(page).press("Escape");
  expect(await at("waiting")).toEqual(["waiting", typed]);
  await search(page).fill("r");
  await expect.poll(() => at("search-results")).toEqual(["search-results", 0]);
  await search(page).fill("");
  expect(await at("waiting")).toEqual(["waiting", typed]);
  await bell(page).click();
  await search(page).fill("o");
  await expect.poll(() => showing(page)).toBe("search-results");
  await search(page).press("Escape");
  expect(await at("projects")).toEqual(["projects", 130]);
});

scene("a current task that changed while Waiting for you showed comes into view with the projects, however much later, once", async (open) => {
  const state = sample({ storage: storage({ sidebar: 150 }) });
  state.file.current = "t-refund";
  const page = await open(state, { height: 480 });
  const inView = (id) => page.evaluate((id) => {
    const view = document.querySelector(".projects").getBoundingClientRect();
    const line = [...document.querySelectorAll(`.task[data-task-id="${id}"] > :is(.task-solo, .task-row)`)].map((e) => e.getBoundingClientRect()).find((r) => r.height > 0);
    return !!line && line.top >= view.top - 0.5 && line.bottom <= view.bottom + 0.5;
  }, id);
  await expect.poll(() => inView("t-refund")).toBe(true);
  expect(await inView("t-deps")).toBe(false);
  await bell(page).click();
  await page.locator(".wait-row .wait-task", { hasText: "Upgrade dependencies" }).click();
  await expect.poll(() => page.evaluate("window.__state.file.current")).toBe("t-deps");
  // Longer than a task whose row is not drawn yet is looked for.
  await page.waitForTimeout(3300);
  expect(await showing(page)).toBe("waiting");
  await first(page).click();
  await expect.poll(() => inView("t-deps")).toBe(true);
  // Not again: from then on the list is where the person puts it.
  await page.waitForTimeout(1200);
  const at = await box(page.locator(".projects"));
  await page.mouse.move(at.left + 100, at.top + 150);
  await page.mouse.wheel(0, -5000);
  await expect.poll(() => scrollTop(page, "projects")).toBe(0);
  await page.waitForTimeout(2200);
  await bell(page).click();
  await bell(page).click();
  await page.waitForTimeout(1200);
  expect(await scrollTop(page, "projects")).toBe(0);
});

scene("Progress, the roles and the bots are icons with their names as tooltips, their click, menu, dot and held messages, also with the sidebar hidden", async (open) => {
  const page = await open(withBots());
  const buttons = strip(page).locator(".resident-section button:visible");
  const names = ["Progress", "Project Manager", "Daily Analysis", "Kumquat", "Snowball", "Pixel"];
  for (const hidden of [false, true]) {
    if (hidden) await menu(page, "sidebar");
    expect(await buttons.evaluateAll((all) => all.map((b) => b.title.split("\n")[0]))).toEqual(names);
    for (const name of names) await icon(page, name).waitFor({ timeout: 2000 });
    // The daily analysis is stopped at an approval; messages are held for the project manager and for Snowball.
    expect(await icon(page, "Daily Analysis").locator(".dot").getAttribute("class")).toBe("dot s-needs_approval");
    expect(await icon(page, "Snowball").getAttribute("aria-label")).toMatch(/^Snowball, Evening list: 12 messages/);
    expect(await buttons.locator(".row-held:visible").allTextContents()).toEqual(["3", "12"]);
    for (const mark of await buttons.locator(".row-held:visible").all()) {
      const [on, edge] = [await box(mark), await box(strip(page))];
      expect([on.left >= edge.left, on.right <= edge.right]).toEqual([true, true]);
    }
    // Each opens what it stands for, and is the one that looks so.
    const active = () => strip(page).locator(".active").evaluateAll((all) => all.map((b) => b.title.split("\n")[0]));
    for (const [name, id] of [["Snowball", "cat1"], ["Project Manager", "pm"]]) {
      await icon(page, name).click();
      await expect.poll(() => page.evaluate("window.__state.file.current")).toBe(id);
      await expect.poll(active).toEqual([name]);
    }
    await icon(page, "Progress").click();
    expect([await page.locator(".progress-page").isVisible(), await active()]).toEqual([true, ["Progress", "Project Manager"]]);
    await icon(page, "Project Manager").click();
    await expect.poll(async () => [await page.locator(".progress-page").isVisible(), await active()]).toEqual([false, ["Project Manager"]]);
    expect(await showing(page)).toBe(hidden ? "" : "projects");
    // Their menus, beside the pointer.
    for (const [name, item] of [["Daily Analysis", "Change Agent or Model"], ["Pixel", "Rename"]]) {
      await icon(page, name).click({ button: "right" });
      expect(await page.locator(".ctx-menu .popup-item").allTextContents()).toEqual([expect.stringMatching(`^${item}`), expect.stringMatching(/^Remove from My Bots.*add it back from the cat at the top$/)]);
      await page.keyboard.press("Escape");
    }
  }
  // Off the strip from its menu, and back from the header's cat.
  await menu(page, "sidebar");
  await icon(page, "Daily Analysis").click({ button: "right" });
  await page.locator(".ctx-menu .popup-item", { hasText: "Remove from My Bots" }).click();
  await expect.poll(() => icon(page, "Daily Analysis").count()).toBe(0);
  await page.locator(".header-cat").click();
  await page.locator(".bot-picker-tabs").getByRole("button", { name: "Add Bots" }).click();
  await page.getByRole("button", { name: "Add Daily Analysis" }).click();
  await icon(page, "Daily Analysis").waitFor({ timeout: 2000 });
});

scene("in the smallest window many bots scroll inside their part of the strip: the bell above them and the update button below stay", async (open) => {
  const state = withBots(14);
  state.agents.push(agent("cat13", "Night list", MIN, { cwd: "/h/bots/cat13" }));
  state.file.tasks.push({ ...task("cat13", "", "Cat 13", ["cat13"]), project: "/h/bots/cat13" });
  const page = await open(state, { width: 720, height: 480 });
  await expect.poll(() => number(page)).toBe("8");
  const inWindow = async (button) => { const b = await box(button); return b.top >= 0 && b.bottom <= 480 && await button.evaluate((e) => { const r = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); }); };
  const part = page.locator(".resident-section");
  for (const hidden of [false, true]) {
    if (hidden) await menu(page, "sidebar");
    for (const end of [0, 9999]) {
      await part.evaluate((e, end) => { e.scrollTop = end; }, end);
      for (const button of [first(page), bell(page), strip(page).locator(".update-button")]) expect(await inWindow(button)).toBe(true);
      expect(await inWindow(icon(page, end ? "Cat 13" : "Progress"))).toBe(true);
    }
    if (!hidden) await shot(page, "smallest-projects");
    // What a notification opens is brought into view there too: the last bot, then the project manager above.
    for (const [name, label] of [["cat13", "Cat 13"], ["pm", "Project Manager"]]) {
      await part.evaluate((e, end) => { e.scrollTop = end; }, name === "pm" ? 9999 : 0);
      expect(await inWindow(icon(page, label))).toBe(false);
      await page.evaluate(`window.__emit("notify-jump", { agent: "${name}" })`);
      await expect.poll(() => inWindow(icon(page, label))).toBe(true);
    }
  }
  // Neither view is cut at the sidebar's edge there.
  for (const view of ["waiting", "projects"]) {
    await bell(page).click();
    expect(await showing(page)).toBe(view);
    expect(await page.locator(`.sidebar .${view}`).evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
    if (view === "waiting") await shot(page, "smallest-waiting");
  }
  // Few of them leave the update button at the bottom.
  const few = await open(sample(), { width: 720, height: 900 });
  expect((await box(strip(few).locator(".update-button"))).bottom).toBeGreaterThan(850);
});

scene("the strip from the keyboard: Tab goes down it, Enter and Space press, and a bot out of sight comes into view", async (open) => {
  const page = await open(withBots(9), { height: 480 });
  await expect.poll(() => number(page)).toBe("8");
  const labels = await strip(page).locator("button:visible").evaluateAll((all) => all.map((b) => b.getAttribute("aria-label")));
  expect(labels.slice(0, 4)).toEqual(["Projects", "8 waiting for you", "Search conversations", "Progress"]);
  // The terminal takes the keyboard once it is attached, as at every start: not in the middle of this.
  await expect.poll(() => focused(page)).toBe("Terminal input");
  await first(page).focus();
  const passed = [await focused(page)];
  while (passed.length < labels.length) {
    await pressTab(page);
    passed.push(await focused(page));
    const [button, part] = [await box(page.locator(":focus")), await box(page.locator(".resident-section"))];
    if (await page.locator(".resident-section :focus").count()) expect([passed.at(-1), button.top >= part.top - 1 && button.bottom <= part.bottom + 1]).toEqual([passed.at(-1), true]);
  }
  expect(passed).toEqual(labels);
  await bell(page).focus();
  for (const [key, view] of [["Enter", "waiting"], ["Space", "projects"], ["Space", "waiting"]]) {
    await page.keyboard.press(key);
    expect([await showing(page), await focused(page)]).toEqual([view, "8 waiting for you"]);
  }
  await first(page).focus();
  for (const view of ["projects", "", "projects"]) {
    await page.keyboard.press("Enter");
    expect([await showing(page), await focused(page)]).toEqual([view, "Projects"]);
  }
});

scene("a bot is renamed in a field beside its icon, inside the window, with the sidebar hidden too", async (open) => {
  const page = await open(withBots(9), { width: 720, height: 480 });
  const field = page.getByRole("textbox").and(page.locator(".bot-rename input"));
  const rename = async (from, to) => {
    await icon(page, from).scrollIntoViewIfNeeded();
    const at = await box(icon(page, from));
    await icon(page, from).click({ button: "right" });
    await page.locator(".ctx-menu .popup-item", { hasText: "Rename" }).click();
    const [on, whole] = [await box(field), await field.evaluate((e) => document.activeElement === e && e.contains(document.elementFromPoint(e.getBoundingClientRect().left + 20, e.getBoundingClientRect().top + 8)))];
    expect([whole, await field.inputValue()]).toEqual([true, from]);
    expect([on.left >= at.right, on.left < at.right + 24, on.right - on.left > 120, on.bottom <= 480, on.top < at.bottom && on.bottom > at.top]).toEqual([true, true, true, true, true]);
    await shot(page, `rename-${to.toLowerCase()}`);
    await page.keyboard.type(to);
    await page.keyboard.press("Enter");
    await expect.poll(() => field.count()).toBe(0);
  };
  await rename("Snowball", "Marzipan");
  await expect.poll(() => page.evaluate("window.__calls.bot_rename")).toEqual([{ id: "cat1", name: "Marzipan" }]);
  expect(await icon(page, "Marzipan").getAttribute("title")).toMatch(/^Marzipan\nSorts your to-dos/);
  // The lowest one, with the sidebar hidden.
  await menu(page, "sidebar");
  await rename("Cat 8", "Nougat");
  await icon(page, "Nougat").waitFor({ timeout: 2000 });
  // A save that fails: the old name again.
  await page.evaluate("window.__state.renameFails = 'disk full'");
  await rename("Nougat", "Truffle");
  await expect.poll(() => page.evaluate("window.__calls.bot_rename.length")).toBe(3);
  await icon(page, "Nougat").waitFor({ timeout: 2000 });
  expect(await icon(page, "Truffle").count()).toBe(0);
});

/** The same numbers for the same seed (mulberry32). */
const random = (seed) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

/** All of it read at once: what shows, what the bell says, and the list it speaks of. */
const look = (page) => page.evaluate(`(async () => {
  const { getWaitingList } = await import("/src/store.ts");
  const list = getWaitingList();
  const [first, bell, count] = [".side-toggle", ".waiting-bell", ".bell-count"].map((s) => document.querySelector(".tool-rail " + s));
  const names = (keep) => [...document.querySelectorAll(".sidebar > .side-scroll")].filter(keep).map((b) => b.className.replace("side-scroll ", ""));
  const drawn = (e) => e.getClientRects().length > 0;
  return { list: list.length, approval: list.some((w) => w.agent.status === "needs_approval"), rows: document.querySelectorAll(".waiting .wait-row:not(.signoff-row)").length,
    views: window.__views, shown: names((b) => !b.hidden), onScreen: names(drawn), pressed: [first, bell].map((b) => b.getAttribute("aria-pressed")),
    number: drawn(count) ? count.textContent : "", amber: drawn(count) && count.classList.contains("approval"), label: bell.getAttribute("aria-label"), badge: window.__calls.set_attention.at(-1).count };
})()`);

// The rule: only the person's press changes which view the sidebar shows, and the bell's number is always the number of
// rows in `getWaitingList`. Everything else that can happen, in an order nobody chose. These three seeds reach all 24
// states between them.
for (const seed of process.env.BELL_SEED ? process.env.BELL_SEED.split(",").map(Number) : [1, 2, 12]) {
  scene(`a random walk (seed ${seed}): only the person's press changes the view, and the bell has the waiting list's number and colour`, async (open) => {
    const next = random(seed);
    const pick = (all) => all[Math.floor(next() * all.length)];
    const page = await open(withBots(2, { storage: storage({ "shifu.showSignoffs": "1" }) }));
    await expect.poll(() => number(page)).toBe("8");
    // Each view the page showed, one that came and went again too.
    await page.evaluate(`(() => {
      const shown = () => [...document.querySelectorAll(".sidebar > .side-scroll:not([hidden])")].map((b) => b.className.replace("side-scroll ", "")).join("+");
      window.__views = [shown()];
      new MutationObserver(() => { if (shown() !== window.__views.at(-1)) window.__views.push(shown()); }).observe(document.querySelector(".sidebar"), { subtree: true, attributeFilter: ["hidden"] });
    })()`);
    /** What the rule says: the view the person chose, a search over it, the sidebar put away. */
    const rule = { view: "projects", query: "", hidden: false };
    const shows = () => rule.query ? "search-results" : rule.view;
    const views = [shows()];
    const names = await page.evaluate("window.__state.agents.map((a) => a.name)");
    const codex = await page.evaluate("window.__state.agents.filter((a) => a.kind === 'codex').map((a) => a.name)");
    const waiting = () => page.evaluate("window.__state.agents.filter((a) => a.wait_id || a.pending_questions).map((a) => a.name)");
    let waits = 0;
    const arrives = (status, wait_kind, said) => becomes(page, pick(names), { status, wait_kind, wait_id: `n-${++waits}`, turn_done: wait_kind !== "approval",
      waiting_for: said, last_message: said, exited: false, status_since: ago(Math.floor(next() * 900)) });
    const press = async (rows) => {
      const count = rule.hidden ? 0 : await rows.count();
      if (count) await rows.nth(Math.floor(next() * count)).click();
      return count > 0;
    };
    const steps = {
      "a question comes": [4, () => arrives("needs_reply", "turn_question", "Which one?")],
      "an approval comes": [3, () => arrives("needs_approval", "approval", "Bash：npm test")],
      "a turn finishes": [4, () => arrives("needs_reply", "turn_done", "Done.")],
      "Codex asks, whatever it does": [3, () => becomes(page, pick(codex), { pending_questions: ["Which branch?"], pending_question_ids: [`call-${++waits}:0`] })],
      "one is answered elsewhere": [4, async () => { const all = await waiting(); if (all.length) await works(page, pick(all)); }],
      "all are answered": [1, async () => { for (const name of await waiting()) await works(page, name); }],
      "one ends": [1, () => becomes(page, pick(names), { status: "exited", exited: true, wait_id: undefined, wait_kind: undefined })],
      "sign-offs change": [2, () => page.evaluate(`(() => {
        window.__state.signoffs = window.__state.signoffs.length ? [] : [{ task_id: "t-crash", task: "Crash on launch", at: 1, by: "crash", checked: "Ran it" }];
        return window.__emit("signoffs-changed", null);
      })()`)],
      "a notification is clicked": [2, () => page.evaluate(`window.__emit("notify-jump", { agent: ${JSON.stringify(pick(names))} })`)],
      "⌘J": [2, () => menu(page, "jump")],
      "a row is opened": [5, async () => {
        await press(page.locator({ projects: ".projects .row-task:visible", waiting: ".waiting .wait-task:visible", "search-results": ".search-row" }[shows()]));
        // Under the pointer a row that is off the list leaves its place empty.
        await page.mouse.move(700, 400);
      }],
      "a row is answered": [2, async () => {
        const row = page.locator(".wait-row", { has: page.locator(".wait-reply button:visible") }).first();
        if (rule.hidden || shows() !== "waiting" || !await row.count()) return;
        const title = await row.locator(".wait-task").textContent();
        // Its buttons show with the pointer on it.
        await row.hover();
        await settle(page);
        await row.locator(".wait-reply button:visible").first().click();
        await works(page, await page.evaluate((title) => window.__state.agents.find((a) => a.title === title).name, title));
        await page.mouse.move(700, 400);
      }],
      "Progress is opened": [1, () => icon(page, "Progress").click()],
      "a bot is opened": [1, () => icon(page, pick(["Project Manager", "Daily Analysis", "Snowball"])).click()],
      // The person's own: these change what shows.
      "a search": [4, async () => { await menu(page, "search"); rule.hidden = false; rule.query = pick(["e", "limit", "nothing like it"]); await search(page).fill(rule.query); }],
      "the search is cleared": [4, async () => {
        if (rule.hidden || !rule.query) return;
        rule.query = "";
        if (next() < 0.5) await search(page).press("Escape");
        else await search(page).fill("");
      }],
      "the bell": [6, async () => {
        await bell(page).click();
        Object.assign(rule, { view: !rule.hidden && shows() === "waiting" ? "projects" : "waiting", hidden: false, query: "" });
      }],
      "the first button": [5, async () => {
        await first(page).click();
        Object.assign(rule, shows() === "waiting" ? { view: "projects", hidden: false } : { hidden: !rule.hidden });
      }],
      "⌘B": [4, async () => { await menu(page, "sidebar"); rule.hidden = !rule.hidden; }],
    };
    const bag = Object.entries(steps).flatMap(([name, [weight]]) => Array(weight).fill(name));
    const walked = [];
    /** The states it was in: what shows over which view, the sidebar there or away, and the bell's colour. */
    const reached = new Set();
    const check = async () => {
      if (shows() !== views.at(-1)) views.push(shows());
      const at = await look(page);
      reached.add([rule.view, rule.query && "search", rule.hidden && "hidden", at.approval ? "amber" : at.list ? "accent" : "none"].filter(Boolean).join(" "));
      const why = `seed ${seed}, step ${walked.length}, after: ${walked.slice(-8).join("; ")}`;
      expect(at, why).toEqual({ ...at, views, shown: [shows()], onScreen: rule.hidden ? [] : [shows()],
        pressed: ["projects", "waiting"].map((view) => String(!rule.hidden && shows() === view)),
        number: at.list ? String(at.list) : "", amber: at.approval, label: at.list ? `${at.list} waiting for you` : "Waiting for you", badge: at.list,
        rows: rule.query ? at.rows : at.list });
    };
    await check();
    while (walked.length < 100) {
      walked.push(pick(bag));
      await steps[walked.at(-1)][1]();
      await check();
    }
    // What a step started and finished later changed nothing either.
    await page.waitForTimeout(500);
    await check();
    console.log(`seed ${seed}: ${views.length - 1} changes of what shows, ${reached.size} of 24 states`);
    if (!process.env.BELL_SEED) expect(reached.size).toBeGreaterThanOrEqual(17);
  }, 90);
}
