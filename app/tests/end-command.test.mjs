// Run with SHIFU_TEST_CONNECTOR. `shifu end` (#548) ends a conversation outside the app: its record and its place in
// the task go, and the watchers tell the window. The tab closes and the row goes, the tab that takes its place does
// not take the keyboard, and it still does when the person ends the conversation here. Text typed for it is not lost.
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

const agent = (name, title) => ({ name, kind: "claude", cwd: "/w/mine", dir_name: "w", branch: null, title, status: "idle",
  status_since: 1, last_message: null, exited: false, session_id: `s-${name}` });
const state = (mode) => ({
  agents: [agent("claude-lead", "Lead"), agent("claude-helper", "Helper")],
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
    const listed = () => ({ seq: ++seq, agents: copy(state.agents) });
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
    window.__killed = [];
    window.__sent = [];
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
        case "reply_to_wait": case "answer_ask": window.__sent.push(args); return null;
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
    const row = (title) => page.locator(".wait-row", { hasText: title });
    const reply = row("Helper").getByRole("textbox", { name: "Reply text" });
    const other = row("Second").getByRole("textbox", { name: "Other answer" });
    await page.locator(".team-chip", { hasText: "Third" }).click();
    // Its terminal takes the keyboard a frame later: text put in a field before that could land in the terminal.
    await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
    await page.locator(".agent-drawer-top").getByRole("textbox", { name: "Other answer" }).fill("the third one");
    await other.fill("the second one");
    await row("Helper").getByRole("button", { name: "Reply…" }).click();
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
    await row("Helper").getByRole("button", { name: "Cancel", exact: true }).click();
    await other.fill("");
    await other.blur();
    await expect.poll(() => page.locator(".wait-row").count()).toBe(0);
  }, "team");
}
