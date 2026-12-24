// Run with SHIFU_TEST_CONNECTOR. Idle work in the page (docs/design/performance.md, row 3): the endless
// animations (running rings, the amber approval pulse, the header cat) are composited, so a page that only shows them
// is not restyled every frame; and the decorative ones hold still while the window is in the background. The real
// main.ts in the browser, against a small backend; style recalcs counted with the DevTools Protocol. In the background
// only the decoration stops: the approval pulse and the computer-use orb, signals, keep going (they cost no
// restyles). Also: the backend hears whether the window, and so the usage bar, is shown, and the page asks for usage
// only when it is in front (row 9).
// scripts/perf/idle-scenes.mjs measures the same scenes for longer and in WebKit too.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";
import { openBell, openProjects } from "./open-bell.mjs";

const connector = process.env.SHIFU_TEST_CONNECTOR;

async function appServer() {
  const unusedCrypto = "\0idle-animations-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "idle-animations-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const now = Math.floor(Date.now() / 1000);
/** 10 conversations running, 3 waiting for an approval, 5 done. */
const statuses = [...Array(10).fill("running"), ...Array(3).fill("needs_approval"), ...Array(5).fill("needs_reply")];
const agents = statuses.map((status, i) => ({ name: `claude-${i}`, kind: "claude", cwd: `/w/p${i % 4}`, dir_name: `p${i % 4}`, branch: "main",
  title: `Task ${i}`, status, status_since: now - 60 * i, last_message: null, exited: false, turn_done: status === "needs_reply",
  waiting_for: status === "needs_approval" ? "Bash" : undefined }));
const tasks = Array.from({ length: 6 }, (_, t) => ({ id: `t${t}`, project: `/w/p${t % 4}`, name: `Task ${t}`, auto_name: false, created_at: t,
  agents: agents.slice(t * 3, t * 3 + 3).map((a) => a.name) }));

async function start(browser, server) {
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1200, height: 800 });
  await page.route("**/idle-animations-fixture", (route) => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "idle-animations-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ agents, file: { current: "t0", tasks } })};
    const copy = (v) => JSON.parse(JSON.stringify(v));
    let seq = 0;
    const work = (cmd, args) => {
      switch (cmd) {
        case "agents_list": return { seq: ++seq, agents: copy(state.agents) };
        case "tasks_load": return copy(state.file);
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        case "pm_dir": return "/h/pm"; case "daily_dir": return "/h/daily"; case "bots_dir": return "/h/bots";
        case "roles_get": return { shown: [], present: [] };
        case "recent_dirs": return [];
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own"; case "permissions_chosen": return true;
        case "clis_detect": return { agents: [{ kind: "claude", name: "claude", path: "/bin/claude", install_url: "" }], tmux: "/bin/tmux", shell_read: true };
        case "language_get": return "en"; case "ui_chinese": return false; case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} }; case "task_goals_get": return {};
        case "computer_watch_get": return computer();
        case "search_conversations": case "bot_list": case "models_list": return [];
        // claude-0 is PTY 1, and so on.
        case "term_attach": return Number(args.name.split("-")[1]) + 1;
        case "pty_resize": window.__resized.push(args); return null;
        case "pty_write": window.__written.push(args); return null;
        default: return null;
      }
    };
    window.__resized = [];
    window.__written = [];
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    // Computer use: nobody acting until a scene calls __act, which reports one action by claude-0 (in the task on
    // screen) just now; it counts as acting for 5 seconds (computerfeed.ts, ACTIVE_MS).
    let actions = [];
    const computer = () => ({ skipped: 0, controlError: null, actions: copy(actions),
      control: { v: 1, stopped: false, stoppedAt: null, stopGeneration: 0 }, hotkey: { registered: true, error: null } });
    window.__act = async () => {
      actions = [{ v: 1, id: "act-1", at: new Date().toISOString(), conversation: "claude-0", task: "t0", app: "TextEdit",
        bundleId: "com.apple.TextEdit", windowId: 41, kind: "click", summary: "click New Document", ok: true,
        verification: null, point: null, before: null, after: null, error: null }];
      await (await import("/node_modules/@tauri-apps/api/event.js")).emit("computer", computer());
    };
    window.__hidden = [];
    window.__asked = 0;
    mockIPC(async (cmd, args) => { if (cmd === "window_hidden_set") window.__hidden.push(args.hidden); if (cmd === "limits_refresh") window.__asked++; return work(cmd, args); }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ timeout: 10000 });
  await page.locator(".projects .dot.s-needs_approval").first().waitFor({ timeout: 5000 });
  // The keyboard leaves the terminal: its blinking cursor is xterm's own, not one of Shifu's indicators.
  await page.evaluate("document.activeElement?.blur()");
  return page;
}

