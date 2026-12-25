// Run with SHIFU_TEST_CONNECTOR. A question an agent asked the person with `shifu ask --you` stays theirs to answer until
// they answer it (#563): one row of Waiting for you, the question, whatever its conversation does meanwhile. It works, a
// later turn ends, an approval covers the question. The real main.ts in the browser, against a small backend.
// SHIFU_SHOTS=<dir> saves pictures, dark and light.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";
import { openBell, openProjects } from "./open-bell.mjs";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
const appServer = () => createServer({
  configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
  plugins: [{
    name: "question-stays-unused-crypto",
    resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0question-stays-unused-crypto" : undefined),
    load: (id) => (id === "\0question-stays-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
  }],
});

const HOUR = 3600;
const ago = (secs) => Math.floor(Date.now() / 1000) - secs;
const view = (name, title, over) => ({ name, kind: "claude", cwd: "/w/mine", dir_name: "w", branch: null, title, status: "idle",
  status_since: ago(9 * HOUR), last_message: null, exited: false, session_id: `s-${name}`, ...over });
/** The conversation that asked, as the backend sends it now: with a pane and a wait only while it waits. */
const ask = { id: "ask-you-7", question: "Which release should I build?", options: ["Stable", "Beta"], at: ago(2 * HOUR) };
const asker = (now) => view("codex-r", "Release build", { kind: "codex", ask, ...now });
const works = () => asker({ status: "running", status_since: ago(5) });
const waits = (wait_id, over) => asker({ status: "needs_reply", status_since: ago(5), pane_id: "%2", wait_id, wait_kind: "turn_done", turn_done: true, ...over });
const ended = (wait_id, said) => waits(wait_id, { waiting_for: said, last_message: said });
const approval = () => waits("P", { status: "needs_approval", wait_kind: "approval", turn_done: false, waiting_for: "Bash：npm publish" });

/** Opens the window on the asker's `now`, in a task led by another conversation, between two that ask in their last line:
 *  one has waited longer than the question, one not as long. */
async function open(browser, server, now, hideRead) {
  const inLine = (name, title, hours, wait) => view(name, title, { status: "needs_reply", status_since: ago(hours * HOUR), pane_id: `%${hours}`,
    wait_id: wait, wait_kind: "turn_question", turn_done: true, last_message: "Shall I merge it?", waiting_for: "Shall I merge it?" });
  const team = { id: "t-1", project: "/w/mine", name: "Ship the release", auto_name: false, created_at: 1, mode: "team", agents: ["claude-lead", "codex-r"] };
  const sample = {
    agents: [view("claude-lead", "Release plan"), now, inLine("claude-old", "Login bug", 3, "L"), inLine("claude-new", "Changelog", 1, "C")],
    file: { current: "t-1", tasks: [team, { ...team, id: "t-2", name: "Fixes", created_at: 2, mode: "simple", agents: ["claude-old", "claude-new"] }] },
  };
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1200, height: 700 });
  await page.route("**/question-stays-fixture", (route) => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "question-stays-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify(sample)};
    if (${hideRead !== undefined}) localStorage.setItem("shifu.hideReadQuestions", ${JSON.stringify(hideRead ? "1" : "0")});
    const copy = (v) => JSON.parse(JSON.stringify(v));
    let seq = 0;
    const listed = () => ({ seq: ++seq, agents: copy(state.agents) });
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
    window.__does = (now) => {
      state.agents = state.agents.map((a) => a.name === now.name ? now : a);
      return emit("agents", listed());
    };
    window.__answers = [];
    mockIPC(async (cmd, args) => {
      switch (cmd) {
        case "agents_list": return listed();
        case "tasks_load": return copy(state.file);
        // As the native command: every argument is a string it must get, and a claimed question is open no more.
        case "answer_ask": {
          for (const need of ["name", "askId", "sessionId", "paneId", "waitId", "text"]) if (typeof args[need] !== "string") throw "invalid args: " + need;
          await window.__hold;
          window.__answers.push(args);
          const agent = state.agents.find((a) => a.name === args.name);
          if (agent.ask?.id !== args.askId) throw "already_answered";
          agent.ask = null;
          setTimeout(() => emit("agents", listed()), 100);
          return { phase: "queued", input: "answer-1" };
        }
        case "ask_answer_status": return "queued";
        case "agent_resume": (window.__resumed ??= []).push(args.name); return null;
        case "task_add_agent": {
          // Its command has ended by the time the list is read.
          state.agents.push({ ...state.agents[0], name: "claude-added", title: "Added", session_id: "s-added", status: "exited", exited: true });
          state.file.tasks.find((t) => t.id === args.id).agents.push("claude-added");
          return { file: copy(state.file), agent: "claude-added" };
        }
        case "roles_get": return { shown: [], present: [] };
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "clis_detect": return { agents: ["claude", "codex"].map((kind) => ({ kind, name: kind, path: "/bin/" + kind, install_url: "https://example.com" })), tmux: "/bin/tmux", shell_read: true };
        case "language_get": return "en";
        case "ui_chinese": return false;
        case "permissions_chosen": case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": case "task_record_new": return {};
        case "task_record_unread": return { total: 0, events: [] };
        case "recent_dirs": case "search_conversations": case "bot_list": case "models_list": case "remote_macs_load": case "signoffs_awaiting": return [];
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        default: return null;
      }
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ timeout: 5000 });
  return openBell(page);
}

