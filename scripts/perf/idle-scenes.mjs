// Idle cost of the real app/src/main.ts in a headless browser, against a fake backend (the pattern of
// app/tests/sleep-idle.test.mjs and scripts/perf/frontend-idle.mjs): style recalcs and main-thread time (Chromium,
// Chrome DevTools Protocol), and the CPU time of the browser's own processes (Chromium and WebKit, from `ps`), over
// 20 s. Never starts Shifu and opens no window. docs/design/performance.md, section 2.4, row 3.
//
// Needs `npm ci` in app/ and `npm ci --ignore-scripts` in web/ (playwright-core), and Playwright's browsers
// (`npx --prefix web playwright-core install chromium webkit`). Run from the repository root, without Shifu's
// environment:
//   env -u SHIFU_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID node scripts/perf/idle-scenes.mjs <running> <total> [flags]
// e.g. `... 10 30` (10 of 30 conversations running). Flags:
//   blurred   the window is shown but in the background, as WebKit reports it when another app is in front:
//             `document.hasFocus()` is false and `blur` reaches the focused element and the window
//   nokeys    the window has the keyboard but no terminal does (xterm's blinking cursor is off then)
//   asks=<n>  n more conversations wait for an approval (the pulsing amber dot)
//   noanim    CSS animations off, to show what they cost
//   webkit    Playwright's headless WebKit instead of Chromium (no DevTools metrics there: CPU time only)
// Process CPU counts the processes of the browser this run started (page, compositor, GPU), not the Vite server and
// not another Playwright browser already running; with a custom PLAYWRIGHT_BROWSERS_PATH it matches that path.
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
const root = fileURLToPath(new URL("../..", import.meta.url));
const appDir = root + "app", pwDir = root + "web";
const [runningArg = "10", totalArg = "30", ...flags] = process.argv.slice(2);
const require = createRequire(appDir + "/package.json");
const { createServer } = await import(require.resolve("vite"));
const pw = createRequire(pwDir + "/package.json")("playwright-core");
const engine = flags.includes("webkit") ? "webkit" : "chromium";
const asks = Number(flags.find((f) => f.startsWith("asks="))?.slice(5) ?? 0);
const running = Number(runningArg), total = Number(totalArg) + asks;
const now = Math.floor(Date.now() / 1000);
const statusOf = (i) => i < running ? "running" : i < running + asks ? "needs_approval" : "needs_reply";
const agents = Array.from({ length: total }, (_, i) => ({
  name: `claude-${i}`, kind: i % 3 ? "claude" : "codex", cwd: `/w/p${i % 8}`, dir_name: `p${i % 8}`, branch: "main", title: `Task ${i}`,
  status: statusOf(i), status_since: now - 60 * i, last_message: "Done, see the PR for the details.", exited: false,
  turn_done: statusOf(i) === "needs_reply", session_id: `s-${i}`, rev: 1, waiting_for: statusOf(i) === "needs_approval" ? "Bash" : undefined,
}));
const tasks = Array.from({ length: Math.ceil(total / 3) }, (_, t) => ({ id: `t${t}`, project: `/w/p${t % 8}`, name: `Task ${t}`, auto_name: false, created_at: t, agents: agents.slice(t * 3, t * 3 + 3).map((a) => a.name) }));
const state = { agents, file: { current: "t0", tasks }, layouts: {},
  resources: { agents: agents.map((a) => ({ name: a.name, bytes: 3e8, processes: 3, cpu: 0, resumable: true })), shifu: { app: 80e6, web: 200e6, tmux: 5e6, cpu: 1 }, strays: [], host_total: 24 * 2 ** 30, host_used_percent: 70, pressure: 1, swap_used: 0, swap_total: 0, warn: false } };
const unused = "\0perf-unused-crypto";
// Its own Vite cache, so a dev server or browser tests running from app/ at the same time are not disturbed.
const cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), "shifu-perf-vite-"));
process.on("exit", () => fs.rmSync(cacheDir, { recursive: true, force: true }));
const server = await createServer({ root: appDir, configFile: false, cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, hmr: false },
  plugins: [{ name: "perf-unused-crypto", resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unused; },
    load(id) { if (id === unused) return "export default function init() {} export class Channel {}"; } }] });
await server.listen();
/** Playwright's browser processes now, by pid, with their CPU seconds. WebKit's page and GPU processes are launchd's
 *  children, not the browser's, so they are told apart by the path of Playwright's browser build instead. */