/** Whether `browser` tells a test how often a page was restyled: only Chromium does. */
const counts = (browser) => browser.browserType().name() === "chromium";

/** Style recalcs a second over `ms`, read with the DevTools Protocol. */
async function recalcsPerSecond(page, ms) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  const count = async () => (await cdp.send("Performance.getMetrics")).metrics.find((m) => m.name === "RecalcStyleCount").value;
  const before = await count();
  await page.waitForTimeout(ms);
  const rate = (await count() - before) * 1000 / ms;
  await cdp.detach();
  return rate;
}

/** The computer-use chip's motes canvas: how much is drawn, and a fingerprint of where, to tell that it moves. */
const motes = (page) => page.evaluate(() => {
  const c = document.querySelector(".watch-chip .watch-motes");
  if (!c || !c.width) return { ink: 0, print: 0 };
  const d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
  let ink = 0, print = 0;
  for (let i = 3; i < d.length; i += 4) { ink += d[i]; print = (print + d[i] * (i % 9973)) % 1e9; }
  return { ink, print };
});
const blur = (page) => page.evaluate("document.hasFocus = () => false; window.dispatchEvent(new FocusEvent('blur'))");
const focus = (page) => page.evaluate("delete document.hasFocus; window.dispatchEvent(new FocusEvent('focus'))");

/** The endless animations that are running, by name. */
const endless = (page) => page.evaluate(`document.getAnimations()
  .filter((a) => a.playState === "running" && a.effect?.getComputedTiming().iterations === Infinity).map((a) => a.animationName).sort()`);

it.skipIf(!connector)("endless animations do not restyle the page, and decoration holds still while the window is in the background", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server);
    await page.waitForTimeout(500);
    const running = await endless(page);
    expect(running).toContain("dot-spin");
    expect(running).toContain("dot-pulse");
    // Before: the approval pulse grew a box-shadow, ~60 restyles a second for as long as one conversation waited.
    // In each of the sidebar's views, whose rows both have the pulse.
    if (counts(browser)) for (const view of [openBell, openProjects]) {
      await view(page);
      await page.waitForTimeout(300);
      expect(await endless(page)).toContain("dot-pulse");
      expect(await recalcsPerSecond(page, 3000)).toBeLessThan(10);
    }

    // The window goes to the background, as WebKit reports it: the page loses focus and hears `blur`.
    await blur(page);
    await page.waitForTimeout(100);
    const pulses = running.filter((name) => name === "dot-pulse");
    expect(await endless(page)).toEqual(pulses);
    expect(await page.evaluate("document.documentElement.classList.contains('window-away')")).toBe(true);
    // A few a second remain from the page's own timers (the usage line turns every 4 s); a restyling animation is 60.
    if (counts(browser)) expect(await recalcsPerSecond(page, 3000)).toBeLessThan(6);

    // Back in front: they go on.
    await focus(page);
    await page.waitForTimeout(100);
    expect(await endless(page)).toEqual(running);

    // A conversation acts on the Mac: the computer-use orb breathes and gives off motes. In the background they go
    // on, a signal like the approval pulse (docs/COMPUTER-USE.md); only the decoration holds still.
    await page.evaluate("window.__act()");
    await expect.poll(() => page.locator(".watch-chip").getAttribute("data-state")).toBe("acting");
    await expect.poll(() => endless(page)).toContain("watch-breathe");
    await expect.poll(async () => (await motes(page)).ink).toBeGreaterThan(0);
    await blur(page);
    await page.waitForTimeout(100);
    const away = await endless(page);
    expect(away).toContain("watch-breathe");
    expect(away.filter((name) => name !== "watch-breathe")).toEqual(pulses);
    const before = await motes(page);
    await page.waitForTimeout(400);
    const after = await motes(page);
    expect(after.ink).toBeGreaterThan(0);
    expect(after.print).not.toBe(before.print);
  } finally {
    await browser.close();
    await server.close();
  }
}, 40000);

