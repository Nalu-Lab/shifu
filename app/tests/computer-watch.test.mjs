// Run with SHIFU_TEST_CONNECTOR. Computer use, the watch view (docs/design/computer-use.md, PR E): a button that stays
// in the window's top-right corner (#406), an icon until a conversation of the task on screen acts on the Mac, a
// request waits or computer use is stopped; its panel shows the record (newest first, by conversation, before/after
// screenshots, and what the person answered), Stop and Resume, the agent-cursor switch, the hotkey's state and the
// requests. The real main.ts in a headless browser, against a small backend that serves
// tests/fixtures/computer-actions.jsonl. SHIFU_SHOTS=<dir> saves pictures, in the dark and light themes.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";
import { openBell } from "./open-bell.mjs";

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

/** What macOS calls the apps of these scenes' requests; the backend looks it up when the person answers. */
const names = { "com.apple.finder": "Finder", "com.apple.TextEdit": "TextEdit", "com.apple.Notes": "Notes" };

const LIGHT = { bg: "#f6f5f2", text: "#26272b", accent: "#2f6fd6" };

/** Loads main.ts against a backend whose computer use is `computer` (actions, control, hotkey), in a window of `size`.
 *  `layouts` holds a task's saved tabs, `stored` what the window remembers, `unread` a task's news. */
async function start(browser, server, { computer, theme, reducedMotion = "no-preference", current = "t-release", agents: people = agents(), tasks = [release, solo], chinese = false,
  size = { width: 1280, height: 780 }, layouts = {}, stored = {}, unread = {} }) {
  const context = await browser.newContext({ viewport: size, deviceScaleFactor: 2, reducedMotion });
  const page = await context.newPage();
  page.on("pageerror", (e) => console.error("page error:", e.message));
  await page.route("**/computer-watch-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "computer-watch-fixture");
  const remembered = { ...stored, ...(theme ? { "shifu.theme": theme } : {}) };
  await page.evaluate((all) => { for (const [key, value] of Object.entries(all)) localStorage.setItem(key, JSON.stringify(value)); }, remembered);
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ agents: people, file: { current, tasks }, computer, layouts, unread })};
    window.__state = state;
    // The page's clock for presses, which a scene can move on (settle) or hold (hold).
    const real = performance.now.bind(performance);
    const clock = window.__clock = { ahead: 0, held: null };
    performance.now = () => clock.held ?? real() + clock.ahead;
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
        case "layout_load": return state.layouts[args.taskId] ?? null;
        case "task_set_current": state.file.current = args.id; return copy(state.file);
        case "term_attach": return { "claude-r": 1, "codex-r": 2, "kimi-s": 3 }[args.name] ?? 9;
        case "computer_watch_get": return snapshot();
        case "computer_control_set": {
          const c = state.computer.control;
          // As computerwatch.rs: Resume names the Stop it was given for; a Stop can fail to write the switch.
          if (args.stopped === false && args.generation !== c.stopGeneration) throw "Stopped again before this Resume";
          if (args.stopped === true && state.failStop) throw "control.json: Permission denied (os error 13)";
          if (args.stopped === false && state.failResume) throw "control.json: Permission denied (os error 13)";
          if (args.stopped === true) {
            if (!c.stopped) c.stoppedAt = new Date().toISOString();
            c.stopped = true; c.stopGeneration = (Number.isSafeInteger(c.stopGeneration) ? c.stopGeneration : 0) + 1; state.computer.controlError = null;
          }
          if (args.stopped === false) { c.stopped = false; c.stoppedAt = null; }
          if (typeof args.overlay === "boolean") c.overlay = args.overlay;
          return snapshot();
        }
        case "computer_grant_answer": {
          // As computerwatch.rs: approving is refused while stopped; either answer takes the request off the list, and
          // is a line of the record, unless that cannot be written.
          if (args.approve && state.computer.control.stopped) throw "Computer use is stopped";
          const asked = (state.computer.requests ?? []).find((r) => r.id === args.id);
          state.computer.requests = (state.computer.requests ?? []).filter((r) => r !== asked);
          if (state.recordFails) return { ...snapshot(), recordError: state.recordFails };
          if (asked) state.computer.actions = [...(state.computer.actions ?? []), { v: 1, id: asked.id, at: new Date().toISOString(), conversation: asked.conversation,
            kind: args.approve ? "approved" : "denied", answeredBy: "app", apps: asked.apps.map((bundleId) => ({ bundleId, name: ${JSON.stringify(names)}[bundleId] ?? null })),
            foreground: asked.foreground, menubar: asked.menubar === true, durationSeconds: asked.durationSeconds }];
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
        case "task_record_new": return {};
        case "task_record_unread": return state.unread[args.id] ?? { total: 0, events: [] };
        case "remote_macs_load": return [];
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
  // The front conversation's terminal takes the keyboard once it is laid out. A scene starts after that, as a person
  // does: it would take the scene's keys, and close a drawer opened before it.
  if (tasks.some((t) => t.id === current && t.agents.length)) {
    await page.waitForFunction(() => document.activeElement?.matches(".xterm-helper-textarea"), null, { timeout: 5000 });
  }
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
/** What the button says now: idle, acting, asking, stopped or failed. */
const state = (page) => chip(page).getAttribute("data-state");
const panel = (page) => page.locator(".watch-panel");
/** Holds the page's clock for presses (`performance.now()`) where it is, so a slow machine is no slower for a scene;
 *  `hold(page, 500)` moves it on by that many milliseconds, and `hold(page, null)` lets it go. */
const hold = (page, more = 0) => page.evaluate((ms) => {
  window.__clock.held = ms === null ? null : performance.now() + ms;
}, more);
/** What just changed is drawn, and what notices it has run: that comes with the frame. */
const drawn = (page) => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
/** An answer button takes no press that begins within onetap.ts SETTLE_MS of the cards moving, scrolling or appearing
 *  with the panel (#457). A scene about something else moves the page's clock past that, with the panel at rest. */
const settle = async (page) => {
  await drawn(page);
  await page.evaluate(async () => {
    await Promise.all(document.querySelector(".watch-panel").getAnimations().map((slide) => slide.finished));
    window.__clock.ahead += 700;
  });
};
/** Presses an answer as a person does: brought into view, and a moment later. */
const tap = async (page, button) => {
  await button.scrollIntoViewIfNeeded();
  await settle(page);
  await button.click();
};
/** The answers sent since the last look. */
const answered = (page) => page.evaluate(() => (window.__calls.computer_grant_answer ?? []).splice(0));
const centre = (box) => [box.x + box.width / 2, box.y + box.height / 2];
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
    await expect.poll(() => state(page)).toBe("acting");
    // b2 is the newest action; a3, newer, was refused and does not count.
    expect(await chip(page).locator(".watch-chip-name").textContent()).toBe("Merge the PR");
    expect(await chip(page).locator(".watch-chip-app").textContent()).toBe("Safari");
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
    // Stopped shows whatever task is on screen, long after the last action, and no row appears for it.
    await page.locator('.task[data-task-id="t-solo"] .row-task').click();
    await expect.poll(() => page.locator(".agent-tab").allTextContents()).toEqual(["Downloads"]);
    expect(await state(page)).toBe("stopped");
    expect(await page.locator(".team-bar").isVisible()).toBe(false);
    await shot(page, `watch-${tone}-6-stopped-chip`, barClip);
    // Resume: the person's, here; the button is an icon again once nothing acts.
    await page.locator(".watch-stop").click();
    await expect.poll(() => page.locator(".watch-stop-label").textContent()).toBe("Stop computer use");
    expect(await page.locator(".watch-stop-note").textContent()).toBe("Resumed. Earlier permissions stay withdrawn; each task has to ask again.");
    expect(await page.evaluate("window.__calls.computer_control_set")).toEqual([{ stopped: true }, { stopped: false, generation: 1 }]);
    await expect.poll(() => state(page), { timeout: 8000 }).toBe("idle");
  });
}

