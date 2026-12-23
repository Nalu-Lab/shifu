// Run with SHIFU_TEST_CONNECTOR. Computer use, the watch view (docs/design/computer-use.md, PR E): while a
// conversation of the task on screen acts on the Mac, a chip with a glowing orb in the team bar; its panel shows the
// record (newest first, by conversation, before/after screenshots), Stop and Resume, the agent-cursor switch, the
// hotkey's state and an empty place for approvals. The real main.ts in a headless browser, against a small backend
// that serves tests/fixtures/computer-actions.jsonl. SHIFU_SHOTS=<dir> saves pictures, in the dark and light themes.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;
const fixture = readFileSync(new URL("./fixtures/computer-actions.jsonl", import.meta.url), "utf8");

async function appServer() {
  const unusedCrypto = "\0computer-watch-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "computer-watch-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const agentView = (name, title, status = "running", kind = "claude") => ({ name, kind, cwd: "/w/mine", dir_name: "w", branch: null, title,
  status, status_since: Math.floor(Date.now() / 1000) - 240, last_message: null, exited: status === "exited" });
const task = (id, name, created, agents) => ({ id, project: "/w/mine", name, auto_name: false, created_at: created, agents });
const clis = { agents: ["claude", "codex", "kimi"].map((kind) => ({ kind, name: kind, path: "/bin/" + kind, install_url: "https://example.com" })), tmux: "/bin/tmux", shell_read: true };
const release = task("t-release", "Ship the release", 1, ["claude-r", "codex-r"]);
const solo = task("t-solo", "Tidy the downloads", 3, ["kimi-s"]);
const agents = () => [agentView("claude-r", "Release notes"), agentView("codex-r", "Merge the PR", "running", "codex"), agentView("kimi-s", "Downloads", "running", "kimi")];

/** The fixture's lines, moved so its last action that reached the screen happened `agoMs` before main.ts loads; the backend sends the lines
 *  that parse, as computerwatch.rs does, and counts the one that does not. */
function record(agoMs, keep = () => true) {
  const parsed = fixture.split("\n").filter(Boolean).flatMap((l) => { try { return [JSON.parse(l)]; } catch { return []; } }).filter(keep);
  // The newest action that reached the screen: refusals do not light the chip.
  const acted = parsed.filter((l) => l.ok);
  const last = Math.max(...(acted.length ? acted : parsed).map((l) => Date.parse(l.at)));
  // Times are made in the page, just before main.ts loads (`ago:<ms>`), so a slow browser start does not age them.
  return parsed.map((l) => ({ ...l, at: `ago:${agoMs + last - Date.parse(l.at)}` }));
}

const LIGHT = { bg: "#f6f5f2", text: "#26272b", accent: "#2f6fd6" };

/** Loads main.ts against a backend whose computer use is `computer` (actions, control, hotkey). */
async function start(browser, server, { computer, theme, reducedMotion = "no-preference", current = "t-release", agents: people = agents(), tasks = [release, solo], chinese = false }) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 780 }, deviceScaleFactor: 2, reducedMotion });
  const page = await context.newPage();
  page.on("pageerror", (e) => console.error("page error:", e.message));
  await page.route("**/computer-watch-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "computer-watch-fixture");
  if (theme) await page.evaluate((t) => localStorage.setItem("shifu.theme", JSON.stringify(t)), theme);
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ agents: people, file: { current, tasks }, computer })};
    window.__state = state;
    const loaded = Date.now();
    for (const a of state.computer.actions ?? []) {
      if (typeof a.at === "string" && a.at.startsWith("ago:")) a.at = new Date(loaded - Number(a.at.slice(4))).toISOString();
    }
    window.__calls = {};
    const copy = (v) => JSON.parse(JSON.stringify(v));
    let seq = 0;
    const snapshot = () => copy({ skipped: 1, controlError: null, ...state.computer });
    /** A stand-in screenshot: a window of an app, drawn here. */
    const shot = async (name) => {
      // A slow disk, when a scene asks for one.
      if (window.__shotDelay) await new Promise((done) => setTimeout(done, window.__shotDelay));
      if (name.startsWith("c1")) throw "no such screenshot";
      const c = new OffscreenCanvas(640, 400);
      const g = c.getContext("2d");
      const after = name.includes("after");
      const safari = name.startsWith("b2");
      g.fillStyle = "#ececec"; g.fillRect(0, 0, 640, 400);
      g.fillStyle = "#dcdcdc"; g.fillRect(0, 0, 640, 38);
      ["#ff5f57", "#febc2e", "#28c840"].forEach((col, i) => { g.fillStyle = col; g.beginPath(); g.arc(20 + i * 20, 19, 6, 0, 7); g.fill(); });
      g.fillStyle = "#fff"; g.fillRect(safari ? 0 : 20, 52, safari ? 640 : 600, 340);
      if (safari) {
        g.fillStyle = "#f6f8fa"; g.fillRect(0, 52, 640, 50);
        g.fillStyle = "#1f2328"; g.font = "bold 20px sans-serif"; g.fillText("Release 0.4.19 #412", 24, 84);
        for (let i = 0; i < 5; i++) { g.fillStyle = "#d0d7de"; g.fillRect(24, 130 + i * 30, 380 - i * 40, 10); }
        g.fillStyle = after ? "#8250df" : "#1f883d"; g.fillRect(420, 300, 190, 44);
        g.fillStyle = "#fff"; g.font = "bold 16px sans-serif"; g.fillText(after ? "Merged" : "Merge pull request", 440, 328);
      } else {
        g.fillStyle = "#222"; g.font = "16px Menlo, monospace";
        const lines = after ? ["Release notes", "", "- Watch view for computer use", "- Stop from anywhere: ctrl-opt-cmd-.", "- Calmer team bar"] : [];
        lines.forEach((t, i) => g.fillText(t, 44, 90 + i * 28));
        if (!after) { g.fillStyle = "#bbb"; g.fillText("Untitled", 44, 90); }
      }
      return await (await c.convertToBlob({ type: "image/png" })).arrayBuffer();
    };
    const work = (cmd, args) => {
      switch (cmd) {
        case "agents_list": return { seq: ++seq, agents: copy(state.agents) };
        case "tasks_load": return copy(state.file);
        case "layout_load": return null;
        case "task_set_current": state.file.current = args.id; return copy(state.file);
        case "term_attach": return { "claude-r": 1, "codex-r": 2, "kimi-s": 3 }[args.name] ?? 9;
        case "computer_watch_get": return snapshot();
        case "computer_control_set": {
          const c = state.computer.control;
          // As computerwatch.rs: Resume names the Stop it was given for; a Stop can fail to write the switch.
          if (args.stopped === false && args.generation !== c.stopGeneration) throw "Stopped again before this Resume";
          if (args.stopped === true && state.failStop) throw "control.json: Permission denied (os error 13)";
          if (args.stopped === true) {
            if (!c.stopped) c.stoppedAt = new Date().toISOString();
            c.stopped = true; c.stopGeneration = (Number.isSafeInteger(c.stopGeneration) ? c.stopGeneration : 0) + 1; state.computer.controlError = null;
          }
          if (args.stopped === false) { c.stopped = false; c.stoppedAt = null; }
          if (typeof args.overlay === "boolean") c.overlay = args.overlay;
          return snapshot();
        }
        case "computer_grant_answer": {
          // As computerwatch.rs: approving is refused while stopped; either answer takes the request off the list.
          if (args.approve && state.computer.control.stopped) throw "Computer use is stopped";
          state.computer.requests = (state.computer.requests ?? []).filter((r) => r.id !== args.id);
          return snapshot();
        }
        case "computer_shot": return shot(args.name);
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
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
        case "ui_chinese": return ${JSON.stringify(chinese)};
        case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": return {};
        case "search_conversations": case "bot_list": case "models_list": return [];
        default: return null;
      }
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      return work(cmd, args);
    }, { shouldMockEvents: true });
    window.__push = async () => (await import("/node_modules/@tauri-apps/api/event.js")).emit("computer", snapshot());
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ timeout: 5000 });
  return page;
}