it.skipIf(!connector)("the backend hears whether the window is shown, and the page asks for usage only in front", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server);
    const hidden = () => page.evaluate("window.__hidden");
    const asked = () => page.evaluate("window.__asked");
    // One report, at start; the page, shown, asks for usage once.
    await expect.poll(hidden).toEqual([false]);
    await expect.poll(asked).toBeGreaterThanOrEqual(1);
    await page.waitForTimeout(200);
    const count = await asked();
    // The window is hidden (covered, minimized, another Space), as WebKit reports it, then shown again.
    const visibility = (hidden) => page.evaluate(`Object.defineProperty(document, "hidden", { configurable: true, get: () => ${hidden} });
      document.dispatchEvent(new Event("visibilitychange"))`);
    await visibility(true);
    await expect.poll(hidden).toEqual([false, true]);
    // Shown behind another app's window: the backend hears it (and asks if its numbers are old); the page does not ask.
    await page.evaluate("document.hasFocus = () => false");
    await visibility(false);
    await expect.poll(hidden).toEqual([false, true, false]);
    await page.waitForTimeout(300);
    expect(await asked()).toBe(count);
    // Shown in front: the page asks too, once (the backend lets one round answer both).
    await visibility(true);
    await page.evaluate("document.hasFocus = () => true");
    await visibility(false);
    await expect.poll(hidden).toEqual([false, true, false, true, false]);
    await expect.poll(asked).toBe(count + 1);
    await page.waitForTimeout(300);
    expect(await asked()).toBe(count + 1);
  } finally {
    await browser.close();
    await server.close();
  }
}, 40000);

/** Per terminal on the page: which conversation (by the text it was sent), whether its tab is in front, and its rows. */
const terminals = (page) => page.evaluate(`[...document.querySelectorAll(".term-host .xterm")].map((x) => ({
  shown: getComputedStyle(x).visibility === "visible", text: x.querySelector(".xterm-rows").textContent }))`);

