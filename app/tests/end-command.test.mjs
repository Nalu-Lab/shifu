// Run with SHIFU_TEST_CONNECTOR. `shifu end` (#548) ends a conversation outside the app: its record and its place in
// the task go, and the watchers tell the window. The tab closes and the row goes, neither the tab in front nor the
// keyboard moves, and both still do when the person ends the conversation here. The tabs that an agent's `shifu move`
// closes and opens leave the keyboard alone too, and so does the tab of a conversation started here that is ready only
// after another was opened. Text typed for one that ended is not lost. The real main.ts in the browser, against a small
// backend.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";
import { openBell } from "./open-bell.mjs";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
const appServer = () => createServer({
  configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
  plugins: [{
    name: "end-command-unused-crypto",
    resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0end-command-unused-crypto" : undefined),
    load: (id) => (id === "\0end-command-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
  }],
});

const agent = (name, title) => ({ name, kind: "claude", cwd: "/w/mine", dir_name: "w", branch: null, title, status: "idle",
  status_since: 1, last_message: null, exited: false, session_id: `s-${name}` });
const state = (mode) => ({
  agents: [agent("claude-lead", "Lead"), agent("claude-helper", "Helper")],
  file: { current: "t-1", tasks: [{ id: "t-1", project: "/w/mine", name: "Release", auto_name: false, created_at: 1, mode, agents: ["claude-lead", "claude-helper"] }] },
});

/** The lead alone on the left and in front, `right` as the tabs of a split beside it, the first of them showing. */
const split = (...right) => {
  const leaf = (id, views) => ({ type: "leaf", size: 450, data: { id, views, activeView: views[0] } });
  const sample = state("simple");
  sample.agents.push(...right.filter((name) => name !== "claude-helper").map((name) => agent(name, "Second")));
  sample.file.tasks[0].agents = ["claude-lead", ...right];
  sample.layouts = { "t-1": JSON.stringify({
    grid: { root: { type: "branch", data: [leaf("1", ["claude-lead"]), leaf("2", right)], size: 670 }, width: 900, height: 670, orientation: "HORIZONTAL" },
    panels: Object.fromEntries(["claude-lead", ...right].map((id) => [id, { id, contentComponent: "terminal", tabComponent: "agent", params: { agent: id }, title: id, renderer: "always" }])),
    activeGroup: "1",
  }) };
  return sample;
};

/** The lead's window of a Team task with two helpers. */
const twoHelpers = () => {
  const sample = state("team");
  sample.agents.push(agent("claude-second", "Second"));
  sample.file.tasks[0].agents.push("claude-second");
  return sample;
};

/** With a second task, "Other", of one conversation. */
const withOther = (sample = state("simple")) => {
  sample.agents.push(agent("claude-other", "Other"));
  sample.file.tasks.push({ id: "t-2", project: "/w/mine", name: "Other", auto_name: false, created_at: 2, mode: "simple", agents: ["claude-other"] });
  return sample;
};

async function start(browser, server, sample) {
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1200, height: 700 });
  await page.route("**/end-command-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "end-command-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ layouts: {}, ...sample })};
    const copy = (v) => JSON.parse(JSON.stringify(v));
    let seq = 0;
    const listed = () => ({ seq: ++seq, agents: copy(state.agents) });
    const end = (name) => {
      state.agents = state.agents.filter((a) => a.name !== name);
      for (const t of state.file.tasks) t.agents = t.agents.filter((a) => a !== name);
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
    // The CLI has written, and the watchers have not told of it yet.
    window.__endUnheard = end;
    // What the watchers send once the CLI has written, in either order, the second after the first has been taken in.
    window.__endOutside = async (name, first) => {
      end(name);
      const send = { agents: () => emit("agents", listed()), tasks: () => emit("tasks-changed", null) };
      for (const what of first === "tasks" ? ["tasks", "agents"] : ["agents", "tasks"]) {
        await send[what]();
        await new Promise((done) => setTimeout(done, 300));
      }
    };
    // An agent's \`shifu move\` of these conversations, each to its task: the task list says where the tabs go too.
    window.__moveOutside = async (moves) => {
      for (const [name, to] of Object.entries(moves)) {
        for (const t of state.file.tasks) t.agents = t.agents.filter((a) => a !== name).concat(t.id === to ? [name] : []);
      }
      state.file.pending_cli_tabs = moves;
      await emit("tasks-changed", null);
      await new Promise((done) => setTimeout(done, 600));
    };
    // One started by something else, whose turn has ended with a question: in its text, or asked with buttons
    // (\`shifu ask --you\`).
    let waits = 0;
    window.__asks = async (agent, buttons) => {
      const known = state.agents.find((a) => a.name === agent.name);
      if (!known) { state.agents.push(agent); state.file.tasks[0].agents.push(agent.name); }
      Object.assign(known ?? agent, { status: "needs_reply", turn_done: true, wait_kind: "turn_question", wait_id: "w-" + ++waits, pane_id: "%" + waits,
        waiting_for: "Which one?", last_message: "Which one?", ask: buttons ? { id: "ask-you-" + waits, question: "Which one?", options: ["This", "That"] } : null });
      await emit("agents", listed());
      await emit("tasks-changed", null);
    };
    window.__menu = (item) => emit("menu", item);
    let started = 0;
    window.__killed = [];
    window.__sent = [];
    /** What was typed into each terminal, and the conversations whose terminals were attached: their ids count up. */
    window.__typed = {};
    const terminals = [];
    mockIPC(async (cmd, args) => {
      switch (cmd) {
        case "agents_list": return listed();
        case "tasks_load": return copy(state.file);
        case "agent_kill": {
          window.__killed.push(args);
          end(args.name);
          await emit("agents", listed());
          return copy(state.file);
        }
        case "task_add_agent": {
          // Its conversation is ready when the scene says so.
          await new Promise((go) => { window.__ready = go; });
          window.__ready = null;
          const name = "claude-new-" + ++started;
          state.agents.push({ ...state.agents[0], name, title: "New " + started, session_id: "s-" + name });
          state.file.tasks.find((t) => t.id === args.id).agents.push(name);
          return { file: copy(state.file), agent: name };
        }
        case "reply_to_wait": case "answer_ask": window.__sent.push(args); return null;
        case "task_delete": {
          await new Promise((go) => { window.__deleteNow = go; });
          state.file.tasks.find((t) => t.id === args.id).agents.forEach(end);
          state.file.tasks = state.file.tasks.filter((t) => t.id !== args.id);
          await emit("agents", listed());
          return copy(state.file);
        }
        case "layout_load": return state.layouts[args.taskId] ?? null;
        case "layout_save": state.layouts[args.taskId] = args.json; return null;
        case "term_attach": return terminals.push(args.name);
        case "pty_write": { const to = terminals[args.id - 1]; window.__typed[to] = (window.__typed[to] ?? "") + args.data; return null; }
        case "roles_get": return { shown: [], present: [] };
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "clis_detect": return { agents: [{ kind: "claude", name: "claude", path: "/bin/claude", install_url: "https://example.com" }], tmux: "/bin/tmux", shell_read: true };
        case "language_get": return "en";
        case "ui_chinese": return false;
        case "permissions_chosen": case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": case "task_record_new": return {};
        case "recent_dirs": case "search_conversations": case "bot_list": case "models_list": case "remote_macs_load": case "signoffs_awaiting": return [];
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        default: return null;
      }
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ timeout: 5000 });
  // The lead's terminal takes the keyboard a frame after it is shown; coming later, that would close a drawer.
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
  return page;
}