function scene(name, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    const pages = [];
    try {
      await server.listen();
      await body(async (opts) => {
        const page = await start(browser, server, opts);
        pages.push(page);
        return page;
      });
    } finally {
      for (const page of pages) await page.context().close();
      await browser.close();
      await server.close();
    }
  }, 40000);
}

const shots = process.env.SHIFU_SHOTS;
const shot = async (page, name, clip) => { if (shots) await page.screenshot({ path: `${shots}/${name}.png`, ...(clip ? { clip } : {}) }); };
const computer = (overrides = {}) => ({
  actions: record(800),
  // No `overlay`: the agent cursor is off unless the person turned it on.
  control: { v: 1, stopped: false, stoppedAt: null, stopGeneration: 0 },
  hotkey: { registered: true, error: null },
  ...overrides,
});
const chip = (page) => page.locator(".watch-chip");
const panel = (page) => page.locator(".watch-panel");
/** Whether anything is drawn on a canvas. */
const inked = (page, selector) => page.evaluate((s) => {
  const c = document.querySelector(s);
  if (!c || !c.width) return 0;
  const d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
  let sum = 0;
  for (let i = 3; i < d.length; i += 4) sum += d[i];
  return sum;
}, selector);
/** The area around the team bar, and the panel, for the pictures. */
const barClip = { x: 300, y: 0, width: 980, height: 64 };

