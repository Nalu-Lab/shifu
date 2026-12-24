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

/** A layout as a returning user has it: every conversation of a task of several in one group, the last in front (as opening them all used to leave it).
 *  Since #369 a task with no saved layout opens on its lead alone; these scenes are about tabs, so they start where
 *  every tab is open. */
const tabsLayout = (names) => JSON.stringify({
  grid: { root: { type: "branch", data: [{ type: "leaf", data: { views: names, activeView: names[names.length - 1], id: "1" }, size: 1000 }], size: 800 },
    width: 1000, height: 800, orientation: "HORIZONTAL" },
  panels: Object.fromEntries(names.map((n) => [n, { id: n, contentComponent: "terminal", tabComponent: "agent", params: { agent: n }, title: n, renderer: "always" }])),
  activeGroup: "1",
});
const allTabs = (state) => Object.fromEntries((state.file?.tasks ?? []).filter((t) => (t.agents ?? []).length > 1).map((t) => [t.id, tabsLayout(t.agents)]));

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
    const state = ${JSON.stringify({ roles: { shown: [], present: [] }, recent: [], clis, agents: [], layouts: allTabs(state), ...state })};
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
    /** \`nth\`: which call of \`cmd\` this is, in the order they were made (a held-back one may finish later). */
    const work = (cmd, args, nth) => {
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
          const agent = launch(owner.project, "Added " + nth);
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
        case "role_refresh": return null;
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
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": return {};
        case "search_conversations": case "bot_list": case "models_list": return [];
        default: return null;
      }
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      const nth = (window.__calls[cmd] ??= []).push(args);
      await gate(cmd, "before");
      const reply = work(cmd, args, nth);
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
const emitMenu = (page, item) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "${item}"))`);
/** ⌘T, then the first agent in the list. */
async function addConversation(page) {
  await emitMenu(page, "new");
  await page.locator(".add-pop .agent-item").first().click({ timeout: 5000 });
}
const savedTabs = async (page, id) => Object.keys(JSON.parse((await layoutOf(page, id)) || '{"panels":{}}').panels);
const loadedLayouts = (page) => page.evaluate("(window.__calls.layout_load ?? []).map((a) => a.taskId)");
/** Clicks the task's row in the sidebar (a task with one conversation shows that conversation's row). */
/** A task of several conversations is folded (#355): this shows its rows without opening it (no request). */
const unfold = async (page, id) => {
  const disclosure = page.locator(`.task[data-task-id="${id}"] .task-disclosure`);
  if (await disclosure.getAttribute("aria-expanded") === "false") await disclosure.click({ timeout: 5000 });
};
const clickTask = (page, id) => page.locator(`.task[data-task-id="${id}"] :is(.task-row, .row-task):visible`).first().click({ timeout: 5000 });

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
    await clickTask(page, "b");
    await clickTask(page, "c");
    await clickTask(page, "b");
    await clickTask(page, "c");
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

const three = (current = "o") => ({
  file: { current, tasks: [task("o", "Orig", 1, ["claude-o", "claude-o2"]), task("b", "Bravo", 2, ["claude-b"], "/w/b"), task("c", "Charlie", 3, ["claude-c"], "/w/c"),
    task("d", "Delta", 4, ["claude-d"], "/w/d")] },
  agents: [agentView("claude-o", "Orig work"), agentView("claude-o2", "Orig more"), agentView("claude-b", "Bravo work", "/w/b"), agentView("claude-c", "Charlie work", "/w/c"),
    agentView("claude-d", "Delta work", "/w/d")],
});

for (const [order, first] of [["finishing in order", 0], ["the second finishing first", 1]]) {
  scene(`two conversations started in a row both get their tab, both are saved, and the later one stays in front (${order})`, orig(), async (page) => {
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Orig work", "Orig more"]);
    await hold(page, "task_add_agent");
    await addConversation(page);
    await parked(page, "task_add_agent", 1);
    await addConversation(page);
    await parked(page, "task_add_agent", 2);
    await release(page, "task_add_agent", "before", first);
    await expect.poll(() => tabs(page), { timeout: 5000 }).toHaveLength(3);
    await release(page, "task_add_agent");
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(expect.arrayContaining(["Added 1", "Added 2"]));
    await settle(page, 900); // the layout's save delay
    expect(await activeTab(page)).toBe("Added 2");
    expect(await savedTabs(page, "o")).toEqual(expect.arrayContaining(["claude-o", "claude-o2", "claude-1", "claude-2"]));
  });
}

scene("a conversation that finishes starting after the user left its task has its tab there on return", three(), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Orig work");
  await hold(page, "task_add_agent");
  await addConversation(page);
  await parked(page, "task_add_agent", 1);
  await clickTask(page, "b"); // saves Orig's layout, without the new tab
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Bravo work"]);
  await release(page, "task_add_agent");
  await expect.poll(() => knownAgents(page), { timeout: 5000 }).toContain("claude-1");
  await settle(page, 900);
  expect(await tabs(page)).toEqual(["Bravo work"]); // not opened where the user is
  expect(await layoutOf(page, "b")).not.toContain("claude-1");
  await clickTask(page, "o");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(expect.arrayContaining(["Orig work", "Orig more", "Added 1"]));
});

scene("a conversation picked from search opens only in its own task, not in the task clicked right after", three("b"), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Bravo work"]);
  await hold(page, "layout_load");
  await page.locator(".side-search-input").fill("Orig more");
  await page.locator(".search-row").first().click({ timeout: 5000 });
  await parked(page, "layout_load", 1); // Orig's layout is on its way
  await page.locator(".side-search-input").fill("");
  await clickTask(page, "c");
  await unhold(page, "layout_load");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Charlie work");
  await settle(page, 900);
  expect(await selected(page)).toBe("c");
  expect(await tabs(page)).toEqual(["Charlie work"]);
  expect(await layoutOf(page, "c")).not.toContain("claude-o");
});

scene("clicking three tasks in a row goes straight to the last: the one in between is never loaded or saved", three(), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Orig work");
  await hold(page, "layout_load");
  await clickTask(page, "b");
  await parked(page, "layout_load", 1);
  await clickTask(page, "c");
  await clickTask(page, "d");
  await unhold(page, "layout_load");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Delta work"]);
  await settle(page, 900);
  expect(await loadedLayouts(page)).toEqual(["o", "b", "d"]);
  // Bravo's layout arrived after Delta was asked for: its terminal was never mounted.
  expect(await page.evaluate("window.__calls.term_attach.map((a) => a.name)")).not.toContain("claude-b");
  expect(await layoutOf(page, "c")).toBe("");
  expect(await savedCurrent(page)).toBe("d");
});

scene("a task picked while the Project Manager's instructions refresh keeps the view",
  { file: { current: "x", tasks: [task("w", "Mine", 2), task("pm", "Project Manager", 1, ["claude-pm"], "/h/pm"), task("x", "Other", 3, [], "/w/other")] },
    agents: [agentView("claude-pm", "Status report", "/h/pm")], roles: { shown: ["pm"], present: ["pm"] } }, async (page) => {
    await hold(page, "role_refresh");
    await page.locator(".resident-section").getByLabel("Project Manager", { exact: true }).first().click({ timeout: 5000 });
    await parked(page, "role_refresh", 1);
    await clickTask(page, "w");
    await unhold(page, "role_refresh");
    await settle(page, 900);
    expect(await selected(page)).toBe("w");
    expect(await tabs(page)).toEqual([]);
    expect(await page.evaluate("window.__calls.task_set_current.map((a) => a.id)")).not.toContain("pm");
    expect(await savedCurrent(page)).toBe("w");
  });

scene("a new task that finishes starting after the user picked another task leaves them there, saved as current, with its tab ready", three(), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Orig work");
  await hold(page, "task_new");
  await newTask(page, "Alpha");
  await parked(page, "task_new", 1);
  await clickTask(page, "b");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Bravo work"]);
  await release(page, "task_new"); // the backend makes the new task current
  await expect.poll(() => sidebarText(page), { timeout: 5000 }).toContain("Alpha");
  await settle(page);
  expect(await selected(page)).toBe("b");
  expect(await tabs(page)).toEqual(["Bravo work"]);
  expect(await savedCurrent(page)).toBe("b"); // the selection on screen was saved over it again
  await clickTask(page, "t1");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Alpha work"]);
});

scene("two new tasks asked for in a row end on the second, also when it finishes first", orig(), async (page) => {
  await hold(page, "task_new");
  await newTask(page, "Alpha");
  await parked(page, "task_new", 1);
  await newTask(page, "Beta");
  await parked(page, "task_new", 2);
  await release(page, "task_new", "before", 1);
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Beta work"]);
  await release(page, "task_new");
  await expect.poll(() => sidebarText(page), { timeout: 5000 }).toContain("Alpha");
  await settle(page);
  expect(await tabs(page)).toEqual(["Beta work"]);
  const beta = await selected(page);
  expect(await page.evaluate((id) => window.__state.file.tasks.find((t) => t.id === id).name, beta)).toBe("Beta");
  expect(await savedCurrent(page)).toBe(beta);
});

scene("a new task asked for from the progress page is shown when it has started; the page opened after asking stays", orig(), async (page) => {
  const progress = page.locator(".tool-rail").getByRole("button", { name: "Progress" });
  await progress.click({ timeout: 5000 });
  await page.locator('.tool-rail .active[aria-label="Progress"]').waitFor({ timeout: 5000 });
  await newTask(page, "Alpha");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Alpha work"]);
  expect(await page.locator('.tool-rail .active[aria-label="Progress"]').count()).toBe(0); // the new task is not left under the page
  // The other way round: the progress page opened while the next task is still starting.
  await hold(page, "task_new");
  await newTask(page, "Beta");
  await parked(page, "task_new", 1);
  await progress.click({ timeout: 5000 });
  await release(page, "task_new");
  await expect.poll(() => sidebarText(page), { timeout: 5000 }).toContain("Beta");
  await settle(page);
  expect(await page.locator('.tool-rail .active[aria-label="Progress"]').count()).toBe(1);
  expect(await page.evaluate((id) => window.__state.file.tasks.find((t) => t.id === id).name, await selected(page))).toBe("Alpha");
});

scene("reopening a closed tab of another task does not put it into the task picked meanwhile", three(), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Orig work", "Orig more"]);
  const closed = await activeTab(page);
  await emitMenu(page, "close");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toHaveLength(1);
  await clickTask(page, "b");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Bravo work"]);
  await hold(page, "layout_load");
  await emitMenu(page, "reopen-closed"); // goes back to Orig first
  await parked(page, "layout_load", 1);
  await clickTask(page, "c");
  await unhold(page, "layout_load");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Charlie work");
  await settle(page, 900);
  expect(await tabs(page)).toEqual(["Charlie work"]);
  expect(await layoutOf(page, "c")).not.toContain("claude-o");
  // The tab is still ready to reopen, in its own task.
  await emitMenu(page, "reopen-closed");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain(closed);
  expect(await selected(page)).toBe("o");
});

/** The sidebar's context menu on the task: Delete, then the confirmation. */
async function deleteTask(page, id) {
  await page.locator(`.task[data-task-id="${id}"] :is(.task-row, .row-task):visible`).first().click({ button: "right", timeout: 5000 });
  await page.locator(".ctx-menu .popup-item.danger").click({ timeout: 5000 });
  await page.locator(".ctx-menu .popup-item.danger").click({ timeout: 5000 });
}

scene("a failed delete does not bring its layout back over the task picked meanwhile", { ...three(), deleteFail: true }, async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Orig work");
  await hold(page, "task_delete");
  await deleteTask(page, "o");
  await parked(page, "task_delete", 1);
  await clickTask(page, "b");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Bravo work"]);
  await release(page, "task_delete");
  await settle(page, 900);
  expect(await selected(page)).toBe("b");
  expect(await tabs(page)).toEqual(["Bravo work"]);
  // Orig is still there, as it was.
  await clickTask(page, "o");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Orig work", "Orig more"]);
});

scene("a failed delete leaves the task as it was, with the conversation clicked meanwhile in front, and saves its layout again",
  { ...orig(), deleteFail: true }, async (page) => {
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Orig work", "Orig more"]);
    expect(await activeTab(page)).toBe("Orig more");
    await hold(page, "task_delete");
    await deleteTask(page, "o");
    await parked(page, "task_delete", 1);
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual([]); // its panels are gone while it is deleted
    await unfold(page, "o");
    await page.locator('.projects .row[data-agent="claude-o"]').click({ timeout: 5000 });
    await release(page, "task_delete");
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Orig work", "Orig more"]);
    await expect.poll(() => activeTab(page), { timeout: 5000 }).toBe("Orig work");
    expect(await selected(page)).toBe("o");
    // The dock belongs to the task again: a change to its tabs is saved.
    await emitMenu(page, "close");
    await settle(page, 900);
    expect(await savedTabs(page, "o")).toEqual(["claude-o2"]);
  });

scene("a task the user clicks into while it is being deleted leaves no layout behind, and the view moves on to another task", three(), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Orig work");
  await hold(page, "task_delete");
  await deleteTask(page, "b");
  await parked(page, "task_delete", 1);
  await clickTask(page, "b");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Bravo work"]);
  await release(page, "task_delete");
  await expect.poll(() => selected(page), { timeout: 5000 }).not.toBe("b");
  await settle(page, 900);
  const next = await selected(page);
  expect(next).not.toBeNull(); // not a blank dock while tasks exist
  expect(await tabs(page)).not.toContain("Bravo work");
  expect(await tabs(page)).not.toEqual([]);
  await clickTask(page, next === "c" ? "d" : "c");
  await settle(page, 900);
  expect(await layoutOf(page, "b")).toBe("");
});

scene("a delete's reply arriving after a new task was made does not hide the new task or blank the dock", orig(), async (page) => {
  await hold(page, "task_new");
  await hold(page, "task_delete", "after");
  await newTask(page, "Alpha");
  await parked(page, "task_new", 1);
  await deleteTask(page, "o");
  await parked(page, "task_delete", 1, "after"); // deleted in the backend; the reply (an empty list) is on its way
  await release(page, "task_new");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Alpha work"]);
  await release(page, "task_delete", "after");
  await settle(page, 900);
  expect(await sidebarText(page)).toContain("Alpha");
  expect(await selected(page)).toBe("t1");
  expect(await tabs(page)).toEqual(["Alpha work"]);
});

scene("deleting the only task while a new one starts ends on the new task, also when a conversation was clicked in between", orig(), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Orig work");
  await hold(page, "task_new");
  await newTask(page, "Alpha");
  await parked(page, "task_new", 1);
  await unfold(page, "o");
  await page.locator('.projects .row[data-agent="claude-o"]').click({ timeout: 5000 }); // a later request than New Task
  await deleteTask(page, "o");
  await expect.poll(() => selected(page), { timeout: 5000 }).toBeNull();
  await release(page, "task_new");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Alpha work"]);
  expect(await selected(page)).toBe("t1");
  expect(await savedCurrent(page)).toBe("t1");
});

scene("a conversation that finished starting in a task whose delete then failed has its tab when the task comes back", { ...orig(), deleteFail: true }, async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Orig work", "Orig more"]);
  await hold(page, "task_add_agent");
  await hold(page, "task_delete");
  await addConversation(page);
  await parked(page, "task_add_agent", 1);
  await deleteTask(page, "o");
  await parked(page, "task_delete", 1);
  await release(page, "task_add_agent");
  await expect.poll(() => knownAgents(page), { timeout: 5000 }).toContain("claude-1");
  await settle(page);
  expect(await tabs(page)).toEqual([]); // nothing opens in the emptied dock
  await release(page, "task_delete");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(expect.arrayContaining(["Orig work", "Orig more", "Added 1"]));
});

scene("the progress page opened after asking for a new task stays open when nothing else is selected; the new task is under it", orig(), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Orig work");
  await hold(page, "task_new");
  await newTask(page, "Alpha");
  await parked(page, "task_new", 1);
  await deleteTask(page, "o");
  await expect.poll(() => selected(page), { timeout: 5000 }).toBeNull();
  await page.locator(".tool-rail").getByRole("button", { name: "Progress" }).click({ timeout: 5000 });
  await page.locator('.tool-rail .active[aria-label="Progress"]').waitFor({ timeout: 5000 });
  await release(page, "task_new");
  await expect.poll(() => selected(page), { timeout: 5000 }).toBe("t1"); // not a blank dock underneath
  await settle(page);
  expect(await page.locator('.tool-rail .active[aria-label="Progress"]').count()).toBe(1);
  expect(await tabs(page)).toEqual(["Alpha work"]);
});

scene("Delete asked twice for the same task deletes it once", three(), async (page) => {
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Orig work");
  await hold(page, "task_delete");
  await hold(page, "tasks_load");
  await deleteTask(page, "o");
  await parked(page, "task_delete", 1);
  await deleteTask(page, "o"); // its row is still in the sidebar until the first delete answers
  await settle(page);
  // Without the guard a second delete waits here; it would fail with "no task o" once the first went through,
  // and its recovery would put the deleted task back on screen and let its layout be saved again.
  expect(await calls(page, "task_delete")).toBe(1);
  await unhold(page, "task_delete");
  await settle(page);
  await unhold(page, "tasks_load");
  await expect.poll(() => selected(page), { timeout: 5000 }).not.toBeNull();
  await settle(page, 900);
  expect(await selected(page)).not.toBe("o");
  expect(await tabs(page)).not.toContain("Orig work");
  expect(await page.locator(".sidebar-errors").innerText()).not.toContain("no task"); // nothing from a second delete
  expect(await layoutOf(page, "o")).toBe("");
});

scene("a conversation clicked just as its task's delete begins, before the dock got round to emptying, is in front after the delete fails",
  { ...three("b"), deleteFail: true }, async (page) => {
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Bravo work"]);
    // Keep the dock busy: a conversation finishes starting in Bravo after the user went to Orig, and noting its
    // tab in Bravo's layout waits for that layout to be read.
    await hold(page, "task_add_agent");
    await addConversation(page);
    await parked(page, "task_add_agent", 1);
    await clickTask(page, "o");
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Orig work", "Orig more"]);
    await hold(page, "layout_load");
    await release(page, "task_add_agent");
    await parked(page, "layout_load", 1);
    await hold(page, "task_delete");
    await deleteTask(page, "o"); // emptying the dock waits its turn
    await unfold(page, "o");
    await page.locator('.projects .row[data-agent="claude-o"]').click({ timeout: 5000 });
    await unhold(page, "layout_load");
    await parked(page, "task_delete", 1);
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual([]);
    await release(page, "task_delete");
    await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Orig work", "Orig more"]);
    await settle(page);
    expect(await activeTab(page)).toBe("Orig work");
  });

scene("a pinned role's agent picker does not pop up over the task picked while its folder was looked up",
  { file: { current: "x", tasks: [task("w", "Mine", 2), task("x", "Other", 3, [], "/w/other")] }, roles: { shown: ["pm"], present: ["pm"] } }, async (page) => {
    await hold(page, "pm_dir");
    await page.locator(".resident-section").getByLabel("Project Manager", { exact: true }).first().click({ timeout: 5000 });
    await parked(page, "pm_dir", 1);
    await clickTask(page, "w");
    await unhold(page, "pm_dir");
    await settle(page, 600);
    expect(await page.locator(".add-pop").count()).toBe(0);
    expect(await selected(page)).toBe("w");
    // Asked for again with nothing in between, it does ask which agent.
    await page.locator(".resident-section").getByLabel("Project Manager", { exact: true }).first().click({ timeout: 5000 });
    await page.locator(".add-pop").waitFor({ timeout: 5000 });
  });
