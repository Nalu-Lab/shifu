// Run with SHIFU_TEST_CONNECTOR. The rows of Waiting for you: a press acts on exactly the row under it when the pointer
// went down, nothing of a row lies over another one, and nothing in the list moves while the pointer is over it, but for the
// rows below one that got higher, as it asks something longer or a press opened or said something in it: they go down, and take
// no press for a moment. The real main.ts in the browser, against a small backend that answers as the native one does.
// SHIFU_SHOTS=<dir> saves pictures; WAITING_SEED=<n>,<n>… walks the random walk other ways, and twice as far.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";
import { openBell } from "./open-bell.mjs";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
const appServer = () => createServer({
  configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
  plugins: [{
    name: "waiting-unused-crypto",
    resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0waiting-unused-crypto" : undefined),
    load: (id) => (id === "\0waiting-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
  }],
});

const MIN = 60;
const HOUR = 3600;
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

/** The mock-up's list: an approval, two questions and four finished turns. */
const sample = () => [
  approval("deps", "Upgrade dependencies", MIN, "git push origin chore/upgrade-deps"),
  asks("push", "Push notifications", 3 * HOUR, "Do you want a sound for finished tasks too?"),
  asks("login", "Fix login redirect", 12 * MIN, "Should the session cookie use SameSite=Lax or Strict?"),
  done("images", "Speed up images", HOUR, "Pages are 38% lighter; three images need a new crop."),
  done("invoice", "Invoice PDF export", 48 * MIN, "PDF export works for all three templates; tests pass."),
  done("sync", "Sync queue", 26 * MIN, "The queue survives a restart now. 41 tests pass."),
  done("vector", "Vector database", 9 * MIN, "Start with pgvector; notes in research/vector-db.md."),
];

const THEMES = { dark: { bg: "#24201c", text: "#e3dcd2", accent: "#d98f77" }, light: { bg: "#f6f5f2", text: "#26272b", accent: "#2f6fd6" } };

/** Loads main.ts with Waiting for you in the sidebar. `agents`: each in a task of its own, in one project. `text` and
 *  `side`: the sidebar's text size in percent and its width. */
async function start(browser, server, agents, { width = 1440, height = 900, scale = 1, text = 100, side = 248, theme = "dark", ...more } = {}) {
  const page = await browser.newPage({ deviceScaleFactor: scale });
  page.setDefaultTimeout(5000);
  await page.setViewportSize({ width, height });
  await page.route("**/waiting-fixture", (route) => route.fulfill({ contentType: "text/html", body: '<!doctype html><div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "waiting-fixture");
  const state = {
    agents, signoffs: [], ...more,
    storage: { "shifu.fontSizes": JSON.stringify({ terminal: 14, sidebar: text, sidebarWidth: side }), "shifu.theme": JSON.stringify(THEMES[theme]), ...more.storage },
    file: { current: null, project_order: ["/w/app"], tasks: agents.map((a, i) => ({ id: `t-${a.name}`, project: "/w/app", name: a.title, auto_name: true, created_at: i, agents: [a.name] })) },
  };
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify(state)};
    window.__state = state;
    window.__calls = {};
    for (const [key, value] of Object.entries(state.storage)) localStorage.setItem(key, value);
    const copy = (v) => JSON.parse(JSON.stringify(v));
    let seq = 0;
    const listed = () => ({ seq: ++seq, agents: copy(state.agents) });
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
    window.__emit = emit;
    window.__push = () => emit("agents", listed());
    // An answer goes in only on the wait it names, and the conversation then goes to work.
    const waits = ({ name, waitId }) => {
      const agent = state.agents.find((a) => a.name === name);
      if (!agent || agent.wait_id !== waitId) throw "stale_wait";
      return agent;
    };
    const works = (agent) => {
      Object.assign(agent, { status: "running", turn_done: false, status_since: Math.floor(Date.now() / 1000), ask: null });
      for (const key of ["wait_id", "wait_kind", "waiting_for", "snoozed_until", "rested"]) delete agent[key];
      setTimeout(window.__push, state.slow);
    };
    window.__works = (name) => { works(state.agents.find((a) => a.name === name)); return window.__push(); };
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      switch (cmd) {
        case "app_name": return "Shifu";
        case "agents_list": return listed();
        // No finished turn was looked at yet (a first start takes them all for seen).
        case "seen_load": return {};
        case "tasks_load": return copy(state.file);
        case "task_set_current": state.file.current = args.id; return copy(state.file);
        case "reply_to_wait": if (state.replyError) { await new Promise((ok) => setTimeout(ok, 100)); throw state.replyError; } works(waits(args)); return "queued";
        case "answer_ask": {
          if (state.replyError) { await new Promise((ok) => setTimeout(ok, 100)); throw state.replyError; }
          const agent = state.agents.find((a) => a.name === args.name);
          if (agent?.ask?.id !== args.askId) throw "already_answered";
          works(agent);
          return { phase: "queued", input: "i-" + args.askId };
        }
        case "wait_reply_status": case "ask_answer_status": return state.outcome ?? "received";
        case "snooze_wait": waits(args).snoozed_until = args.until; return null;
        case "rest_wait": waits(args).rested = true; return null;
        case "update_check": return state.update ?? null;
        case "term_attach": return 1;
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "bots_dir": return "/h/bots";
        case "roles_get": return { shown: [], present: [] };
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
        case "bot_list": case "recent_dirs": case "search_conversations": case "models_list": case "remote_macs_load": return [];
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        default: return null;
      }
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .project").first().waitFor({ state: "attached", timeout: 5000 });
  // It reads the list again once it hears of changes.
  await expect.poll(() => page.evaluate("window.__calls.agents_list.length"), { timeout: 5000 }).toBeGreaterThan(1);
  await openBell(page);
  return page;
}

function scene(name, body, seconds = 30) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    try {
      await server.listen();
      await body((agents, options) => start(browser, server, agents, options));
    } finally {
      await browser.close();
      await server.close();
    }
  }, seconds * 1000);
}

const shots = process.env.SHIFU_SHOTS;
const engine = (page) => page.context().browser().browserType().name();
const shot = async (page, name, options) => {
  if (!shots) return;
  await page.waitForTimeout(300);
  await page.screenshot({ path: `${shots}/${engine(page)}-${name}.png`, ...options });
};

const row = (page, title) => page.locator(".waiting .wait-row", { has: page.locator(".wait-task", { hasText: title }) });
const button = (page, title, name) => row(page, title).getByRole("button", { name, exact: true });
const readAll = (page) => page.locator(".waiting .wait-read-all");
const number = (page) => page.locator(".tool-rail .bell-count:visible").allTextContents().then((all) => all.join());
/** The headings and the rows in sight, from top to bottom, and "Nothing is waiting for you". */
const listed = (page) => page.evaluate(`[...document.querySelectorAll(".waiting > *")].filter((e) => getComputedStyle(e).visibility === "visible")
  .map((e) => (e.querySelector(".wait-task") ?? e.firstChild).textContent)`);
const calls = (page, cmd) => page.evaluate(`window.__calls[${JSON.stringify(cmd)}] ?? []`);
/** The backend's conversation `name` becomes `over`, and the window hears of it. */
const becomes = (page, name, over) => page.evaluate(`(() => {
  Object.assign(window.__state.agents.find((a) => a.name === ${JSON.stringify(name)}), ${JSON.stringify(over)});
  return window.__push();
})()`);
/** `name` was answered somewhere else: it goes back to work. */
const works = (page, name) => page.evaluate(`window.__works(${JSON.stringify(name)})`);
const away = (page) => page.mouse.move(900, 300);
/** Buttons take no press that begins within onetap.ts SETTLE_MS of their rows moving (#457). */
const settle = (page) => page.waitForTimeout(650);
const click = async (page) => { await page.mouse.down(); await page.mouse.up(); };
const middle = async (locator) => { const { left, right, top, bottom } = await box(locator); return [(left + right) / 2, (top + bottom) / 2]; };
/** Until a press at `point` would reach the button `name`: what comes out under the pointer takes none for 0.6 s. */
const reaches = (page, point, name) => page.waitForFunction(([x, y, name]) => document.elementFromPoint(x, y)?.textContent === name, [...point, name]);
/** Presses a button that comes out on its row, once it takes a press. */
const rested = async (page, title, name) => { const point = await middle(button(page, title, name)); await page.mouse.move(...point); await reaches(page, point, name); await click(page); };
const box = (locator) => locator.evaluate((e) => { const { top, bottom, left, right } = e.getBoundingClientRect(); return { top, bottom, left, right }; });
/** For where the buttons of a row are, not when: they come at once, and take a press at once. */
const atOnce = (page) => page.addStyleTag({ content: ".wait-row * { transition: none !important; animation: none !important; }" });
/** Tab, as it goes from button to button in that engine. */
const pressTab = (page, back = false) => page.keyboard.press((back ? "Shift+" : "") + (engine(page) === "webkit" ? "Alt+Tab" : "Tab"));
const focused = (page) => page.evaluate("document.activeElement?.textContent || document.activeElement?.getAttribute('aria-label') || document.activeElement?.tagName");

/** Until the page is drawn as it is now. A row that goes from above those in sight moves none of them: the browser scrolls the
 *  list by its height, but only at the end of the frame, so what is read before that is never on screen. */
const drawn = (page) => page.evaluate("new Promise((done) => requestAnimationFrame(() => setTimeout(done)))");

/** The same numbers for the same seed (mulberry32). */
const random = (seed) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

/** Notes, frame by frame, while the pointer is over the list of the window in front: every row that got smaller, every
 *  heading and row in sight that changed its place by anything else than what rows above it grew, and a scroll of the list that
 *  is not the person's own, by the wheel, a key (Tab goes to a button, typing to its field) or a press in a field that is
 *  partly out of sight, which the browser then shows whole: `window.__moved`. With none of
 *  its rows left it is another list. Also when a row last grew: `window.__grew`. And of the last press (`window.__press`): how
 *  long before it a row had grown, a reply field or a message had lain at its very point, and Continue, Reply… or Not now had
 *  come out there; whether a part of its row had another height until a moment ago; its button; how long
 *  before it that button, if it is Send or Cancel of a reply field, had come from another place on the screen (at most, and at
 *  least), and the list had changed its height; and whether the button, or else the row, is what the first press of the last
 *  double click was on. Last, and knowing nothing of how things move: what else than the button that got the press had shown at
 *  its point less than 0.55 s before. The point is chosen first (`window.__point`), and looked at in every frame. */
const watchPlaces = (page) => page.evaluate(`(() => {
  window.__moved = [];
  window.__scrolls = [];
  window.__grew = -1e9;
  let base = null, own = 0, front = true, down = 0, point = [0, 0], lain = -1e9, first = null, looked = 0, grew = -1e9, high = 0, sized = -1e9, offers = [], turned = -1e9;
  const parts = new Map(), out = new Map(), stand = new Map();
  /** The control at a point and its row, else the row alone. Continue, Reply… and Not now are seen before they take a press. */
  const shows = ([x, y]) => {
    const hit = document.elementFromPoint(x, y), row = hit?.closest(".waiting > *");
    const coming = !row || hit.closest("button, .wait-said") ? [] : [...row.querySelectorAll(".wait-reply:not(.asked) button, .wait-snooze-open")];
    const button = hit?.closest("button") ?? coming.find((b) => { const r = b.getBoundingClientRect(); return r.left <= x && r.right >= x && r.top <= y && r.bottom >= y && getComputedStyle(b.parentElement).clipPath !== "inset(50%)"; });
    return { late: !!button?.matches(".wait-reply:not(.asked) button, .wait-snooze-open"),
      what: [row?.querySelector(".wait-task")?.textContent, button && button.parentElement.className, button && (button.title || button.textContent)].join(" / ") };
  };
  let seen = [];
  const record = () => {
    if (seen.point !== window.__point) seen = Object.assign([], { point: window.__point });
    if (seen.point) seen.push({ at: performance.now(), ...shows(seen.point) });
    while (seen[0]?.at < performance.now() - 700) seen.shift();
  };
  /** What has changed since the last look did so after that: on a busy machine a frame can be long. */
  const covers = () => {
    const now = performance.now(), before = looked, hit = document.elementFromPoint(...point);
    looked = now;
    if (hit?.closest(".wait-said")) lain = now;
    for (const b of document.querySelectorAll(".waiting :is(.wait-reply:not(.asked) button, .wait-snooze-open)")) {
      const is = b.getBoundingClientRect(), row = b.closest(".wait-row").getBoundingClientRect(), [x, y] = [is.left - row.left, is.top - row.top], was = out.get(b);
      if (getComputedStyle(b.parentElement).clipPath === "inset(50%)") out.delete(b);
      else out.set(b, { is, x, y, since: Math.hypot(x - was?.x, y - was?.y) < 3 ? was.since : before });
    }
    for (const e of document.querySelectorAll(".waiting .wait-row")) {
      const heights = [...e.children].map((part) => part.getBoundingClientRect().height.toFixed(1)).join(), was = parts.get(e);
      if (was?.heights !== heights) parts.set(e, { heights, at: was ? now : -1e9 });
    }
    for (const b of document.querySelectorAll(".waiting .wait-said button")) {
      const { left: x, top: y, height } = b.getBoundingClientRect(), was = stand.get(b);
      if (!height) stand.delete(b);
      else if (!was) stand.set(b, { x, y, after: -1e9, by: -1e9 });
      else if (Math.hypot(x - was.x, y - was.y) > 1) stand.set(b, { x, y, after: before, by: now });
    }
    const { height } = document.querySelector(".waiting").getBoundingClientRect();
    if (Math.abs(height - high) > 0.1) [high, sized] = [height, now];
    // A row can also offer something new a moment after a press, as the conversation it opened is read, say.
    const offer = [...document.querySelectorAll(".waiting .wait-row:not(.gone)")].flatMap((e) => ["", ...[...e.querySelectorAll("button")].filter((b) => b.getClientRects().length).map((b) => b.textContent)].map((b) => e.querySelector(".wait-task").textContent + " / " + b));
    if (offer.some((b) => !offers.includes(b))) turned = now;
    offers = offer;
    return hit;
  };
  document.addEventListener("pointermove", (e) => { if (e.clientX !== point[0] || e.clientY !== point[1]) lain = -1e9; point = [e.clientX, e.clientY]; }, true);
  let on = null;
  const slid = () => { const was = stand.get(on); return was ? [down - was.after, down - was.by] : null; };
  document.addEventListener("pointerdown", () => {
    const hit = covers(), pressed = hit?.closest("button") ?? null;
    on = pressed ?? hit?.closest(".wait-row") ?? null;
    down = performance.now();
    if (hit?.tagName === "INPUT") {
      const [field, list] = [hit, document.querySelector(".waiting")].map((e) => e.getBoundingClientRect());
      if (field.top < list.top || field.bottom > list.bottom) own = down + 400;
    }
    record();
    // Those three are seen from 0.15 s after the pointer came to their row, and take a press from 0.6 s after it.
    const got = shows(point), others = String(seen.point) === String(point) ? seen.filter(({ at, what }) => at > down - (got.late ? 350 : 550) && what !== got.what).map(({ what }) => what) : [];
    const there = [...out.values()].find(({ is }) => is.left <= point[0] && is.right >= point[0] && is.top <= point[1] && is.bottom >= point[1]);
    window.__press = { grew: down - grew, lain: hit?.closest(".wait-said") ? 1e9 : down - lain, out: there ? down - there.since : 1e9, near: down - (parts.get(hit?.closest(".wait-row"))?.at ?? -1e9) < 640,
      button: pressed && (pressed.title || pressed.textContent), slid: slid(), sized: down - sized, turned: down - turned, others: [...new Set(others)], got: got.what };
  }, true);
  document.addEventListener("mousedown", (e) => {
    if (e.detail < 2) first = on;
    window.__press.same = on === first;
  }, true);
  document.addEventListener("pointerup", () => { Object.assign(window.__press, { grew: down - grew, slid: slid() }); }, true);
  for (const kind of ["wheel", "keydown", "input"]) document.addEventListener(kind, () => { own = performance.now() + 400; }, { capture: true, passive: true });
  window.addEventListener("blur", () => { front = false; base = null; });
  window.addEventListener("focus", () => { front = true; });
  // Off the list and back on it can be between two frames, as when a notice comes under a pointer that is about to move on.
  document.querySelector(".waiting").addEventListener("pointerleave", () => { base = null; });
  const frame = () => {
    const before = looked;
    record();
    covers();
    const list = document.querySelector(".waiting");
    // scrollTop is in the list's own pixels, drawn larger by the text size.
    const now = { scrolled: list.scrollTop * getComputedStyle(document.documentElement).getPropertyValue("--sidebar-zoom"),
      places: new Map([...list.children].map((e) => { const { top, height } = e.getBoundingClientRect(); return [e, { top, height, seen: getComputedStyle(e).visibility === "visible" }]; })) };
    if (!front || !list.matches(":hover")) base = null;
    else if (base) {
      const by = now.scrolled - base.scrolled, stays = [...now.places].some(([e, { seen }]) => seen && e.matches(".wait-row") && base.places.get(e)?.seen);
      if (Math.abs(by) > 0.1 && stays && performance.now() > own) window.__moved.push(["the list scrolled", Math.round(by * 10) / 10]);
      if (Math.abs(by) > 0.1) window.__scrolls.push([Math.round(base.scrolled), Math.round(now.scrolled), document.activeElement?.tagName].join(" "));
      let pushed = 0;
      if (stays) for (const [e, { top, height, seen }] of now.places) {
        const was = base.places.get(e), name = (e.querySelector(".wait-task") ?? e).textContent.slice(0, 40);
        if (!was) continue;
        const off = top + by - was.top - pushed, more = height - was.height;
        if (seen && was.seen && Math.abs(off) > (by ? 1.5 : 0.1)) window.__moved.push([name, Math.round(off * 10) / 10]);
        if (more < -0.1) window.__moved.push([name, "smaller by", Math.round(-more * 10) / 10]);
        if (more > 0.1) [window.__grew, grew] = [performance.now(), before];
        if (Math.abs(more) > 0.1) pushed += more;
      }
    }
    if (front && list.matches(":hover")) base = now;
    requestAnimationFrame(frame);
  };
  frame();
})()`);