for (const [tone, theme] of [["dark", undefined], ["light", LIGHT]]) {
  scene(`(${tone}) an acting conversation lights the chip; its panel shows the record by conversation, newest first`, async (open) => {
    const page = await open({ computer: computer(), theme });
    await expect.poll(() => chip(page).isVisible()).toBe(true);
    // b2 is the newest action; a3, newer, was refused and does not count.
    expect(await chip(page).locator(".watch-chip-name").textContent()).toBe("Merge the PR");
    expect(await chip(page).locator(".watch-chip-app").textContent()).toBe("Safari");
    expect(await chip(page).getAttribute("data-state")).toBe("acting");
    // The orb gives off motes, drawn at the screen's density.
    await expect.poll(() => inked(page, ".watch-chip .watch-motes"), { timeout: 3000 }).toBeGreaterThan(0);
    expect(await page.evaluate(() => { const c = document.querySelector(".watch-chip .watch-motes"); return c.width / c.clientWidth; })).toBe(2);
    await page.waitForTimeout(700);
    await shot(page, `watch-${tone}-1-chip`, barClip);

    await chip(page).click();
    await expect.poll(() => panel(page).isVisible()).toBe(true);
    expect(await page.locator(".watch-group-name").allTextContents()).toEqual(["Release notes", "Downloads", "Merge the PR"]);
    const first = page.locator(".watch-group").first();
    expect(await first.locator(".watch-what").allTextContents()).toEqual(["press ⌘S", "type 42 characters", 'click "New Document"']);
    expect(await first.locator(".watch-badge").allTextContents()).toEqual(["Refused", "Unverified", "Verified"]);
    expect(await page.locator(".watch-item.o-refused").count()).toBe(7);
    // Refusals say why in words, with the relay's code on hover; other errors stay as written.
    const reason = (id) => page.locator(`.watch-item[data-id="${id}"] .watch-error`);
    expect(await reason("a3").textContent()).toBe("You pressed Stop");
    expect(await reason("a3").getAttribute("title")).toBe("computer_stopped");
    expect(await reason("b1").textContent()).toBe("A password manager; off limits to agents");
    expect(await reason("r1").textContent()).toBe("An older shifu command; not run");
    expect(await reason("r3").textContent()).toBe("A sign-in window; signing in is yours");
    expect(await reason("r5").getAttribute("title")).toBe("recipient_unknown");
    expect(await page.locator(".watch-item.o-failed .watch-error").textContent()).toBe("timeout");
    expect(await page.locator(".watch-skipped").textContent()).toBe("2 unreadable lines skipped");
    // Approvals come with PR D: the place is there, and empty.
    expect(await page.locator('.watch-approvals[data-slot="approvals"] .watch-approvals-empty').textContent()).toBe("No requests waiting for you");
    expect(await page.locator(".watch-approvals .watch-card").count()).toBe(0);
    expect(await page.locator(".watch-hotkey").textContent()).toBe("Press ⌃⌥⌘. in any app to stop computer use, even with Shifu in the background");
    // The agent cursor is off: the switch file has no `overlay`.
    expect(await page.locator(".watch-switch").getAttribute("aria-checked")).toBe("false");
    // Screenshots load as they come into view; a missing one says so.
    await expect.poll(() => page.locator(".watch-thumb.loaded").count(), { timeout: 5000 }).toBe(4);
    await expect.poll(() => page.locator(".watch-thumb.missing").count()).toBe(1);
    // Only the screenshots there are: two with an arrow, one alone (c1 has no after), no row without any.
    expect(await page.locator(".watch-thumb").count()).toBe(5);
    expect(await page.locator('.watch-item[data-id="a1"] .watch-shots > *').count()).toBe(3);
    expect(await page.locator('.watch-item[data-id="c1"] .watch-thumb').allTextContents()).toEqual(["Before"]);
    expect(await page.locator('.watch-item[data-id="c1"] .watch-arrow').count()).toBe(0);
    expect(await page.locator('.watch-item[data-id="a2"] .watch-shots').count()).toBe(0);
    expect(await page.evaluate("window.__calls.computer_shot.map((c) => c.name).sort()")).toEqual(
      ["a1-after.png", "a1-before.png", "b2-after.png", "b2-before.png", "c1-before.png"]);
    await page.waitForTimeout(600);
    await shot(page, `watch-${tone}-2-panel`);

    // A new action arrives at the top of its conversation.
    await page.evaluate(() => {
      // Newer than every line, the refused a3 included (it sits a little after the newest action).
      const newest = Math.max(...window.__state.computer.actions.map((a) => Date.parse(a.at)));
      window.__state.computer.actions.push({ v: 1, id: "a4", at: new Date(newest + 1000).toISOString(), conversation: "claude-r", task: "t-release",
        app: "TextEdit", kind: "click", summary: 'click "Save"', ok: true, verification: { state: "verified" }, before: null, after: null, error: null });
      return window.__push();
    });
    await expect.poll(() => first.locator(".watch-what").first().textContent()).toBe('click "Save"');
    expect(await first.locator(".watch-item").first().getAttribute("class")).toContain("arrived");

    // A screenshot opens large, and Escape closes it, then the panel.
    await page.locator(".watch-thumb.loaded").first().click();
    await expect.poll(() => page.locator(".watch-lightbox").isVisible()).toBe(true);
    await page.waitForTimeout(300);
    await shot(page, `watch-${tone}-3-zoom`);
    await page.keyboard.press("Escape");
    await expect.poll(() => page.locator(".watch-lightbox").isVisible()).toBe(false);
    await page.locator(".watch-stop").focus();
    await page.keyboard.press("Escape");
    await expect.poll(() => panel(page).isVisible()).toBe(false);
  });

  scene(`(${tone}) Stop draws in a burst, greys the chip until Resume, and says the tasks ask again`, async (open) => {
    const page = await open({ computer: computer(), theme });
    await chip(page).click();
    await expect.poll(() => panel(page).isVisible()).toBe(true);
    await page.waitForTimeout(400);
    await page.locator(".watch-stop").click();
    // Mid-burst: motes on the button's canvas.
    await page.waitForTimeout(240);
    expect(await inked(page, ".watch-burst")).toBeGreaterThan(0);
    // The button turns to Resume once the burst has landed.
    expect(await page.locator(".watch-stop-label").textContent()).toBe("Stop computer use");
    await shot(page, `watch-${tone}-4-stop-burst`, { x: 860, y: 0, width: 420, height: 260 });
    expect(await page.evaluate("window.__calls.computer_control_set")).toEqual([{ stopped: true }]);
    await expect.poll(() => page.locator(".watch-stop-label").textContent()).toBe("Resume computer use");
    expect(await page.locator(".watch-stop-note").textContent()).toContain("each task has to ask again");
    expect(await chip(page).getAttribute("data-state")).toBe("stopped");
    expect(await chip(page).locator(".watch-chip-name").textContent()).toBe("Computer use stopped");
    expect(await page.evaluate("window.__state.computer.control.stopGeneration")).toBe(1);
    await page.waitForTimeout(900);
    expect(await inked(page, ".watch-burst")).toBe(0);
    await shot(page, `watch-${tone}-5-stopped`);
    // Stopped shows whatever task is on screen, a task of one conversation too, and long after the last action.
    await page.locator('.task[data-task-id="t-solo"] .row-task').click();
    await expect.poll(() => chip(page).isVisible()).toBe(true);
    await expect.poll(() => page.locator(".team-bar").isVisible()).toBe(true);
    expect(await page.locator(".team-reports").isVisible()).toBe(false);
    await shot(page, `watch-${tone}-6-stopped-chip`, barClip);
    // Resume: the person's, here; the chip goes once nothing acts.
    await page.locator(".watch-stop").click();
    await expect.poll(() => page.locator(".watch-stop-label").textContent()).toBe("Stop computer use");
    expect(await page.locator(".watch-stop-note").textContent()).toBe("Resumed. Earlier permissions stay withdrawn; each task has to ask again.");
    expect(await page.evaluate("window.__calls.computer_control_set")).toEqual([{ stopped: true }, { stopped: false, generation: 1 }]);
    await expect.poll(() => chip(page).isVisible(), { timeout: 8000 }).toBe(false);
  });
}