/** `hideRead`: the setting as it is stored; without it, as it is for someone who never touched it. */
function scene(name, now, body, hideRead) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    try {
      await server.listen();
      await body(await open(browser, server, now(), hideRead));
    } finally {
      await browser.close();
      await server.close();
    }
  }, 30000);
}

const does = (page, now) => page.evaluate(`window.__does(${JSON.stringify(now)})`);
const answers = (page) => page.evaluate("window.__answers");
const answer = { name: "codex-r", askId: ask.id, sessionId: "s-codex-r" };
/** The rows that say their conversation works, to a pointer that rests on them and to a screen reader. */
const works_ = (page) => page.locator('.wait-row[aria-label*="Running"][title*="Running"] .wait-task').allTextContents();
/** The rows of Waiting for you in sight, by title, and the asker's own. */
const listed = (page) => page.locator(".wait-row:not(.gone) .wait-task").allTextContents();
const all = ["Login bug", "Release build", "Changelog"];
const row = (page) => page.locator(".wait-row", { has: page.locator(".wait-task", { hasText: "Release build" }) });
const options = (page) => row(page).locator(".ask-option:visible").allTextContents();
const drawer = (page) => page.locator(".agent-drawer-top .ask-reply");
/** What the person can read in the window: nothing that is hidden. */
const text = (page) => page.evaluate("document.body.innerText");
/** Opens the asker from its row, in the drawer, and closes that again, the pointer off the list it would hold. */
const openRow = async (page) => {
  await row(page).locator(".wait-task").click();
  await expect.poll(() => page.locator(".agent-drawer:not([hidden]) .agent-drawer-name").textContent(), { timeout: 5000 }).toBe("Release build");
};
const closeDrawer = async (page) => {
  await page.locator(".agent-drawer-close").click();
  await page.mouse.move(700, 400);
  await expect.poll(() => page.locator(".agent-drawer").isVisible()).toBe(false);
};
const field = (at) => at.getByRole("textbox", { name: "Other answer" });
/** Buttons take no press that begins within onetap.ts SETTLE_MS of their rows moving (#457). */
const settle = (page) => page.waitForTimeout(700);
const shots = process.env.SHIFU_SHOTS;
const shot = async (page, name) => {
  if (!shots) return;
  await page.mouse.move(700, 400);
  for (const [tone, preset] of [["light", "Light"], ["dark", "Ink Black"]]) {
    await page.evaluate(`import("/src/theme.ts").then((t) => t.setTheme(t.PRESETS.find((p) => p.name === "${preset}").theme))`);
    await settle(page);
    await page.screenshot({ path: `${shots}/${name}-${tone}.png`, clip: { x: 0, y: 0, width: 620, height: 560 } });
  }
};