/** What is at a point of the page: the row whose title stands there, what its conversation waits for, and the button. */
const at = (page, x, y) => page.evaluate(`(async ([x, y]) => {
  const { getAgents, getWaitingList } = await import("/src/store.ts");
  const hit = document.elementFromPoint(x, y);
  const row = hit?.closest(".waiting .wait-row");
  const pressed = hit?.closest("button");
  const agent = row && getAgents().find((a) => a.title === row.querySelector(".wait-task").textContent);
  const { waitingGroup } = await import("/src/tasks.ts");
  return { name: agent?.name ?? null, wait: agent?.wait_id ?? null, ask: agent?.ask?.id ?? null, button: pressed && (pressed.title || pressed.textContent),
    // On the row itself, which opens its conversation: not on a control, a message or the reply field's surroundings.
    opens: !!row && !pressed && hit.tagName !== "INPUT" && !hit.closest(".wait-said, .wait-snooze, .wait-reply, .signoff-row"), field: hit?.tagName === "INPUT", time: !!pressed?.closest(".wait-snooze-menu"), disabled: !!pressed?.disabled, times: !!document.querySelector('.wait-snooze [aria-expanded="true"]') && !hit?.closest(".wait-snooze"),
    finished: getWaitingList().filter((w) => waitingGroup(w.agent) === "new" && [...document.querySelectorAll(".wait-group:has(.wait-read-all) ~ .wait-row:not(.gone, .signoff-row) .wait-task")].some((t) => t.textContent === w.agent.title)).map((w) => w.agent.wait_id).sort() };
})(${JSON.stringify([x, y])})`);

/** Everything a press can bring about, for telling what one did. */
const ACTIONS = ["reply_to_wait", "answer_ask", "snooze_wait", "rest_wait", "task_set_current"];
const done_ = (page) => page.evaluate(`JSON.parse(JSON.stringify(Object.fromEntries(${JSON.stringify(ACTIONS)}.map((cmd) => [cmd, window.__calls[cmd] ?? []]))))`);

/** The list, the bell and the badge, read at once: what the window shows, and what the store says it should. */
const look = (page) => page.evaluate(`(async () => {
  const { getWaitingList, isWindowFocused } = await import("/src/store.ts");
  const { waitingGroup } = await import("/src/tasks.ts");
  const list = document.querySelector(".waiting");
  const shown = [...list.children].filter((e) => getComputedStyle(e).visibility === "visible");
  const word = (e) => (e.querySelector(".wait-task") ?? e.firstChild).textContent;
  const bell = document.querySelector(".tool-rail .bell-count");
  const waits = getWaitingList();
  return {
    over: list.matches(":hover") && isWindowFocused(), front: isWindowFocused(),
    rows: shown.filter((e) => e.matches(".wait-row:not(.signoff-row)")).map(word), order: shown.filter((e) => !e.matches(".signoff-row")).map(word), signoffs: shown.filter((e) => e.matches(".signoff-row")).length,
    places: [...list.querySelectorAll(".wait-row")].map(word).join(), gone: list.querySelectorAll(".gone").length, locked: [...list.children].some((e) => e.style.minHeight),
    spilt: ${SPILT}, grew: performance.now() - window.__grew,
    waits: waits.map((w) => [w.agent.title, waitingGroup(w.agent) === "new" ? "Finished" : "Needs you"]),
    number: bell.hidden ? 0 : Number(bell.textContent), badge: window.__calls.set_attention?.at(-1).count ?? 0,
    form: list.querySelectorAll(".wait-reply-form").length, menu: !!list.querySelector('[aria-expanded="true"]'), scrolled: list.scrollTop > 0,
    said: [...list.querySelectorAll('.wait-said [role="status"]')].some((e) => e.textContent), moved: window.__moved.splice(0),
  };
})()`);

const TITLES = ["Upgrade dependencies", "Push notifications", "Fix login redirect", "Speed up images", "Invoice PDF export", "Sync queue", "Vector database",
  "Refund analysis", "October orders", "Competitor notes with a title that is far too long for any sidebar", "发布流程的自动检查与回滚方案", "Crash on launch", "Conflict rules", "Load test"];
const SAID = ["Done.", "Pages are 38% lighter; three images need a new crop.", "The queue survives a restart now. 41 tests pass, and the two that failed yesterday were waiting for a port that another run held.",
  "已经改好，测试全部通过；要不要顺便把旧的迁移脚本也删掉？", "See averyveryveryverylongfilenamewithoutanyspacesinit/and/another/one/index.test.ts"];

/** The buttons of a row that a press at their middle would reach now, by name. */
const inSight = (row) => row.evaluate((e) => [...e.querySelectorAll("button")].filter((b) => {
  const r = b.getBoundingClientRect();
  return b.contains(document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2));
}).map((b) => b.textContent));
const offered = (page, title) => inSight(row(page, title));

/** What is wrong with how the rows lie, as words, none when it is right: a title is one line with its age at the end of
 *  it, its words are below it, at most two lines of them or all of a question, and a button that is in sight lies inside
 *  the row, over no title, no other button, no question and no command. Those of a finished row lie at the end of its words,
 *  not over its age, and take the line above too only where one is too short. */
const faults = (page) => page.evaluate(`(() => {
  const out = [], list = document.querySelector(".waiting"), edge = list.getBoundingClientRect();
  const over = (a, b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
  // Both are whole numbers: a zoomed width can round up in one and down in the other.
  if (list.scrollWidth > list.clientWidth + 1) out.push("the list is " + (list.scrollWidth - list.clientWidth) + " px too wide");
  for (const row of list.querySelectorAll(".wait-row")) {
    const [title, age, what, words] = [".wait-task", ".wait-age", ".wait-what", ".wait-words"].map((s) => row.querySelector(s).getBoundingClientRect());
    const say = (...words) => out.push([row.querySelector(".wait-task").textContent.slice(0, 24) + ":", ...words].join(" "));
    if (title.height > age.height * 1.4) say("its title wraps");
    if (Math.abs(title.top - age.top) > 2 || age.left < title.right - 0.5 || age.right > edge.right) say("its age is not at the end of its title");
    if (what.top < title.bottom - 2 || what.height < title.height * 0.7) say("its words are not below its title");
    const { scrollHeight, clientHeight } = row.querySelector(".wait-what");
    if (row.querySelector(".s-asked") ? scrollHeight > clientHeight + 1 : what.height > title.height * 2) say("its words are cut off, or more than two lines");
    const buttons = [...row.querySelectorAll("button")].map((b) => [b, b.getBoundingClientRect()])
      .filter(([b, r]) => r.width && b.contains(document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2)));
    const finished = !!row.querySelector(".s-new") && !row.querySelector(".wait-reply-form");
    buttons.forEach(([b, r], i) => {
      if (r.left < edge.left || r.right > edge.right) say(b.textContent, "is cut off");
      if (over(r, title)) say(b.textContent, "lies over its title");
      if (over(r, finished ? age : what)) say(b.textContent, "lies over its", finished ? "age" : "words");
      if (finished && (r.top < words.top - 1 || r.bottom > words.bottom + 1)) say(b.textContent, "is not beside its words");
      if (r.bottom > row.getBoundingClientRect().bottom + 0.5) say(b.textContent, "reaches out of its row");
      for (const [other, o] of buttons.slice(0, i)) if (over(r, o)) say(b.textContent, "lies over", other.textContent);
    });
    if (!finished || !buttons.length) continue;
    const up = buttons.map(([, r]) => Math.round((words.bottom - r.bottom) / r.height)), zoom = getComputedStyle(document.documentElement).getPropertyValue("--sidebar-zoom");
    if (Math.min(...up)) say("no button is on the last line of its words");
    if (Math.max(...up) && buttons.reduce((sum, [, r]) => sum + r.width + 8 * zoom, 0) < row.querySelector(".wait-actions").getBoundingClientRect().width - 2) say("its buttons take two lines with room on one");
  }
  return out;
})()`);

scene("a row is a title with its age, and up to two lines of its words or all of a question, whose answers stay in view; a finished row's buttons come over the end of its words", async (open) => {
  for (const theme of ["dark", "light"]) {
    const page = await open(sample(), { theme, text: 120, scale: 2 });
    await watchPlaces(page);
    expect(await listed(page)).toEqual(["Needs you", "Upgrade dependencies", "Push notifications", "Fix login redirect", "Finished", "Speed up images", "Invoice PDF export", "Sync queue", "Vector database"]);
    expect([await offered(page, "Upgrade dependencies"), await offered(page, "Fix login redirect"), await offered(page, "Speed up images"), await faults(page)]).toEqual([[], ["Yes, go ahead", "No…"], [], []]);
    await shot(page, `rows-${theme}`);
    for (const [title, buttons] of [["Upgrade dependencies", ["Not now"]], ["Fix login redirect", ["Yes, go ahead", "No…", "Not now"]], ["Speed up images", ["Continue", "Reply…", "Not now"]]]) {
      await row(page, title).hover();
      await expect.poll(() => offered(page, title)).toEqual(buttons);
      expect(await faults(page)).toEqual([]);
      await shot(page, `over-${title.split(" ")[0].toLowerCase()}-${theme}`);
    }
    expect(await page.evaluate("window.__moved")).toEqual([]);
    await page.close();
  }
});

