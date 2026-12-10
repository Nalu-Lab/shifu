// Idle cost of the real app/src/main.ts in headless Chromium, against a fake backend (the pattern of
// app/tests/sleep-idle.test.mjs): main-thread task time, style recalcs, JS heap and DOM nodes over 20 s, read with the
// Chrome DevTools Protocol. Never starts Shifu. docs/design/performance.md, section 2.4.
//
// Needs `npm ci` in app/ and `npm ci --ignore-scripts` in web/ (playwright-core), and a Playwright Chromium
// (`npx --prefix web playwright-core install chromium`). Run from the repository root, without Shifu's environment:
//   env -u SHIFU_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID node scripts/perf/frontend-idle.mjs <running> <total> [noanim]
// e.g. `... 10 30` (10 of 30 conversations running); `noanim` turns CSS animations off to show what they cost.
import { createRequire } from "node:module";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
const root = fileURLToPath(new URL("../..", import.meta.url));
const appDir = root + "app", pwDir = root + "web";
const [runningArg = "10", totalArg = "30", animArg] = process.argv.slice(2);
const require = createRequire(appDir + "/package.json");
const { createServer } = await import(require.resolve("vite"));
const { chromium } = createRequire(pwDir + "/package.json")("playwright-core");
const running = Number(runningArg), total = Number(totalArg);
const now = Math.floor(Date.now() / 1000);
const agents = Array.from({ length: total }, (_, i) => ({
  name: `claude-${i}`, kind: i % 3 ? "claude" : "codex", cwd: `/w/p${i % 8}`, dir_name: `p${i % 8}`, branch: "main", title: `Task ${i}`,
  status: i < running ? "running" : "needs_reply", status_since: now - 60 * i, last_message: "Done, see the PR for the details.", exited: false,
  turn_done: i >= running, session_id: `s-${i}`, rev: 1,
}));
const tasks = Array.from({ length: Math.ceil(total / 3) }, (_, t) => ({ id: `t${t}`, project: `/w/p${t % 8}`, name: `Task ${t}`, auto_name: false, created_at: t, agents: agents.slice(t * 3, t * 3 + 3).map((a) => a.name) }));
const state = { agents, file: { current: "t0", tasks }, layouts: {},
  resources: { agents: agents.map((a) => ({ name: a.name, bytes: 3e8, processes: 3, cpu: 0, resumable: true })), shifu: { app: 80e6, web: 200e6, tmux: 5e6, cpu: 1 }, strays: [], host_total: 24 * 2 ** 30, host_used_percent: 70, pressure: 1, swap_used: 0, swap_total: 0, warn: false } };
const unused = "\0perf-unused-crypto";
// Vite's dependency cache goes to a folder made here and removed at the end, never into app/node_modules/.vite.
const cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), "shifu-perf-vite-"));
process.on("exit", () => fs.rmSync(cacheDir, { recursive: true, force: true }));
const server = await createServer({ root: appDir, configFile: false, cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, hmr: false },
  plugins: [{ name: "perf-unused-crypto", resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unused; },
    load(id) { if (id === unused) return "export default function init() {} export class Channel {}"; } }] });
await server.listen();
const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
await page.route("**/perf-fixture", (r) => r.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
await page.goto(server.resolvedUrls.local[0] + "perf-fixture");
const t0 = Date.now();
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
const startMs = Date.now() - t0;
if (animArg === "noanim") await page.addStyleTag({ content: "*, *::before, *::after { animation: none !important; transition: none !important; }" });
await page.waitForTimeout(3000);
const cdp = await page.context().newCDPSession(page);
await cdp.send("Performance.enable");
const m = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((x) => [x.name, x.value]));
await cdp.send("HeapProfiler.collectGarbage");
const a = await m();
const calls0 = await page.evaluate("JSON.stringify(window.__calls)");
const secs = 20;
await page.waitForTimeout(secs * 1000);
const b = await m();
const calls1 = JSON.parse(await page.evaluate("JSON.stringify(window.__calls)"));
const c0 = JSON.parse(calls0);
const per = (k) => ((b[k] - a[k]) * 1000 / secs).toFixed(1);
console.log(JSON.stringify({
  running, total, first_sidebar_ms_dev_server: startMs,
  js_heap_used_mib: +(b.JSHeapUsedSize / 2 ** 20).toFixed(1), dom_nodes: b.Nodes, documents: b.Documents, listeners: b.JSEventListeners,
  per_second_ms: { task: per("TaskDuration"), script: per("ScriptDuration"), layout: per("LayoutDuration"), style: per("RecalcStyleDuration") },
  per_second_counts: { layouts: ((b.LayoutCount - a.LayoutCount) / secs).toFixed(2), style_recalcs: ((b.RecalcStyleCount - a.RecalcStyleCount) / secs).toFixed(2) },
  invokes_in_window: Object.fromEntries(Object.entries(calls1).map(([k, v]) => [k, v - (c0[k] ?? 0)]).filter(([, v]) => v > 0)),
}));
await browser.close();
await server.close();