scene("the button is an icon again after a few quiet seconds, and only the task on screen lights it", async (open) => {
  const page = await open({ computer: computer() });
  await expect.poll(() => state(page)).toBe("acting");
  const shown = Date.now();
  await expect.poll(() => state(page), { timeout: 7000 }).toBe("idle");
  expect(Date.now() - shown).toBeGreaterThan(2500);
  expect(await chip(page).isVisible()).toBe(true);
  // kimi-s acted in another task: it does not light this one's button.
  const kimi = computer({ actions: record(800, (a) => a.conversation === "kimi-s") });
  const other = await open({ computer: kimi });
  await other.waitForTimeout(600);
  expect(await state(other)).toBe("idle");
  // Over the Progress page no task is on screen: whoever acts lights it.
  await progress(other).click();
  expect(await state(other)).toBe("acting");
  expect(await chip(other).locator(".watch-chip-name").textContent()).toBe("Downloads");
  await other.locator('.row[data-agent="claude-r"]').click();
  await expect.poll(() => state(other)).toBe("idle");
  await other.locator('.task[data-task-id="t-solo"] .row-task').click();
  await expect.poll(() => state(other)).toBe("acting");
  const none = await open({ computer: kimi, current: null });
  await expect.poll(() => state(none)).toBe("acting");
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
  await expect.poll(() => state(page)).toBe("acting");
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
  await progress(quiet).click();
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
    // Nobody acts (the last action is old): the button speaks only of the requests.
    const page = await open({ computer: computer({ actions: record(10 * 60000), requests }), theme });
    await expect.poll(() => state(page)).toBe("asking");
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

    await tap(page, cards.first().locator(".watch-approve"));
    await expect.poll(() => cards.count()).toBe(1);
    await tap(page, cards.first().locator(".watch-deny"));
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
    await settle(page);
    await page.mouse.move(...centre(await button.boundingBox()));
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
  await openBell(page);
  for (const pressed of [button, page.locator(".waiting .wait-reply button:visible").first()]) {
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
  await expect.poll(() => state(page)).toBe("asking");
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
    await expect.poll(() => state(page)).toBe("asking");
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
  await expect.poll(() => state(page)).toBe("asking");
  await chip(page).click();
  await expect.poll(() => page.locator(".watch-approvals .watch-request").count()).toBe(1);
  expect(await page.locator(".watch-request-menubar").count()).toBe(0);
});

scene("a request from an MCP client Shifu did not start says so and names no task", async (open) => {
  const requests = [waiting(5000, { conversation: "mcp-client", title: null, task: null, standalone: true })];
  const page = await open({ computer: computer({ actions: record(10 * 60000), requests }) });
  await expect.poll(() => state(page)).toBe("asking");
  await chip(page).click();
  const card = page.locator(".watch-approvals .watch-request");
  await expect.poll(() => card.count()).toBe(1);
  expect(await card.locator(".watch-request-who").textContent()).toBe("MCP client not started by Shifu");
  expect(await card.locator(".watch-request-home").textContent()).toBe("not tied to a task");
});

scene("while stopped a request can be denied but not approved", async (open) => {
  const page = await open({ computer: computer({ actions: record(10 * 60000), requests: [waiting(5000)],
    control: { v: 1, stopped: true, stoppedAt: new Date().toISOString(), stopGeneration: 2, overlay: true } }) });
  await expect.poll(() => state(page)).toBe("stopped");
  // The button says that it is stopped; its name, that a request waits all the same.
  expect(await chip(page).getAttribute("aria-label")).toBe("Computer use stopped: no agent can act on this Mac until you resume; 1 request waiting");
  await chip(page).click();
  const card = page.locator(".watch-approvals .watch-request");
  await expect.poll(() => card.count()).toBe(1);
  expect(await card.locator(".watch-approve").isDisabled()).toBe(true);
  expect(await card.locator(".watch-deny").isDisabled()).toBe(false);
});

// ---------- the button in the corner, and what the person answered (#406) ----------

const team = { ...release, mode: "team" };
/** Nobody acted for a while. */
const quiet = (overrides = {}) => computer({ actions: record(10 * 60000), ...overrides });
const finderAndNotes = (overrides = {}) => waiting(5000, { apps: ["com.apple.finder", "com.apple.Notes"], durationSeconds: 3600, ...overrides });
/** An agent of the task `t-release` acts in `app` now. */
const act = (page, app) => page.evaluate((name) => {
  window.__state.computer.actions.push({ v: 1, id: `act ${name}`, at: new Date().toISOString(), conversation: "claude-r", task: "t-release", app: name,
    kind: "click", summary: 'click "Run"', ok: true, verification: "verified", before: null, after: null, error: null });
  return window.__push();
}, app);
const progress = (page) => page.locator(".tool-rail").getByRole("button", { name: "Progress" });
/** Requests reach the page as the backend's watcher sends them. */
const ask = (page, ...requests) => page.evaluate((all) => { window.__state.computer.requests = all; return window.__push(); }, requests);
const engine = (page) => page.context().browser().browserType().name();

/** Where the button is, whether it is the topmost thing there, which controls and tabs it lies over (of the part of
 *  them that shows), and where the controls beside it are. */
const place = (page) => page.evaluate(async () => {
  // As the next frame shows it: what a change does to the rows is applied with the frame, not at once.
  await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  const shown = (e) => {
    const b = e.getBoundingClientRect();
    const box = { left: b.left, top: b.top, right: b.right, bottom: b.bottom };
    for (let p = e.parentElement; p; p = p.parentElement) {
      if (getComputedStyle(p).overflow === "visible") continue;
      const clip = p.getBoundingClientRect();
      Object.assign(box, { left: Math.max(box.left, clip.left), top: Math.max(box.top, clip.top), right: Math.min(box.right, clip.right), bottom: Math.min(box.bottom, clip.bottom) });
    }
    return box;
  };
  const button = document.querySelector(".watch-chip");
  const box = shown(button);
  const covered = !document.querySelector(".progress-page").hidden;
  const around = covered ? ".sidebar, .progress-page > *"
    : document.querySelector(".agent-drawer:not([hidden])") ? ".sidebar, .team-bar button, .agent-drawer-head > *"
    : ".sidebar, .dv-tab, .dv-tabs-overflow-dropdown-default, .group-actions button, .team-bar button, .since-looked, .empty > *";
  const over = [...document.querySelectorAll(around)].filter((e) => {
    const b = shown(e);
    return b.right - b.left > 0.5 && b.bottom - b.top > 0.5 && Math.min(b.right, box.right) - Math.max(b.left, box.left) > 0.1
      && Math.min(b.bottom, box.bottom) - Math.max(b.top, box.top) > 0.1;
  }).map((e) => e.className);
  // Its own words end inside it.
  for (const e of button.children) if (e.getClientRects().length && e.getBoundingClientRect().right > box.right) over.push(`beside it: ${e.className}`);
  const left = (e) => Math.round(e.getBoundingClientRect().left);
  return { ...box, width: box.right - box.left, onTop: document.elementFromPoint((box.left + box.right) / 2, (box.top + box.bottom) / 2) === button, over,
    beside: [...document.querySelectorAll(".team-end:not([hidden]) button, .group-actions button")].map(left), tabsTop: document.querySelector(".dock-area").getBoundingClientRect().top,
    scrollsUnder: covered && document.querySelector(".progress-page").getBoundingClientRect().top + document.querySelector(".progress-page").clientTop < box.bottom };
});

scene("the button stays in the corner of all four screens: a request comes, is approved, and the panel shows the answer", async (open) => {
  const screens = {
    "several conversations": { tasks: [team, solo] },
    "one conversation": { current: "t-solo" },
    "no task": { current: null },
    "the Progress page": { current: "t-solo" },
  };
  for (const [screen, opts] of Object.entries(screens)) {
    const page = await open({ computer: quiet(), ...opts });
    if (opts.current !== null) await page.locator(".agent-tab").first().waitFor();
    if (screen === "the Progress page") await progress(page).click();
    // Nothing happens: an icon as wide as Split and + are, on no row of its own, over nothing.
    await expect.poll(() => state(page), screen).toBe("idle");
    expect(await chip(page).locator(".watch-chip-icon").isVisible(), screen).toBe(true);
    expect(await chip(page).locator(".watch-orb").isVisible(), screen).toBe(false);
    expect(await page.locator(".team-bar").isVisible(), screen).toBe(screen === "several conversations");
    const quietly = await place(page);
    expect(quietly, screen).toMatchObject({ width: 24, onTop: true, over: [], scrollsUnder: false });
    expect(quietly.top, screen).toBeLessThan(12);
    await page.evaluate(() => { window.__button = document.querySelector(".watch-chip"); });

    // A request: the button says so. It grows to the left; its right end and the buttons beside it stay put, and so do
    // the tabs under it.
    await ask(page, finderAndNotes());
    await expect.poll(() => state(page), screen).toBe("asking");
    expect(await chip(page).locator(".watch-chip-name").isVisible(), screen).toBe(true);
    expect(await chip(page).getAttribute("aria-label"), screen).toBe("Computer use: 1 request waiting");
    const asking = await place(page);
    expect(asking, screen).toMatchObject({ onTop: true, over: [], scrollsUnder: false, right: quietly.right, top: quietly.top, beside: quietly.beside, tabsTop: quietly.tabsTop });
    expect(asking.width, screen).toBeGreaterThan(100);

    // A click opens the panel, below the button, over the Progress page too.
    await chip(page).click();
    await expect.poll(() => panel(page).isVisible(), screen).toBe(true);
    await page.waitForTimeout(300);
    expect(await chip(page).getAttribute("aria-expanded"), screen).toBe("true");
    expect((await panel(page).boundingBox()).y, screen).toBeGreaterThan(asking.bottom);
    await tap(page, page.locator(".watch-approve"));
    // Answered: the same button in the same place, an icon again, and the panel shows what was approved.
    await expect.poll(() => state(page), screen).toBe("idle");
    expect(await place(page), screen).toEqual(quietly);
    expect(await page.evaluate(() => window.__button === document.querySelector(".watch-chip")), screen).toBe(true);
    await expect.poll(() => page.locator(".watch-answer .watch-what").allTextContents(), screen).toEqual(["You approved Finder and Notes for 60 minutes"]);
    // Another click closes the panel, a third opens it again on the same record.
    await chip(page).click();
    await expect.poll(() => panel(page).isVisible(), screen).toBe(false);
    expect(await chip(page).getAttribute("aria-expanded"), screen).toBe("false");
    await chip(page).click();
    await expect.poll(() => page.locator(".watch-answer .watch-what").count(), screen).toBe(1);
    expect(await page.locator(".progress-page").isVisible(), screen).toBe(screen === "the Progress page");
    if (screen !== "the Progress page") continue;
    // Off the page again, it is back in the tab strip, over none of its buttons.
    await page.locator('.row[data-agent="kimi-s"]').click();
    await expect.poll(() => page.locator(".progress-page").isVisible()).toBe(false);
    expect(await place(page)).toMatchObject({ width: 24, onTop: true, over: [] });
  }
});

scene("the row over the tabs takes the button along: what came in since you looked, and a second conversation's bar", async (open) => {
  const news = { total: 1, events: [{ at: Math.floor(Date.now() / 1000) - 20, kind: "reported", from: "kimi-s", to: null, text: "Sorted" }] };
  const page = await open({ computer: quiet(), current: "t-solo", stored: { "shifu.seenTasks": { "t-solo": 1000 } }, unread: { "t-solo": news } });
  const level = () => page.evaluate(() => {
    const middle = (s) => { const b = document.querySelector(s).getBoundingClientRect(); return (b.top + b.bottom) / 2; };
    return middle(".watch-chip") - middle(document.querySelector(".team-bar").hidden ? ".group-actions button" : ".team-end button");
  });
  await page.locator(".since-looked").waitFor();
  // In the tab strip, wherever the strip is.
  await expect.poll(async () => (await place(page)).tabsTop).toBeGreaterThan(20);
  expect(await level()).toBe(0);
  expect(await place(page)).toMatchObject({ onTop: true, over: [] });
  // With no team bar above it, the activity title must clear the window controls when the sidebar folds.
  const title = page.locator(".since-looked-title");
  const inset = () => page.locator(".since-looked").evaluate((el) => getComputedStyle(el).paddingLeft);
  const fullscreen = (on) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js")
    .then(({ emit }) => emit("fullscreen-inset", { fullscreen: ${on}, top: 0 }))`);
  const normal = await inset();
  await page.locator(".side-toggle").click();
  const lights = await page.locator(".lights-drag").boundingBox();
  expect((await title.boundingBox()).x).toBeGreaterThanOrEqual(lights.x + lights.width);
  await fullscreen(true);
  await expect.poll(inset).toBe(normal);
  await fullscreen(false);
  await page.locator(".side-toggle").click();
  await expect.poll(inset).toBe(normal);
  await page.locator(".since-looked-close").click();
  await expect.poll(async () => (await place(page)).tabsTop).toBe(0);
  expect(await level()).toBe(0);
  // The task gets a second conversation, and with it a bar: the button is in the bar, and the strip needs no room for it.
  await page.evaluate(`Object.assign(window.__state.file.tasks[1], { agents: ["kimi-s", "codex-r"], mode: "team" });
    import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("tasks-changed"))`);
  await page.locator(".team-bar").waitFor();
  await expect.poll(async () => Math.abs(await level())).toBeLessThan(1);
  expect(await place(page)).toMatchObject({ onTop: true, over: [] });
  expect(await page.evaluate(() => getComputedStyle(document.querySelector(".group-actions")).marginLeft)).toBe("0px");
});

/** A saved layout of groups side by side, or one over the other. */
const groupsOf = (groups, vertical = false) => JSON.stringify({
  grid: { root: { type: "branch", data: groups.map((views, i) => ({ type: "leaf", data: { views, activeView: views[0], id: String(i + 1) }, size: 300 })), size: 660 },
    width: 900, height: 660, orientation: vertical ? "VERTICAL" : "HORIZONTAL" },
  panels: Object.fromEntries(groups.flat().map((n) => [n, { id: n, contentComponent: "terminal", tabComponent: "agent", params: { agent: n }, title: n, renderer: "always" }])),
  activeGroup: "1",
});

scene("in the narrowest window and with split groups it covers no tab and no button, and its words give way", async (open) => {
  const three = task("t-release", "Ship the release", 1, ["claude-r", "codex-r", "kimi-s"]);
  const small = { width: 720, height: 480 };
  const widestSidebar = { "shifu.fontSizes": { sidebarWidth: 520 } };
  // [what, the groups, options, whether a request is said in words, and whether the rest is: that leaves two tabs their
  //  names]
  const cases = [
    ["one group of three tabs", [["claude-r", "codex-r", "kimi-s"]], {}, true, false],
    ["one tab", [["claude-r"]], {}, true, true],
    ["two groups", [["claude-r"], ["codex-r", "kimi-s"]], {}, false, false],
    ["three groups", [["claude-r"], ["codex-r"], ["kimi-s"]], {}, false, false],
    ["one over the other", [["claude-r"], ["codex-r", "kimi-s"]], { vertical: true }, true, true],
    ["two groups beside the widest sidebar", [["claude-r"], ["codex-r", "kimi-s"]], { stored: widestSidebar }, false, false],
    ["a team's bar", [["claude-r"]], { mode: "team" }, true, true],
    ["a team's bar beside the widest sidebar", [["claude-r"]], { mode: "team", stored: widestSidebar }, false, false],
    ["two groups in a window between", [["claude-r"], ["codex-r"]], { size: { width: 950, height: 640 } }, true, true],
    ["two groups in a wide window", [["claude-r"], ["codex-r"]], { size: { width: 1280, height: 780 } }, true, true],
  ];
  for (const [what, groups, { vertical, mode, ...opts }, asks, rest] of cases) {
    const page = await open({ computer: quiet(), tasks: [{ ...three, ...(mode ? { mode } : {}) }], size: small, layouts: { "t-release": groupsOf(groups, vertical) }, ...opts });
    await expect.poll(() => page.locator(".dv-groupview").count(), what).toBe(groups.length);
    await page.waitForTimeout(300);
    const quietly = await place(page);
    expect(quietly, what).toMatchObject({ width: 24, onTop: true, over: [] });
    for (const [says, words, name] of [
      ["asking", asks, "Computer use: 1 request waiting"],
      ["acting", rest, 'Release notes is acting on Visual Studio Code: click "Run"; 1 request waiting'],
      ["stopped", rest, "Computer use stopped: no agent can act on this Mac until you resume; 1 request waiting"],
    ]) {
      if (says === "asking") await ask(page, finderAndNotes());
      else if (says === "acting") await act(page, "Visual Studio Code");
      else await page.evaluate(() => { Object.assign(window.__state.computer.control, { stopped: true, stopGeneration: 7 }); return window.__push(); });
      const at = `${what}, ${says}`;
      await expect.poll(() => state(page), at).toBe(says);
      await page.waitForTimeout(100);
      const now = await place(page);
      expect(now, at).toMatchObject({ onTop: true, over: [], right: quietly.right, top: quietly.top, beside: quietly.beside });
      // Who acts keeps its room before the app does.
      expect(await chip(page).locator(".watch-chip-name").evaluate((e) => e.clientWidth > 40), at).toBe(words);
      // Without words the orb still says it, and so does the name.
      expect(await chip(page).locator(".watch-orb").isVisible(), at).toBe(true);
      expect(now.width > 24, at).toBe(words);
      expect(await chip(page).getAttribute("aria-label"), at).toBe(name);
      if (at === "two groups, asking") await shot(page, "watch-dark-narrow-orb");
    }
    // Every button beside it can still be pressed, the list of tabs that do not fit too.
    const pressable = await page.evaluate(() => [...document.querySelectorAll(".group-actions button, .team-end button, .dv-tabs-overflow-dropdown-default")]
      .filter((e) => e.getClientRects().length).map((e) => {
        const b = e.getBoundingClientRect();
        const top = document.elementFromPoint((b.left + b.right) / 2, (b.top + b.bottom) / 2);
        return e === top || e.contains(top);
      }));
    expect(pressable.length, what).toBeGreaterThan(1);
    expect(pressable.every(Boolean), what).toBe(true);
  }
  // Dragged wider, a group has room for the words again.
  const page = await open({ computer: quiet({ requests: [finderAndNotes()] }), tasks: [three], size: small, layouts: { "t-release": groupsOf([["claude-r"], ["codex-r"]]) } });
  await expect.poll(() => state(page)).toBe("asking");
  expect(await chip(page).locator(".watch-chip-name").isVisible()).toBe(false);
  await page.setViewportSize({ width: 1280, height: 780 });
  await expect.poll(() => chip(page).locator(".watch-chip-name").isVisible()).toBe(true);
  expect(await place(page)).toMatchObject({ onTop: true, over: [] });
});

scene("a waiting request and a Stop that failed are said in full before a second tab's name", async (open) => {
  // An ordinary window with two panes, two tabs in the one in the corner.
  const three = task("t-release", "Ship the release", 1, ["claude-r", "codex-r", "kimi-s"]);
  const page = await open({ computer: quiet({ requests: [finderAndNotes()] }), tasks: [three], size: { width: 1280, height: 780 },
    layouts: { "t-release": groupsOf([["claude-r"], ["codex-r", "kimi-s"]]) } });
  const name = chip(page).locator(".watch-chip-name");
  const whole = () => name.evaluate((e) => e.clientWidth > 0 && e.scrollWidth <= e.clientWidth);
  /** How much of the tab in front in the corner shows, and how much there is of it. */
  const tab = () => page.evaluate(() => {
    const strip = document.querySelector(".watch-corner");
    const all = strip.querySelector(".dv-active-tab").getBoundingClientRect();
    const shown = strip.querySelector(".dv-tabs-container").getBoundingClientRect();
    return [Math.min(all.right, shown.right) - Math.max(all.left, shown.left), all.width].map(Math.round);
  });
  await expect.poll(() => state(page)).toBe("asking");
  expect(await name.textContent()).toBe("1 request waiting");
  await expect.poll(whole).toBe(true);
  const [seen, wide] = await tab();
  expect(seen).toBe(wide);
  expect(await place(page)).toMatchObject({ onTop: true, over: [] });
  await shot(page, "watch-dark-two-panes-asking");
  // A Stop that did not take effect needs the person as much, in a pane where two tabs would leave no word of it.
  await page.setViewportSize({ width: 1160, height: 780 });
  await page.evaluate(() => { window.__state.computer.requests = []; window.__state.failStop = true; return window.__push(); });
  await expect.poll(() => state(page)).toBe("idle");
  await chip(page).click();
  await page.locator(".watch-stop").click();
  await expect.poll(() => state(page)).toBe("failed");
  expect(await name.textContent()).toBe("Stop failed");
  await expect.poll(whole).toBe(true);
});

scene("while the window's edge is dragged, nothing is written that does not change", async (open) => {
  const three = task("t-release", "Ship the release", 1, ["claude-r", "codex-r", "kimi-s"]);
  for (const mode of [undefined, "team"]) {
    const page = await open({ computer: quiet(), tasks: [{ ...three, mode }], size: { width: 1280, height: 780 },
      layouts: { "t-release": groupsOf([["claude-r"], ["codex-r", "kimi-s"]]) } });
    await page.locator(".agent-tab").first().waitFor();
    await page.waitForTimeout(300);
    // Every place the button's width and place are written to.
    await page.evaluate(() => {
      window.__writes = [];
      const watch = new MutationObserver((all) => all.forEach((m) => {
        const own = m.target.closest(".watch-spot") ? m.attributeName : m.target.matches(".dock, .team-bar, .dv-tabs-and-actions-container, .agent-drawer-head") && m.attributeName === "style" ? "row" : null;
        if (own) window.__writes.push(own);
      }));
      watch.observe(document.querySelector(".dock"), { subtree: true, attributes: true, attributeFilter: ["style", "class", "data-place"] });
    });
    /** Twenty steps of a drag, and what they made this write. */
    const drag = async (from, to) => {
      await page.evaluate(() => { window.__writes = []; });
      for (let i = 1; i <= 20; i++) await page.setViewportSize({ width: Math.round(from + ((to - from) * i) / 20), height: 780 });
      await page.waitForTimeout(150);
      return page.evaluate(() => window.__writes);
    };
    expect(await drag(1280, 1000), "an icon").toEqual([]);
    await ask(page, finderAndNotes());
    await expect.poll(() => state(page)).toBe("asking");
    await page.waitForTimeout(100);
    expect(await drag(1000, 1280), "words that fit").toEqual([]);
    expect(await place(page)).toMatchObject({ onTop: true, over: [] });
  }
});

scene("with a conversation's drawer open and the lead gone, it takes the corner beside the drawer's own buttons", async (open) => {
  // In an ordinary window, and in the narrowest beside a wide sidebar and the widest.
  for (const sidebarWidth of [undefined, 370, 520]) {
    const page = await open({ computer: quiet(), tasks: [team, solo], ...(sidebarWidth ? { size: { width: 720, height: 480 }, stored: { "shifu.fontSizes": { sidebarWidth } } } : {}) });
    // Not with the mouse: in the narrowest window beside the widest sidebar the bar shows none of its chips.
    await page.locator(".team-chip").first().evaluate((e) => e.click());
    await page.locator(".agent-drawer").waitFor();
    expect(await place(page)).toMatchObject({ width: 24, onTop: true, over: [] });
    // One conversation left, and no bar: the drawer covers the tab strip.
    await page.evaluate(`Object.assign(window.__state.file.tasks[0], { agents: ["codex-r"] });
      window.__state.agents = window.__state.agents.filter((a) => a.name !== "claude-r");
      import("/node_modules/@tauri-apps/api/event.js").then(async ({ emit }) => {
        await emit("agents", { seq: 99, agents: window.__state.agents });
        await emit("tasks-changed");
      })`);
    await expect.poll(() => page.locator(".team-bar").isVisible()).toBe(false);
    await page.waitForTimeout(200);
    expect(await place(page)).toMatchObject({ width: 24, onTop: true, over: [] });
    await ask(page, finderAndNotes());
    await expect.poll(() => state(page)).toBe("asking");
    expect(await place(page)).toMatchObject({ onTop: true, over: [] });
    expect(await chip(page).locator(".watch-chip-name").isVisible()).toBe(!sidebarWidth);
    await page.locator(".agent-drawer-close").click();
    await expect.poll(() => page.locator(".agent-drawer").isVisible()).toBe(false);
    expect(await place(page)).toMatchObject({ onTop: true, over: [] });
  }
});

scene("a press on the button counts although the last request is answered meanwhile, and nothing but a press opens the panel", async (open) => {
  const page = await open({ computer: quiet({ requests: [finderAndNotes()] }), current: "t-solo" });
  await expect.poll(() => state(page)).toBe("asking");
  const box = await chip(page).boundingBox();
  // On the first of its words, where the icon does not reach.
  await page.mouse.move(box.x + 30, box.y + box.height / 2);
  await page.mouse.down();
  await ask(page);
  await expect.poll(() => state(page)).toBe("idle");
  await page.waitForTimeout(50);
  await page.mouse.up();
  await expect.poll(() => panel(page).isVisible()).toBe(true);
  // The press over, it is as narrow as the icon.
  await expect.poll(async () => (await chip(page).boundingBox()).width).toBe(24);
  await page.locator(".watch-close").click();

  // A request, a Stop and a failed Stop leave the keyboard where it is, and the panel closed.
  await page.locator(".side-search input").focus();
  const typing = () => page.evaluate(() => document.activeElement?.matches(".side-search input"));
  for (const [says, change] of [
    ["asking", () => ask(page, finderAndNotes())],
    ["stopped", () => page.evaluate(() => { Object.assign(window.__state.computer.control, { stopped: true, stopGeneration: 7 }); return window.__push(); })],
  ]) {
    await change();
    await expect.poll(() => state(page)).toBe(says);
    expect(await typing()).toBe(true);
    expect(await panel(page).isVisible()).toBe(false);
  }
});

scene("the keyboard reaches the button, opens the panel and comes back to the button", async (open) => {
  for (const opts of [{ tasks: [team, solo] }, { current: "t-solo" }, { current: null }]) {
    const page = await open({ computer: quiet({ requests: [finderAndNotes()] }), ...opts });
    await expect.poll(() => state(page)).toBe("asking");
    // From the sidebar on. In WebKit Tab passes over buttons, as on a Mac by default, and Option+Tab does not.
    const next = engine(page) === "webkit" ? "Alt+Tab" : "Tab";
    const reached = () => page.evaluate(() => document.activeElement === document.querySelector(".watch-chip"));
    await page.locator(".side-search input").focus();
    for (let i = 0; i < 60 && !(await reached()); i++) await page.keyboard.press(next);
    expect(await reached()).toBe(true);
    await page.keyboard.press("Enter");
    await expect.poll(() => panel(page).isVisible()).toBe(true);
    await expect.poll(() => page.locator(".watch-stop").evaluate((e) => e === document.activeElement)).toBe(true);
    await page.keyboard.press("Escape");
    await expect.poll(() => panel(page).isVisible()).toBe(false);
    expect(await reached()).toBe(true);
  }
});

scene("what the person answered is in the panel with its time, and nobody acts because of it", async (open) => {
  // mail-x has done nothing here, and its request is denied: that denial is all the record has of it.
  const requests = [finderAndNotes(), finderAndNotes({ id: "1796637900000-ffffffff", conversation: "mail-x", title: "Mail", apps: ["com.example.unknown"], menubar: true, foreground: true })];
  for (const [chinese, waits, approved, denied] of [
    [false, "Computer use: 2 requests waiting", "You approved Finder and Notes for 60 minutes", "You denied com.example.unknown and the menu bar"],
    [true, "电脑操作：2 个请求待批准", "你批准了 Finder 和 Notes，60 分钟", "你拒绝了 com.example.unknown 和菜单栏"],
  ]) {
    const page = await open({ computer: quiet({ requests }), chinese });
    await expect.poll(() => state(page)).toBe("asking");
    expect(await chip(page).getAttribute("aria-label")).toBe(waits);
    await chip(page).click();
    const cards = page.locator(".watch-approvals .watch-request");
    await tap(page, cards.first().locator(".watch-approve"));
    await expect.poll(() => cards.count()).toBe(1);
    await tap(page, cards.first().locator(".watch-deny"));
    await expect.poll(() => cards.count()).toBe(0);
    const groups = page.locator(".watch-group");
    await expect.poll(() => groups.first().locator(".watch-what").allTextContents()).toEqual([denied]);
    expect(await page.locator(".watch-group-name").allTextContents()).toEqual(["mail-x", "Release notes", "Downloads", "Merge the PR"]);
    // Newest first among its steps, of which the number beside the name counts only the steps.
    expect(await groups.nth(1).locator(".watch-what").allTextContents()).toEqual([approved, "press ⌘S", "type 42 characters", 'click "New Document"']);
    expect(await groups.nth(1).locator(".watch-group-count").textContent()).toBe("3");
    expect(await groups.first().locator(".watch-group-count").count()).toBe(0);
    const answer = groups.nth(1).locator(".watch-answer");
    expect(await answer.locator(".watch-when").textContent()).toMatch(/^\d\d:\d\d:\d\d$/);
    expect(await answer.locator(".watch-badge, .watch-shots").count()).toBe(0);
    expect((await answer.locator(".watch-what").getAttribute("title")).split("\n").slice(0, 2)).toEqual(["com.apple.finder", "com.apple.Notes"]);
    // Just answered, and nobody acts.
    expect(await state(page)).toBe("idle");
    expect(await panel(page).getAttribute("data-state")).toBe("idle");
    // The unreadable lines are the fixture's two: an answer is not one.
    expect(await page.locator(".watch-skipped").textContent()).toMatch(/^2 /);
  }

  // The answer counts although its line could not be written, and the person is told, with the sidebar and its
  // notices hidden too.
  const page = await open({ computer: quiet({ requests: [requests[0]] }) });
  await page.locator(".side-toggle").click();
  await expect.poll(() => page.locator(".sidebar").isVisible()).toBe(false);
  const note = page.locator(".watch-answer-note");
  const failure = "Your answer counts, but it could not be written to the record: No space left on device";
  await page.evaluate((text) => { window.__state.recordFails = text; }, failure);
  await chip(page).click();
  expect(await note.isVisible()).toBe(false);
  // Scrolled until only the card's buttons show of it, the note comes into view all the same.
  await page.locator(".watch-approve").evaluate((e) => e.scrollIntoView({ block: "start" }));
  await tap(page, page.locator(".watch-approve"));
  await expect.poll(() => note.textContent()).toBe(failure);
  await expect.poll(() => note.evaluate((e) => {
    const [own, body] = [e.getBoundingClientRect(), e.closest(".watch-body").getBoundingClientRect()];
    return own.height > 0 && own.top >= body.top - 1 && own.bottom <= body.bottom + 1;
  })).toBe(true);
  expect(await note.getAttribute("role")).toBe("status");
  expect(await page.locator(".watch-request").count()).toBe(0);
  expect(await page.locator(".watch-answer").count()).toBe(0);
  // Until the next answer, which is written.
  await page.evaluate(() => { window.__state.recordFails = null; });
  await ask(page, requests[1]);
  await tap(page, page.locator(".watch-deny"));
  await expect.poll(() => page.locator(".watch-answer").count()).toBe(1);
  expect(await note.isVisible()).toBe(false);
});

// One press answers one request, the one it began on (the review of #406): answering a card brings the next one up.
const [one, two] = [finderAndNotes({ id: "1796637845000-00000001" }), finderAndNotes({ id: "1796637845000-00000002", conversation: "codex-r", title: "Merge the PR" })];
const refusal = "The list just changed. Nothing was answered.";

for (const [name, button, approve] of [["Approve", ".watch-approve", true], ["Deny", ".watch-deny", false]]) {
  scene(`a double click on ${name} answers one request, not the next one that comes up under the pointer`, async (open) => {
    const page = await open({ computer: quiet() });
    await chip(page).click();
    const cards = page.locator(".watch-approvals .watch-request");
    // Its second click soon and late, and a second click at once that the system does not count as a double click's.
    for (const [second, count, late] of [["double click", 2, false], ["slow double click", 2, true], ["two clicks", 1, false]]) {
      await ask(page, one, two);
      await expect.poll(() => cards.count()).toBe(2);
      await settle(page);
      const at = centre(await cards.first().locator(button).boundingBox());
      await page.mouse.move(...at);
      await hold(page);
      await page.mouse.down();
      await page.mouse.up();
      await expect.poll(() => cards.count()).toBe(1);
      // The other request's button is where the first one's was.
      expect(await page.evaluate(([x, y]) => {
        const under = document.elementFromPoint(x, y);
        return `${under.closest(".watch-request")?.dataset.id} .${under.className}`;
      }, at), second).toBe(`${two.id} ${button}`);
      if (late) await hold(page, 700);
      await page.mouse.down({ clickCount: count });
      await page.mouse.up({ clickCount: count });
      await page.waitForTimeout(50);
      expect(await answered(page), second).toEqual([{ id: one.id, approve }]);
      expect(await cards.count(), second).toBe(1);
      expect(await page.locator(".watch-request-moved").textContent(), second).toBe(refusal);
      await hold(page, null);
    }
    // A press of its own, once it has been there for a moment, answers it.
    await tap(page, cards.first().locator(button));
    await expect.poll(() => cards.count()).toBe(0);
    expect(await answered(page)).toEqual([{ id: two.id, approve }]);
  });
}

scene("whatever moves the cards while an answer is held down, it answers nothing and says so; a card that did not change stays the same", async (open) => {
  const page = await open({ computer: quiet() });
  await chip(page).click();
  // Listed oldest first: one above, one below.
  const [older, newer] = [-60000, 60000].map((ms) => ({ ...two, id: `1796637845000-0000000${ms < 0 ? 3 : 4}`, createdAt: new Date(Date.parse(one.createdAt) + ms).toISOString() }));
  const card = page.locator(`.watch-request[data-id="${one.id}"]`);
  const said = card.locator(".watch-request-moved");
  const event = (name, payload) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then((all) => all.emit(${JSON.stringify(name)}, ${JSON.stringify(payload)}))`);
  const scrollTo = (top) => page.locator(".watch-body").evaluate((e, y) => { e.scrollTop = y; }, top);
  const cards = page.locator(".watch-request");
  /** Whether the card's button is the very one last pressed. */
  const same = (answer) => card.locator(answer).evaluate((b) => b === window.__pressed);
  /** Holds `answer` of the first card through `change`, lets it go and expects no answer; the pointer goes along with
   *  the button when it `follows`. */
  const held = async (what, answer, change, { follows = true, moves = true } = {}) => {
    const button = card.locator(answer);
    await expect.poll(() => cards.count(), what).toBe(1);
    await settle(page);
    await button.evaluate((b) => { window.__pressed = b; });
    const before = centre(await button.boundingBox());
    await page.mouse.move(...before);
    await page.mouse.down();
    await change();
    await drawn(page);
    const after = centre(await button.boundingBox());
    expect(after[1] !== before[1], what).toBe(moves);
    if (follows) await page.mouse.move(...after);
    await page.mouse.up();
    await page.waitForTimeout(50);
    expect(await answered(page), what).toEqual([]);
    // The same button, so its click arrives, in WebKit too: refused, and said so where it was pressed.
    expect(await same(answer), what).toBe(true);
    expect(await said.textContent(), what).toBe(follows ? refusal : "");
  };
  await ask(page, one);
  await held("a request above, the pointer still", ".watch-approve", () => ask(page, older, one), { follows: false });
  await ask(page, one);
  await held("a request above", ".watch-approve", () => ask(page, older, one));
  await ask(page, one);
  await expect.poll(() => cards.count()).toBe(1);
  // Nor is it made anew when the other one goes, or it would lose what it says.
  expect(await same(".watch-approve")).toBe(true);
  expect(await said.textContent()).toBe(refusal);
  await held("a request below", ".watch-approve", () => ask(page, one, newer), { moves: false });
  await ask(page, one);
  await held("a scroll", ".watch-approve", () => scrollTo(6));
  await scrollTo(0);
  // A Stop that failed says so above the cards.
  await held("a note above the cards", ".watch-approve", () => event("computer-stop-failed", "control.json: Permission denied (os error 13)"));
  // So does a Resume, where a shorter note was: nothing else changes its size. While stopped a request can be denied.
  await page.evaluate(() => { window.__state.computer.control = { v: 1, stopped: true, stopGeneration: 2 }; window.__state.failResume = true; window.__push(); });
  await expect.poll(() => card.locator(".watch-approve").isDisabled()).toBe(true);
  await held("a longer note above the cards", ".watch-deny", () => page.evaluate(() => document.querySelector(".watch-stop").click()));
  // Nor does a request beside it take the keyboard from it. A press after a moment counts, and takes back what was said.
  await card.locator(".watch-deny").focus();
  await ask(page, older, one, newer);
  await expect.poll(() => cards.count()).toBe(3);
  expect(await card.locator(".watch-deny").evaluate((b) => document.activeElement === b)).toBe(true);
  await tap(page, page.locator(`.watch-request[data-id="${older.id}"] .watch-deny`));
  await expect.poll(() => said.textContent()).toBe("");
  expect(await answered(page)).toEqual([{ id: older.id, approve: false }]);
});

