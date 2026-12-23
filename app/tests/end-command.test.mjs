// Run with SHIFU_TEST_CONNECTOR. `shifu end` (#548) ends a conversation outside the app: its record and its place in
// the task go, and the watchers tell the window. The tab closes and the row goes, the tab that takes its place does
// not take the keyboard, and it still does when the person ends the conversation here.
// The other way round, the window publishes which conversations have a reply here that was not sent, for the command to
// refuse.
// The real main.ts in the browser, against a small backend.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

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

/** A conversation's record. The window is sent a view of it, which does not say everything (`view` below). */
const agentRecord = (name, title, id = 1) => ({ created_at: id, session_id: `s-${id}`, pane_id: `%${id}`, name, kind: "claude", cwd: "/w/mine", dir_name: "w", branch: null, title, status: "idle",
  status_since: 1, last_message: null, exited: false });
const state = (mode) => ({
  agents: [agentRecord("claude-lead", "Lead"), agentRecord("claude-helper", "Helper")],
  file: { current: "t-1", tasks: [{ id: "t-1", project: "/w/mine", name: "Release", auto_name: false, created_at: 1, mode, agents: ["claude-lead", "claude-helper"] }] },
});

async function start(browser, server, mode) {
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1200, height: 700 });
  await page.route("**/end-command-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "end-command-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify(state(mode))};
    const copy = (v) => JSON.parse(JSON.stringify(v));
    let seq = 0;
    // As the backend sends it (agents.rs \`build_view\`): with its pane only while a reply to it can be sent.
    const view = ({ pane_id, ...rest }) => (rest.status === "needs_reply" && rest.wait_id && rest.waiting_for ? { ...rest, pane_id } : rest);
    const listed = () => ({ seq: ++seq, agents: copy(state.agents.map(view)) });
    const end = (name) => {
      state.agents = state.agents.filter((a) => a.name !== name);
      for (const t of state.file.tasks) t.agents = t.agents.filter((a) => a !== name);
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
    // What the watchers send once the CLI has written, in either order, the second after the first has been taken in.
    window.__endOutside = async (name, first) => {
      end(name);
      const send = { agents: () => emit("agents", listed()), tasks: () => emit("tasks-changed", null) };
      for (const what of first === "tasks" ? ["tasks", "agents"] : ["agents", "tasks"]) {
        await send[what]();
        await new Promise((done) => setTimeout(done, 300));
      }
    };
    // The name is another conversation's by the next list the page gets.
    window.__replaceOutside = async (agent) => { state.agents = state.agents.map((a) => (a.name === agent.name ? agent : a)); await emit("agents", listed()); };
    window.__startOutside = async (agent) => { state.agents.push(agent); state.file.tasks[0].agents.push(agent.name); await emit("agents", listed()); await emit("tasks-changed", null); };
    window.__killed = [];
    window.__deleted = [];
    window.__drafts = [];
    // The backend's rule (\`Identity::is\`, src/app_session.rs).
    const same = (chosen, now) => now?.created_at === chosen.created_at && (!chosen.session_id || chosen.session_id === now.session_id);
    let waits = 0;
    const turn = async (name, now) => {
      Object.assign(state.agents.find((a) => a.name === name), now);
      await emit("agents", listed());
    };
    // Its turn ended with a question to the person, a new one each time: in its text, or asked with \`shifu ask --you\`.
    window.__asks = (name, buttons) => turn(name, { status: "needs_reply", turn_done: true, wait_kind: "turn_question", wait_id: "w-" + ++waits, waiting_for: "Which one?",
      last_message: "Which one?", ask: buttons ? { id: "ask-you-" + waits, question: "Which one?", options: ["This", "That"] } : null });
    // Something was delivered to it: it works again, with nothing asked.
    window.__works = (name) => turn(name, { status: "running", turn_done: false, wait_kind: undefined, wait_id: undefined, waiting_for: null, ask: null });
    // A reply sent from here waits until the scene lets the backend take it.
    window.__sending = null;
    const taken = (args, answer) => new Promise((done) => { window.__sending = args.text; window.__take = () => { window.__sending = null; done(answer); }; });
    mockIPC(async (cmd, args) => {
      switch (cmd) {
        case "agents_list": return listed();
        case "tasks_load": return copy(state.file);
        case "agent_kill": {
          window.__killed.push(args);
          if (!same(args.chosen, state.agents.find((a) => a.name === args.name))) throw args.name + " is no longer the conversation you chose End for; it was left open";
          end(args.name);
          await emit("agents", listed());
          return copy(state.file);
        }
        case "task_delete": {
          window.__deleted.push(args);
          const task = state.file.tasks.find((t) => t.id === args.id);
          const other = state.agents.find((a) => task.agents.includes(a.name) && !args.expected.some((e) => e.name === a.name && same(e, a)));
          if (other) throw other.name + " joined the task since you chose Delete; nothing was ended.";
          for (const name of [...task.agents]) end(name);
          state.file = { current: null, tasks: state.file.tasks.filter((t) => t !== task) };
          await emit("agents", listed());
          return copy(state.file);
        }
        case "drafts_set": window.__drafts.push(args); return null;
        case "reply_to_wait": return taken(args, "queued");
        case "answer_ask": return taken(args, { phase: "queued", input: "answer-1" });
        case "wait_reply_status": case "ask_answer_status": return "queued";
        case "term_attach": return 1;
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
const helperTab = (page) => page.locator(".dv-tab", { hasText: "Helper" });

/** The helper's tab in front beside the lead's, with the keyboard in its terminal. */
async function helperInFront(page) {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Lead", "Helper"]);
  await helperTab(page).click();
  await expect.poll(() => page.evaluate("document.querySelector('.dv-tab.dv-active-tab')?.textContent")).toBe("Helper");
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
}

function scene(name, body, mode = "simple") {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    try {
      await server.listen();
      await body(await start(browser, server, mode));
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
    expect(await typing(page)).toBe(false);
  });

  scene(`ended by the CLI, ${first} first: its drawer goes, and the lead's terminal does not take the keyboard`, async (page) => {
    await page.locator(".team-chip", { hasText: "Helper" }).click();
    await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
    await page.evaluate(`window.__endOutside('claude-helper', '${first}')`);
    await expect.poll(() => page.locator(".agent-drawer").isVisible(), { timeout: 5000 }).toBe(false);
    await page.waitForTimeout(700);
    expect(await typing(page)).toBe(false);
  }, "team");
}

scene("ending a conversation here still puts the keyboard in the next tab", async (page) => {
  await helperInFront(page);
  await helperTab(page).click({ button: "right" });
  await page.getByText(/^End\b/).first().click();
  await expect.poll(() => tabs(page), { timeout: 12000 }).toEqual(["Lead"]);
  await expect.poll(() => typing(page), { timeout: 5000 }).toBe(true);
  // The backend is told which conversation was chosen, not only its name.
  expect(await page.evaluate("window.__killed")).toEqual([{ name: "claude-helper", chosen: { created_at: 1, session_id: "s-1" } }]);
});

scene("End here, and within the Undo time one starts to wait on a reply and one no longer does: both are ended", async (page) => {
  await helperInFront(page);
  await page.evaluate("window.__asks('claude-helper')");
  await page.locator(".wait-row", { hasText: "Helper" }).waitFor();
  for (const title of ["Helper", "Lead"]) {
    await page.locator(".dv-tab", { hasText: title }).click({ button: "right" });
    await page.getByText(/^End\b/).first().click();
  }
  await expect.poll(() => page.locator(".end-notices .undo-close").count()).toBe(2);
  await page.evaluate("window.__works('claude-helper')");
  await page.evaluate("window.__asks('claude-lead')");
  await page.locator(".wait-row", { hasText: "Lead" }).waitFor();
  expect(await page.locator(".end-notices .undo-close").count()).toBe(2);
  await expect.poll(() => tabs(page), { timeout: 12000 }).toEqual([]);
  expect((await page.evaluate("window.__killed")).map((k) => k.name).sort()).toEqual(["claude-helper", "claude-lead"]);
});

scene("End here, then ended by the CLI within the Undo time: a new conversation of that name is not ended", async (page) => {
  await helperInFront(page);
  await helperTab(page).click({ button: "right" });
  await page.getByText(/^End\b/).first().click();
  await expect.poll(() => page.locator(".end-notices").isVisible()).toBe(true);
  await page.evaluate("window.__endOutside('claude-helper')");
  await expect.poll(() => page.locator(".end-notices").isVisible()).toBe(false);
  await page.evaluate(`window.__startOutside(${JSON.stringify(agentRecord("claude-helper", "Another", 2))})`);
  await page.waitForTimeout(5500);
  expect(await page.evaluate("window.__killed")).toEqual([]);
});

scene("End here, and the next list has another conversation of that name: it is not ended", async (page) => {
  await helperInFront(page);
  await helperTab(page).click({ button: "right" });
  await page.getByText(/^End\b/).first().click();
  await expect.poll(() => page.locator(".end-notices").isVisible()).toBe(true);
  await page.evaluate(`window.__replaceOutside(${JSON.stringify(agentRecord("claude-helper", "Another", 2))})`);
  await expect.poll(() => page.locator(".end-notices").isVisible()).toBe(false);
  await page.waitForTimeout(5500);
  expect(await page.evaluate("window.__killed")).toEqual([]);
});

const said = (page) => page.locator(".sidebar-errors .sidebar-error > span").allTextContents();
const item = (page, name) => page.getByRole("menuitem", { name });

scene("End takes the conversation its menu was opened for, not one that has its name by the click, in every menu that offers it", async (page) => {
  await helperInFront(page);
  const menus = {
    "the tab's ×": () => helperTab(page).locator(".dv-default-tab-action").click(),
    "the tab's menu": () => helperTab(page).click({ button: "right" }),
    "the sidebar's menu": () => page.locator('.sidebar .row[data-agent="claude-helper"]').click({ button: "right" }),
  };
  let launch = 1;
  for (const [menu, open] of Object.entries(menus)) {
    await page.evaluate("window.__works('claude-helper')");
    await open();
    await item(page, /^End /).click();
    await item(page, /^Confirm End/).waitFor();
    // Ended elsewhere, and its name another's, while the menu asks.
    await page.evaluate(`window.__replaceOutside(${JSON.stringify(agentRecord("claude-helper", "Helper", ++launch))})`);
    await item(page, /^Confirm End/).click();
    await expect.poll(() => said(page), { message: menu }).toEqual(["“Helper” is no longer the conversation you chose End for; it was left open"]);
    expect(await page.locator(".end-notices .undo-close").count(), menu).toBe(0);
    await page.locator(".sidebar-errors").getByRole("button", { name: "Close", exact: true }).click();
  }
  // Gone, with nothing in its place.
  await page.locator('.sidebar .row[data-agent="claude-helper"]').click({ button: "right" });
  await page.evaluate("window.__endOutside('claude-helper')");
  await item(page, /^End /).click();
  await expect.poll(() => said(page)).toEqual(["“Helper” has already ended"]);
  // Nothing is on its way either: that shows an Undo notice first.
  expect([await page.locator(".end-notices .undo-close").count(), await page.evaluate("window.__killed")]).toEqual([0, []]);
});

scene("Delete Task ends the conversations its menu was opened for, not one that has the name of one of them by the click", async (page) => {
  const remove = async (before = () => {}) => {
    await page.locator(".task-row", { hasText: "Release" }).click({ button: "right" });
    await item(page, /^Delete Task/).click();
    await item(page, /^End 2 agents/).waitFor();
    await before();
    await item(page, /^End 2 agents/).click();
  };
  // What each delete asked for, its conversations by name (the task lists the one that needs you first).
  const asked = () => page.evaluate("window.__deleted.map(({ id, expected }) => [id, ...expected.toSorted((a, b) => (a.name < b.name ? -1 : 1))])");
  const all = (helper) => ["t-1", { name: "claude-helper", created_at: helper, session_id: `s-${helper}` }, { name: "claude-lead", created_at: 1, session_id: "s-1" }];
  await remove(() => page.evaluate(`window.__replaceOutside(${JSON.stringify(agentRecord("claude-helper", "Helper", 2))})`));
  await expect.poll(() => said(page)).toEqual(["claude-helper joined the task since you chose Delete; nothing was ended."]);
  expect(await asked()).toEqual([all(1)]);
  // Its tabs are back, and chosen again it goes.
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Lead", "Helper"]);
  await remove();
  await expect.poll(() => page.locator(".task-row", { hasText: "Release" }).count(), { timeout: 5000 }).toBe(0);
  expect(await asked()).toEqual([all(1), all(2)]);
});

/** The conversations the window last said have a reply here that was not sent. */
const published = (page, names) => expect.poll(() => page.evaluate("window.__drafts.at(-1)?.names"), { timeout: 5000 }).toEqual(names);
/** Sends the reply in `field` with Enter: it stays published while it is on its way, and is not once taken. */
async function sent(page, field) {
  await field.fill("a secret, sent");
  await published(page, ["claude-helper"]);
  const said = await page.evaluate("window.__drafts.length");
  await field.press("Enter");
  await expect.poll(() => page.evaluate("window.__sending")).toBe("a secret, sent");
  await page.waitForTimeout(200);
  expect(await page.evaluate("window.__drafts.length"), "nothing else was said").toBe(said);
  await page.evaluate("window.__take()");
  await published(page, []);
}
/** Only names are ever published, and never the text. */
const onlyNames = async (page) => {
  const all = await page.evaluate("window.__drafts");
  expect(all.every((d) => Object.keys(d).join() === "names" && d.names.every((n) => n.startsWith("claude-")))).toBe(true);
};

scene("a reply typed in a Waiting row is published by its conversation's name until it is cancelled, erased or sent", async (page) => {
  // Said as the window starts, so that a list from before it is replaced.
  await expect.poll(() => page.evaluate("window.__drafts")).toEqual([{ names: [] }]);
  const row = page.locator(".wait-row", { hasText: "Helper" });
  // "Reply…", on a question in its text.
  const reply = row.getByRole("textbox", { name: "Reply text" });
  await page.evaluate("window.__asks('claude-helper')");
  for (const cancel of ["Escape", "Cancel"]) {
    await row.getByRole("button", { name: "Reply…" }).click();
    await reply.fill("half a secret");
    await published(page, ["claude-helper"]);
    if (cancel === "Escape") await reply.press("Escape");
    else await row.getByRole("button", { name: "Cancel", exact: true }).click();
    await published(page, []);
  }
  await row.getByRole("button", { name: "Reply…" }).click();
  await sent(page, reply);
  // "Other…", on a question asked with buttons.
  const other = row.getByRole("textbox", { name: "Other answer" });
  await page.evaluate("window.__asks('claude-helper', true)");
  await other.fill("half a secret");
  await published(page, ["claude-helper"]);
  await other.fill("");
  await published(page, []);
  await sent(page, other);
  // The question goes away: the row stays for the text, and so does the name, until that is erased.
  await page.evaluate("window.__asks('claude-helper', true)");
  await other.fill("half a secret");
  await published(page, ["claude-helper"]);
  await page.evaluate("window.__works('claude-helper')");
  await expect.poll(() => row.locator(".ask-status").textContent()).toMatch(/draft is kept/i);
  await published(page, ["claude-helper"]);
  await other.fill("");
  await published(page, []);
  await onlyNames(page);
});

scene("a reply typed above the drawer's terminal is published until it is erased, sent, or the drawer closes or moves on", async (page) => {
  await page.evaluate(`window.__startOutside(${JSON.stringify(agentRecord("claude-other", "Second", 3))})`);
  await page.evaluate("window.__asks('claude-helper', true)");
  await page.evaluate("window.__asks('claude-other', true)");
  const show = async (title) => {
    await page.locator(".team-chip", { hasText: title }).click();
    await expect.poll(() => page.locator(".agent-drawer-name").textContent()).toBe(title);
    // Its terminal takes the keyboard a frame later: text put in a field before that could land in the terminal.
    await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
  };
  const other = page.locator(".agent-drawer-top").getByRole("textbox", { name: "Other answer" });
  await show("Helper");
  await other.fill("half a secret");
  await published(page, ["claude-helper"]);
  await other.fill("");
  await published(page, []);
  // Closed.
  await other.fill("half a secret");
  await published(page, ["claude-helper"]);
  await page.locator(".agent-drawer-close").click();
  await published(page, []);
  // Typed in its Waiting row as well: closing the drawer takes only what was typed there.
  await show("Helper");
  const inRow = page.locator(".wait-row", { hasText: "Helper" }).getByRole("textbox", { name: "Other answer" });
  await inRow.fill("one half");
  await other.fill("the other half");
  await page.locator(".agent-drawer-close").click();
  await page.waitForTimeout(200);
  await published(page, ["claude-helper"]);
  await inRow.fill("");
  await published(page, []);
  // Moved to another conversation, which has nothing typed until something is.
  await show("Helper");
  await other.fill("half a secret");
  await published(page, ["claude-helper"]);
  await show("Second");
  await published(page, []);
  await other.fill("half a secret");
  await published(page, ["claude-other"]);
  await show("Helper");
  await published(page, []);
  await sent(page, other);
  // The question goes away under the hand: the text stays, and so does its name as it is typed on.
  await page.evaluate("window.__asks('claude-helper', true)");
  await other.click();
  await page.keyboard.type("half");
  await published(page, ["claude-helper"]);
  await page.evaluate("window.__works('claude-helper')");
  await expect.poll(() => page.locator(".agent-drawer-top .ask-status").textContent()).toMatch(/draft is kept/i);
  await page.keyboard.type(" a secret");
  expect(await other.inputValue()).toBe("half a secret");
  await page.waitForTimeout(200);
  await published(page, ["claude-helper"]);
  await page.locator(".agent-drawer-close").click();
  await published(page, []);
  await onlyNames(page);
}, "team");

scene("text dictation is still composing in a terminal is published until the program has it", async (page) => {
  await helperInFront(page);
  await published(page, []);
  const compose = (type, data) => page.evaluate(([type, data]) => document.activeElement.dispatchEvent(new CompositionEvent(type, { data, bubbles: true })), [type, data]);
  await compose("compositionstart", "");
  await compose("compositionupdate", "half a secret");
  await published(page, ["claude-helper"]);
  // Ended here, xterm.js has yet to hand it to the program. Looked at inside the page, whose timers keep their order
  // however slow the machine is.
  const soonAfter = await page.evaluate(async () => {
    document.activeElement.dispatchEvent(new CompositionEvent("compositionend", { data: "half a secret", bubbles: true }));
    await new Promise((done) => setTimeout(done, 100));
    return window.__drafts.at(-1);
  });
  expect(soonAfter).toEqual({ names: ["claude-helper"] });
  await published(page, []);
  await onlyNames(page);
});