const tabs = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)");
const typing = (page) => page.evaluate("!!document.activeElement?.closest('.xterm')");
/** Once the drawer's terminal has the keyboard. */
const drawerTyping = (page) => expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
const helperTab = (page) => page.locator(".dv-tab", { hasText: "Helper" });
/** The tab shown in each group. */
const shown = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab.dv-active-tab')].map((t) => t.textContent)");
/** The tab in front, and the conversation the window takes to be in front. */
const front = (page) => page.evaluate("import('/src/store.ts').then((s) => [document.querySelector('.dv-active-group .dv-tab.dv-active-tab')?.textContent, s.getActiveAgent()])");
const LEAD = ["Lead", "claude-lead"];

/** The helper's tab in front beside the lead's, with the keyboard in its terminal. */
async function helperInFront(page) {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Lead", "Helper"]);
  await helperTab(page).click();
  await expect.poll(() => front(page), { timeout: 5000 }).toEqual(["Helper", "claude-helper"]);
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
}

function scene(name, body, sample = state("simple")) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    try {
      await server.listen();
      await body(await start(browser, server, sample));
    } finally {
      await browser.close();
      await server.close();
    }
  }, 30000);
}

for (const first of ["agents", "tasks"]) {
  scene(`ended by the CLI, ${first} first: its tab and row go, and the next tab does not take the keyboard`, async (page) => {
    await helperInFront(page);
    await page.evaluate(`window.__endOutside('claude-helper', '${first}')`);
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Lead"]);
    await expect.poll(() => page.locator(".sidebar").textContent()).not.toContain("Helper");
    await page.waitForTimeout(700);
    expect([await front(page), await typing(page)]).toEqual([LEAD, false]);
  });

  scene(`ended by the CLI, ${first} first: its drawer goes, and the lead's terminal does not take the keyboard`, async (page) => {
    await page.locator(".team-chip", { hasText: "Helper" }).click();
    await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
    await page.evaluate(`window.__endOutside('claude-helper', '${first}')`);
    await expect.poll(() => page.locator(".agent-drawer").isVisible(), { timeout: 5000 }).toBe(false);
    await page.waitForTimeout(700);
    expect(await typing(page)).toBe(false);
  }, state("team"));
}