scene("the chip goes after a few quiet seconds, and only the task on screen lights it", async (open) => {
  const page = await open({ computer: computer() });
  await expect.poll(() => chip(page).isVisible()).toBe(true);
  const shown = Date.now();
  await expect.poll(() => chip(page).isVisible(), { timeout: 7000 }).toBe(false);
  expect(Date.now() - shown).toBeGreaterThan(2500);
  // kimi-s acted in another task: not this one's chip.
  const other = await open({ computer: computer({ actions: record(800, (a) => a.conversation === "kimi-s") }) });
  await other.waitForTimeout(600);
  expect(await chip(other).isVisible()).toBe(false);
  await other.locator('.task[data-task-id="t-solo"] .row-task').click();
  await expect.poll(() => chip(other).isVisible()).toBe(true);
  expect(await chip(other).locator(".watch-chip-name").textContent()).toBe("Downloads");
});

scene("the switch writes overlay; a hotkey that could not be registered is said so", async (open) => {
  const page = await open({ computer: computer({ hotkey: { registered: false, error: "HotKey already registered" } }) });
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "computer-watch"))`);
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  expect(await page.locator(".watch-hotkey").textContent()).toBe("The ⌃⌥⌘. hotkey is unavailable: HotKey already registered; use the button above");
  expect(await page.locator(".watch-stop-keys").isVisible()).toBe(false);
  // Off by default; the switch turns it on.
  expect(await page.locator(".watch-switch").getAttribute("aria-checked")).toBe("false");
  await page.locator(".watch-switch").click();
  await expect.poll(() => page.locator(".watch-switch").getAttribute("aria-checked")).toBe("true");
  expect(await page.evaluate("window.__calls.computer_control_set")).toEqual([{ overlay: true }]);
  expect(await page.evaluate("window.__state.computer.control")).toMatchObject({ overlay: true, stopped: false });
  await shot(page, "watch-dark-7-hotkey-unavailable");
});

scene("the task menu always offers Computer Use, marked while Stop is on", async (open) => {
  const page = await open({ computer: computer({ actions: [], control: { v: 1, stopped: true, stoppedAt: new Date().toISOString(), stopGeneration: 2, overlay: true } }) });
  await page.locator('.task[data-task-id="t-release"] .task-row').first().click({ button: "right" });
  const item = page.locator(".ctx-menu .popup-item", { hasText: "Computer Use…" });
  await expect.poll(() => item.isVisible()).toBe(true);
  expect(await item.locator(".popup-badge").textContent()).toBe("Stopped");
  await shot(page, "watch-dark-8-task-menu");
  await item.click();
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  expect(await page.locator(".watch-empty").textContent()).toContain("Nothing yet");
  expect(await page.locator(".watch-head-state").textContent()).toMatch(/^Stopped at /);
});

scene("under reduced motion nothing moves: no motes, no burst", async (open) => {
  const page = await open({ computer: computer(), reducedMotion: "reduce" });
  await expect.poll(() => chip(page).isVisible()).toBe(true);
  await page.waitForTimeout(800);
  expect(await inked(page, ".watch-chip .watch-motes")).toBe(0);
  await chip(page).click();
  await page.locator(".watch-stop").click();
  await page.waitForTimeout(200);
  expect(await inked(page, ".watch-burst")).toBe(0);
  await expect.poll(() => page.locator(".watch-stop-label").textContent()).toBe("Resume computer use");
});

scene("a Resume never clears a Stop the person did not see", async (open) => {
  const page = await open({ computer: computer({ control: { v: 1, stopped: true, stoppedAt: new Date().toISOString(), stopGeneration: 2, overlay: true } }) });
  await chip(page).click();
  await expect.poll(() => page.locator(".watch-stop-label").textContent()).toBe("Resume computer use");
  // The hotkey stops again (stop 3) before the panel hears of it; the Resume the person clicks names stop 2.
  await page.evaluate("window.__state.computer.control.stopGeneration = 3");
  await page.locator(".watch-stop").click();
  await page.waitForTimeout(300);
  expect(await page.evaluate("window.__state.computer.control.stopped")).toBe(true);
  expect(await page.evaluate("window.__calls.computer_control_set")).toEqual([{ stopped: false, generation: 2 }]);
  await expect.poll(() => page.locator(".watch-stop-label").textContent()).toBe("Resume computer use");
});

scene("a Stop that could not write the switch says so, from the button and from the hotkey", async (open) => {
  const page = await open({ computer: computer() });
  await page.evaluate("window.__state.failStop = true");
  await chip(page).click();
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  await page.locator(".watch-stop").click();
  // Not stopped: the button stays Stop, the panel and the chip say it failed, in red, not as a stopped state.
  await expect.poll(() => page.locator(".watch-stop-note.fail").isVisible()).toBe(true);
  expect(await page.locator(".watch-stop-note").textContent()).toContain("Stop did not take effect: control.json: Permission denied");
  expect(await page.locator(".watch-stop-label").textContent()).toBe("Stop computer use");
  expect(await panel(page).getAttribute("data-state")).toBe("failed");
  expect(await chip(page).getAttribute("data-state")).toBe("failed");
  expect(await chip(page).locator(".watch-chip-name").textContent()).toBe("Stop failed");
  await page.waitForTimeout(500);
  await shot(page, "watch-dark-9-stop-failed");
  // Pressed again, and written this time: the failure is over.
  await page.evaluate("window.__state.failStop = false");
  await page.locator(".watch-stop").click();
  await expect.poll(() => page.locator(".watch-stop-label").textContent()).toBe("Resume computer use");
  expect(await page.locator(".watch-stop-note.fail").count()).toBe(0);
  expect(await chip(page).getAttribute("data-state")).toBe("stopped");

  // The hotkey, with Shifu in the background: the backend sends a notification and tells the page.
  const quiet = await open({ computer: computer() });
  await quiet.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) =>
    emit("computer-stop-failed", "⌃⌥⌘. was pressed but computer use was not stopped: control.json: Read-only file system"))`);
  await expect.poll(() => chip(quiet).getAttribute("data-state")).toBe("failed");
  // A click on that notification opens the panel on the failure, out of Progress if that was on screen.
  await quiet.locator(".sidebar .nav-row", { hasText: "Progress" }).click();
  await expect.poll(() => quiet.locator(".progress-page").isVisible()).toBe(true);
  await quiet.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "@computer" }))`);
  await expect.poll(() => panel(quiet).isVisible()).toBe(true);
  expect(await quiet.locator(".progress-page").isVisible()).toBe(false);
  expect(await quiet.locator(".watch-stop-note.fail").textContent()).toContain("Read-only file system");
});

scene("a switch the relay would not believe counts as stopped, and only Stop rewrites it", async (open) => {
  const page = await open({ computer: computer({ control: {}, controlError: "control.json: stopped is not true or false" }) });
  await expect.poll(() => chip(page).getAttribute("data-state")).toBe("stopped");
  await chip(page).click();
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  expect(await page.locator(".watch-control-error").textContent()).toContain("so it counts as stopped");
  // The button is Stop, not Resume: Resume would write over a switch nobody can read.
  expect(await page.locator(".watch-stop-label").textContent()).toBe("Stop computer use");
  await page.locator(".watch-stop").click();
  await expect.poll(() => page.locator(".watch-stop-label").textContent()).toBe("Resume computer use");
  expect(await page.evaluate("window.__calls.computer_control_set")).toEqual([{ stopped: true }]);
  expect(await page.locator(".watch-control-error").count()).toBe(0);
});

/** `n` steps of one conversation, newest last; the `withShots`-th newest has screenshots before and after. */
function longRecord(n, withShots) {
  return Array.from({ length: n }, (_, i) => {
    const fromNewest = n - i;
    const shots = fromNewest === withShots;
    return { v: 1, id: `long-${fromNewest}`, at: `ago:${800 + (fromNewest - 1) * 1000}`, conversation: "claude-r",
      task: "t-release", app: "TextEdit", kind: "click", summary: `click step ${fromNewest}`, ok: true, verification: "verified",
      before: shots ? `long${fromNewest}-before.png` : null, after: shots ? `long${fromNewest}-after.png` : null, error: null };
  });
}

scene("earlier steps of a long conversation open thirty at a time, screenshots and all", async (open) => {
  const page = await open({ computer: computer({ actions: longRecord(70, 31) }) });
  await chip(page).click();
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  const items = page.locator(".watch-group").first().locator(".watch-item");
  expect(await items.count()).toBe(30);
  const more = page.locator(".watch-more");
  expect(await more.textContent()).toBe("Show 30 earlier steps (40 in all)");
  await more.click();
  expect(await items.count()).toBe(60);
  // The 31st newest is there, with the keyboard on it, its screenshots load and open large.
  const step = page.locator('.watch-item[data-id="long-31"]');
  await expect.poll(() => step.evaluate((e) => e === document.activeElement)).toBe(true);
  await step.scrollIntoViewIfNeeded();
  await expect.poll(() => step.locator(".watch-thumb.loaded").count(), { timeout: 5000 }).toBe(2);
  await step.locator(".watch-thumb.loaded").first().click();
  await expect.poll(() => page.locator(".watch-lightbox").isVisible()).toBe(true);
  expect(await page.locator(".watch-lightbox-caption").textContent()).toBe("Before · long31-before.png");
  await page.keyboard.press("Escape");
  // Older ones are not "new": no arrival animation.
  expect(await step.getAttribute("class")).not.toContain("arrived");
  expect(await more.textContent()).toBe("Show 10 earlier steps");
  await more.click();
  expect(await items.count()).toBe(70);
  expect(await more.count()).toBe(0);
  // Closed and opened again: thirty, as at first.
  await page.locator(".watch-close").click();
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "computer-watch"))`);
  await expect.poll(() => items.count()).toBe(30);
});