scene("half a second after the cards appeared a press answers nothing and says so; a moment later it counts, and so does a click without a press", async (open) => {
  const page = await open({ computer: quiet({ requests: [one, two] }) });
  await hold(page);
  await chip(page).click();
  await page.waitForTimeout(300);
  const cards = page.locator(".watch-approvals .watch-request");
  const approve = cards.first().locator(".watch-approve");
  const height = (await cards.first().boundingBox()).height;
  await hold(page, 500);
  await approve.click();
  await page.waitForTimeout(50);
  expect(await answered(page)).toEqual([]);
  expect(await cards.first().locator(".watch-request-moved").textContent()).toBe(refusal);
  // Saying so moves nothing, which would have the next press refused as well.
  expect((await cards.first().boundingBox()).height).toBe(height);
  await shot(page, "watch-answer-refused");
  await hold(page, 110);
  await approve.click();
  await expect.poll(() => cards.count()).toBe(1);
  expect(await answered(page)).toEqual([{ id: one.id, approve: true }]);
  // A screenshot shown large lies over the cards, and a click takes it away: the next one there is no answer either.
  await hold(page, 700);
  const at = centre(await approve.boundingBox());
  await page.locator(".watch-thumb").first().evaluate((e) => e.click());
  await expect.poll(() => page.locator(".watch-lightbox").isVisible()).toBe(true);
  await page.mouse.click(...at);
  expect(await page.locator(".watch-lightbox").isVisible()).toBe(false);
  await hold(page, 500);
  await page.mouse.click(...at);
  await page.waitForTimeout(50);
  expect(await answered(page)).toEqual([]);
  expect(await cards.first().locator(".watch-request-moved").textContent()).toBe(refusal);
  // An assistive tool's click has no press, and counts at once.
  await page.evaluate(() => document.querySelector(".watch-deny").click());
  await expect.poll(() => cards.count()).toBe(0);
  expect(await answered(page)).toEqual([{ id: two.id, approve: false }]);
});