const END = "window.__endOutside('claude-helper')";
const MOVE = "window.__moveOutside({ 'claude-helper': 't-2' })";
const beside = () => split("claude-helper", "claude-second");

for (const [what, gone, sample, left, field] of [
  ["ended by the CLI, a conversation whose tab shows in a split that is not in front", END, beside(), ["Lead", "Second"]],
  ["ended by the CLI, a conversation whose tab shows in a split that is not in front", END, beside(), ["Lead", "Second"], true],
  ["ended by the CLI, a conversation whose tab is the only one of a split", END, split("claude-helper"), ["Lead"]],
  ["moved to another task by an agent, a conversation whose tab shows in a split that is not in front", MOVE, withOther(beside()), ["Lead", "Second"]],
]) {
  scene(`${what}: the front stays, and every key typed meanwhile goes to ${field ? "the sidebar's field" : "the terminal"} that has the keyboard`, async (page) => {
    await expect.poll(() => shown(page), { timeout: 5000 }).toEqual(["Lead", "Helper"]);
    if (field) await page.locator(".side-search-input").click();
    const text = "and the notes go out with the release";
    const typed = page.keyboard.type(text, { delay: 30 });
    typed.catch(() => {}); // It is awaited below; a check that fails first closes the page under it.
    await page.waitForTimeout(300);
    await page.evaluate(gone);
    expect([await shown(page), await front(page)]).toEqual([left, LEAD]);
    await expect.poll(() => page.locator(".term-panel:visible").count(), { timeout: 5000 }).toBe(left.length);
    await typed;
    await expect.poll(() => page.evaluate("[document.querySelector('.side-search-input').value, window.__typed]"), { timeout: 5000 }).toEqual(field ? [text, {}] : ["", { "claude-lead": text }]);
    expect(await front(page)).toEqual(LEAD);
  }, sample);
}

for (const [what, gone, sample] of [
  ["ended by the CLI, a conversation alone in the split in front", END, split("claude-helper")],
  ["moved to another task by an agent, the conversation in front", MOVE, withOther()],
]) scene(`${what}: its tab goes, and the next one does not take the keyboard`, async (page) => {
  await helperInFront(page);
  await page.evaluate(gone);
  expect([await tabs(page), await front(page), await typing(page)]).toEqual([["Lead"], LEAD, false]);
}, sample);

scene("opened as a tab, and ended by the CLI before another list holds it: its tab goes after its grace, and every key typed meanwhile goes to the drawer that has the keyboard", async (page) => {
  await page.locator(".team-chip", { hasText: "Helper" }).click();
  await drawerTyping(page);
  await page.locator(".agent-drawer-tab").click();
  await expect.poll(() => front(page), { timeout: 5000 }).toEqual(["Helper", "claude-helper"]);
  await page.evaluate(END);
  expect(await tabs(page), "a tab just opened has five seconds").toEqual(["Lead", "claude-helper"]);
  await page.locator(".team-chip", { hasText: "Second" }).click();
  await drawerTyping(page);
  const text = "and the notes go out with the release, today";
  const typed = page.keyboard.type(text, { delay: 100 });
  typed.catch(() => {});
  await expect.poll(() => tabs(page), { timeout: 10000 }).toEqual(["Lead"]);
  await typed;
  await page.keyboard.type(" or tomorrow");
  await expect.poll(() => page.evaluate("window.__typed"), { timeout: 5000 }).toEqual({ "claude-second": `${text} or tomorrow` });
}, twoHelpers());

/** Moved by an agent in one update: the lead, whose tab is the only one, away and another conversation in. */
const SWAP = "window.__moveOutside({ 'claude-lead': 't-2', 'claude-other': 't-1' })";
const TEXT = "and the notes go out with the release";