scene("a screenshot that loads after the panel closed is not shown", async (open) => {
  const page = await open({ computer: computer() });
  await page.evaluate("window.__shotDelay = 900");
  await chip(page).click();
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  // Asked for large before it has loaded; the panel closes while it loads.
  await page.locator('.watch-item[data-id="a1"] .watch-thumb').first().click();
  await page.locator(".watch-close").click();
  await page.waitForTimeout(1200);
  expect(await page.locator(".watch-lightbox").isVisible()).toBe(false);
  await page.evaluate("window.__shotDelay = 0");
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "computer-watch"))`);
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  await page.waitForTimeout(300);
  expect(await page.locator(".watch-lightbox").isVisible()).toBe(false);
});

scene("Computer Use from another task's menu opens the panel there: that task is not switched to, nor its lead woken", async (open) => {
  const now = Math.floor(Date.now() / 1000);
  // kimi-s has a reply waiting for the person; claude-z's process has ended (asleep), nothing waiting.
  const people = [agentView("claude-r", "Release notes"), agentView("codex-r", "Merge the PR", "running", "codex"),
    { ...agentView("kimi-s", "Downloads", "needs_reply", "codex"), status_since: now - 30, mark: "new", turn_done: true, session_id: "s-kimi", rev: 3, last_message: "Done." },
    { ...agentView("claude-z", "Old research", "exited"), exited: true, asleep: true, session_id: "s-z" }];
  const old = task("t-old", "Old research", 2, ["claude-z"]);
  const page = await open({ computer: computer({ actions: [] }), agents: people, tasks: [release, old, solo] });
  // Everything present at the first start counts as seen; a reply that arrives afterwards waits for the person.
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "kimi-s" ? { ...a, status_since: a.status_since + 20, rev: 4 } : a);
    import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: 1000, agents: window.__state.agents }))`);
  const waiting = page.locator(".sidebar .waiting");
  await expect.poll(() => waiting.textContent()).toContain("Downloads");
  const before = await waiting.textContent();
  const switched = () => page.evaluate("(window.__calls.task_set_current ?? []).map((c) => c.id)");
  const woken = () => page.evaluate("(window.__calls.agent_resume ?? []).length");
  const switchedBefore = await switched();
  for (const id of ["t-old", "t-solo"]) {
    await page.locator(`.task[data-task-id="${id}"] .row-task`).click({ button: "right" });
    await page.locator(".ctx-menu .popup-item", { hasText: "Computer Use…" }).click();
    await expect.poll(() => panel(page).isVisible()).toBe(true);
    await page.waitForTimeout(400);
    // Still the task that was on screen; the other one neither selected nor woken, and its waiting reply still waits.
    expect(await switched()).toEqual(switchedBefore);
    expect(await woken()).toBe(0);
    expect(await page.evaluate("window.__state.file.current")).toBe("t-release");
    expect(await waiting.textContent()).toBe(before);
    await page.locator(".watch-close").click();
  }
});

