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
    const work = (cmd) => {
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
        default: return null;
      }
    };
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
    mockIPC(async (cmd, args) => { if (cmd === "window_hidden_set") window.__hidden.push(args.hidden); if (cmd === "limits_refresh") window.__asked++; return work(cmd); }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ timeout: 10000 });
  await page.locator(".dot.s-needs_approval").first().waitFor({ timeout: 5000 });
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
    if (counts(browser)) expect(await recalcsPerSecond(page, 3000)).toBeLessThan(10);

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