scene("long titles and words, Chinese, options and a half-sent turn keep their lines in the narrowest and the widest sidebar, at every text size", async (open) => {
  const long = "Competitor notes with a title that is far too long for any sidebar, whatever its width and text size";
  const file = "See/averyveryveryverylongfilenamewithoutanyspacesinit/and/another/one/that/is/just/as/long/index.test.ts";
  const ask = { id: "ask-1", question: "Which channel should the build go to, now that both of them are open again?", options: ["Stable", "Beta", "Both, but not before Monday morning when somebody is there"] };
  const question = "The old import script still reads last year's export, and two of its columns have other names now. Should I map them by hand, or drop them?";
  const agents = [
    approval("command", long, 3 * HOUR, "git push origin chore/upgrade-deps --force-with-lease && gh pr create --draft --title 'Upgrade every dependency'"),
    done("ask", "Release 0.5", 2 * HOUR, "Built both.", { ask }),
    asks("chinese", "发布流程的自动检查与回滚方案，以及每一步失败以后怎么恢复", 50 * MIN, `${"已经改好，测试全部通过。".repeat(12)}要不要顺便把旧的迁移脚本也一起删掉，再把文档里提到它的地方改掉？`),
    asks("whole", "Import script", 40 * MIN, question, { turn_done: false }),
    asks("short", "Tiny", MIN, "Now?"),
    done("words", long, 26 * HOUR, `${long}. ${long}.`),
    done("file", "FileNameWithoutAnySpacesThatIsAlsoFarTooLongForASidebar", 40 * MIN, file),
    done("stopped", "Load test", 30 * MIN, "", { turn_done: false, last_message: null, waiting_for: null }),
    done("one", "Notes", 9 * MIN, "Done."),
  ];
  const answers = { command: [], ask: [...ask.options, "Send", "Open"], chinese: ["Yes, go ahead", "No…"], whole: ["Reply…"], short: ["Yes, go ahead", "No…"], stopped: ["Reply…"] };
  const words = { Send: "发送", Open: "打开", "Yes, go ahead": "好，就这么做", "No…": "不…", Continue: "继续", "Reply…": "回复…", "Not now": "稍后" };
  for (const [theme, chinese, sizes] of [["dark", false, [[180, 100], [180, 120], [180, 150], [248, 120], [248, 150], [520, 100]]], ["light", true, [[180, 120], [180, 150], [248, 100], [520, 150]]]]) {
    const page = await open(agents, { theme, chinese, height: 2400, scale: 2 });
    await watchPlaces(page);
    await atOnce(page);
    for (const [sidebarWidth, sidebar] of sizes) {
      await away(page);
      await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes(${JSON.stringify({ sidebarWidth, sidebar })}))`);
      const at_ = `${sidebarWidth} px, ${sidebar}%, ${theme}`;
      expect([at_, await faults(page)]).toEqual([at_, []]);
      await shot(page, `long-${sidebarWidth}-${sidebar}-${theme}`, { clip: { x: 0, y: 0, width: 580, height: 2400 } });
      for (const { name, title } of agents) {
        const it_ = page.locator(".waiting .wait-row").nth(agents.findIndex((a) => a.name === name));
        await it_.hover({ position: { x: 60, y: 8 } });
        const all = [...(answers[name] ?? ["Continue", "Reply…"]), "Not now"].map((word) => (chinese && words[word]) || word);
        await expect.poll(async () => [at_, title, await inSight(it_)]).toEqual([at_, title, all]);
        expect([at_, title, await faults(page)]).toEqual([at_, title, []]);
        const [last, not] = [await box(it_.getByRole("button", { name: all.at(-2), exact: true }).last()), await box(it_.locator(".wait-snooze-open"))];
        // The three of a finished row take two lines in the narrowest sidebar with the largest text, and one at the usual size.
        if (name === "one" && (sidebar === 100 || !chinese && sidebarWidth / sidebar === 1.2)) expect([at_, not.top < last.top - 3]).toEqual([at_, sidebar === 150]);
        if (["one", "words"].includes(name)) await shot(page, `three-${sidebarWidth}-${sidebar}-${theme}-${name}`, { clip: { x: 0, y: 0, width: 580, height: 2400 } });
      }
    }
    expect(await page.evaluate("window.__moved")).toEqual([]);
    await page.close();
  }
}, 90);

scene("Mark all read puts away the finished rows that were on screen at the press, in one step; a question and a turn that come in that instant stay", async (open) => {
  const finished = Array.from({ length: 40 }, (_, i) => done(`f${i}`, `Finished ${i + 1}`, 2 * HOUR - i, `Result ${i + 1}: all three templates work and the tests pass.`));
  const page = await open([approval("deps", "Upgrade dependencies", MIN, "git push"), asks("login", "Fix login redirect", 12 * MIN, "SameSite=Lax or Strict?"), ...finished,
    agent("late", "Late question", MIN, { status: "running" }), agent("next", "Next result", MIN, { status: "running" })]);
  await watchPlaces(page);
  expect([await number(page), (await listed(page)).length]).toEqual(["42", 44]);
  // The bell's number, the Dock badge's and how many rows there are, each time one of them has changed.
  await page.evaluate(`{
    window.__steps = [];
    const bell = document.querySelector(".tool-rail .bell-count"), list = document.querySelector(".waiting");
    new MutationObserver(() => {
      const now = [Number(bell.textContent), window.__calls.set_attention.at(-1).count, [...list.querySelectorAll(".wait-row")].filter((e) => getComputedStyle(e).visibility === "visible").length].join(" ");
      if (now !== window.__steps.at(-1)) window.__steps.push(now);
    }).observe(document.querySelector(".sidebar"), { subtree: true, childList: true, characterData: true, attributes: true });
  }`);
  await readAll(page).hover();
  await settle(page);
  await page.mouse.down();
  await becomes(page, "late", { status: "needs_reply", wait_id: "w-late", wait_kind: "turn_question", turn_done: true, waiting_for: "Merge it now?", last_message: "Merge it now?", status_since: ago(0) });
  await becomes(page, "next", { status: "needs_reply", wait_id: "w-next", wait_kind: "turn_done", turn_done: true, waiting_for: "Merged.", last_message: "Merged.", status_since: ago(0) });
  await expect.poll(() => number(page)).toBe("44");
  await page.evaluate("void (window.__steps = [])");
  await page.mouse.up();
  await expect.poll(() => number(page)).toBe("4");
  // All at once, and nothing moved: what came under the pointer's list is shown once the pointer leaves it.
  expect(await page.evaluate("window.__steps")).toEqual(["4 4 2"]);
  expect(await listed(page)).toEqual(["Needs you", "Upgrade dependencies", "Fix login redirect"]);
  await shot(page, "all-read-over");
  await away(page);
  expect(await listed(page)).toEqual(["Needs you", "Upgrade dependencies", "Fix login redirect", "Late question", "Finished", "Next result"]);
  expect(await page.evaluate("window.__moved")).toEqual([]);
  // As a click on each would have it: recorded as opened, for good, and nothing said to or done with any conversation.
  expect(Object.keys(await page.evaluate(`JSON.parse(localStorage.getItem("shifu.waiting-seen"))`)).sort()).toEqual(finished.map((a) => a.name).sort());
  expect(Object.values(await done_(page)).flat()).toEqual([]);
  const marks = await page.evaluate(`import("/src/store.ts").then((m) => Object.fromEntries(m.getAgents().map((a) => [a.name, a.mark])))`);
  expect([finished.filter((a) => marks[a.name] !== "parked"), marks.next, Object.keys((await calls(page, "seen_save")).at(-1).seen).length]).toEqual([[], "new", 40]);

  // As the list moves the press is refused, and says so. From the keyboard the bell has the focus after it.
  await becomes(page, "late", { status: "running", wait_id: null, wait_kind: null });
  await readAll(page).hover();
  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => page.locator(".sidebar").innerText()).toContain("The list just changed. Nothing was marked read.");
  expect(await number(page)).toBe("3");
  await settle(page);
  // Also when a title changes under it: that is no other wait.
  await page.locator(".sidebar-error-close").first().evaluate((close) => close.click());
  await settle(page);
  await becomes(page, "deps", { wait_id: "w-deps-2" });
  await page.mouse.down();
  await becomes(page, "next", { title: "Next result, merged" });
  await page.mouse.up();
  await expect.poll(() => page.locator(".sidebar").innerText()).toContain("The list just changed. Nothing was marked read.");
  expect(await number(page)).toBe("3");
  await away(page);
  await readAll(page).focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => number(page)).toBe("2");
  expect([await listed(page), await page.evaluate("document.activeElement.className")]).toEqual([["Needs you", "Upgrade dependencies", "Fix login redirect"], expect.stringContaining("bell")]);
});

scene("while the pointer is over the list nothing in it moves: what comes waits, what goes leaves its place empty, and what a press opens or says pushes the rows below it down, which stay there", async (open) => {
  const page = await open([...sample(), agent("late", "Late question", MIN, { status: "running" })], { text: 120 });
  await watchPlaces(page);
  const all = ["Needs you", "Upgrade dependencies", "Push notifications", "Fix login redirect", "Finished", "Speed up images", "Invoice PDF export", "Sync queue", "Vector database"];
  const without = (...gone) => all.filter((title) => !gone.includes(title));
  await row(page, "Fix login redirect").hover();
  await settle(page);
  // Answered elsewhere, and an approval that would come above everything it is over.
  await works(page, "push");
  await becomes(page, "late", { status: "needs_approval", wait_id: "w-late", wait_kind: "approval", waiting_for: "Bash：npm publish", status_since: ago(5 * HOUR) });
  await expect.poll(() => listed(page)).toEqual(without("Push notifications"));
  expect(await number(page)).toBe("7");
  await shot(page, "held");
  // The answer has room in its row, which keeps it once it is closed. The times open over the rows below.
  const before = await places(page);
  await button(page, "Fix login redirect", "No…").click();
  await page.keyboard.type("Strict");
  await drawn(page);
  const opened = await places(page), more = opened["Fix login redirect"][1] - before["Fix login redirect"][1], [own] = before["Fix login redirect"];
  // By as much as the row grew, but for a rounded pixel.
  const wrong = Object.entries(before).filter(([title, [top, height]]) => Math.abs(opened[title][0] - top - (top > own ? more : 0)) > 1 || (top !== own && opened[title][1] !== height));
  expect([more > 20, wrong]).toEqual([true, []]);
  await shot(page, "answer-open");
  await settle(page);
  await button(page, "Fix login redirect", "Cancel").click();
  await settle(page);
  await rested(page, "Fix login redirect", "Not now");
  expect([await page.locator(".wait-reply-form").count(), await places(page)]).toEqual([0, opened]);
  await shot(page, "times-open");
  await settle(page);
  await button(page, "Fix login redirect", "Not now").click();
  // The row under the pointer is answered elsewhere, between down and up: no other row gets the press.
  await settle(page);
  await button(page, "Fix login redirect", "Yes, go ahead").hover();
  await page.mouse.down();
  await works(page, "login");
  await expect.poll(() => number(page)).toBe("6");
  await page.mouse.up();
  await expect.poll(() => listed(page)).toEqual(without("Push notifications", "Fix login redirect"));
  // Opened, a finished row goes the same way.
  await row(page, "Speed up images").locator(".wait-task").click();
  await expect.poll(() => page.evaluate("window.__state.file.current")).toBe("t-images");
  expect([await calls(page, "reply_to_wait"), await page.evaluate("window.__moved")]).toEqual([[], []]);
  await away(page);
  await expect.poll(() => listed(page)).toEqual(["Needs you", "Late question", "Upgrade dependencies", "Finished", "Invoice PDF export", "Sync queue", "Vector database"]);
  // With nothing left there is no row to keep still.
  await row(page, "Sync queue").hover();
  for (const name of ["deps", "invoice", "sync", "vector", "late", "images"]) await works(page, name);
  await expect.poll(() => listed(page)).toEqual(["Nothing is waiting for you"]);
});

/** Where the rows are and how high, in whole pixels, by title. */
const places = (page) => page.evaluate(`Object.fromEntries([...document.querySelectorAll(".waiting .wait-row")].map((e) => { const r = e.getBoundingClientRect(); return [e.querySelector(".wait-task").textContent, [Math.round(r.top), Math.round(r.height)]]; }))`);
/** What breaks the rule that nothing of a row lies over another one, as words: a part of a row outside that row's box, two boxes
 *  that overlap, and a place in a row or a heading where something else shows. But for open Not now times, which lie over the rows. */
const SPILT = `[...document.querySelectorAll(".waiting > *")].flatMap((e, i, all) => {
  const name = (e.querySelector(".wait-task") ?? e).textContent.slice(0, 24), out = [], times = (part) => part?.closest(".wait-snooze-menu");
  const [list, r, next] = [e.parentElement, e, all[i + 1]].map((e) => e?.getBoundingClientRect());
  for (const part of e.querySelectorAll("*")) {
    const p = part.getBoundingClientRect();
    if (p.width && p.height && !times(part) && (p.top < r.top - 0.6 || p.bottom > r.bottom + 0.6 || p.left < r.left - 0.6 || p.right > r.right + 0.6)) out.push(name + ": ." + part.className + " is outside its row");
  }
  if (next && next.top < r.bottom - 0.1) out.push(name + ": lies over the next row");
  // Not at the right edge, where the list has its scroll bar.
  if (getComputedStyle(e).visibility === "visible") for (const x of [r.left + 14, (r.left + r.right) / 2, r.right - 24]) for (const y of [r.top + 2, (r.top + r.bottom) / 2, r.bottom - 2]) {
    if (y < list.top + 1 || y > list.bottom - 1) continue;
    const hit = document.elementFromPoint(x, y);
    if (!e.contains(hit) && !times(hit)) out.push(name + ": ." + (hit?.className ?? "nothing") + " lies over it");
  }
  return out;
})`;
/** What stands in the reply fields, by title. */
const inFields = (page) => page.evaluate(`Object.fromEntries([...document.querySelectorAll(".wait-reply-form input")].map((e) => [e.closest(".wait-row").querySelector(".wait-task").textContent, e.value]))`);
const REFUSED = "The list just changed. Nothing was sent.";
/** Every answer sent and wait ended, as who and what, and the task that was opened. */
const outcome = async (page) => {
  const { reply_to_wait, answer_ask, snooze_wait, rest_wait, task_set_current } = await done_(page);
  return [[...reply_to_wait, ...answer_ask, ...snooze_wait, ...rest_wait].map(({ name, text }) => [name, text ?? "put off"]), task_set_current.map(({ id }) => id)];
};

scene("a row that now asks something longer pushes the rows below it down and lies over none; taken back or gone, it keeps its place", async (open) => {
  const ask = { id: "ask-1", question: "The build for the review is ready, and both channels take it. Which one should it go to first, or should it wait?", options: ["Friday", "Monday", "Both, but not before the review"] };
  const page = await open([asks("first", "Pricing page", 9 * MIN, "Ship it?"), asks("second", "Release build", 5 * MIN, "Push to production?"), done("third", "Docs", 3 * MIN, "The guide is ready.")]);
  await watchPlaces(page);
  const start = await places(page);
  await row(page, "Pricing page").hover();
  await settle(page);
  await becomes(page, "first", { wait_id: "w-first-2", waiting_for: ask.question, ask });
  await drawn(page);
  // The next row's answer comes under the hand: it takes no press for a moment.
  await page.mouse.move(...await middle(button(page, "Release build", "Yes, go ahead")));
  await click(page);
  await expect.poll(() => row(page, "Release build").innerText()).toContain(REFUSED);
  // And what that row says has a line in it, or two.
  const grown = await places(page), more = grown["Pricing page"][1] - start["Pricing page"][1], line = grown["Release build"][1] - start["Release build"][1];
  expect([more > 40, line > 10, grown, await page.evaluate(SPILT), await outcome(page)]).toEqual([true, true, { "Pricing page": [start["Pricing page"][0], start["Pricing page"][1] + more],
    "Release build": [start["Release build"][0] + more, start["Release build"][1] + line], Docs: [start.Docs[0] + more + line, start.Docs[1]] }, [], [[], []]]);
  await row(page, "Pricing page").hover();
  await shot(page, "grown");
  await becomes(page, "first", { ask: null });
  await drawn(page);
  expect([await places(page), await faults(page)]).toEqual([grown, []]);
  // Then it goes to work as the hand is over the next answer. That one stays where it was, and nothing had lain over it, so it
  // counts at once.
  await button(page, "Release build", "Yes, go ahead").hover();
  await settle(page);
  await works(page, "first");
  await drawn(page);
  await click(page);
  await expect.poll(() => outcome(page)).toEqual([[["second", "Yes, go ahead"]], []]);
  expect([await places(page), await page.evaluate("window.__moved")]).toEqual([grown, []]);
  await away(page);
  await expect.poll(() => listed(page)).toEqual(["Finished", "Docs"]);
});

scene("a hand that goes down from one row's draft to the title of the next opens that conversation: the draft is neither sent nor discarded on the way", async (open) => {
  for (const name of ["Cancel", "Send"]) {
    const page = await open([asks("first", "First", 9 * MIN, "Now?"), asks("second", "Second", 5 * MIN, "Now?")]);
    await settle(page);
    await rested(page, "First", "No…");
    await page.keyboard.type("not before Monday");
    const texts = await inFields(page);
    // The cursor leaves the field, but not the list.
    await page.locator(".waiting .wait-group").first().click();
    await page.waitForTimeout(700);
    const [x] = await middle(button(page, "First", name)), [, y] = await middle(row(page, "Second").locator(".wait-task"));
    await page.mouse.move(x, y, { steps: 15 });
    await click(page);
    await page.waitForTimeout(100);
    expect([name, await inFields(page), await outcome(page)]).toEqual([name, texts, [[], ["t-second"]]]);
    await page.close();
  }
});

scene("nothing of a row lies over another one, whatever is open in it and wherever the list is scrolled to, in every width and text size: a reply field and a message have room in their own row, and at the foot of the list they stay in sight over that row's own words", async (open) => {
  const ask = { id: "ask-1", question: "Which channel should the build go to, now that both of them are open again?", options: ["Stable", "Beta", "Both, but not before Monday morning"] };
  const agents = [
    approval("deps", "Upgrade dependencies", 3 * HOUR, "git push origin chore/upgrade-deps --force-with-lease"),
    done("ask", "Release 0.5", 2 * HOUR, "Built both.", { ask }),
    asks("chinese", "发布流程的自动检查与回滚方案", 50 * MIN, "已经改好，测试全部通过；要不要顺便把旧的迁移脚本也一起删掉？"),
    asks("tiny", "Tiny", 40 * MIN, "Now?"),
    done("long", "Competitor notes with a title that is far too long for any sidebar", 30 * MIN, "The queue survives a restart now. 41 tests pass, and the two that failed yesterday were waiting for a port that another run held."),
    done("file", "Search", 20 * MIN, "See/averyveryveryverylongfilenamewithoutanyspacesinit/and/another/one/index.test.ts"),
    done("last", "Last", MIN, "Done."),
  ];
  // Each opens the field of its row; what goes on after that has a message under it.
  const fields = ["chinese", "tiny", "long", "last"], goOn = ["tiny", "last"];
  for (const chinese of [false, true]) {
    for (const [sidebarWidth, sidebar] of [[180, 150], [248, 100], [340, 120], ...(chinese ? [] : [[180, 100], [248, 150], [340, 150]])]) {
      const page = await open(agents, { chinese, side: sidebarWidth, text: sidebar, height: 420, theme: chinese ? "light" : "dark", storage: { "shifu.showSignoffs": "1" }, signoffs: [{ task_id: "t-last", task: "Last", at: 1, by: "last", checked: "Ran it" }] });
      const list = page.locator(".waiting"), at_ = `${sidebarWidth} px, ${sidebar}%, ${chinese ? "Chinese" : "English"}`;
      const of = (name) => page.locator(".waiting .wait-row:not(.signoff-row)").nth(agents.findIndex((a) => a.name === name));
      await atOnce(page);
      await watchPlaces(page);
      await list.hover({ position: { x: 60, y: 8 } });
      /** All the way down the list. And a field or a message is in sight as soon as its row shows as much as it is high. */
      const holds = async (what) => expect([at_, what, await page.evaluate(`(async () => {
        const list = document.querySelector(".waiting"), was = list.scrollTop, out = [];
        for (let y = 0; y < list.scrollHeight - list.clientHeight + 37; y += 37) {
          list.scrollTop = y;
          await new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
          const foot = list.getBoundingClientRect().bottom;
          out.push(...${SPILT}.map((what) => what + " at " + y));
          for (const said of list.querySelectorAll(".wait-said")) {
            const { height, bottom } = said.getBoundingClientRect(), { top } = said.parentElement.getBoundingClientRect();
            if (height && top + height <= foot && bottom > foot + 0.6) out.push(said.innerText + " is not all in sight at " + y);
          }
        }
        list.scrollTop = was;
        return out;
      })()`)]).toEqual([at_, what, []]);
      for (const name of fields) {
        await of(name).locator(".wait-reply button:visible").last().focus();
        await page.keyboard.press("Enter");
        await page.keyboard.type(chinese ? "先等测试" : "wait for CI");
      }
      await holds("with four fields");
      for (const name of goOn) await works(page, name);
      await expect.poll(() => of("last").locator(".wait-reply-status").innerText()).not.toBe("");
      // Refused as its question has just changed: the row says so.
      await becomes(page, "ask", { ask: { ...ask, id: "ask-2" } });
      await of("ask").locator(".ask-option").first().hover();
      await click(page);
      await expect.poll(() => of("ask").locator(".ask-status").innerText()).not.toBe("");
      await holds("with messages");
      await shot(page, `rule-${sidebarWidth}-${sidebar}-${chinese ? "zh" : "en"}`);
      // The option that was chosen has a mark before it, and its row stays until the window hears of the answer.
      await page.evaluate("void (window.__state.slow = 1e6)");
      await of("ask").locator(".ask-option").last().hover();
      await settle(page);
      await click(page);
      await expect.poll(() => of("ask").locator(".ask-chosen").count()).toBe(1);
      await holds("with an option chosen");
      // The times are the one thing that lies over the rows.
      await of("file").locator(".wait-snooze-open").focus();
      await page.keyboard.press("Enter");
      expect([at_, await of("file").locator(".wait-snooze-menu").isVisible(), await page.evaluate(SPILT)]).toEqual([at_, true, []]);
      await page.keyboard.press("Escape");
      // Closed, answered or gone: no row went up for a frame.
      const top = () => list.evaluate((e) => { e.scrollTop = 0; });
      await top();
      const before = await places(page);
      for (const name of fields) {
        await of(name).locator(".wait-reply-form input").focus();
        await page.keyboard.press("Escape");
      }
      await works(page, "ask");
      await drawn(page);
      await holds("with all of it closed");
      await top();
      expect([at_, await places(page), (await page.evaluate("window.__moved")).filter(([what]) => what !== "the list scrolled")]).toEqual([at_, before, []]);
      await page.close();
    }
  }
}, 120);

scene("a press on a row's words opens its conversation, also where a button came out under the pointer less than 0.6 s ago; then the button takes it, and from the keyboard at once", async (open) => {
  // All with the same words, so that a button comes out in the same place in each.
  const words = "The guide is ready to read.";
  const rows = [approval("a1", "Approval", 9 * MIN, words), asks("q1", "Question one", 8 * MIN, words), asks("q2", "Question two", 8 * MIN, words), ...["one", "two", "three"].map((n, i) => done(`d${i + 1}`, `Result ${n}`, 7 * MIN, words))];
  const places = [["Approval", "Not now"], ["Question one", "Not now"], ["Result one", "Continue"], ["Result two", "Reply…"], ["Result three", "Not now"]];
  const id = (title) => `t-${rows.find((a) => a.title === title).name}`;
  /** What was sent, which conversations were opened, and what lies open over the rows. */
  const all = async (page) => [...await outcome(page), await page.locator(":is(.wait-reply-form, .wait-snooze-menu):visible").evaluateAll((open) => open.map((e) => [e.closest(".wait-row").querySelector(".wait-task").textContent, e.className]))];
  const point = async (page, title, name) => page.mouse.move(...await middle(button(page, title, name)));
  /** Pressed as soon as it is in sight, after 0.15 s: the row opens. */
  const early = async (page, title, name) => { await expect.poll(() => button(page, title, name).evaluate((b) => getComputedStyle(b.parentElement).clipPath), { interval: 20 }).toBe("inset(0px)"); await click(page); };
  for (const reducedMotion of ["no-preference", "reduce"]) {
    const page = await open(rows);
    await page.emulateMedia({ reducedMotion });
    for (const [i, [title, name]] of places.entries()) {
      await point(page, title, name);
      await early(page, title, name);
      await expect.poll(async () => [reducedMotion, title, name, await all(page)]).toEqual([reducedMotion, title, name, [[], places.slice(0, i + 1).map(([t]) => id(t)), []]]);
    }
    await rested(page, "Approval", "Not now");
    await expect.poll(async () => [reducedMotion, (await all(page))[2]]).toEqual([reducedMotion, [["Approval", "wait-snooze-menu"]]]);
    await page.close();
  }
  // Rested on, each does its own thing, once.
  let page = await open(rows);
  for (const [title, name] of places) {
    await rested(page, title, name);
    const opens = { "Not now": "wait-snooze-menu", "Reply…": "wait-reply-form" }[name];
    if (opens) await expect.poll(async () => (await all(page))[2]).toEqual([[title, opens]]);
    if (name === "Reply…") await page.keyboard.press("Escape");
    else if (opens) await page.mouse.click(900, 300);
  }
  expect(await all(page)).toEqual([[["d1", "Continue"]], [], []]);
  // The pointer rests where one comes out as its row turns into another: it has only come out then.
  for (const [i, [title, name, kind, like]] of [["Question one", "Continue", "turn_done", "Result two"], ["Question two", "Not now", "turn_done", "Result two"], ["Result three", "Not now", "turn_question", "Approval"]].entries()) {
    const [[x, y], from, to] = [await middle(button(page, like, name)), await box(row(page, like)), await box(row(page, title))];
    await page.mouse.move(x, y - from.top + to.top);
    await page.waitForTimeout(700);
    await becomes(page, id(title).slice(2), { wait_kind: kind, wait_id: `w-other-${i}` });
    await early(page, title, name);
    await expect.poll(async () => [title, await all(page)]).toEqual([title, [[["d1", "Continue"]], ["t-q1", "t-q2", "t-d3"].slice(0, i + 1), []]]);
  }
  await page.close();
  // From the keyboard at once, though the pointer has only just come.
  page = await open(rows);
  await readAll(page).focus();
  await point(page, "Result one", "Continue");
  await pressTab(page);
  await page.keyboard.press("Enter");
  await expect.poll(() => all(page)).toEqual([[["d1", "Continue"]], [], []]);
  // The times it opens take a press at once, and nothing under them does.
  await away(page);
  await button(page, "Result two", "Reply…").focus();
  await pressTab(page);
  await page.keyboard.press("Enter");
  expect((await at(page, ...await middle(row(page, "Result two").getByRole("menuitem").first()))).time).toBe(true);
  // A button that has been out for the keyboard takes the pointer's press at once too.
  await page.keyboard.press("Escape");
  await page.waitForTimeout(700);
  await point(page, "Result two", "Continue");
  await click(page);
  await expect.poll(() => all(page)).toEqual([[["d1", "Continue"], ["d2", "Continue"]], [], []]);
}, 60);

scene("where the reply field of a row lay a moment ago a press on that row's own answer sends nothing and says so, and counts a moment later; on a finished row's words it opens the conversation", async (open) => {
  for (const [kind, opener, answer] of [[asks, "No…", "Yes, go ahead"], [done, "Reply…", "Continue"]]) {
    const words = kind === done ? "Done." : "Now?";
    const page = await open([...Array.from({ length: 9 }, (_, i) => kind(`n${i}`, `Result ${i + 1}`, HOUR - i, words)), kind("last", "Last", MIN, words)], { height: 420 });
    await page.locator(".waiting").evaluate((list) => { list.scrollTop = 1e6; });
    const point = await middle(button(page, "Last", answer));
    await settle(page);
    await rested(page, "Last", opener);
    await watchPlaces(page);
    await page.mouse.move(...point);
    await settle(page);
    const under = await at(page, ...point);
    expect([answer, under.name, under.button === answer]).toEqual([answer, "last", false]);
    await page.keyboard.press("Escape");
    if (kind === done) {
      await page.waitForTimeout(200);
      await click(page);
      await expect.poll(() => outcome(page)).toEqual([[], ["t-last"]]);
    } else {
      await reaches(page, point, answer);
      await click(page);
      await expect.poll(() => row(page, "Last").innerText()).toContain(REFUSED);
      expect(await outcome(page)).toEqual([[], []]);
      await settle(page);
      await click(page);
      await expect.poll(async () => (await outcome(page))[0]).toEqual([["last", answer]]);
    }
    expect([answer, await page.evaluate("window.__moved")]).toEqual([answer, []]);
    await page.close();
  }
}, 60);

scene("Send and Cancel take no press for 0.6 s after they went to another place on the screen, as when a message under the field, a notice under the list or shorter words above it put them where the field was: the draft stays, and the row says so", async (open) => {
  const words = "wait for the review", last = done("last", "Last", MIN, "Done.");
  const button_ = (page, name) => row(page, "Last").locator(".wait-reply-form").getByRole("button", { name, exact: true });
  const field = (page) => row(page, "Last").locator(".wait-reply-form input");
  /** The pointer on the last row of a list that is scrolled to its end. */
  const atFoot = async (kind, last, height = 420) => {
    const page = await open([...Array.from({ length: 9 }, (_, i) => kind(`n${i}`, `Result ${i + 1}`, HOUR - i, "The guide is ready to read.")), last], { height });
    await page.evaluate(`document.addEventListener("pointerdown", () => { window.__down = performance.now(); }, true)`);
    await page.locator(".waiting").evaluate((list) => { list.scrollTop = 1e6; });
    await row(page, "Last").hover();
    return page;
  };
  /** And a draft in its reply field. */
  const drafted = async (height) => {
    const page = await atFoot(done, last, height);
    await page.waitForTimeout(100);
    await rested(page, "Last", "Reply…");
    await page.keyboard.type(words);
    return page;
  };
  const goesOn = (page) => works(page, "last"), isBack = (page) => becomes(page, "last", last);
  const told = (page) => page.evaluate(`import("/src/store.ts").then((m) => m.reportError("The relay did not answer."))`);
  const closed = (page) => page.evaluate(`document.querySelector(".sidebar-error-close").click()`);
  const nothing = async () => {};
  /** What stands in the field, what was sent and opened, and whether the row says that the list just changed. */
  const all = async (page) => [await field(page).evaluateAll((all) => all.map((e) => e.value)), await outcome(page), (await row(page, "Last").innerText()).includes(REFUSED)];
  const kept = [[words], [[], []], true];
  // What was so before, what puts the two elsewhere, what takes that back, and when the pointer goes down after it. What goes on
  // takes no reply, so Send is off then.
  const cases = [
    ["its conversation goes on", nothing, goesOn, isBack, ["Cancel"], [0, 90, 300, 550]],
    ["its conversation is back at the turn", goesOn, isBack, goesOn, ["Send", "Cancel"], [90]],
    ["a notice comes", nothing, told, closed, ["Send", "Cancel"], [0, 90, 300, 550]],
    ["a notice goes", told, closed, told, ["Send", "Cancel"], [90]],
  ];
  for (const [what, first, moves, back, names, times] of cases) {
    let page = await drafted();
    await first(page);
    await drawn(page);
    // Where each will be, on what is there now: the field, when it goes up.
    const was = await box(field(page)), points = {};
    await moves(page);
    await drawn(page);
    for (const name of names) {
      const is = await box(button_(page, name)), top = Math.max(is.top, was.top), bottom = Math.min(is.bottom, was.bottom);
      points[name] = [(is.left + is.right) / 2, top < bottom ? (top + bottom) / 2 : (is.top + is.bottom) / 2];
      if ([goesOn, told].includes(moves)) expect([what, name, bottom - top > 4]).toEqual([what, name, true]);
    }
    const again = async (name) => {
      await back(page);
      await field(page).evaluate((e) => e.dispatchEvent(new Event("input")));
      await page.mouse.move(...points[name]);
      await settle(page);
      const under = await at(page, ...points[name]);
      expect([what, name, under.field, under.button === name]).toEqual([what, name, [goesOn, told].includes(moves), false]);
    };
    for (const name of names) for (const after of times) {
      await again(name);
      const start = await page.evaluate("performance.now()"), began = Date.now();
      await moves(page);
      await page.waitForTimeout(Math.max(0, after - (Date.now() - began)));
      await click(page);
      await page.waitForTimeout(60);
      // On a busy machine the press can come later than it was meant to.
      if (await page.evaluate("window.__down") - start < 595) expect([what, name, after, ...await all(page)]).toEqual([what, name, after, ...kept]);
    }
    // A moment later the first press counts, also of a pointer that only comes then: when they went is known by itself, not from
    // the pointer.
    for (const name of [names[0], "Cancel"]) {
      const comes = page === null;
      if (comes) {
        page = await drafted();
        await first(page);
        await away(page);
        await settle(page);
      } else await again(name);
      await moves(page);
      await page.waitForTimeout(700);
      if (comes) {
        // The part of it that is in sight: with a notice under the list the row has less room than its field and the two.
        const { left, right, top, bottom } = await box(button_(page, name)), edge = (await box(page.locator(".waiting"))).bottom;
        await page.mouse.move((left + right) / 2, (top + Math.min(bottom, edge)) / 2);
      }
      await click(page);
      await expect.poll(async () => [what, name, comes, await field(page).count(), (await outcome(page))[0]]).toEqual([what, name, comes, 0, name === "Send" ? [["last", words]] : []]);
      await page.close();
      page = null;
    }
  }
  // A tap can be over before the browser tells of the change, at its next frame; also one on an answer that a message lay over.
  // From the keyboard Send and Cancel count at once: Enter and Esc in the field, Space on Send.
  for (const [name, moves, key] of [["Send", told, "Enter"], ["Cancel", goesOn, "Escape"], ["Cancel", told, "Space"], ["Yes, go ahead", closed]]) {
    const page = key ? await drafted() : await atFoot(asks, asks("last", "Last", MIN, "Now?"));
    if (!key) {
      await button(page, "Last", name).hover();
      await becomes(page, "last", { wait_id: "w-last-2" });
      await click(page);
      await expect.poll(() => row(page, "Last").innerText()).toContain(REFUSED);
      await told(page);
      expect(await offered(page, "Last")).not.toContain(name);
    }
    await settle(page);
    await page.evaluate(`(async () => {
      const { reportError } = await import("/src/store.ts");
      const button = [...document.querySelectorAll(".wait-row:last-of-type :is(.wait-said, .wait-reply) button")].find((b) => b.textContent === ${JSON.stringify(name)});
      window.__tell = () => reportError("The relay did not answer.");
      window.__tap = () => {
        const { left, top } = button.getBoundingClientRect(), at = { bubbles: true, cancelable: true, detail: 1, clientX: left + 3, clientY: top + 3 };
        for (const kind of ["pointerdown", "pointerup"]) button.dispatchEvent(new PointerEvent(kind, at));
        button.dispatchEvent(new MouseEvent("click", at));
      };
    })()`);
    await page.evaluate(moves === told ? "window.__tell(), window.__tap()" : moves === closed ? `document.querySelector(".sidebar-error-close").click(), window.__tap()` : `window.__works("last").then(window.__tap)`);
    expect([name, ...await all(page)]).toEqual([name, key ? [words] : [], [[], []], true]);
    if (key === "Space") await button_(page, "Send").focus();
    if (key) await page.keyboard.press(key);
    if (key) await expect.poll(async () => [key, await field(page).count(), (await outcome(page))[0]]).toEqual([key, 0, key === "Escape" ? [] : [["last", words]]]);
    await page.close();
  }
  // In a list that does not scroll the words above the field get a line shorter, and the row keeps its height: the field goes up
  // in it. No other row's answer is elsewhere for that.
  for (const [name, after] of [["Cancel", 0], ["Cancel", 300], ["Cancel", 700], ["Yes, go ahead", 0]]) {
    const page = await open([asks("other", "Other", HOUR, "Now?"), last], { height: 900 });
    await page.evaluate(`document.addEventListener("pointerdown", () => { window.__down = performance.now(); }, true)`);
    await rested(page, "Last", "Reply…");
    await page.keyboard.type(words);
    await goesOn(page);
    await becomes(page, "last", { last_message: "The guide is ready to read, and all of the pictures in it are new." });
    await drawn(page);
    const input = await box(field(page));
    await page.mouse.move(...name === "Cancel" ? [(await middle(button_(page, name)))[0], input.bottom - 5] : await middle(button(page, "Other", name)));
    await settle(page);
    const start = await page.evaluate("performance.now()");
    await becomes(page, "last", { last_message: "Done." });
    await drawn(page);
    expect([name, input.top - (await box(field(page))).top > 10, (await at(page, ...name === "Cancel" ? await middle(button_(page, name)) : [0, 0])).button]).toEqual([name, true, name === "Cancel" ? name : null]);
    await page.waitForTimeout(after);
    await click(page);
    await page.waitForTimeout(60);
    if (name !== "Cancel") expect((await outcome(page))[0]).toEqual([["other", name]]);
    else if (after === 700) expect(await field(page).count()).toBe(0);
    else if (await page.evaluate("window.__down") - start < 595) expect([after, ...await all(page)]).toEqual([after, ...kept]);
    await page.close();
  }
  // There a row above them that goes while the pointer is elsewhere takes them along. A press just after that does nothing
  // either when its conversation goes on under it.
  const page = await drafted(900);
  await away(page);
  await works(page, "n1");
  await page.mouse.move(...await middle(button_(page, "Cancel")));
  await page.mouse.down();
  await goesOn(page);
  await drawn(page);
  await page.mouse.up();
  expect(["under the press", ...await all(page)]).toEqual(["under the press", ...kept]);
  await isBack(page);
  await away(page);
  const { top } = await box(button_(page, "Cancel"));
  await works(page, "n0");
  await page.waitForTimeout(700);
  expect((await box(button_(page, "Cancel"))).top).toBeLessThan(top - 20);
  await page.mouse.move(...await middle(button_(page, "Cancel")));
  await click(page);
  await expect.poll(() => field(page).count()).toBe(0);
}, 120);

const TEXTS = { Upper: "to the upper one", Lower: "to the lower one" };
/** A scrolled list whose last two rows have a draft each, opened with the pointer over the list all along. */
const twoDrafts = async (open) => {
  const page = await open([...Array.from({ length: 9 }, (_, i) => done(`n${i}`, `Result ${i + 1}`, HOUR - i, "The guide is ready to read.")), done("upper", "Upper", 2 * MIN, "Done."), done("lower", "Lower", MIN, "Done.")], { height: 420 });
  await page.evaluate(`document.addEventListener("pointerdown", () => { window.__down = performance.now(); }, true)`);
  await page.locator(".waiting").evaluate((list) => { list.scrollTop = 1e6; });
  await row(page, "Lower").hover();
  for (const title of ["Lower", "Upper"]) {
    await page.waitForTimeout(100);
    await rested(page, title, "Reply…");
    await page.keyboard.type(TEXTS[title]);
  }
  return page;
};

scene("two drafts at the foot of the list: a scroll that puts Send or Cancel of one of them where that of the other was, or the field, sends and discards nothing; a moment later the first press counts", async (open) => {
  for (const name of ["Cancel", "Send"]) for (const over of ["button", "input"]) {
    const page = await twoDrafts(open);
    // Where the list has to stand for the pointer to be on the upper one's, and the least scroll that puts the button there: that
    // of the lower one, or from its field its own.
    const found = await page.evaluate(`(() => {
      const list = document.querySelector(".waiting"), rows = ["Upper", "Lower"].map((title) => [...document.querySelectorAll(".wait-row")].find((e) => e.querySelector(".wait-task").textContent === title));
      const buttons = rows.map((row) => [...row.querySelectorAll(".wait-reply-form button")].find((b) => b.textContent === ${JSON.stringify(name)}));
      const [on, then] = ${JSON.stringify(over)} === "input" ? [rows[0].querySelector(".wait-reply-form input"), buttons[0]] : buttons, r = (e) => e.getBoundingClientRect(), box = r(list);
      let best = null;
      for (let from = list.scrollHeight - list.clientHeight; from > 0; from -= 2) {
        list.scrollTop = from;
        const x = Math.round((r(then).left + r(then).right) / 2), y = Math.round((r(on).top + r(on).bottom) / 2);
        if (r(on).bottom > box.bottom || r(on).top < box.top) continue;
        for (let by = 2; by < (best?.by ?? 200); by += 2) {
          list.scrollTop = from + by;
          if (list.scrollTop !== from + by) break;
          if (r(then).top + 3 < y && r(then).bottom - 3 > y) best = { from, by, x, y };
        }
      }
      return best;
    })()`);
    expect([name, over, found !== null]).toEqual([name, over, true]);
    const { from, by, x, y } = found, lands = over === "input" ? "upper" : "lower";
    const under = async () => { const { name, button } = await at(page, x, y); return [name, button]; };
    for (const after of [0, 60, 300, 550, 700]) {
      // As before the scroll, with nothing said, and the keyboard in the upper field.
      await page.evaluate(`(() => {
        for (const input of document.querySelectorAll(".wait-reply-form input")) input.dispatchEvent(new Event("input"));
        document.querySelector(".wait-reply-form[data-agent=upper] input").focus({ preventScroll: true });
        document.querySelector(".waiting").scrollTop = ${from};
      })()`);
      await page.mouse.move(x + 1, y);
      await page.mouse.move(x, y);
      await settle(page);
      expect([name, over, after, await under()]).toEqual([name, over, after, ["upper", over === "input" ? null : name]]);
      const start = await page.evaluate("performance.now()");
      await page.mouse.wheel(0, by);
      await expect.poll(under, { interval: 5 }).toEqual([lands, name]);
      await page.waitForTimeout(after);
      await click(page);
      await page.waitForTimeout(60);
      const title = lands === "upper" ? "Upper" : "Lower", { [title]: text, ...rest } = TEXTS;
      const all = [name, over, after, await inFields(page), await outcome(page), (await row(page, title).innerText()).includes(REFUSED)];
      if (after === 700) expect(all).toEqual([name, over, after, rest, [name === "Send" ? [[lands, text]] : [], []], false]);
      // On a busy machine the press can come later than it was meant to.
      else if (await page.evaluate("window.__down") - start < 595) expect(all).toEqual([name, over, after, TEXTS, [[], []], true]);
    }
    await page.close();
  }
}, 60);

scene("an answer that is back in the place it had left takes no press for 0.6 s; what other conversations do meanwhile takes nothing from Send", async (open) => {
  const rest = (page, name, on) => page.evaluate(`(() => { window.__state.agents.find((a) => a.name === ${JSON.stringify(name)}).rested = ${on}; return window.__push(); })()`);
  let page = await open(sample());
  const point = await middle(button(page, "Fix login redirect", "Yes, go ahead"));
  await row(page, "Fix login redirect").hover();
  await rest(page, "login", true);
  await page.mouse.move(...point);
  await settle(page);
  expect((await at(page, ...point)).name).toBe(null);
  await rest(page, "login", false);
  await drawn(page);
  expect((await at(page, ...point)).button).toBe("Yes, go ahead");
  await click(page);
  await expect.poll(() => row(page, "Fix login redirect").innerText()).toContain(REFUSED);
  expect(await outcome(page)).toEqual([[], []]);
  await page.close();
  // Others finish, or are answered elsewhere, every 150 ms: with the pointer over the list that moves nothing in it.
  page = await open([...Array.from({ length: 6 }, (_, i) => done(`n${i}`, `Result ${i + 1}`, HOUR - i, "The guide is ready to read.")), done("last", "Last", MIN, "Done."), ...Array.from({ length: 6 }, (_, i) => agent(`r${i}`, `Run ${i + 1}`, MIN, { status: "running" }))]);
  await rested(page, "Last", "Reply…");
  await page.keyboard.type("not yet");
  await page.evaluate(`void setInterval(() => {
    const n = window.__n = (window.__n ?? 0) + 1, run = window.__state.agents.find((a) => a.name === "r" + n % 6);
    Object.assign(run, run.status === "running" ? { status: "needs_reply", wait_id: "w" + n, wait_kind: "turn_done", turn_done: true, waiting_for: "Said " + n, last_message: "Said " + n } : { status: "running", wait_id: null, wait_kind: null });
    if (n % 3) return window.__push();
    return window.__works("n" + Math.min(n / 3, 5));
  }, 150)`);
  await button(page, "Last", "Send").hover();
  await page.waitForTimeout(700);
  await click(page);
  await expect.poll(async () => (await outcome(page))[0]).toEqual([["last", "not yet"]]);
});

scene("down the list each press on the next answer counts at once, and on Continue once that has been there for 0.6 s, though the row before it goes meanwhile, or is still there and is read out to a screen reader alone", async (open) => {
  const ask = { id: "ask-1", question: "Which channel should the build go to?", options: ["Stable", "Beta", "Nightly", "None"] };
  const page = await open([asks("a", "Alpha", 9 * MIN, "Ship it?"), asks("b", "Bravo", 8 * MIN, "Built both.", { ask }), asks("c", "Charlie", 7 * MIN, "Later?"),
    ...["Delta", "Echo", "Foxtrot"].map((title, i) => done(title[0].toLowerCase(), title, (6 - i) * MIN, "Done."))]);
  await watchPlaces(page);
  // When each row went, and when the pointer went down.
  await page.evaluate(`{
    window.__went = new Map();
    window.__downs = [];
    new MutationObserver((all) => { for (const { target } of all) if (target.matches(".wait-row.gone") && !window.__went.has(target)) window.__went.set(target, performance.now()); }).observe(document.querySelector(".waiting"), { subtree: true, attributeFilter: ["class"] });
    document.addEventListener("pointerdown", () => window.__downs.push(performance.now()), true);
  }`);
  const answers = [["Alpha", "Yes, go ahead"], ["Bravo", "None"], ["Charlie", "Yes, go ahead"], ["Delta", "Continue"], ["Echo", "Continue"], ["Foxtrot", "Continue"]];
  await button(page, ...answers[0]).hover();
  await settle(page);
  for (const [i, [title, name]] of answers.entries()) {
    if (i) await expect.poll(() => listed(page), { interval: 20 }).not.toContain(answers[i - 1][0]);
    const point = await middle(button(page, title, name));
    await page.mouse.move(...point);
    await reaches(page, point, name);
    await click(page);
  }
  await expect.poll(async () => (await outcome(page))[0].sort()).toEqual([["a", "Yes, go ahead"], ["b", "None"], ["c", "Yes, go ahead"], ["d", "Continue"], ["e", "Continue"], ["f", "Continue"]]);
  expect((await outcome(page))[1]).toEqual([]);
  // The mark on the option that was chosen gave its row no other line, and the presses came as soon as they are meant to.
  expect([await page.evaluate("window.__moved"), await page.evaluate("window.__grew < 0")]).toEqual([[], true]);
  expect(await page.evaluate("Math.min(...[...window.__went.values()].map((went, i) => (window.__downs[i + 1] ?? Infinity) - went))")).toBeLessThan(600);
  await page.close();
  // The window hears of it two seconds later, and the first of them had been refused, and said so.
  const slow = await open([asks("a", "Alpha", 9 * MIN, "Ship it?"), asks("b", "Bravo", 8 * MIN, "Built both.", { ask }), asks("c", "Charlie", 7 * MIN, "Later?"), asks("d", "Delta", 6 * MIN, "Now?")], { slow: 2000, outcome: "written" });
  await button(slow, "Alpha", "Yes, go ahead").hover();
  await becomes(slow, "a", { wait_id: "w-a-2" });
  await click(slow);
  await expect.poll(() => row(slow, "Alpha").innerText()).toContain(REFUSED);
  await settle(slow);
  await watchPlaces(slow);
  const before = await places(slow);
  for (const [title, name] of [["Alpha", "Yes, go ahead"], ["Bravo", "Beta"], ["Charlie", "Yes, go ahead"]]) {
    await button(slow, title, name).hover();
    await click(slow);
    // The option has its mark before its name by now.
    expect([title, await row(slow, title).getByRole("button", { name }).isDisabled()]).toEqual([title, true]);
  }
  expect([(await outcome(slow))[0].sort(), await listed(slow)]).toEqual([[["a", "Yes, go ahead"], ["b", "Beta"], ["c", "Yes, go ahead"]], ["Needs you", "Alpha", "Bravo", "Charlie", "Delta"]]);
  // What became of it is there to be read out, in no more than a pixel, and no row has another height or place for it.
  const words = await slow.locator('.wait-said [role="status"] .quiet').evaluateAll((all) => all.map((e) => [e.closest(".wait-row").querySelector(".wait-task").textContent, e.textContent, e.offsetWidth * e.offsetHeight]));
  expect(words).toEqual([["Alpha", expect.stringMatching(/Submi/), 1], ["Bravo", expect.stringMatching(/Submi/), 1], ["Charlie", expect.stringMatching(/Submi/), 1]]);
  expect([await places(slow), await slow.evaluate("window.__moved")]).toEqual([before, []]);
});

scene("a double click on an option, on Send or Cancel or on a time does what its first click does, and nothing to the row below; one on a row's words opens it and sends nothing", async (open) => {
  const question = "Which channel should the build go to?";
  const four = { id: "ask-1", question, options: ["Ship it on Friday", "Wait until Monday morning", "Both, but not before the review", "Ask the team first"] };
  const nexts = { answers: asks("second", "Release build", 5 * MIN, "Push to production?"), options: asks("second", "Release build", 5 * MIN, question, { ask: { id: "ask-2", question, options: ["Stable", "Beta"] } }) };
  const twice = async (page) => { await click(page); await page.waitForTimeout(250); await page.mouse.down({ clickCount: 2 }); await page.mouse.up({ clickCount: 2 }); await page.waitForTimeout(300); };
  // The row under the pointer comes to ask with four options: one of them where the next row's own answer was.
  for (const [name, next] of Object.entries(nexts)) {
    const page = await open([asks("first", "Pricing page", 9 * MIN, "Ship it?"), next, done("third", "Docs", 3 * MIN, "The guide is ready.")]);
    await watchPlaces(page);
    await row(page, "Pricing page").hover();
    await page.waitForTimeout(300);
    const was = await box(row(page, "Release build").locator(".wait-reply button:visible, .ask-option").first());
    await becomes(page, "first", { wait_id: "w-first-2", waiting_for: question, ask: four });
    await drawn(page);
    const options = await Promise.all(four.options.map(async (text) => [text, await box(button(page, "Pricing page", text))]));
    const [chosen, there] = options.find(([, r]) => r.top < was.bottom - 4 && r.bottom > was.top + 4);
    await page.mouse.move(was.left + 20, (Math.max(there.top, was.top) + Math.min(there.bottom, was.bottom)) / 2);
    await settle(page);
    await twice(page);
    expect([name, await outcome(page), await page.evaluate("window.__moved")]).toEqual([name, [[["first", chosen]], []], []]);
    await page.close();
  }
  for (const [what, opener, sent] of [["Send", "Reply…", [["first", "not yet"]]], ["Cancel", "Reply…", []], ["In an hour", "Not now", [["first", "put off"]]]]) {
    const page = await open([done("first", "Pricing page", 9 * MIN, "Done."), ...["Release build", "Docs", "Refunds", "Orders", "Search"].map((title, i) => done(`n${i}`, title, (5 - i) * MIN, "Done."))]);
    await settle(page);
    await rested(page, "Pricing page", opener);
    if (opener === "Reply…") await page.keyboard.type("not yet");
    await row(page, "Pricing page").getByRole(what === "In an hour" ? "menuitem" : "button", { name: what, exact: true }).hover();
    await settle(page);
    await twice(page);
    expect([what, await outcome(page)]).toEqual([what, [sent, []]]);
    await page.close();
  }
  // Its buttons are out by the second click, and it is still there: a question stays, and a finished row does as long as its
  // conversation does not count as read, as with the window not in front.
  const page = await open([asks("first", "Pricing page", 9 * MIN, "Ship it?"), done("guide", "Docs guide", 5 * MIN, "The guide is ready to read.")], { storage: { "shifu.hideReadQuestions": "0" } });
  const again = async (clickCount) => { await page.mouse.down({ clickCount }); await page.mouse.up({ clickCount }); await page.waitForTimeout(100); };
  const window_ = (event) => page.evaluate(`window.dispatchEvent(new Event("${event}"))`);
  // On Reply… it opens the field, and not the conversation too.
  await rested(page, "Docs guide", "Reply…");
  await again(2);
  expect([await page.locator(".wait-reply-form").count(), await outcome(page)]).toEqual([1, [[], []]]);
  await settle(page);
  await button(page, "Docs guide", "Cancel").click();
  await away(page);
  for (const [title, name] of [["Pricing page", "Not now"], ["Docs guide", "Continue"]]) {
    if (name === "Continue") await window_("blur");
    const point = await middle(button(page, title, name));
    await page.mouse.move(...point);
    await page.waitForTimeout(400);
    await click(page);
    await reaches(page, point, name);
    await again(2);
    await again(3);
    expect([title, await page.locator(".wait-snooze-menu:visible").count()]).toEqual([title, 0]);
  }
  expect(await outcome(page)).toEqual([[], ["t-first", "t-guide"]]);
  // Refused as its row had changed, a press on the same button is made again: that one counts, 0.6 s after what the row says has
  // pushed the rows below it down.
  await window_("focus");
  await button(page, "Pricing page", "Yes, go ahead").hover();
  await becomes(page, "first", { wait_id: "w-first-2" });
  await drawn(page);
  await page.waitForTimeout(250);
  await click(page);
  await expect.poll(() => row(page, "Pricing page").innerText()).toContain(REFUSED);
  await settle(page);
  await again(2);
  await expect.poll(async () => (await outcome(page))[0]).toEqual([["first", "Yes, go ahead"]]);
  // So does the second of two on a window that was behind: the first only brought it to the front.
  await becomes(page, "first", asks("first", "Pricing page", 0, "And now?", { wait_id: "w-first-3" }));
  await away(page);
  await window_("blur");
  await window_("focus");
  await button(page, "Pricing page", "Yes, go ahead").hover();
  await settle(page);
  await again(2);
  await expect.poll(async () => (await outcome(page))[0]).toEqual([["first", "Yes, go ahead"], ["first", "Yes, go ahead"]]);
}, 60);

scene("a press on its way to what a row showed a moment ago does nothing to what it shows now, and Mark all read leaves a result that came into another row's place", async (open) => {
  const ask = { id: "ask-1", question: "Publish the build?", options: ["Not yet", "Beta", "Stable"] };
  const page = await open([asks("release", "Release 0.5", HOUR, "Shall I publish it?", { ask }), asks("login", "Fix login redirect", 12 * MIN, "SameSite=Lax or Strict?"),
    done("images", "Speed up images", HOUR, "Pages are 38% lighter."), done("notes", "Notes", 9 * MIN, "Done.")],
  { storage: { "shifu.showSignoffs": "1" }, signoffs: [{ task_id: "t-notes", task: "Notes", at: 1, by: "notes", checked: "Ran it" }] });
  await watchPlaces(page);
  // The question is taken back: the answers to its turn's own last line stand where its options were.
  const point = await middle(button(page, "Release 0.5", "Not yet"));
  await page.mouse.move(...point);
  await settle(page);
  await becomes(page, "release", { ask: null });
  await page.waitForTimeout(80);
  expect((await at(page, ...point)).button).toBe("Yes, go ahead");
  await click(page);
  await expect.poll(() => row(page, "Release 0.5").innerText()).toContain("The list just changed. Nothing was sent.");
  expect(await calls(page, "reply_to_wait")).toEqual([]);
  // Looked at, it is answered.
  await settle(page);
  await click(page);
  await expect.poll(() => calls(page, "reply_to_wait")).toMatchObject([{ name: "release", text: "Yes, go ahead" }]);
  // Under "Needs you" one goes on by itself, and ends another turn there.
  await readAll(page).hover();
  await settle(page);
  await becomes(page, "login", { wait_id: "w-login-2", wait_kind: "turn_done", waiting_for: "Lax it is.", last_message: "Lax it is.", status_since: ago(0) });
  await settle(page);
  await click(page);
  await expect.poll(() => number(page)).toBe("1");
  // No row is left under "Finished", so there is nothing to mark.
  expect([(await listed(page)).slice(0, 2), await readAll(page).isVisible()]).toEqual([["Needs you", "Fix login redirect"], false]);
  await away(page);
  expect([(await listed(page)).slice(0, 2), await readAll(page).isVisible(), await page.evaluate("window.__moved")]).toEqual([["Finished", "Fix login redirect"], true, []]);
});

scene("Update and Restart first names the replies typed in the rows and not sent, and installs nothing; once they are gone it goes on (#598)", async (open) => {
  const ask = { id: "ask-1", question: "Which channel should the build go to?", options: ["Stable", "Beta"] };
  const page = await open([asks("release", "Release 0.5", HOUR, "Built both.", { ask }), ...sample()], { update: { status: "available", current: "1.0", version: "1.1" } });
  await button(page, "Fix login redirect", "No…").hover();
  await settle(page);
  await click(page);
  const fields = [row(page, "Release 0.5").locator(".ask-other input"), row(page, "Fix login redirect").locator(".wait-reply-form input")];
  for (const field of fields) await field.fill("wait for CI");
  await page.locator(".update-button").click();
  const go = page.locator(".update-actions button");
  // The button stays where it is: a double click asks, and does not answer what it asks.
  await go.dblclick();
  const said = await page.locator(".update-status").textContent();
  for (const title of ["Release 0.5", "Fix login redirect"]) expect(said).toContain(title);
  await shot(page, "update-drafts");
  expect(await calls(page, "update_install")).toEqual([]);
  for (const field of fields) expect(await field.inputValue()).toBe("wait for CI");
  // Another question takes the field: the words are in a notice alone, which the restart would drop as well.
  await fields[1].fill("");
  await becomes(page, "release", { ask: { ...ask, id: "ask-2", question: "Tag it now?" } });
  const notice = page.locator(".sidebar-error", { hasText: "wait for CI" });
  await notice.waitFor();
  await go.click();
  expect(await page.locator(".update-status").textContent()).toContain("or saved yet: the reply quoted in a sidebar notice.");
  expect(await calls(page, "update_install")).toEqual([]);
  await page.locator(".update-collapse").click();
  await notice.locator(".sidebar-error-close").click();
  // A field that holds only what "No…" put in it holds nothing typed.
  await fields[1].fill("No, ");
  await page.locator(".update-button").click();
  await go.click();
  await expect.poll(() => calls(page, "update_install")).toHaveLength(1);
});

/** What is written down of what was typed (keptdrafts.ts). */
const entries = (page) => page.evaluate("Object.fromEntries(Object.entries(localStorage).filter(([key]) => key.startsWith('shifu.unsentDrafts:')).sort())");
const kept = async (page) => Object.values(await entries(page));
/** What is stored at every change of the page: a text that comes back is there with it, not a look later. */
const watch = (page) => page.evaluate(`(() => {
  window.__stored = [];
  new MutationObserver(() => window.__stored.push({ sending: [...document.querySelectorAll(":is(.wait-reply-form, .ask-other) input:disabled")].some((field) => field.value), notices: document.querySelectorAll(".sidebar-error > span").length,
    words: document.querySelectorAll(".sidebar-error > span").length > 0 || !!document.querySelector(".waiting form input:enabled:not(:placeholder-shown)")?.value,
    texts: Object.keys(localStorage).filter((key) => key.startsWith("shifu.unsentDrafts:")).map((key) => localStorage[key]).join() })).observe(document.body, { subtree: true, childList: true, attributes: true });
})()`);
const stored = (page) => page.evaluate("window.__stored");
/** What the storage held at each change while the text was on its way: Shifu may close before its answer is heard. */
const underWay = async (page) => [...new Set((await stored(page)).filter((then) => then.sending).map((then) => then.texts))];
const onItsWay = (label, text) => `Still on its way when Shifu closed, and may not have been sent (${label}): ${text}`;

scene("what was typed and not sent is in a notice after a restart, until the person closes it; what was sent or erased is not (#600)", async (open) => {
  const said = async (page) => (await kept(page)).join();
  const notices = (page) => page.locator(".sidebar-error > span").allTextContents();
  const restart = async (page) => {
    const storage = await entries(page);
    await page.close();
    return open(sample(), { storage });
  };
  const type = async (page, title, text) => {
    await button(page, title, "No…").hover();
    await settle(page);
    await click(page);
    await row(page, title).locator(".wait-reply-form input").fill(text);
  };
  let page = await open(sample());
  await type(page, "Fix login redirect", "No, wait for CI");
  await type(page, "Push notifications", "No, only errors");
  await expect.poll(() => said(page)).toContain("wait for CI");
  await expect.poll(() => said(page)).toContain("only errors");
  // Sent: it is not told as unsent.
  await row(page, "Push notifications").locator(".wait-reply-form input").press("Enter");
  await expect.poll(() => said(page)).not.toContain("only errors");
  const told = "Not sent or saved (Fix login redirect): No, wait for CI";
  for (let i = 0; i < 2; i++) {
    page = await restart(page);
    // The second time it is the notice that was open, as it was.
    await expect.poll(() => notices(page)).toEqual([told]);
    await page.waitForTimeout(700);
    expect(await kept(page)).toEqual([told]);
    expect(await calls(page, "reply_to_wait")).toEqual([]);
  }
  // No answer, refused, or cancelled later, with nothing else typed: it is a draft again, or in a notice, and written down again.
  for (const [error, text] of [["no answer", "No, only failures"], ["stale_wait", "No, only errors"]]) {
    await page.locator(".sidebar-error-close").click();
    await expect.poll(() => kept(page)).toEqual([]);
    await page.evaluate(`void (window.__state.replyError = ${JSON.stringify(error)})`);
    await type(page, "Push notifications", text);
    await watch(page);
    await row(page, "Push notifications").locator(".wait-reply-form input").press("Enter");
    await expect.poll(() => calls(page, "reply_to_wait")).toHaveLength(1);
    await expect.poll(async () => (await stored(page)).at(-1)?.sending).toBe(false);
    const at = await stored(page);
    expect(await underWay(page)).toEqual([onItsWay("Push notifications", text)]);
    expect([error, at[at.findLastIndex((then) => then.sending) + 1].texts]).toEqual([error, `Not sent or saved (Push notifications): ${text}`]);
    page = await restart(page);
    await expect.poll(() => notices(page)).toEqual([`Not sent or saved (Push notifications): ${text}`]);
  }
  await page.evaluate("void (window.__state.outcome = 'written')");
  await type(page, "Fix login redirect", "No, use Lax");
  await page.locator(".sidebar-error-close").click();
  await watch(page);
  await row(page, "Fix login redirect").locator(".wait-reply-form input").press("Enter");
  await expect.poll(() => kept(page)).toEqual([]);
  await page.evaluate("void (window.__state.outcome = 'cancelled')");
  // From when it was sent and nothing was stored: the first change that brings a notice.
  const cancelled = async () => { const at = await stored(page); return at.slice(at.findIndex((then) => !then.texts)).find((then) => then.notices); };
  await expect.poll(async () => !!await cancelled(), { timeout: 8000 }).toBe(true);
  expect((await cancelled()).texts).toContain("use Lax");
  page = await restart(page);
  await expect.poll(async () => (await notices(page)).join()).toContain("use Lax");
  await type(page, "Fix login redirect", "x");
  await expect.poll(async () => (await kept(page)).length).toBe(2);
  await row(page, "Fix login redirect").locator(".wait-reply-form input").press("Escape");
  await page.locator(".sidebar-error-close").click();
  await expect.poll(() => kept(page)).toEqual([]);
});

scene("a typed answer that is refused or cancelled is written down with that (#600)", async (open) => {
  const question = "Which channel should the build go to?";
  for (const [error, outcome] of [["no answer"], ["stale_wait"], [null, "cancelled"]]) {
    const page = await open([asks("release", "Release build", 5 * MIN, question, { ask: { id: "ask-1", question, options: ["Stable", "Beta"] } })]);
    await page.evaluate(`void Object.assign(window.__state, ${JSON.stringify({ replyError: error, outcome: outcome && "written", slow: 1e6 })})`);
    await row(page, "Release build").locator(".wait-reply button:visible, .ask-reply button:visible, button.ask-other:visible").last().focus();
    const field = row(page, "Release build").getByRole("textbox", { name: "Other answer" });
    if (!await field.isVisible()) await page.keyboard.press("Enter");
    await field.fill("Neither, wait");
    await expect.poll(() => kept(page)).toEqual(["Not sent or saved (Release build): Neither, wait"]);
    await watch(page);
    await field.press("Enter");
    await expect.poll(() => calls(page, "answer_ask")).toHaveLength(1);
    await expect.poll(() => underWay(page)).toEqual([onItsWay("Release build", "Neither, wait")]);
    // Taken: it is in the queue, and nothing of it is left here.
    if (outcome) await expect.poll(() => kept(page)).toEqual([]);
    if (outcome) await page.evaluate(`void (window.__state.outcome = ${JSON.stringify(outcome)})`);
    // The first change after which the page has the words again: in the field, or in a notice.
    const back = async () => { const at = await stored(page); return at.slice(at.findLastIndex((then) => then.sending) + 1).find((then) => then.words); };
    await expect.poll(async () => !!await back(), { timeout: 8000 }).toBe(true);
    const { texts } = await back();
    expect([error, texts, texts.includes("on its way")]).toEqual([error, expect.stringContaining("Neither, wait"), false]);
    await page.close();
  }
});

scene("a long goal in a notice keeps its lines and hides no other notice, nor an error that comes later", async (open) => {
  const reply = "Not sent or saved (Fix login redirect): No, wait for CI", goal = ["# Goal", ...Array.from({ length: 40 }, (_, i) => `- [ ] step ${i + 1}`)].join("\n");
  const page = await open(sample(), { storage: Object.fromEntries([goal, reply, `${reply} as well`, `${reply}, then tag it`].map((text, i) => [`shifu.unsentDrafts:${i}`, text])) });
  const notice = (i) => page.locator(".sidebar-errors .sidebar-error").nth(i);
  await notice(3).waitFor();
  await shot(page, "kept-notices");
  const inView = (i) => notice(i).evaluate((e) => {
    const { top, bottom } = e.getBoundingClientRect(), list = e.parentElement.getBoundingClientRect();
    return top >= list.top && bottom <= list.bottom + 1 && e.scrollHeight - e.clientHeight <= 0;
  });
  expect(await inView(1)).toBe(true);
  // As it is copied, and closed from its end.
  expect(await notice(0).locator("span").evaluate((e) => { getSelection().selectAllChildren(e); return getSelection().toString(); })).toBe(goal);
  await notice(0).evaluate((e) => { e.scrollTop = e.scrollHeight; });
  const close = notice(0).locator(".sidebar-error-close");
  expect(await close.evaluate((e) => { const { left, top } = e.getBoundingClientRect(); return document.elementFromPoint(left + 3, top + 3) === e; })).toBe(true);
  await page.evaluate(`import("/src/store.ts").then((store) => store.reportError("The conversation could not be opened."))`);
  await notice(4).waitFor();
  expect(await inView(4)).toBe(true);
});

scene("what became of an answer is told also once its row has gone from under the pointer", async (open) => {
  const ask = { id: "ask-1", question: "Which channel should the build go to?", options: ["Stable", "Beta"] };
  const page = await open([asks("release", "Release 0.5", HOUR, "Built both.", { ask }), ...sample()], { outcome: "written" });
  for (const [title, answer] of [["Fix login redirect", "Yes, go ahead"], ["Release 0.5", "Beta"]]) {
    await button(page, title, answer).hover();
    await settle(page);
    await click(page);
    await expect.poll(() => listed(page)).not.toContain(title);
  }
  await page.evaluate("void (window.__state.outcome = 'unknown')");
  const told = () => page.locator(".sidebar-error").allInnerTexts().then((all) => all.join(" "));
  // It is asked about every two seconds.
  await expect.poll(told, { timeout: 5000 }).toContain("Delivery of your reply to “login” is unconfirmed.");
  await expect.poll(told, { timeout: 5000 }).toContain("Delivery of your answer to “release” is unconfirmed.");
});

scene("a question that comes while No… is being answered, and times that do not fit the window, can be pressed and seen", async (open) => {
  const ask = { id: "ask-1", question: "Which channel should the build go to?", options: ["Stable", "Beta", "Both, but not before Monday"] };
  const page = await open(sample());
  await button(page, "Push notifications", "No…").hover();
  await settle(page);
  await click(page);
  await page.keyboard.type("only for the first");
  await becomes(page, "push", { ask });
  await away(page);
  await expect.poll(() => offered(page, "Push notifications")).toEqual([...ask.options, "Send", "Open", "Not now", "Send", "Cancel"]);
  expect(await faults(page)).toEqual([]);
  await shot(page, "asked-over-draft");
  await page.close();
  // Given up with the pointer still there, it leaves the options alone, and no row moves, not for a frame either.
  const over = await open(sample());
  await settle(over);
  await rested(over, "Push notifications", "No…");
  await over.keyboard.type("only for the first");
  await becomes(over, "push", { ask });
  // Cancel went down for the options.
  await settle(over);
  await watchPlaces(over);
  await rested(over, "Push notifications", "Cancel");
  await over.waitForTimeout(200);
  expect([await offered(over, "Push notifications"), await over.evaluate("window.__moved"), await over.evaluate("window.__grew < 0")]).toEqual([[...ask.options, "Send", "Open", "Not now"], [], true]);
  await over.close();
  // Its times scroll in a very low window. A press on its way as they do so is for the one that was there.
  const low = await open(["Older", "Before", "Notes", "After", "Newer"].map((title, i) => done(title.toLowerCase(), title, HOUR - i, "Done.")), { side: 180, text: 150, height: 320 });
  await row(low, "Notes").hover();
  await settle(low);
  await rested(low, "Notes", "Not now");
  await settle(low);
  const menu = row(low, "Notes").locator(".wait-snooze-menu");
  await shot(low, "times-scroll");
  expect(await menu.evaluate((e) => e.scrollHeight > e.clientHeight + 5)).toBe(true);
  await menu.locator("button").first().hover();
  await low.mouse.wheel(0, 200);
  await expect.poll(() => menu.evaluate((e) => e.scrollTop)).toBeGreaterThan(5);
  await low.waitForTimeout(80);
  await click(low);
  await expect.poll(() => row(low, "Notes").innerText()).toContain("The list just changed. Nothing was sent.");
  expect([await calls(low, "snooze_wait"), await calls(low, "rest_wait")]).toEqual([[], []]);
  // At the end of the list there is room for all of the last row's reply field, under its title.
  await low.locator(".waiting").evaluate((list) => { list.scrollTop = 1e6; });
  await row(low, "Newer").hover();
  await settle(low);
  await rested(low, "Newer", "Reply…");
  await shot(low, "reply-at-the-foot");
  expect(await low.evaluate(`[...document.querySelectorAll(".wait-row:has(.wait-reply-form) .wait-task, .wait-reply-form :is(input, button)")].map((e) => {
    const { left, top, bottom } = e.getBoundingClientRect();
    return document.elementFromPoint(left + 9, (top + bottom) / 2) === e && bottom <= document.querySelector(".waiting").getBoundingClientRect().bottom;
  })`)).toEqual([true, true, true, true]);
});

scene("with the keyboard alone every button is reached in reading order, in sight, and named with its row", async (open) => {
  const page = await open(sample(), { text: 120, height: 420 });
  await atOnce(page);
  await page.locator(".side-search-input").focus();
  const stops = [];
  for (let i = 0; i < 22; i++) {
    await pressTab(page);
    // Its name, the row a screen reader says it is in, and whether it is in sight, over everything else.
    stops.push(await page.evaluate(`(() => {
      const b = document.activeElement, r = b.getBoundingClientRect(), row = b.closest(".wait-row");
      return [b.textContent, row && row.getAttribute("role") + " " + row.getAttribute("aria-label").split(", ").slice(0, 2).join(", "), b.contains(document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2))];
    })()`));
  }
  const question = (title) => ["Yes, go ahead", "No…", "Not now"].map((name) => [name, `group ${title}, Needs reply`, true]);
  const finished = (title) => ["Continue", "Reply…", "Not now"].map((name) => [name, `group ${title}, Done`, true]);
  expect(stops.slice(0, 20)).toEqual([["Not now", "group Upgrade dependencies, Needs your approval", true], ...question("Push notifications"), ...question("Fix login redirect"), ["Mark all read", null, true],
    ...["Speed up images", "Invoice PDF export", "Sync queue", "Vector database"].flatMap(finished)]);
  // An answer, a reply that is given up, a time and Mark all read.
  await button(page, "Push notifications", "Yes, go ahead").focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => calls(page, "reply_to_wait")).toMatchObject([{ name: "push", waitId: "w-push", text: "Yes, go ahead" }]);
  await button(page, "Fix login redirect", "No…").focus();
  await page.keyboard.press("Enter");
  expect(await page.evaluate("document.activeElement.value")).toBe("No, ");
  await page.keyboard.press("Escape");
  expect(await focused(page)).toBe("No…");
  // On a finished row, words of one's own in a field that starts empty.
  await button(page, "Invoice PDF export", "Reply…").focus();
  await page.keyboard.press("Enter");
  expect(await page.evaluate("document.activeElement.value")).toBe("");
  await page.keyboard.type("Ship it");
  expect(await faults(page)).toEqual([]);
  await shot(page, "reply-open");
  await page.keyboard.press("Enter");
  await expect.poll(() => calls(page, "reply_to_wait")).toMatchObject([{ name: "push" }, { name: "invoice", waitId: "w-invoice", text: "Ship it" }]);
  await button(page, "Sync queue", "Not now").focus();
  await page.keyboard.press("Enter");
  await pressTab(page);
  await page.keyboard.press("Enter");
  await expect.poll(() => calls(page, "snooze_wait")).toMatchObject([{ name: "sync", waitId: "w-sync" }]);
  await expect.poll(() => listed(page)).toEqual(["Needs you", "Upgrade dependencies", "Fix login redirect", "Finished", "Speed up images", "Vector database"]);
});

scene("the bell stays readable under its number of one, two and three digits, and the number stays inside the strip", async (open) => {
  for (const [theme, text] of [["dark", 100], ["light", 120]]) {
    const page = await open([agent("n0", "Result 0", MIN, { status: "running" })], { theme, text, scale: 4, signoffs: [] });
    for (const count of [1, 12, 128]) {
      await page.evaluate(`(() => {
        const state = window.__state, now = Math.floor(Date.now() / 1000);
        state.agents = Array.from({ length: ${count} }, (_, i) => ({ name: "n" + i, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title: "Result " + i, status: "needs_reply", status_since: now - i,
          last_message: "Done.", waiting_for: "Done.", exited: false, session_id: "s" + i, pane_id: "%n" + i, wait_id: "w" + i, wait_kind: "turn_done", turn_done: true }));
        state.file.tasks = state.agents.map((a, i) => ({ id: "t-" + a.name, project: "/w/app", name: a.title, auto_name: true, created_at: i, agents: [a.name] }));
        window.__emit("tasks-changed", null);
        return window.__push();
      })()`);
      await expect.poll(() => number(page)).toBe(String(count));
      await shot(page, `bell-${count}-${theme}`, { clip: { x: 0, y: 40, width: 60, height: 90 } });
      const [on, bell, strip] = [await box(page.locator(".bell-count")), await box(page.locator(".waiting-bell svg")), await box(page.locator(".tool-rail"))];
      expect([count, on.left >= strip.left && on.right <= strip.right && on.top >= strip.top]).toEqual([count, true]);
      // How much of the bell it lies over.
      const [across, down] = [Math.min(on.right, bell.right) - Math.max(on.left, bell.left), Math.min(on.bottom, bell.bottom) - Math.max(on.top, bell.top)];
      expect(Math.max(across, 0) * Math.max(down, 0) / ((bell.right - bell.left) * (bell.bottom - bell.top)), `${count}, ${theme}`).toBeLessThan(0.15);
    }
    await page.close();
  }
});

// The rule: a press acts on exactly the row under it when the pointer went down, and nothing in the list moves while the
// pointer is over it. Everything the agents and the person can do, in an order nobody chose, also between a pointer that
// goes down and comes up. These two seeds notice when a row may get smaller, or keeps its height when it asks something
// longer, and when Send of another draft counts that a scroll has just put under the pointer.
for (const seed of process.env.WAITING_SEED ? process.env.WAITING_SEED.split(",").map(Number) : [2, 602]) {
  scene(`a random walk (seed ${seed}): a press acts on the row it went down on, and nothing moves under the pointer`, async (open) => {
    const next = random(seed);
    const pick = (all) => all[Math.floor(next() * all.length)];
    const names = TITLES.map((_, i) => `a${i}`);
    let waits = 0;
    const said = () => pick(SAID);
    const waiting = {
      finished: (over) => { const words = said(); return { status: "needs_reply", wait_id: `n-${++waits}`, wait_kind: "turn_done", turn_done: true, waiting_for: words, last_message: words, ask: null, snoozed_until: null, rested: false, exited: false, status_since: ago(Math.floor(next() * 900)), ...over }; },
      question: () => waiting.finished({ wait_kind: "turn_question", waiting_for: pick(["Which one?", "Should the session cookie use SameSite=Lax or Strict?", "要不要现在就合并？"]) }),
      interrupted: () => waiting.finished({ turn_done: false }),
      ask: () => waiting.finished({ ask: { id: `ask-${++waits}`, question: "Which channel should the build go to?", options: pick([["Stable", "Beta"], ["Stable", "Beta", "Both, but not before Monday"], []]) } }),
      approval: () => waiting.finished({ status: "needs_approval", wait_kind: "approval", turn_done: false, waiting_for: "Bash：git push origin chore/upgrade-deps --force-with-lease" }),
    };
    const kinds = Object.keys(waiting);
    // A conversation's next wait is never from before its last one: Mark all read goes by that time too.
    const since = {};
    const wait = (name, kind) => { const over = waiting[kind](); return { ...over, status_since: since[name] = Math.max(over.status_since, (since[name] ?? 0) + 1) }; };
    const page = await open(names.map((name, i) => agent(name, TITLES[i], HOUR, i < 9 ? wait(name, pick(kinds)) : { status: "running" })),
      { text: pick([100, 110, 120, 150]), side: pick([180, 248, 340]), height: pick([420, 560, 900]), theme: pick(["dark", "light"]), storage: { "shifu.showSignoffs": "1" } });
    await watchPlaces(page);
    let pointer = { x: 900, y: 300 };
    const go = async (x, y) => { pointer = { x, y }; await page.mouse.move(x, y); await drawn(page); };
    /** When the rows last moved, or a menu over them closed: a one-tap press within 600 ms of it is refused (#457). */
    let changed = Date.now();
    /** The row a press is on its way to: half of what happens meanwhile happens to it, and all that is to put its Send and
     *  Cancel elsewhere (`slides`). `nudged`: the list is scrolled a little then. */
    let aimed = null, slides = false, nudged = false;
    const who = () => (aimed && (slides || next() < 0.5) ? aimed : pick(names));
    const comes = (kind) => { const name = who(); return becomes(page, name, wait(name, kind)); };
    const events = {
      "a turn finishes": [4, () => comes("finished")],
      "a question comes": [4, () => comes("question")],
      "an ask comes": [2, () => comes("ask")],
      "an approval comes": [2, () => comes("approval")],
      "one is stopped with Esc": [1, () => comes("interrupted")],
      "one is answered elsewhere": [6, () => works(page, who())],
      "an ask is taken back": [2, () => becomes(page, who(), { ask: null })],
      "all are answered": [0.25, async () => { for (const name of names) await works(page, name); }],
      "one ends": [1, () => becomes(page, who(), { status: "exited", exited: true, wait_id: null, wait_kind: null, ask: null })],
      "one is put off from the phone": [1, () => becomes(page, who(), { snoozed_until: Math.floor(Date.now() / 1000) + 600 })],
      "a sign-off comes or goes": [1, () => page.evaluate(`(() => {
        const state = window.__state;
        state.signoffs = state.signoffs.length ? [] : [0, 1].map((i) => ({ task_id: "t-a" + i, task: "Release 0.4." + i, at: 1, by: "a1", checked: "Ran it" }));
        return window.__emit("signoffs-changed", null);
      })()`)],
      "one is let rest on the phone, or that is taken back": [1, () => page.evaluate(`(() => {
        const agent = window.__state.agents.find((a) => a.name === ${JSON.stringify(who())});
        if (agent.wait_id) agent.rested = !agent.rested;
        return window.__push();
      })()`)],
      "an error is told": [1, () => page.evaluate(`import("/src/store.ts").then((m) => m.reportError("The relay did not answer (" + Math.random() + ")"))`)],
    };
    /** The least scroll that puts Send or Cancel of another draft where the pointer is: a field sticks to the foot of the list
     *  as far as its row reaches. */
    const over = () => page.evaluate(`(() => {
      const r = (e) => e.getBoundingClientRect(), foot = r(document.querySelector(".waiting")).bottom, [x, y] = window.__point, on = document.elementFromPoint(x, y)?.closest(".wait-reply-form button");
      return on && Array.from({ length: 200 }, (_, i) => (i % 2 ? 1 : -1) * (i + 3)).find((by) => [...document.querySelectorAll(".waiting .wait-row:not(.gone) .wait-reply-form button")].some((b) => {
        const said = b.closest(".wait-said"), row = b.closest(".wait-row"), high = r(said).height;
        const off = Math.max(Math.min(r(said.previousElementSibling).bottom + high - by, foot), r(row).top + high - by) - r(said).bottom;
        return row !== on.closest(".wait-row") && r(b).left < x && r(b).right > x && r(b).top + off + 2 < y && r(b).bottom + off - 2 > y;
      })) || null;
    })()`);
    events["the list is scrolled a little"] = [3, async () => { await page.mouse.wheel(0, (nudged && next() < 0.8 && await over()) || pick([-25, 15, 25, 35])); await drawn(page); changed = Date.now(); }];
    const bag = (steps) => Object.entries(steps).flatMap(([name, [weight, step]]) => Array(Math.ceil(weight * 4)).fill([name, step]));
    const eventBag = bag(events);
    // What puts Send and Cancel elsewhere: a message under them, that one going, a notice under the list, or a scroll.
    const slideBag = eventBag.filter(([name]) => /answered elsewhere|let rest|error|a little/.test(name)), little = slideBag.filter(([name]) => /a little/.test(name));
    const walked = [];
    const why = () => `seed ${seed}, step ${walked.length}, after: ${walked.slice(-7).join("; ")}`;
    /** What the listed conversations with a row wait for. */
    const shows = () => page.evaluate(`import("/src/store.ts").then(({ getWaitingList, getActiveAgent }) => {
      const rows = new Set([...document.querySelectorAll(".waiting .wait-task")].map((e) => e.textContent));
      return getWaitingList().filter((w) => rows.has(w.agent.title)).map((w) => ({ wait: w.agent.wait_id, key: [w.agent.title, w.agent.wait_id, w.agent.ask?.id].join(" "), front: w.agent.name === getActiveAgent() }));
    })`);
    const event = async () => {
      slides = !!aimed && (await drafts())[aimed] !== undefined && next() < 0.6;
      const [name, step] = pick(nudged ? little : slides ? slideBag : eventBag);
      const before = (await shows()).map(({ key }) => key);
      await step();
      slides = false;
      await drawn(page);
      // A notice takes its room from the list, and a row can wait for something else in its place.
      const after = (await shows()).map(({ key }) => key);
      if (name === "an error is told" || after.some((key) => !before.includes(key))) changed = Date.now();
      walked.push(name);
    };
    /** The controls in sight, each at a point where a press would reach it: whole pixels, as a pointer's place is. */
    const targets = () => page.evaluate(`[...document.querySelectorAll(".waiting :is(.wait-row:not(.signoff-row), .wait-row button, .wait-row input), .wait-read-all")].flatMap((e) => {
      const list = document.querySelector(".waiting").getBoundingClientRect(), r = e.getBoundingClientRect();
      const x = Math.min(r.right, list.right) - (e.matches(".wait-row") ? r.width * 0.7 : r.width / 2), y = e.matches(".wait-row") ? r.top + 12 : (r.top + r.bottom) / 2;
      if (y < list.top || y > list.bottom || getComputedStyle(e).visibility !== "visible" || !r.width) return [];
      const kind = e.matches(".wait-row") ? "row" : e.matches("input") ? "field" : e.closest(".wait-snooze-menu") ? "time" : e.title || e.textContent;
      return [{ x: Math.floor(x), y: Math.floor(y), kind }];
    })`);
    /** What stands in the reply fields, by conversation. */
    const drafts = async () => Object.fromEntries((await page.evaluate(`[...document.querySelectorAll(".waiting .wait-reply-form input")].map((e) => [e.closest(".wait-row").querySelector(".wait-task").textContent, e.value])`))
      .map(([title, text]) => [names[TITLES.indexOf(title)], text]));
    let pressed = 0, refused = 0, cut = 0, uncovered = 0, early = 0, doubled = 0, slipped = 0, stood = 0, swapped = 0, lost = 0, both = 0;
    /** The reply fields and times that are open. */
    const fields = () => page.locator(".waiting :is(.wait-reply-form, .wait-snooze-menu):visible").count();
    /** What the rows but `name`'s offer. A press can change that by itself: it takes the cursor out of another's field, which
     *  goes then if its question has gone, and a row that changes counts as the rows moving. */
    const others = async (name) => JSON.stringify((await page.evaluate(`[...document.querySelectorAll(".waiting .wait-row:not(.signoff-row)")]
      .map((e) => [e.querySelector(".wait-task").textContent, ...[...e.querySelectorAll("button, input")].filter((b) => b.getClientRects().length).map((b) => b.textContent)])`))
      .filter(([title]) => title !== TITLES[names.indexOf(name)]));
    /** One press, on something in the list. `between`: something happens while the pointer is down, or just `before` it goes
     *  down, too late for the hand to stop. `soon`: this many ms after the pointer has come. `on`: one of these, if any is in sight. */
    const press = async (between, before_ = false, soon = undefined, on = undefined) => {
      const all = await targets();
      if (!all.length) return walked.push("(nothing to press)");
      // First which kind, so that forty rows do not hide the one button for all of them.
      const kinds = [...new Set(all.map((t) => t.kind))], reply = kinds.filter((kind) => (on ?? ["Send", "Cancel", "field"]).includes(kind));
      const kind = pick(reply.length && (on || next() < 0.7) ? reply : kinds);
      const target = pick(all.filter((t) => t.kind === kind));
      await page.evaluate(`void (window.__point = [${target.x}, ${target.y}])`);
      await go(target.x, target.y);
      await page.waitForTimeout(soon ?? (next() < 0.7 ? Math.max(pick([200, 700]), 650 - (Date.now() - changed)) : pick([0, 200])));
      const sure = Date.now() - changed >= 640;
      const before = await done_(page), had = await fields();
      const front = await page.evaluate(`import("/src/store.ts").then((m) => m.isWindowFocused())`);
      const under = await at(page, target.x, target.y), beside = await others(under.name);
      aimed = under.name;
      if (before_) {
        await event();
        await page.waitForTimeout(pick([0, 80, 250]));
      }
      // Which conversation opens is a matter of where the pointer went down; what is sent, of what the hand was on its way to.
      const down = before_ ? await at(page, target.x, target.y) : under, texts = await drafts();
      await page.mouse.down();
      if (between) await event();
      aimed = null;
      const there = await shows();
      await page.mouse.up();
      walked.push(`${between ? "that while " : before_ ? "that just before " : ""}pressing ${under.button ?? (under.field ? "the field" : under.opens ? "the row" : "nothing")} of ${under.name}`);
      await page.waitForTimeout(40);
      // A conversation takes a moment to open: waited for, so that the next press is not taken for it.
      for (let i = 0; i < 12 && (down.opens || down.button === "Open") && (await done_(page)).task_set_current.length === before.task_set_current.length; i++) await page.waitForTimeout(50);
      const after = await done_(page);
      const made = ACTIONS.flatMap((cmd) => after[cmd].slice(before[cmd].length).map((args) => ({ cmd, ...args })));
      if (process.env.WAITING_TRACE) console.log(JSON.stringify({ under, made, sure, front, between, said: await page.evaluate(`[...document.querySelectorAll('.waiting [role="status"]')].filter((e) => e.textContent).map((e) => [e.closest(".wait-row").querySelector(".wait-task").textContent, e.textContent])`) }));
      const { grew, lain, near, out, slid, sized, turned, button: hit, others: instead, got } = await page.evaluate("window.__press");
      const sent = made.filter(({ cmd }) => cmd !== "task_set_current");
      // First without a word on how that comes about: where something else than the button that got the press showed less than
      // 0.55 s before, nothing is sent, answered or put off, and no draft goes.
      const filled = (all) => Object.entries(all).filter(([, text]) => text.trim()).sort();
      if (Object.keys(texts).length > 1) both++;
      if (instead.length) {
        swapped++;
        if (/ \/ (Send|Cancel)$/.test(got)) lost++;
        expect([got, instead, sent, filled(await drafts())], why()).toEqual([got, instead, [], filled(texts)]);
      }
      // Whatever it did, it did to the row it went down on, and to the wait that row showed.
      for (const { cmd, name, id, waitId, askId } of made) {
        expect(cmd === "task_set_current" ? id : `t-${name}`, why()).toBe(`t-${(cmd === "task_set_current" ? down : under).name}`);
        if (waitId !== undefined && cmd !== "answer_ask") expect(waitId, why()).toBe(under.wait);
        if (askId !== undefined) expect(askId, why()).toBe(under.ask);
      }
      // Nor does it send anything, or put anything off, within 600 ms of rows going down as one above them grew, or when they do
      // before it ends. Nor where a reply field or a message lay as short a time ago.
      if (grew < 590 || lain < 590) expect(sent, why()).toEqual([]);
      if (lain < 590) uncovered++;
      // Nor does what has only just come out under it take the press: 0.6 s, of which it is not seen for the first 0.15.
      if (out < 350) {
        early++;
        expect([sent, await fields() > had], why()).toEqual([[], false]);
      }
      // Send and Cancel count only where they have stood for 0.6 s, or since they came: until then nothing is sent, the draft
      // stays, and the row says so. After that they count at the first press.
      const clear = !between && !under.times && !down.disabled, text = texts[down.name], calm = sure && sized > 640 && turned > 640 && front && !near;
      if (slid) {
        const now = (await drafts())[down.name], says = async () => (await page.locator(".waiting .wait-row:not(.signoff-row)", { has: page.locator(".wait-task", { hasText: TITLES[names.indexOf(down.name)] }) }).innerText()).includes(REFUSED);
        if (slid[0] < 590) {
          slipped++;
          expect([sent, now], why()).toEqual([[], between && !text.trim() ? now : text]);
          if (clear) expect(await says(), why()).toBe(true);
        } else if (clear && !before_ && slid[1] > 640 && calm) {
          stood++;
          expect([hit, now, sent.map(({ cmd, text }) => [cmd, text])], why()).toEqual([hit, undefined, hit === "Send" ? [["reply_to_wait", text.trim()]] : []]);
        }
      }
      pressed++;
      if (between || before_) cut++;
      if (!made.length) refused++;
      // And with nothing in its way it did act. (With times open, a press anywhere else closes them. A button can have come out
      // in the instant before it.)
      if (!between && !before_ && calm && !under.disabled && !under.times && hit === under.button && await others(under.name) === beside) {
        const did = made.map((m) => m.cmd);
        const { button: b } = under;
        if (["Yes, go ahead", "Continue"].includes(b)) expect(did, why()).toEqual(["reply_to_wait"]);
        else if (["Stable", "Beta", "Both, but not before Monday"].includes(b)) expect(did, why()).toEqual(["answer_ask"]);
        else if (under.time) expect(did, why()).toEqual([b === "Done, let it rest" ? "rest_wait" : "snooze_wait"]);
        else if (["No…", "Reply…"].includes(b)) expect(await page.locator(".wait-reply-form input").evaluateAll((all) => all.some((e) => e === document.activeElement)), why()).toBe(true);
        else if (under.opens) expect(await page.evaluate("window.__state.file.current"), why()).toBe(`t-${under.name}`);
        else if (!b) expect(did, why()).toEqual([]);
      }
      // Mark all read: every finished turn that was on screen when the pointer went down, and nothing else; nothing at all
      // when the button came under a pointer that was on its way to something else.
      if (down.button === "Mark all read") {
        const now = await page.evaluate(`import("/src/store.ts").then((m) => m.getWaitingList().map((w) => w.agent.wait_id))`);
        const meant = under.button === down.button ? under.finished : [];
        if (!between && !before_ && calm && !under.times) expect(now.filter((id) => meant.includes(id)), why()).toEqual([]);
        // The conversation in front of the person is read there.
        expect(there.filter((w) => !w.front && !meant.includes(w.wait) && !now.includes(w.wait)), why()).toEqual([]);
      }
      // Times that close show what they covered, and what Mark all read says takes its room from the list.
      if (under.times || under.time || [under, down].some(({ button }) => ["Not now", "Mark all read"].includes(button))) changed = Date.now();
      // Now and then it is a double click: what its second click does, it does to what the first went down on.
      if (between || before_ || next() < 0.7) return;
      const once = await done_(page), open = await fields();
      await page.waitForTimeout(pick([0, 100, 350]));
      await page.mouse.down({ clickCount: 2 });
      await page.mouse.up({ clickCount: 2 });
      await page.waitForTimeout(60);
      const twice = await done_(page), { same } = await page.evaluate("window.__press");
      walked.push("again, as a double click");
      doubled++;
      expect(ACTIONS.flatMap((cmd) => twice[cmd].slice(once[cmd].length).map(({ name, id }) => id ?? `t-${name}`)).filter((id) => !same || id !== `t-${down.name}`), why()).toEqual([]);
      if (!same) expect(await fields(), why()).toBeLessThanOrEqual(open);
      changed = Date.now();
    };
    const steps = {
      "something happens": [10, async () => { await event(); }],
      "the pointer goes to the list": [4, async () => { const all = await targets(); const t = all.length ? pick(all) : { x: 150, y: 200 }; await go(t.x, t.y); walked.push("the pointer goes to the list"); }],
      // By way of the list, as a hand does: when what was under the pointer has been taken out, as rows change with the window
      // at the back, WebKit does not tell a jump from there to the outside, and the list stays as it is.
      "the pointer leaves": [3, async () => { if (await page.evaluate("document.querySelector('.waiting').matches(':hover')")) await go(150, 200); await go(900, 300); walked.push("the pointer leaves"); }],
      "a press": [10, () => press(false)],
      "a press at a bad moment": [8, () => press(true)],
      "a press on its way when something happens": [5, () => press(false, true)],
      "the wheel": [2, async () => { await page.mouse.wheel(0, pick([-400, -90, 90, 400])); await page.waitForTimeout(450); changed = Date.now(); walked.push("the wheel"); }],
      "typing": [3, async () => {
        const row = await page.evaluate("document.activeElement?.matches('.waiting input') ? document.activeElement.closest('.wait-row').querySelector('.wait-task').textContent : null");
        if (!row) return walked.push("(no field)");
        const before = await done_(page);
        await page.keyboard.type(pick(["x", "wait for CI", "先等测试"]));
        if (next() < 0.4) await page.keyboard.press(pick(["Enter", "Escape"]));
        walked.push("typing");
        // What is typed goes to the conversation whose row it is in.
        const after = await done_(page);
        const sent = ["reply_to_wait", "answer_ask"].flatMap((cmd) => after[cmd].slice(before[cmd].length));
        expect(sent.map(({ name }) => TITLES[names.indexOf(name)]), why()).toEqual(sent.map(() => row));
      }],
      "Tab": [1.5, async () => { for (let i = Math.floor(next() * 4); i >= 0; i--) await pressTab(page, next() < 0.3); await page.waitForTimeout(450); changed = Date.now(); walked.push("Tab"); }],
      "two drafts at the foot": [4, async () => {
        // Two rows that follow each other get a draft each, the lower one first, as the pointer stays over the list with the
        // lower one at its foot, where its field then sticks. Mostly the drafts there are given up first.
        for (let open = next() < 0.8 ? await page.locator(".waiting .wait-reply-form").count() : 0; open > 0; open--) {
          await page.locator(".waiting .wait-reply-form input").first().focus();
          await page.keyboard.press("Escape");
        }
        // By way of the list: WebKit does not tell it that the pointer left, when what was under that has just been taken out.
        await go(150, 200);
        await go(900, 300);
        const opener = ".wait-reply:not([hidden], .covered) button:not([hidden])", rows = page.locator(".waiting .wait-row:not(.gone, .signoff-row)");
        const pair = () => rows.evaluateAll((all, opener) => all.findLastIndex((e, i) => i && [e, all[i - 1]].every((e) => e.querySelector(opener) && !e.querySelector(".wait-reply-form"))), opener);
        for (let tries = 0; await pair() < 0 && tries < 4; tries++) await comes(pick(["finished", "question"]));
        const low = await pair();
        if (low < 0) return walked.push("(no two rows that take a reply)");
        await go(150, 200);
        await page.mouse.wheel(0, await rows.nth(low).evaluate((e) => e.getBoundingClientRect().bottom + 5 - e.parentElement.getBoundingClientRect().bottom));
        await page.waitForTimeout(450);
        for (const i of [low, low - 1]) {
          await go(...(await middle(rows.nth(i).locator(opener).last())).map(Math.floor));
          await page.waitForTimeout(700);
          await click(page);
          if (await rows.nth(i).locator(".wait-reply-form").count()) await page.keyboard.type("wait for CI");
        }
        changed = Date.now();
        walked.push("two drafts at the foot");
        // And the hand goes on to them, mostly as something happens.
        for (let i = pick([2, 3, 4]); i > 0; i--) {
          // Mostly from about where the lower field is only just whole, at the foot of the list, and its row begins where it does.
          const off = await page.evaluate(`(() => {
            const row = [...document.querySelectorAll(".waiting .wait-row:not(.gone):has(.wait-reply-form)")].at(-1), said = row?.querySelector(".wait-said").getBoundingClientRect();
            return row && row.getBoundingClientRect().top + said.height - row.parentElement.getBoundingClientRect().bottom;
          })()`);
          const far = Math.round(off) + pick([0, 5, 10, 15]);
          // A pixel or two is no scroll of a hand, and with larger text `scrollTop` does not tell it (`watchPlaces`).
          if (off && Math.abs(far) > 2 && next() < 0.9) await page.mouse.wheel(0, far);
          await drawn(page);
          changed = Date.now();
          nudged = next() < 0.7;
          await press(next() < 0.1, next() < 0.9, undefined, ["Send", "Cancel"]);
          nudged = false;
        }
      }],
      "a notice is closed": [2, async () => {
        const close = page.locator(".sidebar-error-close").first();
        if (!(await close.count())) return walked.push("(no notice)");
        await go(...(await middle(close)).map(Math.floor));
        await click(page);
        // The list can come under the pointer then. WebKit tells it so a moment later, or once the pointer moves: a hand is not
        // quite still.
        await go(pointer.x - 1, pointer.y);
        changed = Date.now();
        walked.push("a notice is closed");
        // And the hand goes on at once.
        if (next() < 0.7) await press(false, false, pick([0, 90, 300, 550]));
      }],
      "the window goes away": [1, async () => {
        await page.evaluate(`window.dispatchEvent(new Event("blur"))`);
        await event();
        await page.evaluate(`window.dispatchEvent(new Event("focus"))`);
        changed = Date.now();
        walked.push("the window comes back");
      }],
    };
    const stepBag = bag(steps);
    const reached = new Set();
    let places = "", menu = false;
    const check = async () => {
      const now = await look(page);
      // Times that are open close with their row too, whoever answered it, and show what they covered.
      if (now.places !== places || (menu && !now.menu)) changed = Date.now();
      [places, menu] = [now.places, now.menu];
      if (process.env.WAITING_TRACE && now.moved.length) console.log("moved", JSON.stringify(now), JSON.stringify(await page.evaluate("window.__log ?? []")));
      expect([now.moved, now.spilt], why()).toEqual([[], []]);
      changed = Math.max(changed, Date.now() - now.grew);
      const titles = now.waits.map(([title]) => title);
      expect([now.number, now.badge], why()).toEqual([titles.length, titles.length]);
      // Free, the list is what waits and what holds the person's text or keyboard, under its two headings, all in place.
      if (!now.over) {
        expect([now.gone, now.locked], why()).toEqual([0, false]);
        expect(now.rows.filter((title) => titles.includes(title)), why()).toEqual(titles);
        if (now.rows.length === titles.length) expect(now.order.filter((word) => !now.signoffs || titles.includes(word) || ["Needs you", "Finished"].includes(word)), why())
          .toEqual(titles.length || now.signoffs ? now.waits.flatMap(([title, group], i) => i && now.waits[i - 1][1] === group ? [title] : [group, title]) : ["Nothing is waiting for you"]);
      }
      const late = titles.filter((title) => !now.rows.includes(title)).length;
      reached.add([now.over ? "over" : now.front ? "off" : "away", late && "held back", now.gone && "places empty", now.form && "reply", now.menu && "times", now.said && "said", now.signoffs && "sign-offs", now.scrolled && "scrolled",
        !titles.length && "none"].filter(Boolean).join(" "));
      if (!now.over || (now.gone && !now.places)) changed = Date.now();
    };
    await check();
    while (walked.length < (process.env.WAITING_SEED ? 100 : 50)) {
      await pick(stepBag)[1]();
      if (process.env.WAITING_TRACE) console.log(walked.length, walked.at(-1), JSON.stringify(await page.evaluate("window.__scrolls.splice(0)")));
      await check();
    }
    console.log(`seed ${seed}: ${pressed} presses (${cut} with a change while the pointer was down or on its way, ${uncovered} where a field or a message had just lain, ${early} where a button had just come out, ${slipped} on Send or Cancel that had just gone elsewhere, ${stood} on one that had stood there, ${swapped} where something else had just shown, ${lost} of them on Send or Cancel, ${both} with two drafts or more open, ${doubled} made twice, ${refused} that did nothing or only opened something in the row), ${reached.size} states: ${[...reached].join(" | ")}`);
    if (!process.env.WAITING_SEED) expect(reached.size).toBeGreaterThanOrEqual(4);
  }, 150);
}