// As the app's watcher lists them: the title is the launch record's, and `otherHome` is set only for a conversation
// Shifu launched in another Shifu home than this app's.
const waiting = (createdAgoMs, overrides = {}) => ({ id: "1796637845000-0a1b2c3d", conversation: "claude-r", title: "Release notes", task: "t-release",
  apps: ["com.apple.TextEdit", "com.apple.Notes"], foreground: false, durationSeconds: 7200, reason: "Check the release notes render",
  createdAt: new Date(Date.now() - createdAgoMs).toISOString(), ...overrides });

for (const [tone, theme] of [["dark", undefined], ["light", LIGHT]]) {
  scene(`(${tone}) a request for apps shows in the chip and as a card the person approves or denies`, async (open) => {
    const requests = [waiting(60000), waiting(30000, { id: "1796637900000-ffffffff", conversation: "codex-r", title: "Merge the PR", apps: ["com.apple.Safari"],
      foreground: true, durationSeconds: 1800, reason: "Merge the PR in the browser" })];
    // Nobody acts (the last action is old): the chip is there only for the requests.
    const page = await open({ computer: computer({ actions: record(10 * 60000), requests }), theme });
    await expect.poll(() => chip(page).isVisible()).toBe(true);
    expect(await chip(page).getAttribute("data-state")).toBe("asking");
    expect(await chip(page).locator(".watch-chip-name").textContent()).toBe("2 requests waiting");
    await shot(page, `watch-${tone}-requests-chip`, barClip);

    await chip(page).click();
    await expect.poll(() => panel(page).isVisible()).toBe(true);
    const cards = page.locator(".watch-approvals .watch-request");
    expect(await cards.count()).toBe(2);
    expect(await page.locator(".watch-approvals-empty").isVisible()).toBe(false);
    expect(await cards.first().locator(".watch-request-who").textContent()).toBe("Release notes");
    expect(await cards.first().locator(".watch-request-app").allTextContents()).toEqual(["com.apple.TextEdit", "com.apple.Notes"]);
    expect(await cards.first().locator(".watch-request-terms").textContent()).toBe("For 2 h · Background only");
    expect(await cards.nth(1).locator(".watch-request-terms").textContent()).toBe("For 30 min · May take the foreground (switch apps, clipboard)");
    expect(await cards.nth(1).locator(".watch-request-reason").textContent()).toBe("Merge the PR in the browser");
    expect(await cards.first().locator(".watch-request-home").count()).toBe(0);
    await page.waitForTimeout(400);
    await shot(page, `watch-${tone}-requests-panel`);

    await cards.first().locator(".watch-approve").click();
    await expect.poll(() => cards.count()).toBe(1);
    await cards.first().locator(".watch-deny").click();
    await expect.poll(() => page.locator(".watch-approvals-empty").isVisible()).toBe(true);
    expect(await page.evaluate(() => window.__calls.computer_grant_answer)).toEqual([
      { id: "1796637845000-0a1b2c3d", approve: true }, { id: "1796637900000-ffffffff", approve: false },
    ]);
  });
}