const browsersDir = (() => {
  // Where Playwright keeps its browser builds, from the engine's own path (PLAYWRIGHT_BROWSERS_PATH may be unset, a
  // directory, or 0 for the package's own folder); the headless shell sits next to the full browser.
  const parts = pw[engine].executablePath().split(path.sep);
  const at = parts.findIndex((p) => p.startsWith(`${engine}-`) || p.startsWith(`${engine}_`));
  return at > 0 ? parts.slice(0, at).join(path.sep) + path.sep : "/ms-playwright/";
})();
const engineProcesses = () => new Map(execFileSync("ps", ["-axo", "pid=,time=,command="]).toString().split("\n")
  .map((l) => l.trim().split(/\s+/)).filter((f) => f.length > 2 && f.slice(2).join(" ").includes(browsersDir) && f.slice(2).join(" ").includes(engine))
  .map(([pid, time]) => [pid, time.split(":").map(Number).reduce((s, p) => s * 60 + p, 0)]));
// Only processes started for this run count: another Playwright browser on the machine (a shared test browser) does not.
// One of the same engine started during the 3 s before the first sample would still count (WebKit's processes are not
// the browser's descendants, so there is no tree to follow): run scenes one at a time and check `browser_processes`.
const already = new Set(engineProcesses().keys());
const browser = await pw[engine].launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
await page.route("**/perf-fixture", (r) => r.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
await page.goto(server.resolvedUrls.local[0] + "perf-fixture");
await page.evaluate(`(async () => {
  const state = ${JSON.stringify(state)};
  window.__calls = {};
  const copy = (v) => JSON.parse(JSON.stringify(v));
  let seq = 0;
  const work = (cmd, args) => {
    switch (cmd) {
      case "agents_list": return { seq: ++seq, agents: copy(state.agents) };
      case "tasks_load": return copy(state.file);
      case "layout_load": return null;
      case "resources_get": return copy(state.resources);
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
      case "search_conversations": case "bot_list": case "models_list": return [];
      default: return null;
    }
  };
  const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
  mockIPC(async (cmd, args) => { window.__calls[cmd] = (window.__calls[cmd] ?? 0) + 1; return work(cmd, args); }, { shouldMockEvents: true });
  await import("/src/main.ts");
})()`);
await page.locator(".sidebar .new-task").waitFor({ timeout: 10000 });
if (flags.includes("noanim")) await page.addStyleTag({ content: "*, *::before, *::after { animation: none !important; transition: none !important; }" });
if (flags.includes("nokeys")) await page.evaluate("document.activeElement?.blur()");
if (flags.includes("blurred")) {
  await page.evaluate(`document.hasFocus = () => false;
    document.activeElement?.dispatchEvent(new FocusEvent("blur"));
    window.dispatchEvent(new FocusEvent("blur"));`);
}
await page.waitForTimeout(3000);
let cdp = null;
if (engine === "chromium") {
  cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  await cdp.send("HeapProfiler.collectGarbage");
}
const metrics = async () => cdp ? Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((x) => [x.name, x.value])) : {};
const ours = () => new Map([...engineProcesses()].filter(([pid]) => !already.has(pid)));
const a = await metrics(), cpu0 = ours();
const secs = 20;
await page.waitForTimeout(secs * 1000);
const b = await metrics(), cpu1 = ours();
// Processes in both samples only, so one that starts or exits in between does not skew the sum; none: no figure.
const both = [...cpu1.keys()].filter((pid) => cpu0.has(pid));
// macOS's `ps` gives CPU time in hundredths of a second; Linux's procps only whole seconds, too coarse here: no figure.
const browserCpu = both.length && process.platform === "darwin" ? (both.reduce((s, pid) => s + cpu1.get(pid) - cpu0.get(pid), 0) * 1000 / secs).toFixed(1) : null;
const per = (k) => ((b[k] - a[k]) * 1000 / secs).toFixed(1);
const animations = JSON.parse(await page.evaluate(`JSON.stringify(document.getAnimations().filter((a) => a.playState === "running")
  .map((a) => (a.animationName ?? "?") + " on " + (a.effect?.target?.className?.baseVal ?? a.effect?.target?.className ?? "?") + (a.effect?.pseudoElement ?? "")))`));
const counted = {};
for (const name of animations) counted[name] = (counted[name] ?? 0) + 1;
console.log(JSON.stringify({
  engine, running, asks, total, flags,
  browser_cpu_ms_per_s: browserCpu, browser_processes: both.length,
  ...(cdp ? {
    per_second_ms: { task: per("TaskDuration"), script: per("ScriptDuration"), layout: per("LayoutDuration"), style: per("RecalcStyleDuration") },
    per_second_counts: { layouts: ((b.LayoutCount - a.LayoutCount) / secs).toFixed(2), style_recalcs: ((b.RecalcStyleCount - a.RecalcStyleCount) / secs).toFixed(2) },
  } : {}),
  running_animations: counted,
}));
await browser.close();
await server.close();
