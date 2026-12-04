// Run with SHIFU_TEST_CONNECTOR. Navigation while launches and saves are still on their way (#317): the real
// main.ts in the browser, against a small backend whose commands the test holds back and lets go one by one.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0nav-order-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "nav-order-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const agentView = (name, title, cwd = "/w/mine") => ({ name, kind: "claude", cwd, dir_name: "w", branch: null, title,
  status: "running", status_since: 1, last_message: null, exited: false });
const task = (id, name, created, agents = [], project = "/w/mine") => ({ id, project, name, auto_name: false, created_at: created, agents });
const clis = { agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com" }], tmux: "/bin/tmux", shell_read: true };

/** Loads main.ts with a backend that keeps `state` like the native one: the task list, the agents (their lists
 *  numbered in the order they are read), the saved layouts and the saved current task.
 *
 *  `__hold(cmd, phase)` makes every later call of `cmd` wait: "before" it does its work (a slow launch, a slow
 *  save), or "after", with its reply already made (a reply overtaken on its way). `__parked` counts the calls
 *  waiting, `__release(cmd, phase, i)` lets the i-th go, `__unhold` lets all go and stops holding. */
async function start(browser, server, state) {
  const page = await browser.newPage();
  await page.route("**/nav-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "nav-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ roles: { shown: [], present: [] }, recent: [], clis, agents: [], layouts: {}, ...state })};
    window.__state = state;
    window.__calls = {};
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const held = { before: {}, after: {} };
    window.__hold = (cmd, phase = "before") => { held[phase][cmd] ??= []; };
    window.__parked = (cmd, phase = "before") => held[phase][cmd]?.length ?? 0;
    window.__release = (cmd, phase = "before", i = 0) => held[phase][cmd].splice(i, 1)[0]();
    window.__unhold = (cmd, phase = "before") => { const waiting = held[phase][cmd] ?? []; delete held[phase][cmd]; waiting.forEach((go) => go()); };
    const gate = (cmd, phase) => held[phase][cmd] && new Promise((go) => held[phase][cmd].push(go));
    let seq = 0;
    let made = 0;
    const listed = () => ({ seq: ++seq, agents: copy(state.agents) });
    const launch = (project, title) => {
      const agent = { name: "claude-" + (++made), kind: "claude", cwd: project, dir_name: "w", branch: null, title,
        status: "running", status_since: 1, last_message: null, exited: false };
      state.agents.push(agent);
      return agent.name;
    };
    const work = (cmd, args) => {
      switch (cmd) {
        case "agents_list": return listed();
        case "tasks_load": return copy(state.file);
        case "layout_load": return state.layouts[args.taskId] ?? null;
        case "layout_save": state.layouts[args.taskId] = args.json; return null;
        case "task_new": {
          const name = args.name || "Task " + (made + 1);
          const agent = launch(args.project, name + " work");
          const id = "t" + made;
          state.file.tasks.push({ id, project: args.project, name, auto_name: !args.name, created_at: 100 + made, agents: [agent] });
          state.file.current = id;
          return { file: copy(state.file), agent };
        }
        case "task_add_agent": {
          const owner = state.file.tasks.find((t) => t.id === args.id);
          if (!owner) throw "no task " + args.id;
          const agent = launch(owner.project, "Added " + (made + 1));
          owner.agents.push(agent);
          return { file: copy(state.file), agent };
        }
        case "task_delete": {
          if (state.deleteFail) throw "could not end its agents";
          const gone = state.file.tasks.find((t) => t.id === args.id);
          if (!gone) throw "no task " + args.id;
          state.file.tasks = state.file.tasks.filter((t) => t !== gone);
          state.agents = state.agents.filter((a) => !gone.agents.includes(a.name));
          delete state.layouts[args.id];
          if (state.file.current === args.id) state.file.current = state.file.tasks.at(-1)?.id ?? null;
          return copy(state.file);
        }
        case "task_set_current":
          if (!state.file.tasks.some((t) => t.id === args.id)) throw "no task " + args.id;
          state.file.current = args.id;
          return copy(state.file);
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "bots_dir": return "/h/bots";
        case "roles_get": return state.roles;
        case "recent_dirs": return state.recent;
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "permissions_chosen": return true;
        case "clis_detect": return state.clis;
        case "language_get": return "en";
        case "ui_chinese": return false;
        case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "search_conversations": case "bot_list": case "models_list": case "task_goals_get": return [];
        default: return null;
      }
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      await gate(cmd, "before");
      const reply = work(cmd, args);
      await gate(cmd, "after");
      return reply;
    }, { shouldMockEvents: true });
    const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
    /** The watcher noticed a change: the whole list, numbered at this moment. */
    window.__watcher = () => emit("agents", listed());
    await import("/src/main.ts");
  })()`);
  return page;
}

/** Runs `body` on a page started with `state`, in the shared browser. */
function scene(name, state, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    try {
      await server.listen();
      const page = await start(browser, server, state);
      try {
        await page.locator(".sidebar .new-task").waitFor({ timeout: 5000 });
        await body(page);
      } finally { await page.close(); }
    } finally { await browser.close(); await server.close(); }
  }, 30000);
}

const hold = (page, cmd, phase = "before") => page.evaluate(([c, p]) => window.__hold(c, p), [cmd, phase]);
const release = (page, cmd, phase = "before", i = 0) => page.evaluate(([c, p, n]) => window.__release(c, p, n), [cmd, phase, i]);
const unhold = (page, cmd, phase = "before") => page.evaluate(([c, p]) => window.__unhold(c, p), [cmd, phase]);
/** Waits until `count` calls of `cmd` are held back. */
const parked = (page, cmd, count, phase = "before") =>
  expect.poll(() => page.evaluate(([c, p]) => window.__parked(c, p), [cmd, phase]), { timeout: 5000 }).toBe(count);
const calls = (page, cmd) => page.evaluate((c) => (window.__calls[c] ?? []).length, cmd);
/** The conversations the page knows (its store, the same module main.ts uses). */
const knownAgents = (page) => page.evaluate('import("/src/store.ts").then((store) => store.getAgents().map((a) => a.name))');
/** The task selected in the page. */
const selected = (page) => page.evaluate('import("/src/store.ts").then((store) => store.getCurrentId())');
const sidebarText = (page) => page.evaluate("document.querySelector('.projects').innerText");
const tabs = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)");
const activeTab = (page) => page.evaluate("document.querySelector('.dv-groupview.dv-active-group .dv-tab.dv-active-tab')?.textContent ?? null");
const savedCurrent = (page) => page.evaluate("window.__state.file.current");
const layoutOf = (page, id) => page.evaluate((t) => window.__state.layouts[t] ?? "", id);
/** Lets every promise and timer already due in the page run. */
const settle = (page, ms = 300) => page.waitForTimeout(ms);

/** Fills the New Task popover with `name` in its preselected folder and submits it. */
async function newTask(page, name) {
  await page.locator(".sidebar .new-task").click();
  await page.locator(".new-pop .text-input").fill(name);
  await page.locator(".new-pop").getByRole("button", { name: "Create" }).click();
}
const clickTask = (page, name) => page.locator(".projects").getByText(name, { exact: true }).first().click({ timeout: 5000 });

const orig = () => ({ file: { current: "o", tasks: [task("o", "Orig", 1, ["claude-o", "claude-o2"])] },
  agents: [agentView("claude-o", "Orig work"), agentView("claude-o2", "Orig more")] });

scene("an older New Task reply arriving late does not hide the task made after it", orig(), async (page) => {
  await hold(page, "task_new", "after");
  await newTask(page, "Alpha");
  await parked(page, "task_new", 1, "after");
  await newTask(page, "Beta");
  await parked(page, "task_new", 2, "after");
  // Beta's reply first, then Alpha's, which was made before Beta existed.
  await release(page, "task_new", "after", 1);
  await expect.poll(() => sidebarText(page), { timeout: 5000 }).toContain("Beta");
  await release(page, "task_new", "after", 0);
  await expect.poll(() => sidebarText(page), { timeout: 5000 }).toContain("Alpha");
  await settle(page);
  expect(await sidebarText(page)).toContain("Beta");
});

scene("an agent list read before the watcher's newer one does not hide the conversation that started since", orig(), async (page) => {
  await hold(page, "agents_list", "after");
  await newTask(page, "Alpha");
  // The launch's list is read (Alpha's conversation is in it) and its reply is still on its way...
  await parked(page, "agents_list", 1, "after");
  // ...when a conversation joins Orig from outside (shifu new) and the watcher reports the list with it.
  await page.evaluate(`(() => {
    const s = window.__state;
    s.agents.push({ ...s.agents[0], name: "claude-late", title: "Late arrival" });
    s.file.tasks.find((t) => t.id === "o").agents.push("claude-late");
    return window.__watcher();
  })()`);
  await expect.poll(() => knownAgents(page), { timeout: 5000 }).toContain("claude-late");
  await unhold(page, "agents_list", "after");
  await expect.poll(() => sidebarText(page), { timeout: 5000 }).toContain("Alpha");
  await settle(page);
  expect(await knownAgents(page)).toEqual(expect.arrayContaining(["claude-late", "claude-1"]));
});

scene("the saved current task ends as the one on screen, however the saves are delayed",
  { file: { current: "o", tasks: [task("o", "Orig", 1), task("b", "Bravo", 2), task("c", "Charlie", 3)] } }, async (page) => {
    await hold(page, "task_set_current");
    await clickTask(page, "Bravo");
    await clickTask(page, "Charlie");
    await clickTask(page, "Bravo");
    await clickTask(page, "Charlie");
    await parked(page, "task_set_current", 1); // one save at a time
    // Saves sent together could land in any order: let the newest waiting one go first, until none is left.
    for (let quiet = 0; quiet < 3;) {
      const waiting = await page.evaluate("window.__parked('task_set_current')");
      if (waiting) await release(page, "task_set_current", "before", waiting - 1);
      quiet = waiting ? 0 : quiet + 1;
      await settle(page, 100);
    }
    expect(await selected(page)).toBe("c");
    expect(await savedCurrent(page)).toBe("c");
    // Startup's own save, Bravo's first, then only the last: the ones between were replaced while they waited.
    expect(await page.evaluate("window.__calls.task_set_current.map((a) => a.id)")).toEqual(["o", "b", "c"]);
  });