scene("a question whose conversation works is its row, which says so, in its place and with its age, and is answered once", works, async (page) => {
  // By when it was asked, two hours ago: the conversation has worked for seconds.
  await expect.poll(() => listed(page), { timeout: 5000 }).toEqual(all);
  expect(await row(page).locator(".wait-what").textContent()).toBe(ask.question);
  expect([await row(page).getAttribute("aria-label"), await works_(page)]).toEqual([expect.stringMatching(/^Release build, Needs reply, Running, /), ["Release build"]]);
  expect(await row(page).locator(".wait-age").textContent()).toBe("2h");
  expect(await options(page)).toEqual(ask.options);
  await shot(page, "question-at-work");
  await settle(page);
  await row(page).getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => listed(page)).toEqual(["Login bug", "Changelog"]);
  await page.waitForTimeout(300);
  expect(await answers(page)).toEqual([{ ...answer, paneId: "", waitId: "", text: "Stable" }]);
});

for (const hideRead of [false, true]) {
  scene(`what a later turn ended with is a line under a question that was read, until that is opened${hideRead ? "; the row is back for it with read questions hidden" : ""}`, () => ended("A", "I asked you which one."), async (page) => {
    await expect.poll(() => listed(page), { timeout: 5000 }).toEqual(all);
    const read = hideRead ? ["Login bug", "Changelog"] : all;
    await openRow(page);
    await closeDrawer(page);
    await expect.poll(() => listed(page)).toEqual(read);
    await does(page, works());
    await settle(page);
    expect([await listed(page), await page.locator(".wait-turn:visible").count()]).toEqual([read, 0]);
    await does(page, ended("B", "All 214 tests pass."));
    // The same row, in the same place: the question, its buttons, and the line.
    await expect.poll(() => page.locator(".wait-turn:visible").allTextContents()).toEqual(["Done: All 214 tests pass."]);
    expect(await listed(page)).toEqual(all);
    expect([await row(page).locator(".wait-what").textContent(), await row(page).locator(".wait-turn").count(), await options(page)]).toEqual([ask.question, 1, ask.options]);
    expect([await works_(page), await row(page).locator(".wait-age").textContent()]).toEqual([[], "2h"]);
    if (!hideRead) await shot(page, "question-later-turn");
    await openRow(page);
    await closeDrawer(page);
    await expect.poll(async () => [await listed(page), await page.locator(".wait-turn:visible").count()]).toEqual([read, 0]);
  }, hideRead);
}