/** Types TEXT slowly, with `what` happening in the page meanwhile. */
async function typeDuring(page, what) {
  const typed = page.keyboard.type(TEXT, { delay: 30 });
  typed.catch(() => {});
  await page.waitForTimeout(300);
  await page.evaluate(what);
  await typed;
}

scene("moved by an agent, the only tab away and another conversation in: its tab opens, and every key typed goes to the drawer that has the keyboard", async (page) => {
  await page.locator(".team-chip", { hasText: "Helper" }).click();
  await drawerTyping(page);
  await typeDuring(page, SWAP);
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Other"]);
  await page.keyboard.type(", today");
  await expect.poll(() => page.evaluate("window.__typed"), { timeout: 5000 }).toEqual({ "claude-helper": `${TEXT}, today` });
  expect(await page.locator(".agent-drawer").isVisible()).toBe(true);
}, withOther(state("team")));

scene("moved by an agent, the only tab away while the person types in it and another conversation in: no key reaches that one before a click on its terminal", async (page) => {
  await typeDuring(page, SWAP);
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Other"]);
  await page.keyboard.type(", today");
  expect([await typing(page), await page.evaluate("Object.keys(window.__typed)")]).toEqual([false, ["claude-lead"]]);
  await page.locator(".term-panel:visible").click();
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
  await page.keyboard.type("for you");
  await expect.poll(() => page.evaluate("window.__typed['claude-other']"), { timeout: 5000 }).toBe("for you");
}, withOther(state("team")));

scene("started here: its tab takes the keyboard when it is ready, but not from a drawer opened since, also when it is the only tab", async (page) => {
  const launch = async () => {
    await page.evaluate("window.__menu('new')");
    await page.locator(".add-pop .agent-item").first().click();
    await expect.poll(() => page.evaluate("!!window.__ready"), { timeout: 5000 }).toBe(true);
  };
  await launch();
  await page.evaluate("window.__ready()");
  await expect.poll(() => front(page), { timeout: 5000 }).toEqual(["New 1", "claude-new-1"]);
  await expect.poll(() => page.locator(".term-panel:visible").evaluate((panel) => panel.contains(document.activeElement)), { timeout: 5000 }).toBe(true);
  await page.keyboard.type("for you");
  await launch();
  for (const left of [["Lead"], []]) {
    await page.evaluate("window.__menu('close')");
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(left);
  }
  await page.locator(".team-chip", { hasText: "Helper" }).click();
  await drawerTyping(page);
  await typeDuring(page, "window.__ready()");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["New 2"]);
  await page.waitForTimeout(300);
  await page.keyboard.type(", today");
  await expect.poll(() => page.evaluate("window.__typed"), { timeout: 5000 }).toEqual({ "claude-new-1": "for you", "claude-helper": `${TEXT}, today` });
  expect(await page.locator(".agent-drawer").isVisible()).toBe(true);
}, state("team"));

scene("ended by the CLI, and a command here reads the list before the watcher tells of it: the tab goes, and the notice of an End", async (page) => {
  await helperInFront(page);
  await helperTab(page).click({ button: "right" });
  await page.getByText(/^End\b/).first().click();
  await expect.poll(() => page.locator(".end-notices").isVisible()).toBe(true);
  await page.evaluate("window.__endUnheard('claude-helper')");
  // A rename reads the list again. The watcher has nothing new to say after that.
  await page.locator(".dv-tab", { hasText: "Lead" }).dblclick();
  await page.keyboard.type("Lead of the release");
  await page.keyboard.press("Enter");
  // At once: some seconds later both would go by themselves (the grace of a tab just opened, the End carried out).
  await expect.poll(async () => [await tabs(page), await page.locator(".end-notices").isVisible()], { timeout: 1500 }).toEqual([["Lead"], false]);
});

/** The line of a task, or of its one conversation that stands in for it. */
const taskRow = (page, id) => page.locator(`.sidebar .task[data-task-id="${id}"] .row-task:visible`);

scene("a task chosen after the CLI ended the conversation in front of it: the tab in its place has the keyboard, as in any task chosen", async (page) => {
  await helperInFront(page);
  await taskRow(page, "t-2").click();
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Other"]);
  await page.evaluate("window.__endOutside('claude-helper')");
  await taskRow(page, "t-1").click();
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Lead"]);
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
}, withOther());

