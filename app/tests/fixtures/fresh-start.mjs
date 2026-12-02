// Run with SHIFU_TEST_CONNECTOR. A new user's first start and a returning one's after opening the Project Manager
// (#313), on the local workspace with the backend mocked.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0fresh-start-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "fresh-start-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const emitMenu = (page, item) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "${item}"))`);

/** Loads main.ts with `state` as the backend; `window.__calls` records the commands' arguments. */
async function start(browser, server, state) {
  const page = await browser.newPage();
  await page.route("**/fresh-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "fresh-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify(state)};
    window.__calls = {};
    window.__seq = [];
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms ?? 0));
    let rolesGets = 0;
    let pmLookups = 0;
    let newTasks = 0;
    let delayedOnce = false;
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      window.__seq.push(cmd);
      switch (cmd) {
        case "agents_list":
          // \`agentsListDelayOnce\`: the first list read after a task_new answers that late (an overtaken response).
          if (state.agentsListDelayOnce && newTasks > 0 && !delayedOnce) { delayedOnce = true; await sleep(state.agentsListDelayOnce); }
          return state.agents ?? [];
        case "search_conversations": return [];
        case "tasks_load": return copy(state.file);
        case "layout_load": return (state.layouts ?? {})[args.taskId] ?? null;
        case "layout_save": (window.__layouts ??= {})[args.taskId] = args.json; return null;
        case "task_new":
          if (state.backend) {
            // A small task store, like the native one: the task is written when its launch finishes.
            const n = ++newTasks;
            await sleep((state.taskNewDelays ?? [])[n - 1]);
            const agent = { name: \`claude-\${n}\`, kind: "claude", cwd: args.project, dir_name: "p", branch: null, title: (args.name || \`Task \${n}\`) + " work",
              status: "running", status_since: 1, last_message: null, exited: false };
            state.agents = [...(state.agents ?? []), agent];
            const task = { id: \`t\${n}\`, project: args.project, name: args.name || \`Task \${n}\`, auto_name: !args.name, created_at: 100 + n, agents: [agent.name] };
            state.file.tasks.push(task);
            state.file.current = task.id;
            return { file: copy(state.file), agent: agent.name };
          }
          if (!state.taskNewResult) return null;
          await sleep(state.taskNewDelay);
          state.agents = [...(state.agents ?? []), state.taskNewResult.agent];
          return { file: state.taskNewResult.file, agent: state.taskNewResult.agent.name };
        case "task_delete":
          await sleep(state.deleteDelay);
          if (state.deleteFail) throw "could not end its agents";
          state.file.tasks = state.file.tasks.filter((t) => t.id !== args.id);
          if (state.file.current === args.id) state.file.current = state.file.tasks.at(-1)?.id ?? null;
          return copy(state.file);
        case "task_set_current": if (state.backend) state.file.current = args.id; return null;
        case "setup_run":
          if (!state.setupResult) return null;
          state.agents = [...(state.agents ?? []), state.setupResult.agent];
          return { file: state.setupResult.file, agent: state.setupResult.agent.name };
        case "pm_dir": if (state.pmFail || ++pmLookups <= (state.pmFailFirst ?? 0)) throw "pm lookup failed"; return "/h/pm";
        case "role_refresh": await sleep(state.roleRefreshDelay); return null;
        case "daily_dir": return "/h/daily";
        case "bots_dir": if (state.botsDirFail) throw "bots lookup failed"; return "/h/bots";
        case "roles_get":
          // \`rolesGetFail\`: always fails; \`rolesGetFailFirst\`: the first n fail, later ones answer after \`rolesGetDelay\`.
          if (state.rolesGetFail || ++rolesGets <= (state.rolesGetFailFirst ?? 0)) throw "settings.json: permission denied";
          await sleep(state.rolesGetDelay);
          return state.roles;
        case "roles_set":
          await sleep(state.rolesSetDelay);
          if (state.rolesSetFail) throw "settings.json: disk full";
          return null;
        case "recent_dirs": return state.recent;
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "permissions_chosen": return true;
        case "clis_detect": return state.clis ?? null;
        case "plugin:dialog|open": return state.pick ?? null;
        case "language_get": return "en";
        case "ui_chinese": return false;
        case "guide_done_get": return false;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "bot_list": if (state.botsFail) throw "bots/tabby/.shifu-cat.json is not valid JSON"; return [];
        case "models_list": case "task_goals_get": return [];
        default: return null;
      }
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  return page;
}

it.skipIf(!connector)("starts a new user in their own workspace and reopens the guide from the Help menu", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server, { file: { current: null, tasks: [] }, roles: { shown: null, present: [] }, recent: ["/h/pm", "/w/mine"] });
    try {
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      // My Bots starts empty, and that is saved.
      expect(await page.getByLabel("Project Manager", { exact: true }).isHidden()).toBe(true);
      expect(await page.evaluate("window.__calls.roles_set")).toEqual([{ roles: [] }]);
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      // New Task offers the user's own folder, never the Project Manager's.
      await page.getByRole("button", { name: "New Task" }).click();
      const project = page.getByLabel("Project", { exact: true });
      await expect.poll(() => project.inputValue()).toBe("/w/mine");
      expect(await project.locator("option").evaluateAll(options => options.map(o => o.value))).not.toContain("/h/pm");
      await page.keyboard.press("Escape");
      // Help → Welcome Guide.
      await emitMenu(page, "welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      // Over the Setup Checklist, which looks the same, too.
      await emitMenu(page, "setup-check");
      await page.locator(".setup-overlay").waitFor({ timeout: 5000 });
      await emitMenu(page, "welcome-guide");
      await guide.waitFor({ timeout: 5000 });
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("keeps a returning user's Project Manager, but not as the folder for new work", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const pm = { id: "pm", project: "/h/pm", name: "Project Manager", auto_name: false, created_at: 1, agents: [] };
    const page = await start(browser, server, { file: { current: "pm", tasks: [pm] }, roles: { shown: null, present: ["pm", "daily"] }, recent: ["/h/pm"] });
    try {
      // Its own tasks are none, so the guide still shows.
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await page.getByLabel("Project Manager", { exact: true }).waitFor({ timeout: 5000 });
      expect(await page.evaluate("window.__calls.roles_set")).toEqual([{ roles: ["pm", "daily"] }]);
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      // With the Project Manager's task current and no project of their own, New Task asks for a folder.
      await page.getByRole("button", { name: "New Task" }).click();
      await page.locator(".new-pop .dir-choose").waitFor({ timeout: 5000 });
      expect(await page.locator(".new-pop .dir-select").count()).toBe(0);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("tells a bot's folder by its path when the bot catalog cannot be read", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const cat = { id: "cat", project: "/h/bots/tabby", name: "Kumquat", auto_name: false, created_at: 1, agents: [] };
    const page = await start(browser, server, { file: { current: "cat", tasks: [cat] }, roles: { shown: [], present: [] }, recent: ["/h/bots/tabby"], botsFail: true });
    try {
      // The bot's task is not the user's own: the guide still shows, and New Task asks for a folder.
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      await page.getByRole("button", { name: "New Task" }).click();
      await page.locator(".new-pop .dir-choose").waitFor({ timeout: 5000 });
      expect(await page.locator(".new-pop .dir-select").count()).toBe(0);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("never suggests a role's or bot's folder from a project row while the lookups fail", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    for (const [failing, project] of [[{ botsFail: true, botsDirFail: true }, "/h/bots/cheddar"], [{ pmFail: true }, "/h/pm"]]) {
      const task = { id: "t", project, name: "Internal", auto_name: false, created_at: 1, agents: [] };
      const page = await start(browser, server, { file: { current: "t", tasks: [task] }, roles: { shown: [], present: [] }, recent: [project], ...failing });
      try {
        const guide = page.locator(".welcome-guide");
        await guide.waitFor({ timeout: 5000 });
        await guide.getByRole("button", { name: "Skip" }).click();
        await guide.waitFor({ state: "detached" });
        await page.getByRole("button", { name: "New task in this project" }).first().click();
        await page.locator(".new-pop .dir-choose").waitFor({ timeout: 5000 });
        expect(await page.locator(".new-pop .dir-select").count(), project).toBe(0);
      } finally { await page.close(); }
    }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("shows Add again in the open picker when saving My Bots fails, and never saves over an unreadable choice", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  const done = { current: null, tasks: [{ id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 1, agents: [] }] };
  try {
    await server.listen();
    // The save fails: the picker offers Add again, the sidebar shows no Project Manager.
    let page = await start(browser, server, { file: done, roles: { shown: [], present: [] }, recent: [], rolesSetFail: true });
    try {
      await page.getByRole("button", { name: "Add or Remove Bots" }).click();
      await page.getByRole("button", { name: "Add Project Manager" }).click();
      await page.getByRole("button", { name: "Add Project Manager" }).waitFor({ timeout: 5000 });
      expect(await page.getByRole("button", { name: "Open Conversation" }).count()).toBe(0);
      expect(await page.locator(".resident-section").getByLabel("Project Manager", { exact: true }).isHidden()).toBe(true);
      expect(await page.evaluate("window.__calls.roles_set.length")).toBe(1);
    } finally { await page.close(); }
    // The saved choice cannot be read: nothing is shown, and adding writes nothing over it.
    page = await start(browser, server, { file: done, roles: { shown: [], present: [] }, recent: [], rolesGetFail: true });
    try {
      await expect.poll(() => page.evaluate("(window.__calls.roles_get ?? []).length"), { timeout: 5000 }).toBe(3);
      expect(await page.getByLabel("Project Manager", { exact: true }).isHidden()).toBe(true);
      await page.getByRole("button", { name: "Add or Remove Bots" }).click();
      await page.getByRole("button", { name: "Add Project Manager" }).click();
      await expect.poll(() => page.evaluate("(window.__calls.roles_get ?? []).length")).toBe(4);
      expect(await page.evaluate("window.__calls.roles_set")).toBeUndefined();
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("brings a restored Project Manager task's instructions up to date before anything starts there", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const pm = { id: "pm", project: "/h/pm", name: "Project Manager", auto_name: false, created_at: 1, agents: [] };
    const page = await start(browser, server, { file: { current: "pm", tasks: [pm] }, roles: { shown: ["pm"], present: ["pm"] }, recent: [] });
    try {
      await expect.poll(() => page.evaluate("window.__calls.role_refresh"), { timeout: 5000 }).toEqual([{ role: "pm" }]);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("does not take the setup checklist's install task for the user's first project", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const install = { id: "s", project: "/Users/me", name: "Install Codex", auto_name: false, created_at: 1, agents: [], setup: true };
    const page = await start(browser, server, { file: { current: "s", tasks: [install] }, roles: { shown: [], present: [] }, recent: ["/Users/me"] });
    try {
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      await page.getByRole("button", { name: "New Task" }).click();
      await page.locator(".new-pop .dir-choose").waitFor({ timeout: 5000 });
      expect(await page.locator(".new-pop .dir-select").count()).toBe(0);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("applies two My Bots changes made during settings recovery, in order, to the recovered list", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  const file = { current: null, tasks: [{ id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 1, agents: [] }] };
  try {
    await server.listen();
    const page = await start(browser, server, { file, roles: { shown: [], present: [] }, recent: [], rolesGetFailFirst: 3, rolesGetDelay: 400 });
    try {
      await expect.poll(() => page.evaluate("window.__calls.roles_get.length"), { timeout: 5000 }).toBe(3);
      await page.getByRole("button", { name: "Add or Remove Bots" }).click();
      await page.getByRole("button", { name: "Add Project Manager" }).click();
      await page.getByRole("button", { name: "Add Daily Analysis" }).click();
      await expect.poll(() => page.evaluate("window.__calls.roles_set"), { timeout: 5000 }).toEqual([{ roles: ["pm"] }, { roles: ["pm", "daily"] }]);
      expect(await page.evaluate("window.__calls.roles_get.length")).toBe(4);
      await page.keyboard.press("Escape");
      await page.locator(".resident-section").getByLabel("Daily Analysis", { exact: true }).waitFor({ timeout: 5000 });
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("keeps a reopened picker in step with a save that fails after it opened", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  const file = { current: null, tasks: [{ id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 1, agents: [] }] };
  try {
    await server.listen();
    const page = await start(browser, server, { file, roles: { shown: [], present: [] }, recent: [], rolesSetFail: true, rolesSetDelay: 800 });
    try {
      const addOrRemove = page.getByRole("button", { name: "Add or Remove Bots" });
      await addOrRemove.click();
      await page.getByRole("button", { name: "Add Project Manager" }).click();
      await page.keyboard.press("Escape");
      await page.locator(".bot-picker").waitFor({ state: "detached" });
      await addOrRemove.click();
      // Reopened while the write is pending: it shows the change, then what was saved once the write fails.
      await page.getByRole("button", { name: "Add Project Manager" }).waitFor({ timeout: 5000 });
      expect(await page.getByRole("button", { name: "Open Conversation" }).count()).toBe(0);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("brings a role's instructions up to date before resuming its conversation from Search", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const pmAgent = { name: "claude-pm", kind: "claude", cwd: "/h/pm", dir_name: "pm", branch: null, title: "Status report",
      status: "exited", status_since: 1, last_message: null, exited: true };
    const tasks = [
      { id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 2, agents: [] },
      { id: "pm", project: "/h/pm", name: "Project Manager", auto_name: false, created_at: 1, agents: ["claude-pm"] },
    ];
    const page = await start(browser, server, { file: { current: "w", tasks }, roles: { shown: ["pm"], present: ["pm"] }, recent: [], agents: [pmAgent] });
    try {
      const guide = page.locator(".welcome-guide");
      if (await guide.count()) {
        await guide.getByRole("button", { name: "Skip" }).click();
        await guide.waitFor({ state: "detached" });
      }
      await page.locator(".side-search-input").fill("Status");
      await page.locator(".search-row").first().click();
      await expect.poll(() => page.evaluate("window.__seq.filter((c) => c === 'role_refresh' || c === 'agent_resume')"), { timeout: 5000 })
        .toEqual(["role_refresh", "agent_resume"]);
      expect(await page.evaluate("window.__calls.role_refresh")).toEqual([{ role: "pm" }]);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("asks for a project instead of adding a conversation to a setup task, and lists Home once it is the user's", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const install = { id: "s", project: "/Users/me", name: "Install Codex", auto_name: false, created_at: 1, agents: [], setup: true };
    let page = await start(browser, server, { file: { current: "s", tasks: [install] }, roles: { shown: [], present: [] }, recent: ["/Users/me"] });
    try {
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      // ⌘T → an agent: New Task asks for the user's project; nothing is added to the install task.
      await emitMenu(page, "new");
      await page.locator(".add-pop .agent-item").first().click();
      await page.locator(".new-pop .dir-choose").waitFor({ timeout: 5000 });
      expect(await page.evaluate("window.__calls.task_add_agent")).toBeUndefined();
    } finally { await page.close(); }
    // A conversation of the user's own in Home (adopted from \`shifu new\`, or New Task there) has its project row.
    const mine = { id: "m", project: "/Users/me", name: "Mine", auto_name: false, created_at: 2, agents: [] };
    page = await start(browser, server, { file: { current: "m", tasks: [install, mine] }, roles: { shown: [], present: [] }, recent: [] });
    try {
      await page.locator('.projects [title="/Users/me"]').first().waitFor({ timeout: 5000 });
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("refreshes a role's folder by where the process launches: a moved PM conversation, and a role folder chosen in the guide", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  const clis = { agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com" }], tmux: "/bin/tmux", shell_read: true };
  try {
    await server.listen();
    // A PM conversation dragged into a personal task still runs in the PM folder.
    const pmAgent = { name: "claude-pm", kind: "claude", cwd: "/h/pm", dir_name: "pm", branch: null, title: "Status report",
      status: "exited", status_since: 1, last_message: null, exited: true };
    const tasks = [
      { id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 2, agents: ["claude-pm"] },
      { id: "x", project: "/w/other", name: "Other", auto_name: false, created_at: 3, agents: [] },
    ];
    let page = await start(browser, server, { file: { current: "x", tasks }, roles: { shown: ["pm"], present: ["pm"] }, recent: [], agents: [pmAgent] });
    try {
      await page.locator(".side-search-input").fill("Status");
      await page.locator(".search-row").first().click();
      await expect.poll(() => page.evaluate("window.__seq.filter((c) => c === 'role_refresh' || c === 'agent_resume')"), { timeout: 5000 })
        .toEqual(["role_refresh", "agent_resume"]);
      expect(await page.evaluate("window.__calls.role_refresh")).toEqual([{ role: "pm" }]);
    } finally { await page.close(); }
    // Welcome Guide → Choose Folder… → the Daily Analysis folder → Start.
    page = await start(browser, server, { file: { current: null, tasks: [] }, roles: { shown: [], present: [] }, recent: [], clis, pick: "/h/daily" });
    try {
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await guide.getByRole("button", { name: "Choose Folder…" }).click();
      await guide.getByRole("button", { name: "Start" }).click();
      await expect.poll(() => page.evaluate("window.__seq.filter((c) => c === 'role_refresh' || c === 'task_new')"), { timeout: 5000 })
        .toEqual(["role_refresh", "task_new"]);
      expect(await page.evaluate("window.__calls.role_refresh")).toEqual([{ role: "daily" }]);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("opens Sign In's terminal in the task it was asked in, and leaves the task the user moved to alone, also after a restart", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  const clis = { agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com", login_command: "claude /login", signed_in: false }],
    tmux: "/bin/tmux", shell_read: true };
  const terminal = { name: "terminal-pm", kind: "terminal", cwd: "/h/pm", dir_name: "pm", branch: null, title: "Sign in to Claude",
    status: "running", status_since: 1, last_message: null, exited: false };
  const mine = { id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 2, agents: [] };
  const pm = { id: "pm", project: "/h/pm", name: "Project Manager", auto_name: false, created_at: 1, agents: [] };
  // What the backend answers: the terminal joined PM, and the user's own selection (Mine) is still current.
  const after = { current: "w", tasks: [{ ...pm, agents: [terminal.name] }, mine] };
  const tabs = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)");
  try {
    await server.listen();
    let page = await start(browser, server, { file: { current: "pm", tasks: [pm, mine] }, roles: { shown: ["pm"], present: ["pm"] }, recent: [], clis,
      roleRefreshDelay: 1000, setupResult: { file: after, agent: terminal } });
    let layouts;
    try {
      await expect.poll(() => page.evaluate("(window.__calls.role_refresh ?? []).length"), { timeout: 5000 }).toBe(1); // the restored PM task
      // Startup goes on (the menu is listened to) once that refresh answers.
      await page.waitForTimeout(1500);
      await emitMenu(page, "setup-check");
      await page.locator(".setup-overlay button", { hasText: "Sign In" }).first().click({ timeout: 5000 });
      await expect.poll(() => page.evaluate("(window.__calls.role_refresh ?? []).length")).toBe(2);
      await page.keyboard.press("Escape");
      await page.locator(".projects").getByText("Mine", { exact: true }).first().click({ timeout: 5000 });
      // The user really is in the other task before the preparation answers.
      await expect.poll(() => page.evaluate("window.__calls.task_set_current.map((a) => a.id)"), { timeout: 900 }).toContain("w");
      await expect.poll(() => page.evaluate("window.__calls.setup_run"), { timeout: 5000 }).toEqual([expect.objectContaining({ task: "pm" })]);
      // Completed: the user stays in Mine, and the PM terminal is neither shown there nor saved in its layout.
      await page.waitForTimeout(800);
      expect(await page.evaluate("window.__calls.task_set_current.at(-1).id")).toBe("w");
      expect(await tabs(page)).not.toContain("Sign in to Claude");
      layouts = await page.evaluate("window.__layouts ?? {}");
      expect(layouts.w ?? "").not.toContain("terminal-pm");
    } finally { await page.close(); }
    // After a restart in Mine, its restored layout has no PM terminal either.
    page = await start(browser, server, { file: after, roles: { shown: ["pm"], present: ["pm"] }, recent: [], clis, agents: [terminal], layouts });
    try {
      await page.locator(".projects").getByText("Mine", { exact: true }).first().waitFor({ timeout: 5000 });
      await page.waitForTimeout(800);
      expect(await tabs(page)).not.toContain("Sign in to Claude");
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("refreshes the Project Manager when its row is opened after its startup lookup failed", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const pmAgent = { name: "claude-pm", kind: "claude", cwd: "/h/pm", dir_name: "pm", branch: null, title: "Status report",
      status: "running", status_since: 1, last_message: null, exited: false };
    const tasks = [
      { id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 2, agents: [] },
      { id: "pm", project: "/h/pm", name: "Project Manager", auto_name: false, created_at: 1, agents: ["claude-pm"] },
    ];
    const page = await start(browser, server, { file: { current: "w", tasks }, roles: { shown: ["pm"], present: ["pm"] }, recent: [], agents: [pmAgent], pmFailFirst: 1 });
    try {
      // With the PM folder unknown, which tasks are the user's own is not known either: the guide shows.
      const guide = page.locator(".welcome-guide");
      await guide.waitFor({ timeout: 5000 });
      await guide.getByRole("button", { name: "Skip" }).click();
      await guide.waitFor({ state: "detached" });
      await page.locator(".resident-section").getByLabel("Project Manager", { exact: true }).first().click({ timeout: 5000 });
      await expect.poll(() => page.evaluate("window.__calls.role_refresh"), { timeout: 5000 }).toEqual([{ role: "pm" }]);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("keeps the task the user moved to while a new task was starting", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  const fresh = { name: "claude-new", kind: "claude", cwd: "/w/mine", dir_name: "mine", branch: null, title: "New work",
    status: "running", status_since: 1, last_message: null, exited: false };
  const mine = { id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 2, agents: [] };
  const other = { id: "x", project: "/w/other", name: "Other", auto_name: false, created_at: 3, agents: [] };
  const made = { id: "n", project: "/w/mine", name: "Task 2", auto_name: true, created_at: 4, agents: [fresh.name] };
  try {
    await server.listen();
    const page = await start(browser, server, { file: { current: "w", tasks: [mine, other] }, roles: { shown: [], present: [] }, recent: [],
      taskNewDelay: 1000, taskNewResult: { file: { current: "n", tasks: [mine, other, made] }, agent: fresh } });
    try {
      await page.locator(".sidebar .new-task").click();
      await page.locator(".new-pop").getByRole("button", { name: "Create" }).click();
      await page.locator(".projects").getByText("Other", { exact: true }).first().click({ timeout: 5000 });
      await expect.poll(() => page.evaluate("(window.__calls.task_new ?? []).length"), { timeout: 5000 }).toBe(1);
      await page.waitForTimeout(1500);
      // The backend made the new task current; the user's choice wins, on screen and as saved.
      expect(await page.evaluate("window.__calls.task_set_current.at(-1).id")).toBe("x");
      expect(await page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)")).not.toContain("New work");
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

/** Fills the New Task popover with `name` in its preselected folder and submits it. */
async function newTask(page, name) {
  await page.locator(".sidebar .new-task").click();
  await page.locator(".new-pop .text-input").fill(name);
  await page.locator(".new-pop").getByRole("button", { name: "Create" }).click();
}
const lastCurrent = (page) => page.evaluate("window.__calls.task_set_current?.at(-1)?.id ?? null");
const projectTexts = (page) => page.evaluate("document.querySelector('.projects').innerText");
const tabTexts = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)");
const roles0 = { shown: [], present: [] };
const task0 = (id, name, project, created, agents = []) => ({ id, project, name, auto_name: false, created_at: created, agents });

it.skipIf(!connector)("an overtaken New Task response never brings back an older task list (Alpha, then Beta)", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server, { backend: true, file: { current: "o", tasks: [task0("o", "Orig", "/w/mine", 1)] }, roles: roles0, recent: [], agentsListDelayOnce: 1500 });
    try {
      await newTask(page, "Alpha");
      await expect.poll(() => page.evaluate("(window.__calls.task_new ?? []).length")).toBe(1);
      await newTask(page, "Beta");
      await expect.poll(() => lastCurrent(page), { timeout: 5000 }).toBe("t2");
      await page.waitForTimeout(2000); // Alpha's late reply arrives
      expect(await projectTexts(page)).toContain("Beta");
      expect(await projectTexts(page)).toContain("Alpha");
      expect(await lastCurrent(page)).toBe("t2");
      expect(await page.locator(".projects .active").count()).toBeGreaterThan(0);
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("two New Tasks submitted in a row end on the second, whichever finishes first", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server, { backend: true, file: { current: "o", tasks: [task0("o", "Orig", "/w/mine", 1)] }, roles: roles0, recent: [], taskNewDelays: [600, 1200] });
    try {
      await newTask(page, "First");
      await newTask(page, "Second");
      await page.waitForTimeout(2500);
      expect(await lastCurrent(page)).toBe("t2");
      expect(await projectTexts(page)).toContain("First");
      expect(await tabTexts(page)).toContain("Second work");
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("deleting the only task while a new one starts ends on the new task, not a blank dock", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await start(browser, server, { backend: true, file: { current: "o", tasks: [task0("o", "Orig", "/w/mine", 1)] }, roles: roles0, recent: [], taskNewDelays: [1500] });
    try {
      await newTask(page, "Fresh");
      await page.locator(".projects").getByText("Orig", { exact: true }).first().click({ button: "right" });
      await page.locator(".ctx-menu .popup-item.danger").click();
      await page.locator(".ctx-menu .popup-item.danger").click();
      await expect.poll(() => page.evaluate("(window.__calls.task_delete ?? []).length")).toBe(1);
      await page.waitForTimeout(2500);
      expect(await lastCurrent(page)).toBe("t1");
      expect(await tabTexts(page)).toContain("Fresh work");
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("a task clicked while the Project Manager refreshes keeps the view", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const pmAgent = { name: "claude-pm", kind: "claude", cwd: "/h/pm", dir_name: "pm", branch: null, title: "Status report",
      status: "running", status_since: 1, last_message: null, exited: false };
    const tasks = [task0("w", "Mine", "/w/mine", 2), task0("pm", "Project Manager", "/h/pm", 1, ["claude-pm"])];
    const page = await start(browser, server, { file: { current: "x", tasks: [...tasks, task0("x", "Other", "/w/other", 3)] }, roles: { shown: ["pm"], present: ["pm"] },
      recent: [], agents: [pmAgent], roleRefreshDelay: 1000 });
    try {
      await page.waitForTimeout(500);
      await page.locator(".resident-section").getByLabel("Project Manager", { exact: true }).first().click();
      await page.locator(".projects").getByText("Mine", { exact: true }).first().click();
      await page.waitForTimeout(1800);
      expect(await page.evaluate("window.__calls.task_set_current.map((a) => a.id)")).not.toContain("pm");
      expect(await lastCurrent(page)).toBe("w");
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);

it.skipIf(!connector)("a failed delete does not bring back its layout over the task picked meanwhile", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const aAgent = { name: "claude-a", kind: "claude", cwd: "/w/a", dir_name: "a", branch: null, title: "A work",
      status: "running", status_since: 1, last_message: null, exited: false };
    // Two conversations, so the row shows the task's own name.
    const aMore = { ...aAgent, name: "claude-a2", title: "A more" };
    const page = await start(browser, server, { backend: true, file: { current: "a", tasks: [task0("a", "Alpha", "/w/a", 1, ["claude-a", "claude-a2"]), task0("b", "Bravo", "/w/b", 2)] },
      roles: roles0, recent: [], agents: [aAgent, aMore], deleteDelay: 800, deleteFail: true });
    try {
      await expect.poll(() => tabTexts(page), { timeout: 5000 }).toContain("A work");
      await page.locator(".projects").getByText("Alpha", { exact: true }).first().click({ button: "right", timeout: 5000 });
      await page.locator(".ctx-menu .popup-item.danger").click({ timeout: 5000 });
      await page.locator(".ctx-menu .popup-item.danger").click({ timeout: 5000 });
      await page.locator(".projects").getByText("Bravo", { exact: true }).first().click({ timeout: 5000 });
      await page.waitForTimeout(1500);
      expect(await lastCurrent(page)).toBe("b");
      expect(await tabTexts(page)).not.toContain("A work");
    } finally { await page.close(); }
  } finally { await browser.close(); await server.close(); }
}, 30000);