it.skipIf(!connector)("a terminal behind another tab is not drawn, and shows its latest output when its tab is opened", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server);
    // The task on screen has three conversations, one tab each in one group: PTYs 1 to 3.
    await expect.poll(async () => (await terminals(page)).length).toBe(3);
    await page.evaluate(`(async () => {
      const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
      const sent = {};
      window.__out = (id, data) => { sent[id] = (sent[id] ?? 0) + data.length; return emit("pty-data", { id, data, seq: sent[id] }); };
      // How many rows are rebuilt in terminals behind another tab, and in the one in front.
      window.__drawn = { hidden: 0, shown: 0 };
      new MutationObserver((changes) => { for (const { target } of changes) {
        const rows = target.nodeType === 1 && target.closest(".xterm-rows");
        if (rows) window.__drawn[getComputedStyle(rows).visibility === "visible" ? "shown" : "hidden"]++;
      } }).observe(document.body, { childList: true, subtree: true });
    })()`);
    // What tmux sends for a working conversation: one line redrawn, the cursor put back.
    const tick = async (n) => {
      for (const id of [1, 2, 3]) await page.evaluate(`window.__out(${id}, "\\x1b[3;1HPTY${id} tick ${n} \\x1b[K\\x1b[6;3H")`);
      await page.waitForTimeout(40);
    };
    // xterm.js hears a frame or two later that it is hidden: count from when that has settled.
    const count = async () => { await page.waitForTimeout(300); await page.evaluate("window.__drawn = { hidden: 0, shown: 0 }"); };
    await count();
    for (let n = 1; n <= 20; n++) await tick(n);
    await page.waitForTimeout(200);
    const drawn = await page.evaluate("window.__drawn");
    expect(drawn.shown).toBeGreaterThan(10);
    // Before: as many for each of the two hidden ones as for the one in front.
    expect(drawn.hidden).toBe(0);

    // Each tab brought to the front shows the last tick, and the one it covered stops being drawn.
    for (const id of [1, 2, 3]) {
      await page.locator(".dv-tab", { hasText: `Task ${id - 1}` }).first().click();
      await expect.poll(async () => (await terminals(page)).find((t) => t.shown)?.text).toContain(`PTY${id} tick 20`);
    }
    await count();
    for (let n = 21; n <= 25; n++) await tick(n);
    await expect.poll(async () => (await terminals(page)).find((t) => t.shown)?.text).toContain("PTY3 tick 25");
    expect((await page.evaluate("window.__drawn")).hidden).toBe(0);

    // The very first frame a tab is seen in has its latest output, not what was there when it was left: PTY 1 has drawn
    // tick 20 only, and PTY 2's screen was cleared since. The look is registered last, so it runs after dockview has
    // shown the tab and just before the frame is painted. The cursor is on neither row (xterm.js redraws its row at once).
    const firstFrame = (id) => page.evaluate(`new Promise((done) => {
      const tab = [...document.querySelectorAll(".dv-tab")].find((t) => t.textContent.includes("Task ${id - 1}"));
      const own = [...document.querySelectorAll(".term-host .xterm")].find((t) => t.querySelector(".xterm-rows").textContent.includes("PTY${id}"));
      const { x, y } = tab.getBoundingClientRect(), at = { bubbles: true, button: 0, clientX: x + 9, clientY: y + 9 };
      for (const e of [new PointerEvent("pointerdown", at), new MouseEvent("mousedown", at), new PointerEvent("pointerup", at), new MouseEvent("mouseup", at), new MouseEvent("click", at)]) tab.dispatchEvent(e);
      const look = () => requestAnimationFrame(() => getComputedStyle(own).visibility === "visible" ? done(own.querySelector(".xterm-rows").textContent) : look());
      look();
    })`);
    await page.evaluate(`window.__out(2, "\\x1b[2J\\x1b[4;1HPTY2 cleared\\x1b[6;3H")`);
    await page.waitForTimeout(100);
    expect(await firstFrame(1)).toContain("PTY1 tick 25");
    // What is typed right away goes to that terminal, and to no other.
    await page.evaluate("window.__written = []");
    await page.keyboard.type("k");
    await expect.poll(() => page.evaluate("window.__written")).toEqual([{ id: 1, data: "k" }]);
    const cleared = await firstFrame(2);
    expect(cleared).toContain("PTY2 cleared");
    expect(cleared).not.toContain("tick");
    expect(await firstFrame(3)).toContain("PTY3 tick 25");

    // The window changes size while PTY 1's tab is hidden, and output meant for the new size arrives. Shown again, the
    // terminal has the columns and rows of the one that was in front, and only the new picture.
    const size = () => page.evaluate(`(() => { const x = [...document.querySelectorAll(".term-host .xterm")].find((x) => getComputedStyle(x).visibility === "visible");
      const rows = x.querySelectorAll(".xterm-rows > div"); return { rows: rows.length, width: rows[0].style.width, height: x.querySelector(".xterm-screen").style.height }; })()`);
    const was = await size();
    await page.setViewportSize({ width: 960, height: 620 });
    await expect.poll(async () => (await size()).rows).toBeLessThan(was.rows);
    const inFront = await size();
    expect(inFront.width).not.toBe(was.width);
    await page.evaluate(`window.__out(1, "\\x1b[2J\\x1b[2;1HPTY1 after the resize")`);
    await page.locator(".dv-tab", { hasText: "Task 0" }).first().click();
    await expect.poll(async () => (await terminals(page)).find((t) => t.shown)?.text).toContain("PTY1 after the resize");
    expect((await terminals(page)).find((t) => t.shown).text).not.toContain("tick");
    await expect.poll(size).toEqual(inFront);
    // tmux was told the same size for both.
    const told = await page.evaluate("Object.fromEntries(window.__resized.map((r) => [r.id, r.cols + 'x' + r.rows]))");
    expect(told[3]).toMatch(/^\d+x\d+$/);
    expect(told[1]).toBe(told[3]);
  } finally {
    await browser.close();
    await server.close();
  }
}, 60000);