scene("a task chosen 150 ms after the CLI ended the conversation in front: its tab has the keyboard", async (page) => {
  await helperInFront(page);
  await page.evaluate(`void ${END}`);
  await expect.poll(() => tabs(page), { timeout: 5000, interval: 10 }).toEqual(["Lead"]);
  await page.waitForTimeout(150);
  await taskRow(page, "t-2").click();
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Other"]);
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
}, withOther());

scene("a task deleted here and chosen again before it is gone: the task shown next has the keyboard", async (page) => {
  await taskRow(page, "t-2").click({ button: "right" });
  await page.getByText(/^Delete Task/).click();
  await page.getByText(/^End 1 agent and Delete Task/).click();
  await expect.poll(() => page.evaluate("!!window.__deleteNow"), { timeout: 5000 }).toBe(true);
  await taskRow(page, "t-2").click();
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Other"]);
  await page.evaluate("window.__deleteNow()");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Lead", "Helper"]);
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
}, withOther());

scene("ending a conversation here still puts the keyboard in the next tab", async (page) => {
  await helperInFront(page);
  await helperTab(page).click({ button: "right" });
  await page.getByText(/^End\b/).first().click();
  await expect.poll(() => tabs(page), { timeout: 12000 }).toEqual(["Lead"]);
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
  expect(await page.evaluate("window.__killed")).toEqual([{ name: "claude-helper" }]);
});

scene("End here, then ended by the CLI within the Undo time: the notice goes, and nothing is said", async (page) => {
  await helperInFront(page);
  await helperTab(page).click({ button: "right" });
  await page.getByText(/^End\b/).first().click();
  await expect.poll(() => page.locator(".end-notices").isVisible()).toBe(true);
  await page.evaluate("window.__endOutside('claude-helper')");
  await expect.poll(() => page.locator(".end-notices").isVisible()).toBe(false);
  await page.waitForTimeout(5500);
  expect([await page.evaluate("window.__killed"), await notices(page)]).toEqual([[], []]);
});

const notices = (page) => page.locator(".sidebar-errors .sidebar-error > span").allTextContents();

for (const first of ["agents", "tasks"]) {
  scene(`ended by the CLI, ${first} first: text typed for it stays in its Waiting row, and what was typed above the drawer is quoted`, async (page) => {
    for (const [name, title, buttons] of [["claude-helper", "Helper", false], ["claude-second", "Second", true], ["claude-third", "Third", true]]) {
      await page.evaluate(`window.__asks(${JSON.stringify(agent(name, title))}, ${buttons})`);
    }
    await openBell(page);
    const row = (title) => page.locator(".wait-row", { hasText: title });
    const reply = row("Helper").getByRole("textbox", { name: "Reply text" });
    const other = row("Second").getByRole("textbox", { name: "Other answer" });
    await page.locator(".team-chip", { hasText: "Third" }).click();
    // Its terminal takes the keyboard a frame later: text put in a field before that could land in the terminal.
    await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
    await page.locator(".agent-drawer-top").getByRole("textbox", { name: "Other answer" }).fill("the third one");
    await other.fill("the second one");
    // It takes no press right after its rows were drawn (#457).
    await page.waitForTimeout(700);
    await row("Helper").getByRole("button", { name: "No…" }).click();
    await reply.fill("the first");

    for (const name of ["claude-helper", "claude-second", "claude-third"]) await page.evaluate(`window.__endOutside('${name}', '${first}')`);
    await expect.poll(() => page.locator(".agent-drawer").isVisible(), { timeout: 5000 }).toBe(false);
    await expect.poll(() => notices(page)).toEqual(["Your draft “the third one” for “claude-third” was not sent."]);
    // The keyboard is still where the person was typing.
    await page.keyboard.type(" one");
    expect([await reply.inputValue(), await other.inputValue()]).toEqual(["the first one", "the second one"]);
    expect(await row("Helper").locator(".wait-reply-status").textContent()).toBe("The conversation cannot be reached now. Your draft is kept and was not sent.");
    // Neither goes anywhere, and each row goes with its text.
    await reply.press("Enter");
    await other.press("Enter");
    expect(await row("Second").locator(".ask-status").textContent()).toMatch(/draft is kept/i);
    expect([await other.inputValue(), await page.evaluate("window.__sent")]).toEqual(["the second one", []]);
    // Its field lies over the next row again once the keyboard is in it.
    await reply.click();
    await row("Helper").getByRole("button", { name: "Cancel", exact: true }).click();
    await other.fill("");
    await other.blur();
    await expect.poll(() => page.locator(".wait-row").count()).toBe(0);
  }, state("team"));
}