scene("a snapshot that lands during a press costs no click, and one that changes what is pressed lets none through (#552)", async (open) => {
  const requests = [waiting(60000), waiting(30000, { id: "1796637900000-ffffffff", conversation: "codex-r", title: "Merge the PR" })];
  const page = await open({ computer: computer({ requests }) });
  await chip(page).click();
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  await page.waitForTimeout(400);
  /** Presses `button`; before the release `change` happens to the record, and a snapshot of it arrives. */
  const press = async (button, change = "") => {
    const box = await button.boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.evaluate(`${change}; window.__push()`);
    await page.waitForTimeout(50);
    await page.mouse.up();
    await page.waitForTimeout(100);
  };
  const answers = () => page.evaluate(() => window.__calls.computer_grant_answer ?? []);
  const switches = () => page.evaluate(() => window.__calls.computer_control_set ?? []);
  const cards = page.locator(".watch-approvals .watch-request");
  // Another request, for the same or for another app, has taken its place by the release: not the one pressed on.
  const asks = (change) => `Object.assign(window.__state.computer.requests[0], ${JSON.stringify(change)})`;
  await press(cards.first().locator(".watch-approve"), asks({ id: "1796637845000-00000001" }));
  await press(cards.first().locator(".watch-deny"), asks({ id: "1796637845000-00000002" }));
  await press(cards.first().locator(".watch-approve"), asks({ id: "1796637845000-0a1b2c3d", apps: ["com.apple.Terminal"] }));
  await expect.poll(() => cards.first().locator(".watch-request-app").allTextContents()).toEqual(["com.apple.Terminal"]);
  expect(await answers()).toEqual([]);
  // WebKit, the app's engine, sends no click when the text pressed on is replaced, even by the same one. Chromium does,
  // so for the words this looks at whether they stay.
  const words = [".watch-stop-label", ".watch-chip-name"];
  await page.evaluate((all) => { window.__words = all.map((s) => document.querySelector(s).firstChild); }, words);
  await press(cards.first().locator(".watch-approve"));
  await expect.poll(() => cards.count()).toBe(1);
  await press(cards.first().locator(".watch-deny"));
  await expect.poll(() => cards.count()).toBe(0);
  expect(await answers()).toEqual([{ id: "1796637845000-0a1b2c3d", approve: true }, { id: "1796637900000-ffffffff", approve: false }]);
  expect(await page.evaluate((all) => all.map((s, i) => document.querySelector(s).firstChild === window.__words[i]), words)).toEqual([true, true]);
});

scene("Stop always stops, and only a press that began on Resume resumes (#552)", async (open) => {
  const waits = { ...agentView("claude-r", "Release notes", "needs_reply"), turn_done: true, wait_kind: "turn_question", wait_id: "w-1",
    session_id: "s", pane_id: "%1", waiting_for: "Merge it?" };
  const page = await open({ computer: computer(), agents: [waits, ...agents().slice(1)] });
  // As WebKit on a Mac does: a mouse going down on a button takes the keyboard out of what had it.
  await page.evaluate(() => document.addEventListener("mousedown", (e) => {
    if (e.target.closest?.("button")) { e.preventDefault(); document.activeElement?.blur(); }
  }));
  // Without the burst, which keeps the button busy for a while, Resume stands there as soon as Stop is done.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await chip(page).click();
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  const button = page.locator(".watch-stop");
  const says = (label) => expect.poll(() => button.locator(".watch-stop-label").textContent()).toBe(label);
  const settle = () => page.waitForTimeout(700);
  const stops = "Object.assign(window.__state.computer.control, { stopped: true, stopGeneration: window.__state.computer.control.stopGeneration + 1 }); window.__push()";
  /** What was sent since the last look. */
  let seen = 0;
  const sent = async () => {
    const all = await page.evaluate(() => window.__calls.computer_control_set ?? []);
    const news = all.slice(seen);
    seen = all.length;
    return news;
  };
  const stop = { stopped: true };
  /** Stopped by the hotkey, nothing was sent from here: then resumed as an assistive tool does it, with a bare click. */
  const resume = async () => {
    await says("Resume computer use");
    await settle();
    expect(await sent()).toEqual([]);
    await page.evaluate(() => document.querySelector(".watch-stop").click());
    await says("Stop computer use");
    expect((await sent()).map((c) => c.stopped)).toEqual([false]);
  };
  await says("Stop computer use");
  // The first press after the panel opened: the button has the keyboard, and loses it to this press.
  await expect.poll(() => button.evaluate((b) => document.activeElement === b)).toBe(true);
  await button.hover();
  await page.mouse.down();
  expect(await button.evaluate((b) => document.activeElement === b)).toBe(false);
  await page.evaluate(stops);
  await page.mouse.up();
  await resume();
  await settle();
  // A double click on Stop.
  await button.dblclick();
  await says("Resume computer use");
  await settle();
  expect(await sent()).toEqual([stop]);
  // Another Stop comes while Resume is pressed; then a press of its own.
  await button.hover();
  await page.mouse.down();
  await page.evaluate(stops);
  await page.mouse.up();
  await settle();
  expect(await sent()).toEqual([]);
  await button.click();
  await says("Stop computer use");
  expect(await sent()).toEqual([{ stopped: false, generation: 3 }]);
  // Space held down on Stop, the hotkey pressed and let go meanwhile.
  await button.focus();
  await page.keyboard.down("Space");
  await page.keyboard.down("Control");
  await page.keyboard.down("Alt");
  await page.evaluate(stops);
  await page.keyboard.up("Alt");
  await page.keyboard.up("Control");
  await page.waitForTimeout(50);
  await page.keyboard.up("Space");
  await resume();
  // Enter held down on Stop.
  await button.focus();
  for (let i = 0; i < 4; i++) {
    await page.keyboard.down("Enter");
    await page.waitForTimeout(60);
  }
  await page.keyboard.up("Enter");
  await says("Resume computer use");
  await settle();
  expect(await sent()).toEqual([stop]);
  await page.evaluate(() => document.querySelector(".watch-stop").click());
  await says("Stop computer use");
  await sent();
  // Presses let go elsewhere, on this button and on a one-tap reply, leave the next click of an assistive tool alone.
  for (const pressed of [button, page.locator(".waiting .wait-reply-quick button").first()]) {
    await pressed.focus();
    await page.keyboard.down("Space");
    await page.locator(".watch-close").focus();
    await page.keyboard.up("Space");
  }
  await button.hover();
  await page.mouse.down();
  await page.mouse.move(5, 5);
  await page.mouse.up();
  await page.waitForTimeout(50);
  expect(await sent()).toEqual([]);
  await page.evaluate(() => document.querySelector(".watch-stop").click());
  await says("Resume computer use");
  expect(await sent()).toEqual([stop]);
});