scene("a later turn that ends on a question of its own: that is below the buttons of the one that was read, which stay where they are and answer theirs, as the answer given does", () => ended("A", "I asked you which one."), async (page) => {
  await expect.poll(() => listed(page), { timeout: 5000 }).toEqual(all);
  await openRow(page);
  await closeDrawer(page);
  await settle(page);
  const part = (name) => row(page).locator(name).boundingBox();
  const before = await part(".wait-actions");
  const other = "Do you want me to run the tests first?";
  await does(page, waits("B", { wait_kind: "turn_question", waiting_for: other, last_message: other }));
  await expect.poll(() => row(page).locator(".wait-turn").textContent()).toBe(`Needs reply: ${other}`);
  const [question, buttons, turn] = [await part(".wait-what"), await part(".wait-actions"), await part(".wait-turn")];
  expect(buttons).toEqual(before);
  expect(buttons.y).toBeGreaterThanOrEqual(question.y + question.height - 1);
  expect(turn.y).toBeGreaterThanOrEqual(buttons.y + buttons.height - 1);
  // Nothing to press for the later question: it is answered in its conversation.
  expect(await row(page).locator("button:visible").allTextContents()).toEqual(["Stable", "Beta", "Send", "Open", "Not now"]);
  await settle(page);
  await row(page).getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answers(page)).toEqual([{ ...answer, paneId: "%2", waitId: "B", text: "Stable" }]);
  // The question has left the conversation, which still waits on its own: nothing in the row changes its place, and what
  // becomes of the answer is only read out.
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((s) => s.findAgent("codex-r").ask)`)).toBeNull();
  const lines = () => row(page).locator(":is(.wait-what, .ask-chosen, .ask-status, .wait-turn):visible").allTextContents();
  await expect.poll(lines).toEqual([ask.question, "Stable", `Needs reply: ${other}`]);
  expect([await row(page).locator(".ask-status").textContent(), await part(".wait-turn")]).toEqual(["Answer queued", turn]);
  expect(await row(page).getAttribute("title")).toContain(ask.question);
  // That wait over, the row is the next one alone.
  await does(page, waits("C", { ask: null, wait_kind: "turn_question", waiting_for: "And the notes?", last_message: "And the notes?" }));
  await expect.poll(lines).toEqual(["And the notes?"]);
}, false);

for (const gone of ["answered in the drawer", "taken back"]) {
  scene(`text typed for a question that is then ${gone} stays under that question, and what its conversation says itself is below; an approval shows alone`, () => ended("A", "I asked you which one."), async (page) => {
    const [other, moved] = ["Do you want me to run the tests first?", "The conversation moved on. Your draft is kept and will not be sent."];
    const now = (over) => waits("B", { wait_kind: "turn_question", waiting_for: other, last_message: other, ...over });
    await expect.poll(() => listed(page), { timeout: 5000 }).toEqual(all);
    await does(page, now());
    const input = field(row(page));
    await input.fill("Neither yet");
    if (gone === "taken back") await does(page, now({ ask: null }));
    else {
      await openRow(page);
      await settle(page);
      await drawer(page).getByRole("button", { name: "Stable", exact: true }).click();
      await expect.poll(() => answers(page)).toEqual([{ ...answer, paneId: "%2", waitId: "B", text: "Stable" }]);
    }
    const lines = () => row(page).locator(":is(.wait-what, .ask-status, .wait-turn):visible").allTextContents();
    await expect.poll(lines).toEqual([ask.question, moved, other]);
    // Nothing there answers the later question, and the text is not sent to it.
    expect([await input.inputValue(), await row(page).locator("button:visible:enabled").allTextContents()]).toEqual(["Neither yet", ["Open", "Not now"]]);
    expect(await row(page).getAttribute("title")).toContain(ask.question);
    await does(page, { ...approval(), ask: null });
    await expect.poll(lines).toEqual(["Run: npm publish"]);
    await does(page, now({ ask: null }));
    await expect.poll(lines).toEqual([ask.question, moved, other]);
    // The text dropped, the row is the later question's, with its own buttons.
    await input.fill("");
    await page.locator(".side-search-input").focus();
    await expect.poll(lines).toEqual([other]);
    await expect.poll(() => row(page).locator(".wait-reply:visible").count()).toBeGreaterThan(0);
  }, false);
}

scene("an approval that comes while a typed answer is on its way shows at once", () => ended("A", "I asked you which one."), async (page) => {
  await expect.poll(() => listed(page), { timeout: 5000 }).toEqual(all);
  await page.evaluate("void (window.__hold = new Promise((go) => { window.__go = go; }))");
  await field(row(page)).fill("Neither");
  await page.keyboard.press("Enter");
  await does(page, approval());
  const shows = async () => [await row(page).locator(":is(.wait-what, .wait-turn):visible").allTextContents(), await row(page).locator(".ask-reply :visible").count()];
  await expect.poll(shows).toEqual([["Run: npm publish"], 0]);
  await page.evaluate("window.__go()");
  await expect.poll(() => answers(page)).toHaveLength(1);
  await settle(page);
  expect(await shows()).toEqual([["Run: npm publish"], 0]);
});

// With read questions hidden: had the approval's opening marked the question as read, its row would not come back.
scene("under an approval nothing of the question shows, in the row and in the drawer; approved, it is back and still unread", works, async (page) => {
  await expect.poll(() => options(page), { timeout: 5000 }).toEqual(ask.options);
  await does(page, approval());
  const approvalOnly = async () => {
    await expect.poll(() => row(page).locator(".wait-what").textContent()).toBe("Run: npm publish");
    expect([await page.locator(".ask-reply :visible, .wait-turn:visible").count(), await works_(page)]).toEqual([0, []]);
    expect(await text(page)).not.toContain(ask.question);
  };
  /** The approval comes with the keyboard in the empty field: what is typed at it is in no answer to the question. */
  const typedAtIt = async (at) => {
    await does(page, works());
    await field(at).click();
    await does(page, approval());
    await approvalOnly();
    await page.keyboard.type("yes, publish");
    await page.keyboard.press("Enter");
    await does(page, works());
    await expect.poll(() => field(at).isVisible()).toBe(true);
    expect([await field(at).inputValue(), await answers(page)]).toEqual(["", []]);
    await does(page, approval());
  };
  await approvalOnly();
  await typedAtIt(row(page));
  await approvalOnly();
  // An approval comes first, once the pointer is off the list.
  await page.mouse.move(700, 400);
  expect(await listed(page)).toEqual(["Release build", "Login bug", "Changelog"]);
  await openRow(page);
  await approvalOnly();
  await typedAtIt(drawer(page));
  await approvalOnly();
  await does(page, works());
  await expect.poll(() => drawer(page).locator(".ask-option:visible").allTextContents()).toEqual(ask.options);
  expect(await drawer(page).locator(".ask-question").textContent()).toBe(ask.question);
  // Text out of sight under an approval is not dropped with the drawer's × unseen.
  await field(drawer(page)).fill("Neither");
  await does(page, approval());
  await approvalOnly();
  await closeDrawer(page);
  await expect.poll(() => page.locator(".sidebar-errors .sidebar-error > span").allTextContents()).toEqual(["Your draft “Neither” for “codex-r” was not sent."]);
  await does(page, works());
  await settle(page);
  expect([await listed(page), await row(page).locator(".wait-what").textContent(), await options(page)]).toEqual([all, ask.question, ask.options]);
}, true);

scene("an answer half typed keeps its text and the keyboard through a turn that begins; an approval puts it out of sight, and after it, it is back and sent", () => ended("A", "I asked you which one."), async (page) => {
  const other = field(row(page));
  const send = row(page).getByRole("button", { name: "Send", exact: true });
  const draft = async () => [await other.inputValue(), await send.isDisabled(), await row(page).locator(".ask-status").textContent()];
  await other.click();
  await page.keyboard.type("Neither");
  await does(page, works());
  await expect.poll(() => works_(page)).toEqual(["Release build"]);
  expect(await draft()).toEqual(["Neither", false, ""]);
  await page.keyboard.type(" yet: wait for");
  await does(page, approval());
  await expect.poll(() => row(page).locator(".ask-reply :visible").count()).toBe(0);
  await page.keyboard.type(" yes");
  await page.keyboard.press("Enter");
  // Not now would take it away with the row, and says where it is.
  await settle(page);
  await row(page).hover();
  await settle(page);
  await row(page).getByRole("button", { name: "Not now", exact: true }).click();
  expect(await row(page).locator(".wait-snooze-status").textContent()).toBe("Answer this first. The answer you started is kept and comes back after it.");
  await does(page, ended("B", "All 214 tests pass."));
  await expect.poll(draft).toEqual(["Neither yet: wait for", false, ""]);
  expect(await answers(page)).toEqual([]);
  await other.evaluate((e) => { e.focus(); e.setSelectionRange(e.value.length, e.value.length); });
  await page.keyboard.type(" #12");
  await page.keyboard.press("Enter");
  await expect.poll(() => answers(page)).toEqual([{ ...answer, paneId: "%2", waitId: "B", text: "Neither yet: wait for #12" }]);
  await expect.poll(() => row(page).locator(".ask-reply:visible").count()).toBe(1);
});

// By default a question leaves once the person has seen it and goes on: not one that was only opened behind a page.
const menu = (page, item) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "${item}"))`);
const front = (page) => page.evaluate("import('/src/store.ts').then((s) => s.getActiveAgent())");
const quiet = () => asker({ ask: null });