scene("Enter held down on the button in the corner opens the panel and presses nothing in it", async (open) => {
  for (const [stopped, sent] of [[true, { stopped: false, generation: 2 }], [false, { stopped: true }]]) {
    const page = await open({ computer: quiet(stopped ? { control: { v: 1, stopped: true, stoppedAt: new Date().toISOString(), stopGeneration: 2 } } : {}) });
    const calls = () => page.evaluate(() => window.__calls.computer_control_set ?? []);
    await chip(page).focus();
    await page.keyboard.down("Enter");
    await expect.poll(() => page.locator(".watch-stop").evaluate((b) => document.activeElement === b)).toBe(true);
    // Its repeats go to what has the keyboard now.
    for (let i = 0; i < 5; i++) {
      await page.keyboard.down("Enter");
      await page.waitForTimeout(30);
    }
    await page.keyboard.up("Enter");
    expect(await panel(page).isVisible()).toBe(true);
    expect(await calls()).toEqual([]);
    // A press of its own does what the button says.
    await page.keyboard.press("Enter");
    await expect.poll(calls).toEqual([sent]);
  }
});

scene("a Resume that did not work says so beside the button, with the sidebar hidden too", async (open) => {
  const usual = "Stopping also withdrew every permission given. After you resume, each task has to ask again.";
  const failure = "Resume did not take effect: control.json: Permission denied (os error 13). Computer use is still stopped. Press the button above again; if that fails too, run shifu computer resume in Terminal";
  const page = await open({ computer: quiet({ control: { v: 1, stopped: true, stoppedAt: new Date().toISOString(), stopGeneration: 2 } }) });
  await page.locator(".side-toggle").click();
  await expect.poll(() => page.locator(".sidebar").isVisible()).toBe(false);
  await page.evaluate(() => { window.__state.failResume = true; });
  const note = page.locator(".watch-stop-note");
  const resume = page.locator(".watch-stop");
  await chip(page).click();
  expect(await note.textContent()).toBe(usual);
  await resume.click();
  await expect.poll(() => note.textContent()).toBe(failure);
  expect(await note.getAttribute("class")).toContain("fail");
  expect(await note.isVisible()).toBe(true);
  // Still stopped, and no more than that: the button in the corner is red only for a Stop that failed.
  expect(await state(page)).toBe("stopped");
  expect(await resume.locator(".watch-stop-label").textContent()).toBe("Resume computer use");
  // Until the panel is opened anew, another Stop comes, or a Resume works.
  await page.locator(".watch-close").click();
  await chip(page).click();
  expect(await note.textContent()).toBe(usual);
  await resume.click();
  await expect.poll(() => note.textContent()).toBe(failure);
  // What that Stop could not withdraw is said beside the next failure too, on a line of its own.
  const kept = "Stopped, but 1 permissions could not be withdrawn; check them before resuming: mail-x.json: Permission denied (os error 13)";
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then((all) => all.emit("computer-stopped", ${JSON.stringify(kept)})).then(() => window.__push())`);
  await expect.poll(() => note.textContent()).toBe(kept);
  await resume.click();
  await expect.poll(() => note.innerText()).toBe(`${failure}\n${kept}`);
  await page.evaluate(() => { window.__state.failResume = false; });
  await resume.click();
  await expect.poll(() => note.textContent()).toBe("Resumed. Earlier permissions stay withdrawn; each task has to ask again.");
  expect(await note.getAttribute("class")).not.toContain("fail");
  // Over by then: the next Stop does not bring it back.
  await resume.click();
  await expect.poll(() => note.textContent()).toBe(usual);
});

scene("an approval older than the steps on show is there all the same, below the button for the earlier ones", async (open) => {
  const answer = (id, ago, kind) => ({ v: 1, id, at: `ago:${ago}`, conversation: "claude-r", kind, answeredBy: "app",
    apps: [{ bundleId: "com.apple.TextEdit", name: "TextEdit" }], foreground: false, menubar: false, durationSeconds: 7200 });
  // Seventy steps, one a second; denied before all of them, approved between the 40th newest and the 41st.
  const page = await open({ computer: computer({ actions: [answer("before", 90000, "denied"), ...longRecord(70, 0), answer("between", 40500, "approved")] }) });
  await chip(page).click();
  const group = page.locator(".watch-group").first();
  const all = () => group.locator(".watch-item, .watch-more").evaluateAll((items) => items.map((e) => e.dataset.id ?? "more"));
  await expect.poll(async () => (await all()).length).toBe(33);
  expect((await all()).slice(29)).toEqual(["long-30", "more", "between", "before"]);
  await page.locator(".watch-more").click();
  expect((await all()).slice(39, 42)).toEqual(["long-40", "between", "long-41"]);
  expect((await all()).slice(60)).toEqual(["long-60", "more", "before"]);
  await page.locator(".watch-more").click();
  expect((await all()).slice(70)).toEqual(["long-70", "before"]);
  expect(await group.locator(".watch-group-count").textContent()).toBe("70");
});

scene("the second click of a slow double click on Stop does not resume", async (open) => {
  const page = await open({ computer: computer(), reducedMotion: "reduce" });
  await chip(page).click();
  const button = page.locator(".watch-stop");
  const label = () => button.locator(".watch-stop-label").textContent();
  const sent = () => page.evaluate(() => window.__calls.computer_control_set ?? []);
  /** The `count`-th click of a series, as the system counts them however slow they are set to be. */
  const click = async (count) => {
    await page.mouse.down({ clickCount: count });
    await page.mouse.up({ clickCount: count });
  };
  await button.hover();
  await click(1);
  await expect.poll(label).toBe("Resume computer use");
  // Resume has long settled: the pause alone does not tell this click from one meant for Resume.
  await page.waitForTimeout(900);
  await click(2);
  await page.waitForTimeout(300);
  expect(await sent()).toEqual([{ stopped: true }]);
  // A click of its own resumes; and Stop takes every click, a second one too.
  await click(1);
  await expect.poll(label).toBe("Stop computer use");
  await page.waitForTimeout(900);
  await click(2);
  await expect.poll(label).toBe("Resume computer use");
  expect(await sent()).toEqual([{ stopped: true }, { stopped: false, generation: 1 }, { stopped: true }]);
});