scene("same-named conversations of two Shifu homes each show their own launch's title, and only the other home is named", async (open) => {
  // The workbench's claude-r (another home) and this window's claude-r, whose title here is "Release notes".
  const requests = [waiting(9000, { id: "1796637800000-00000001", title: "Workbench chat", task: "t-work", otherHome: "~/.shifu" }),
    waiting(5000, { id: "1796637845000-0a1b2c3d", title: "Desktop chat" })];
  const page = await open({ computer: computer({ actions: record(10 * 60000), requests }) });
  await expect.poll(() => chip(page).isVisible()).toBe(true);
  await chip(page).click();
  const cards = page.locator(".watch-approvals .watch-request");
  await expect.poll(() => cards.count()).toBe(2);
  expect(await cards.locator(".watch-request-who").allTextContents()).toEqual(["Workbench chat", "Desktop chat"]);
  expect(await cards.first().locator(".watch-request-home").textContent()).toBe("Shifu home ~/.shifu");
  expect(await cards.nth(1).locator(".watch-request-home").count()).toBe(0);
});

scene("a request for the menu bar says plainly what the strip shows, in English and Chinese", async (open) => {
  const requests = [waiting(9000, { apps: [], menubar: true, reason: "Identify my menu bar icons" }),
    waiting(5000, { id: "1796637900000-ffffffff", conversation: "codex-r", title: "Merge the PR", apps: ["com.apple.Safari"], menubar: true })];
  for (const [chinese, says, apps] of [
    [false, "Screenshots of the menu bar strip at the top of the screen: whatever is in it, including every app's menu bar icons, the clock, notification indicators and the top edge of any window that reaches into it (nothing below the strip)", "Lets it do only what is listed above (the apps and menu bar screenshots), until it expires; you can press Stop at any time"],
    [true, "拍屏幕最上面菜单栏这一条：这一条里有什么都会拍到，包括所有 App 的菜单栏图标、时钟、通知提示，以及伸进这一条的任何窗口的顶边（拍不到这一条以下的内容）", "只允许它做上面写的这些（App 和菜单栏截图），到期自动收回；你随时可以按停止"],
  ]) {
    const page = await open({ computer: computer({ actions: record(10 * 60000), requests }), chinese });
    await expect.poll(() => chip(page).isVisible()).toBe(true);
    await chip(page).click();
    const cards = page.locator(".watch-approvals .watch-request");
    await expect.poll(() => cards.count()).toBe(2);
    // The menu bar alone: no app chips, the line that says what it shows, and the approve button's terms.
    expect(await cards.first().locator(".watch-request-app").count()).toBe(0);
    expect(await cards.first().locator(".watch-request-apps").count()).toBe(0);
    expect(await cards.first().locator(".watch-request-menubar").textContent()).toBe(says);
    expect(await cards.first().locator(".watch-approve").getAttribute("title")).toBe(apps);
    // With an app: both.
    expect(await cards.nth(1).locator(".watch-request-app").allTextContents()).toEqual(["com.apple.Safari"]);
    expect(await cards.nth(1).locator(".watch-request-menubar").textContent()).toBe(says);
    if (!chinese) await shot(page, "watch-dark-menubar-request");
  }
  // A request for apps only has no such line.
  const page = await open({ computer: computer({ actions: record(10 * 60000), requests: [waiting(5000)] }) });
  await expect.poll(() => chip(page).isVisible()).toBe(true);
  await chip(page).click();
  await expect.poll(() => page.locator(".watch-approvals .watch-request").count()).toBe(1);
  expect(await page.locator(".watch-request-menubar").count()).toBe(0);
});

scene("a request from an MCP client Shifu did not start says so and names no task", async (open) => {
  const requests = [waiting(5000, { conversation: "mcp-client", title: null, task: null, standalone: true })];
  const page = await open({ computer: computer({ actions: record(10 * 60000), requests }) });
  await expect.poll(() => chip(page).isVisible()).toBe(true);
  await chip(page).click();
  const card = page.locator(".watch-approvals .watch-request");
  await expect.poll(() => card.count()).toBe(1);
  expect(await card.locator(".watch-request-who").textContent()).toBe("MCP client not started by Shifu");
  expect(await card.locator(".watch-request-home").textContent()).toBe("not tied to a task");
});

scene("while stopped a request can be denied but not approved", async (open) => {
  const page = await open({ computer: computer({ actions: record(10 * 60000), requests: [waiting(5000)],
    control: { v: 1, stopped: true, stoppedAt: new Date().toISOString(), stopGeneration: 2, overlay: true } }) });
  await expect.poll(() => chip(page).isVisible()).toBe(true);
  expect(await chip(page).getAttribute("data-state")).toBe("stopped");
  await chip(page).click();
  const card = page.locator(".watch-approvals .watch-request");
  await expect.poll(() => card.count()).toBe(1);
  expect(await card.locator(".watch-approve").isDisabled()).toBe(true);
  expect(await card.locator(".watch-deny").isDisabled()).toBe(false);
});
