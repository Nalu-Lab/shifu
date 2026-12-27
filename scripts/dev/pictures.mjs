// The pictures of the sidebar in the README and on the website, made from the app itself: its real page
// (app/index.html and app/src/main.ts) in headless WebKit, the engine the installed app draws with, against a stand-in
// backend with made-up projects and terminals. Nothing opens on the screen, no agent runs, and nothing of the Shifu on
// this Mac is read. Run it again when the sidebar changes, look at every picture, and commit them.
// Usage: node scripts/dev/pictures.mjs [app folder] [folder to write into]
//        The app folder is this repository's app/, unless another workspace's is given. The pictures go to docs/images/
//        and site/assets/ of this repository, or of the folder given, to look at them first.
// Needs a Mac (the pictures are drawn with its fonts), npm ci in app/ and web/, Playwright's WebKit, and cwebp.
import { execFileSync } from "node:child_process";
import { accessSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const app = resolve(process.argv[2] ?? join(root, "app"));
const out = resolve(process.argv[3] ?? root);

/** The window as it opens (tauri.conf.json), with the bottom bar's 30 pixels. */
const WINDOW = { width: 1200, height: 800 };
/** Each window drawn: what its sidebar shows, how wide that is, and the files made from it ({L} is the language) with
 *  the part each keeps ([x, y, width, height]; `list` is where the sidebar's list begins). */
const WINDOWS = [
  { view: "projects", sidebar: 248, files: {
    "docs/images/shifu-workspace-{L}.png": () => [0, 0, 1200, 800],
    // Without the bottom bar.
    "site/assets/main-{L}.webp": () => [0, 0, 1200, 770],
  } },
  // The icon strip (40) and the sidebar are as wide as the picture.
  { view: "waiting", sidebar: 208, files: { "site/assets/waiting-{L}.webp": () => [0, 0, 248, 470] } },
  // Only the list.
  { view: "waiting", sidebar: 248, files: { "site/assets/waitlist-{L}.webp": (list) => [list.x, list.y, 248, 280] } },
];

/** The finished turns that nobody has looked at yet, so that they wait for you. */
const FINISHED = ["vector", "limiter", "sync", "images"];

/** The made-up work in `lang`: projects, tasks and conversations. An approval and a question wait for you, and the first
 *  `unread` of `FINISHED`; the others have been looked at. */
function demo(lang, unread) {
  const t = (en, zh) => (lang === "zh" ? zh : en);
  // 20 seconds into the minute, so that a slow start shows the same ages.
  const ago = (min) => Math.floor(Date.now() / 1000) - min * 60 - 20;
  const running = { status: "running" };
  const approval = (command) => ({ status: "needs_approval", wait_kind: "approval", waiting_for: `Bash：${command}` });
  const turn = (kind, said) => ({ status: "needs_reply", wait_kind: kind, turn_done: true, last_message: said, waiting_for: said });
  const asks = (said) => turn("turn_question", said);
  const done = (said) => turn("turn_done", said);
  const asleep = { status: "exited", exited: true, asleep: true };
  const alone = (folder, id, kind, name, min, state) => [folder, name, [id, kind, name, min, state]];
  // Folder, task, then its conversations: id, agent, title, for how many minutes, state.
  const work = [
    ["billing-service", t("Add API rate limiting", "给 API 加限流"),
      ["deps", "codex", t("Dependency upgrade", "升级依赖"), 1, approval("git push origin chore/upgrade-deps")],
      ["bench", "kimi", t("Load test", "限流压测"), 2, running],
      ["limiter", "claude", t("Sliding-window limiter", "滑动窗口限流"), 3, done(t("Past the limit, /api/* now returns 429.", "超限的请求现在返回 429。"))]],
    alone("billing-service", "login", "claude", t("Fix login redirect", "修复登录重定向"), 12,
      asks(t("Should the session cookie use SameSite=Lax or Strict?", "session cookie 要设 SameSite=Lax 还是 Strict？"))),
    alone("mobile-app", "sync", "claude", t("Offline mode", "离线模式"), 26,
      done(t("The queue survives a restart now. 41 tests pass.", "重启后队列还在，41 个测试全部通过。"))),
    alone("mobile-app", "push", "codex", t("Push notifications", "推送通知"), 190,
      done(t("Notifications arrive on both test phones.", "两台测试手机都收到了通知。"))),
    alone("website", "pricing", "claude", t("New pricing page", "新的价格页"), 5, running),
    alone("website", "images", "antigravity", t("Speed up images", "图片提速"), 75,
      done(t("Pages are 38% lighter; three images need a new crop.", "页面小了 38%，有三张图要重新裁。"))),
    alone("research", "vector", "claude", t("Vector database", "向量数据库调研"), 9,
      done(t("Start with pgvector; notes in research/vector-db.md.", "先用 pgvector，笔记在 research/vector-db.md。"))),
    alone("research", "rivals", "codex", t("Competitor notes", "竞品笔记"), 1500, asleep),
    alone("data-reports", "orders", "codex", t("October orders", "十月订单分析"), 2900, asleep),
  ];
  const agents = [], tasks = [];
  for (const [folder, name, ...conversations] of work) {
    for (const [id, kind, title, min, state] of conversations) {
      agents.push({ name: id, kind, cwd: `/w/${folder}`, dir_name: folder, branch: null, title, status_since: ago(min),
        last_message: null, exited: false, session_id: `s-${id}`, pane_id: `%${id}`, wait_id: `w-${id}`, rev: 1, ...state });
    }
    tasks.push({ id: `t${tasks.length}`, project: `/w/${folder}`, name, auto_name: false, created_at: 100 - tasks.length,
      agents: conversations.map(([id]) => id) });
  }
  const seen = Object.fromEntries(["push", ...FINISHED.slice(unread)].map((id) => [id, agents.find((a) => a.name === id).status_since]));
  return { agents, seen, tasks: { current: "t0", project_order: [...new Set(tasks.map((task) => task.project))], tasks } };
}

/** What the three terminals of the task in front show in `lang`, line by line. */
function screens(lang) {
  const t = (en, zh) => (lang === "zh" ? zh : en);
  const sgr = (code) => (text) => `\x1b[${code}m${text}\x1b[0m`;
  const [grey, orange, green, red, blue, yellow, cyan] = [245, 173, 114, 174, 111, 221, 80].map((n) => sgr(`38;5;${n}`));
  const bold = sgr("1"), added = sgr("38;2;190;235;195;48;2;22;58;32"), removed = sgr("38;2;240;190;190;48;2;72;26;30");
  return {
    limiter: [
      `${orange("✻")} ${bold("Claude Code")}  ${grey("~/code/billing-service")}`, "",
      `${grey(">")} ${t("Rate-limit /api/*: 120 req/min per key", "给 /api/* 加限流，每个 key 每分钟 120 次")}`, "",
      `${green("⏺")} ${t("First, how the middleware is wired.", "先看中间件是怎么挂的。")}`,
      `${green("⏺")} ${bold("Read")}(src/middleware/index.ts)`,
      grey("  ⎿  Read 48 lines"),
      `${green("⏺")} ${bold("Update")}(src/middleware/rateLimit.ts)`,
      `  ${removed("- const max = 600;                      ")}`,
      `  ${added("+ const limiter = new SlidingWindow({   ")}`,
      `  ${added("+   windowMs: 60_000, max: 120,         ")}`,
      `  ${added('+   key: (req) => req.get("x-api-key"), ')}`,
      `  ${added("+ });                                   ")}`,
      `${green("⏺")} ${bold("Bash")}(npm test -- rateLimit)`,
      `${grey("  ⎿")}  ${green("✓ 18 passed")} ${grey("(1.9s)")}`,
      `${green("⏺")} ${t("Past the limit, /api/* now returns 429.", "超限的请求现在返回 429。")}`,
    ],
    bench: [
      `${blue("●")} ${bold("Kimi Code")}  ${grey("~/code/billing-service")}`, "",
      `${blue(">")} ${t("Load-test the limiter at 150 req/min.", "给限流写个压测脚本，每分钟 150 次。")}`, "",
      `${green("✓")} ${bold("ReadFile")} package.json`,
      `${green("✓")} ${bold("WriteFile")} bench/rate-limit.k6.js`,
      green("    + scenarios: { burst: { rate: 150,"),
      green('    +   timeUnit: "1m", duration: "3m" } }'),
      `${yellow("⠹")} ${bold("Shell")} k6 run bench/rate-limit.k6.js`, "",
      grey(t("Burst test running: 150 req/min (38s)", "压测进行中：每分钟 150 次请求 (38s)")),
    ],
    deps: [
      `${bold(">_ OpenAI Codex")}  ${grey("~/code/billing-service")}`, "",
      `${grey("›")} ${t("Upgrade deps; push once tests pass.", "升级依赖，测试通过后推送。")}`, "",
      `${grey("•")} ${bold("Ran")} npm outdated`,
      grey("  └ 14 packages have newer versions"),
      `${grey("•")} ${bold("Edited")} package.json (${green("+14")} ${red("-14")})`,
      red('    31 -  "typescript": "^5.8.3",'),
      green('    31 +  "typescript": "^5.9.2",'),
      red('    34 -  "vitest": "^2.1.8",'),
      green('    34 +  "vitest": "^3.2.4",'),
      `${grey("•")} ${bold("Ran")} npm install`,
      grey("  └ changed 61 packages in 8s"),
      `${grey("•")} ${bold("Ran")} npm test`,
      `${grey("  └")} ${green("✓ 186 passed")} ${grey("(12.4s)")}`,
      `${grey("•")} ${bold("Ran")} git commit -m "chore: upgrade deps"`,
      grey("  └ [chore/upgrade-deps 3f9c2a1] 2 files"), "",
      bold("Would you like to run the following command?"), "",
      `  ${grey("$")} ${cyan("git push origin chore/upgrade-deps")}`, "",
      cyan("› 1. Yes, proceed"),
      "  2. Yes, and don't ask again for this command",
      "  3. No, and tell Codex what to do differently", "",
      grey("Press enter to confirm or esc to cancel"),
    ],
  };
}

/** The saved panes of the task in front: Claude Code over Kimi, and beside them Codex, which has the keyboard. */
const LAYOUT = (() => {
  const leaf = (id, size) => ({ type: "leaf", size, data: { id, views: [id], activeView: id } });
  const left = { type: "branch", size: 456, data: [leaf("limiter", 452), leaf("bench", 318)] };
  const panel = (id) => [id, { id, title: id, contentComponent: "terminal", tabComponent: "agent", params: { agent: id } }];
  return { grid: { root: { type: "branch", size: 770, data: [left, leaf("deps", 456)] }, width: 912, height: 770, orientation: "HORIZONTAL" },
    panels: Object.fromEntries(["limiter", "bench", "deps"].map(panel)), activeGroup: "deps" };
})();

/** Runs in the page: answers what the app asks its backend, then starts the app. */
async function start(state) {
  localStorage.setItem("shifu.fontSizes", JSON.stringify({ terminal: 14, sidebar: 100, sidebarWidth: state.sidebar }));
  const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
  const names = state.agents.map((a) => a.name);
  let seq = 0;
  const frames = new Map();
  /** A terminal's text comes once it is attached, for it has its size then; no cursor. */
  const attach = ({ name }) => {
    const id = names.indexOf(name) + 1, data = `\x1b[?25l${(state.terminals[name] ?? []).join("\r\n")}`;
    frames.set(id, new TextEncoder().encode(data).buffer);
    return id;
  };
  const answers = {
    app_name: "Shifu", language_get: state.lang, ui_chinese: state.lang === "zh", fullscreen_inset: { fullscreen: false, top: 0 },
    agents_list: () => ({ seq: ++seq, agents: state.agents }), seen_load: state.seen, tasks_load: state.tasks, task_set_current: state.tasks,
    layout_load: JSON.stringify(state.layout), term_attach: attach,
    pm_dir: "/h/pm", daily_dir: "/h/daily", bots_dir: "/h/bots", roles_get: { shown: [], present: [] }, bot_list: [], signoffs_awaiting: [],
    goals_get: { files: [], agents: {} }, task_goals_get: {}, task_record_new: {}, task_record_unread: { total: 0, events: [] },
    projects_scan: { projects: [], protected_left: [], partial: false }, recent_dirs: [], search_conversations: [], models_list: [], remote_macs_load: [],
    permissions_get: "own", permissions_chosen: true, guide_done_get: true, team_intro_seen_get: true,
    // No account's usage in the bottom bar: the last three would have a line there even without a figure.
    clis_detect: { agents: Object.entries({ claude: "/bin/claude", codex: "/bin/codex", kimi: null, codebuddy: null, antigravity: null })
      .map(([kind, path]) => ({ kind, name: kind, path, install_url: "" })), tmux: "/bin/tmux", shell_read: true },
    limits_get: { antigravity: { groups: [], updated_at: 0, error: null } },
    power_get: { mode: "off", until: null, minutes: null, lid: { enabled: false, active: false, ready: false, paused: null, error: null } },
    resources_get: { agents: state.agents.filter((a) => !a.exited).map(({ name }) => ({ name, bytes: 230 * 2 ** 20, processes: 3, cpu: 0, resumable: false })),
      shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 24 * 2 ** 30, host_used_percent: 48, pressure: 1, swap_used: 0, swap_total: 0, warn: false },
  };
  mockIPC((cmd, args) => {
    if (cmd === "pty_read") {
      const frame = frames.get(args.id);
      frames.delete(args.id);
      return frame ?? null;
    }
    const answer = answers[cmd] ?? null;
    return JSON.parse(JSON.stringify(typeof answer === "function" ? answer(args) : answer));
  }, { shouldMockEvents: true });
  await import("/src/main.ts");
}

/** Where the last line of text in `element` ends, from the top of the window. */
const textEnd = (element) => element.evaluate((box) => {
  const texts = document.createTreeWalker(box, NodeFilter.SHOW_TEXT), range = document.createRange();
  let end = 0;
  while (texts.nextNode()) {
    range.selectNodeContents(texts.currentNode);
    for (const line of range.getClientRects()) end = Math.max(end, line.bottom);
  }
  return end;
});

/** The window as a PNG once it has come to rest: two pictures half a second apart are the same. */
async function still(page) {
  const shot = () => page.screenshot({ animations: "disabled" });
  // The conversation in front counts as looked at after 1.5 seconds (store.ts).
  await page.waitForTimeout(2000);
  for (let last = await shot(), tries = 0; tries < 20; tries++) {
    await page.waitForTimeout(500);
    const next = await shot();
    if (next.equals(last)) return next;
    last = next;
  }
  throw new Error("the page does not come to rest");
}

/** A part of the window as a Mac shows it: with the three buttons (`trafficLightPosition` in tauri.conf.json) and the
 *  round corners, which macOS draws and the page leaves room for. */
const framed = async (page, png, [x, y, width, height]) => Buffer.from(await page.evaluate(async (shot) => {
  const image = new Image();
  image.src = `data:image/png;base64,${shot.png}`;
  await image.decode();
  const canvas = Object.assign(document.createElement("canvas"), { width: shot.width, height: shot.height });
  const draw = canvas.getContext("2d");
  const fill = (color, shape) => { draw.beginPath(); shape(); draw.fillStyle = color; draw.fill(); };
  draw.translate(-shot.x, -shot.y);
  fill("#000", () => draw.roundRect(0, 0, image.width, image.height, 16));
  draw.globalCompositeOperation = "source-atop";
  draw.drawImage(image, 0, 0);
  ["#ff5f57", "#febc2e", "#28c840"].forEach((color, i) => fill(color, () => draw.arc(23 + 23 * i, 18, 7, 0, 2 * Math.PI)));
  return canvas.toDataURL("image/png").split(",")[1];
}, { png: png.toString("base64"), x, y, width, height }), "base64");

/** Puts a picture at `path` in one step. What is there, a link to a file elsewhere too, is replaced and never written through. */
const put = (path, picture) => {
  mkdirSync(dirname(path), { recursive: true });
  const beside = mkdtempSync(join(dirname(path), ".pictures-"));
  try {
    writeFileSync(join(beside, "new"), picture);
    renameSync(join(beside, "new"), path);
  } finally { rmSync(beside, { recursive: true, force: true }); }
};

const quit = (why) => { console.error(`pictures.mjs: ${why}`); process.exit(2); };
if (process.platform !== "darwin") quit("run it on a Mac: the pictures are drawn with its fonts");
const vite = await import(pathToFileURL(join(app, "node_modules/vite/dist/node/index.js")).href).catch(() => quit(`run npm ci in ${app} first`));
// Playwright takes these from the shell: the first opens a window in spite of `headless` (where it is not set, npm's settings
// can say so), the second is a file it empties.
process.env.PWDEBUG = "0";
delete process.env.DEBUG_FILE;
const web = join(root, "web");
const { webkit } = await import(pathToFileURL(join(web, "node_modules/playwright-core/index.mjs")).href).catch(() => quit(`run npm ci in ${web} first`));
try { accessSync(webkit.executablePath()); } catch { quit(`Playwright's WebKit is missing. In ${web}, run: npx playwright-core install --no-remove webkit`); }
try { execFileSync("cwebp", ["-version"]); } catch { quit("cwebp is missing. Run: brew install webp"); }

// Whatever ends the run, this folder goes with it, and so does the browser (Playwright's own exit handler, which an error
// here would stop). Retried, because Vite may still be writing its cache.
const temp = mkdtempSync(join(tmpdir(), "shifu-pictures-"));
process.on("exit", () => {
  try { rmSync(temp, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 }); } catch (error) { console.error(`pictures.mjs: could not delete ${temp}: ${error.message}`); }
});
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => process.exit(1));