scene("questions that ⌘J opens under the Setup Checklist stay listed; without it, one leaves once it was in front of the person and they go on", quiet, async (page) => {
  const two = ["Login bug", "Changelog"];
  await expect.poll(() => listed(page)).toEqual(two);
  await menu(page, "setup-check");
  await page.locator(".setup-overlay").waitFor();
  for (const name of ["claude-old", "claude-new"]) {
    await menu(page, "jump");
    await expect.poll(() => front(page), { timeout: 5000 }).toBe(name);
  }
  await page.waitForTimeout(2000);
  expect(await listed(page)).toEqual(two);
  await page.locator(".setup-overlay").getByRole("button", { name: "Close", exact: true }).click();
  await page.waitForTimeout(2000);
  expect(await listed(page)).toEqual(two);
  await openProjects(page);
  await page.locator(".task-row, .row-task", { hasText: "Ship the release" }).first().click();
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
});

scene("a question opened from its notification leaves, though the window has yet to say that it is in front", quiet, async (page) => {
  await page.evaluate("document.hasFocus = () => false; window.dispatchEvent(new Event('blur'))");
  expect(await listed(page)).toEqual(["Login bug", "Changelog"]);
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "claude-old" }))`);
  await expect.poll(() => front(page), { timeout: 5000 }).toBe("claude-old");
  await expect.poll(() => listed(page)).toEqual(["Changelog"]);
});

scene("a question the person has read leaves as they add a conversation with ⌘T, reopen a tab with ⇧⌘T or drag one in; a command that has ended is not run again", quiet, async (page) => {
  const said = "Which branch?";
  const both = ["Login bug", "Changelog"];
  const leadAsks = async (wait_id) => {
    await does(page, view("claude-lead", "Release plan", { status: "needs_reply", status_since: ago(5), pane_id: "%9", wait_id, wait_kind: "turn_question", turn_done: true, waiting_for: said, last_message: said }));
    await page.waitForTimeout(2000);
    expect(await listed(page)).toEqual([...both, "Release plan"]);
  };
  await leadAsks("Q");
  await menu(page, "new");
  await page.locator(".add-pop .agent-item").first().click();
  await expect.poll(() => front(page), { timeout: 5000 }).toBe("claude-added");
  await expect.poll(() => listed(page)).toEqual(both);
  await menu(page, "close");
  await expect.poll(() => front(page), { timeout: 5000 }).toBe("claude-lead");
  await leadAsks("R");
  await menu(page, "reopen-closed");
  await expect.poll(() => front(page), { timeout: 5000 }).toBe("claude-added");
  await expect.poll(() => listed(page)).toEqual(both);
  // The task's row unfolds its conversations.
  await openProjects(page);
  await page.locator(".task-row", { hasText: "Ship the release" }).click();
  await page.locator(".dv-tab", { hasText: "Release plan" }).click();
  await expect.poll(() => front(page), { timeout: 5000 }).toBe("claude-lead");
  await leadAsks("S");
  await page.locator('.sidebar .row[data-agent="codex-r"]').dragTo(page.locator(".term-panel:visible"));
  await expect.poll(() => front(page), { timeout: 5000 }).toBe("codex-r");
  await expect.poll(() => listed(page)).toEqual(both);
  expect(await page.evaluate("window.__resumed ?? []")).toEqual([]);
});