// Vite keeps its cache in that folder, so that nothing is written into the app folder.
const server = await vite.createServer({ root: app, cacheDir: join(temp, "vite"), configFile: false, logLevel: "error",
  server: { host: "127.0.0.1", port: 0, hmr: false },
  plugins: [{ name: "unused-crypto", resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0unused" : undefined),
    load: (id) => (id === "\0unused" ? "export default function init() {} export class Channel {}" : undefined) }] });
let browser;
try {
  await server.listen();
  browser = await webkit.launch({ headless: true });
  const url = `${server.resolvedUrls.local[0]}pictures`;
  // The app's own page, whose script waits until `start` has put the backend there.
  const html = readFileSync(join(app, "index.html"), "utf8").replace('<script type="module" src="/src/main.ts"></script>', "");

  for (const lang of ["en", "zh"]) for (const { view, sidebar, files } of WINDOWS) {
    const t = (en, zh) => (lang === "zh" ? zh : en);
    const terminals = screens(lang);
    // The last words of each terminal, without their colours.
    const lastWords = Object.values(terminals).map((lines) => lines.at(-1).replace(/\x1b\[[\d;]*m/g, ""));
    // As many finished turns wait as a picture of the list has room for: it cuts no row.
    for (let unread = FINISHED.length, drawn = false; !drawn; unread--) {
      if (unread < 0) throw new Error(`the approval and the question alone are too tall for ${Object.keys(files)}`);
      const page = await browser.newPage({ viewport: WINDOW });
      const errors = [];
      page.on("pageerror", (error) => errors.push(error));
      await page.route(url, (route) => route.fulfill({ contentType: "text/html", body: html }));
      await page.goto(url);
      await page.evaluate(start, { lang, sidebar, terminals, layout: LAYOUT, ...demo(lang, unread) });
      await page.waitForFunction((words) => words.every((w) => document.body.innerText.includes(w)), lastWords);
      if (view === "waiting") {
        const strip = page.getByRole("navigation", { name: t("Workspace tools", "工作区工具栏") });
        await strip.getByRole("button", { name: t(/waiting for you/i, /等你/) }).click();
        await page.mouse.move(700, 600);
      }
      const side = page.getByRole("complementary").first();
      const search = await page.getByRole("searchbox", { name: t("Search conversations", "搜索对话") }).boundingBox();
      const list = { x: (await side.boundingBox()).x, y: Math.round(search.y + search.height) + 8 };
      const parts = Object.entries(files).map(([file, part]) => [file.replace("{L}", lang), part(list)]);
      const end = await textEnd(side);
      if (view === "projects" || parts.every(([, [, y, , height]]) => end + 8 <= y + height)) {
        const png = await still(page);
        if (errors.length) throw errors[0];
        for (const [file, part] of parts) {
          const picture = await framed(page, png, part);
          put(join(out, file), file.endsWith(".png") ? picture
            : execFileSync("cwebp", ["-quiet", "-lossless", "-z", "9", "-o", "-", "--", "-"], { input: picture }));
          console.log(file);
        }
        drawn = true;
      }
      await page.close();
    }
  }
} finally {
  await browser?.close();
  await server.close();
}
