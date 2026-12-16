// Run with SHIFU_TEST_CONNECTOR. Choosing an exited conversation's top tab brings it back, as its sidebar row does
// (#348): the real main.ts in the browser, against a small backend that counts the resumes it is asked for.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0tab-resume-unused-crypto";
  return createServer({
    configFile: false, cacheDir: process.env.SHIFU_TEST_VITE_CACHE_DIR, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "tab-resume-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

const agentView = (name, title, exited = false) => ({ name, kind: "claude", cwd: "/w/mine", dir_name: "w", branch: null, title,
  status: exited ? "exited" : "running", status_since: 1, last_message: null, exited });
/** Team tasks (`isTeam`): these scenes are about the lead, the team bar and the drawer, as on main before Simple. */
const task = (id, name, created, agents) => ({ id, project: "/w/mine", name, auto_name: false, created_at: created, agents, mode: "team" });
const clis = { agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com" }], tmux: "/bin/tmux", shell_read: true };

/** A layout as a returning user has it: every conversation of a task of several in one group, the last in front (as opening them all used to leave it).
 *  Since #369 a task with no saved layout opens on its lead alone; these scenes are about tabs, so they start where
 *  every tab is open. */
const tabsLayout = (names, active = names[names.length - 1]) => JSON.stringify({
  grid: { root: { type: "branch", data: [{ type: "leaf", data: { views: names, activeView: active, id: "1" }, size: 1000 }], size: 800 },
    width: 1000, height: 800, orientation: "HORIZONTAL" },
  panels: Object.fromEntries(names.map((n) => [n, { id: n, contentComponent: "terminal", tabComponent: "agent", params: { agent: n }, title: n, renderer: "always" }])),
  activeGroup: "1",
});
const allTabs = (state) => Object.fromEntries((state.file?.tasks ?? []).filter((t) => (t.agents ?? []).length > 1).map((t) => [t.id, tabsLayout(t.agents)]));

/** Loads main.ts with a backend that keeps `state` like the native one: tasks, agents, saved layouts, bots. A resume
 *  starts the conversation's process (it is no longer exited), or fails while `state.resumeFails`; one asked for a
 *  conversation that is running is refused, as the native one does. `__hold("agent_resume")` makes later resumes
 *  wait until `__unhold`; `__parked` counts the ones waiting. */
async function start(browser, server, state) {
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1200, height: 700 });
  await page.route("**/tab-resume-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "tab-resume-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ layouts: allTabs(state), resumeFails: false, ...state })};
    window.__state = state;
    window.__calls = {};
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const held = {};
    window.__hold = (cmd) => { held[cmd] ??= []; };
    window.__parked = (cmd) => held[cmd]?.length ?? 0;
    window.__unhold = (cmd) => { const waiting = held[cmd] ?? []; delete held[cmd]; waiting.forEach((go) => go()); };
    let seq = 0;
    const listed = () => ({ seq: ++seq, agents: copy(state.agents) });
    const work = (cmd, args) => {
      switch (cmd) {
        case "agents_list": return listed();
        case "tasks_load": return copy(state.file);
        case "layout_load": return state.layouts[args.taskId] ?? null;
        case "layout_save": state.layouts[args.taskId] = args.json; return null;
        case "agent_resume": case "agent_retry": {
          const agent = state.agents.find((a) => a.name === args.name);
          if (!agent) throw "no agent named " + args.name;
          if (!agent.exited) throw args.name + " is still running";
          if (state.resumeFails) throw "could not start " + args.name;
          Object.assign(agent, { exited: false, status: "running", status_since: agent.status_since + 1 });
          return null;
        }
        case "agent_restart": {
          const agent = state.agents.find((a) => a.name === args.name);
          if (!agent) throw "no agent named " + args.name;
          if (state.restartFails) throw "could not restart " + args.name;
          Object.assign(agent, { exited: false, status: "idle", status_since: agent.status_since + 1 });
          return null;
        }
        case "bot_list": return copy(state.bots ?? []);
        case "bot_rename": {
          if (state.botSaveFails) throw state.botSaveFails;
          state.bots.find((b) => b.id === args.id).name = args.name.trim();
          return copy(state.bots);
        }
        case "agent_launch_failure": return state.launchFailure ?? null;
        case "task_delete": {
          const gone = state.file.tasks.find((t) => t.id === args.id);
          if (!gone) throw "no task " + args.id;
          state.file.tasks = state.file.tasks.filter((t) => t !== gone);
          state.agents = state.agents.filter((a) => !gone.agents.includes(a.name));
          delete state.layouts[args.id];
          if (state.file.current === args.id) state.file.current = state.file.tasks.at(-1)?.id ?? null;
          return copy(state.file);
        }
        case "task_set_current": state.file.current = args.id; return copy(state.file);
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
        case "ui_chinese": return false;
        case "guide_done_get": return true;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": return {};
        case "search_conversations": case "models_list": return [];
        // The memory meter reads warn from this every few seconds: an answer with nothing to warn about.
        case "resources_get": return { agents: [], shifu: { app: 0, web: 0, tmux: 0, cpu: 0 }, strays: [], host_total: 16e9, host_used_percent: 40, pressure: 1, swap_used: 0, swap_total: 0, warn: false };
        default: return null;
      }
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      if (held[cmd]) await new Promise((go) => held[cmd].push(go));
      return work(cmd, args);
    }, { shouldMockEvents: true });
    // The backend's own push of the agent list, as its watcher sends one when a record changes.
    const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
    window.__push = () => emit("agents", listed());
    await import("/src/main.ts");
  })()`);
  await page.locator(".sidebar .new-task").waitFor({ timeout: 5000 });
  return page;
}

/** Runs `body` in the shared browser; `open(state)` starts the app on a new page with that backend state. */
function scene(name, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    const pages = [];
    try {
      await server.listen();
      await body(async (state) => {
        const page = await start(browser, server, state);
        pages.push(page);
        return page;
      });
    } finally {
      for (const page of pages) await page.close();
      await browser.close();
      await server.close();
    }
  }, 30000);
}

/** The conversations a resume was asked for, in order. */
const resumes = (page) => page.evaluate("(window.__calls.agent_resume ?? []).map((a) => a.name)");
/** Every start of a conversation asked for, resume or retry, in order. */
const starts = (page) => page.evaluate("[...(window.__calls.agent_resume ?? []).map((a) => 'resume ' + a.name), ...(window.__calls.agent_retry ?? []).map((a) => 'retry ' + a.name)]");
const parked = (page, cmd, count) => expect.poll(() => page.evaluate((c) => window.__parked(c), cmd), { timeout: 5000 }).toBe(count);
const unhold = (page, cmd) => page.evaluate((c) => window.__unhold(c), cmd);
/** Lets every promise, frame and timer already due in the page run. */
const settle = (page, ms = 400) => page.waitForTimeout(ms);
const tab = (page, title) => page.locator(".dv-tabs-container .dv-tab", { hasText: title });
const activeTab = (page) => page.evaluate("document.querySelector('.dv-groupview.dv-active-group .dv-tab.dv-active-tab')?.textContent ?? null");
const frontIs = (page, title) => expect.poll(() => activeTab(page), { timeout: 5000 }).toBe(title);
/** The tab that has the keyboard focus. */
const focusedTab = (page, title) => expect.poll(() => page.evaluate("document.activeElement?.closest('.dv-tab')?.textContent ?? null"), { timeout: 5000 }).toBe(title);
/** The Exited banner of the terminal in front. */
const bannerShown = (page) => page.evaluate("[...document.querySelectorAll('.term-banner')].some((b) => !b.hidden && b.getClientRects().length > 0)");
const emitMenu = (page, item) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "${item}"))`);

/** The Resume (or Retry) button of the banner in front. */
const bannerButton = (page) => page.locator(".term-banner:visible .term-banner-head .btn");
/** Whether the page has shown an error with this text. */
const errorShown = (page, text) => page.evaluate((t) => document.body.innerText.includes(t), text);
/** A conversation that ended right at its launch: its banner offers Retry. */
const launchFailure = { reason: "other", message: "It ended as it started", command: null, install_url: null, output: [] };

/** One task with a running conversation and one whose process is gone; with no saved layout the last is in front. */
const pair = () => ({ file: { current: "o", tasks: [task("o", "Orig", 1, ["live", "gone"])] },
  agents: [agentView("live", "Live work"), agentView("gone", "Gone work", true)] });

scene("a click on an exited conversation's top tab asks for one resume; a second click while it is on its way does not ask again", async (open) => {
  const page = await open(pair());
  await frontIs(page, "Gone work");
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  await page.evaluate(() => window.__hold("agent_resume"));
  await tab(page, "Gone work").click();
  await parked(page, "agent_resume", 1);
  await frontIs(page, "Gone work");
  expect(await bannerShown(page)).toBe(true);
  await tab(page, "Gone work").click();
  // Nor does its row in the sidebar meanwhile (the task is folded, #355: unfolding it asks for nothing).
  await page.locator('.task[data-task-id="o"] .task-disclosure').click();
  await page.locator('.sidebar [data-agent="gone"]:visible').first().click();
  await settle(page);
  expect(await resumes(page)).toEqual(["gone"]);
  // It started: the banner goes, and its tab is an ordinary one from here on.
  await unhold(page, "agent_resume");
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(false);
  await tab(page, "Live work").click();
  await tab(page, "Gone work").click();
  await settle(page);
  expect(await resumes(page)).toEqual(["gone"]);
});

scene("a click on the exited conversation's tab that is already in front asks for one resume", async (open) => {
  const page = await open(pair());
  await frontIs(page, "Gone work");
  await tab(page, "Gone work").click();
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone"]);
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(false);
});

scene("choosing an exited conversation's tab from the keyboard asks for one resume", async (open) => {
  const page = await open(pair());
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  // The terminal of a tab brought to the front takes the focus a frame later (terminal.ts `focusWhenShown`).
  await settle(page);
  await tab(page, "Live work").focus();
  await focusedTab(page, "Live work");
  await page.keyboard.press("ArrowRight");
  await focusedTab(page, "Gone work");
  await settle(page, 100);
  // Moving along the tab bar chooses nothing yet.
  expect(await resumes(page)).toEqual([]);
  await page.keyboard.press("Enter");
  await frontIs(page, "Gone work");
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone"]);
  await settle(page);
  expect(await resumes(page)).toEqual(["gone"]);
});

scene("picking an exited conversation from the list of tabs that do not fit asks for one resume", async (open) => {
  const names = ["one", "two", "three", "four", "five", "six", "seven"];
  // Its tab at the far end, beyond what fits once the window is narrow.
  const page = await open({ file: { current: "o", tasks: [task("o", "Orig", 1, ["gone", ...names])] },
    agents: [agentView("gone", "Gone work", true), ...names.map((n) => agentView(n, "Conversation number " + n))],
    layouts: { o: tabsLayout([...names, "gone"], "seven") } });
  await frontIs(page, "Conversation number seven");
  await page.setViewportSize({ width: 760, height: 600 });
  await page.locator(".dv-tabs-overflow-dropdown-default").click({ timeout: 5000 });
  await page.locator(".dv-tabs-overflow-container .dv-tab", { hasText: "Gone work" }).click({ timeout: 5000 });
  await frontIs(page, "Gone work");
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone"]);
  await settle(page);
  expect(await resumes(page)).toEqual(["gone"]);
});

scene("a click on a running conversation's tab asks for no resume", async (open) => {
  const page = await open({ file: { current: "o", tasks: [task("o", "Orig", 1, ["live", "also"])] },
    agents: [agentView("live", "Live work"), agentView("also", "Also live")] });
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  await tab(page, "Also live").click();
  await frontIs(page, "Also live");
  await settle(page);
  expect(await resumes(page)).toEqual([]);
});

scene("restoring the saved layout at startup asks for no resume, also with an exited conversation in front", async (open) => {
  // The layout as the app itself saves it, with the second conversation in front.
  const before = await open({ file: { current: "o", tasks: [task("o", "Orig", 1, ["live", "gone"])] },
    agents: [agentView("live", "Live work"), agentView("gone", "Gone work")] });
  await tab(before, "Live work").click();
  await tab(before, "Gone work").click();
  await frontIs(before, "Gone work");
  await expect.poll(() => before.evaluate("JSON.parse(window.__state.layouts.o ?? '{}').activeGroup ?? null"), { timeout: 5000 }).not.toBe(null);
  await settle(before, 700);
  const layout = await before.evaluate("window.__state.layouts.o");
  // The app starts again; its process is gone meanwhile.
  const page = await open({ ...pair(), layouts: { o: layout } });
  await frontIs(page, "Gone work");
  expect(await page.evaluate("(window.__calls.layout_load ?? []).map((a) => a.taskId)")).toEqual(["o"]);
  await settle(page);
  expect(await bannerShown(page)).toBe(true);
  expect(await resumes(page)).toEqual([]);
});

scene("a task that comes on screen because the one before it was deleted asks for no resume", async (open) => {
  const page = await open({ file: { current: "o", tasks: [task("b", "Before", 1, ["gone"]), task("o", "Orig", 2, ["live"])] },
    agents: [agentView("live", "Live work"), agentView("gone", "Gone work", true)] });
  await frontIs(page, "Live work");
  // The sidebar's context menu on the task: Delete, then the confirmation.
  await page.locator('.task[data-task-id="o"] :is(.task-row, .row-task):visible').first().click({ button: "right" });
  await page.locator(".ctx-menu .popup-item.danger").click({ timeout: 5000 });
  await page.locator(".ctx-menu .popup-item.danger").click({ timeout: 5000 });
  await expect.poll(() => page.evaluate("(window.__calls.task_delete ?? []).length"), { timeout: 5000 }).toBe(1);
  await frontIs(page, "Gone work");
  await settle(page);
  expect(await bannerShown(page)).toBe(true);
  expect(await resumes(page)).toEqual([]);
});

scene("a click on another task in the sidebar asks only for the conversation it puts in front, not for the tabs behind it", async (open) => {
  const page = await open({ file: { current: "o", tasks: [task("b", "Before", 1, ["gone", "gone2"]), task("o", "Orig", 2, ["live"])] },
    agents: [agentView("live", "Live work"), agentView("gone", "Gone work", true), agentView("gone2", "Gone too", true)] });
  await frontIs(page, "Live work");
  await page.locator('.task[data-task-id="b"] .task-row:visible').first().click({ timeout: 5000 });
  // The task opens on its lead, the first conversation it started (#355); "Gone too" stays behind, not resumed.
  await frontIs(page, "Gone work");
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone"]);
  await settle(page);
  expect(await resumes(page)).toEqual(["gone"]);
});

scene("an exited conversation's tab that comes to the front because its neighbour was closed asks for no resume", async (open) => {
  const page = await open(pair());
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  await emitMenu(page, "close");
  await frontIs(page, "Gone work");
  await settle(page);
  expect(await bannerShown(page)).toBe(true);
  expect(await resumes(page)).toEqual([]);
});

scene("the menu and the close button of an exited conversation's tab ask for no resume", async (open) => {
  const page = await open(pair());
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  await tab(page, "Gone work").click({ button: "right" });
  await page.locator(".ctx-menu").waitFor({ timeout: 5000 });
  await page.keyboard.press("Escape");
  await page.locator(".ctx-menu").waitFor({ state: "detached", timeout: 5000 });
  // Closing only the tab keeps the exited conversation available.
  await tab(page, "Gone work").hover();
  await tab(page, "Gone work").locator(".dv-default-tab-action").click({ force: true });
  await page.getByRole("menuitem", { name: /Close Tab Only/ }).click();
  await expect.poll(() => tab(page, "Gone work").count(), { timeout: 5000 }).toBe(0);
  expect(await page.locator(".ctx-menu").count()).toBe(0);
  await settle(page);
  expect(await resumes(page)).toEqual([]);
});

scene("a resume that fails is not asked again until the tab is clicked again", async (open) => {
  const page = await open({ ...pair(), resumeFails: true });
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  await tab(page, "Gone work").click();
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone"]);
  await settle(page, 1000);
  expect(await resumes(page)).toEqual(["gone"]);
  expect(await bannerShown(page)).toBe(true);
  await tab(page, "Gone work").click();
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone", "gone"]);
  await settle(page);
  expect(await resumes(page)).toEqual(["gone", "gone"]);
});

scene("the banner's Resume while a tab click's resume is on its way asks for none and shows no error", async (open) => {
  const page = await open(pair());
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  await page.evaluate(() => window.__hold("agent_resume"));
  await tab(page, "Gone work").click();
  await parked(page, "agent_resume", 1);
  // Disabled while the resume is on its way; a click on it does nothing.
  await expect.poll(() => bannerButton(page).isDisabled(), { timeout: 5000 }).toBe(true);
  await bannerButton(page).click({ force: true });
  await bannerButton(page).evaluate((b) => b.click());
  await settle(page);
  expect(await resumes(page)).toEqual(["gone"]);
  await unhold(page, "agent_resume");
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(false);
  await settle(page);
  expect(await resumes(page)).toEqual(["gone"]);
  expect(await errorShown(page, "still running")).toBe(false);
});

scene("a tab click while the banner's Resume is on its way asks for no second resume", async (open) => {
  const page = await open(pair());
  await frontIs(page, "Gone work");
  await page.evaluate(() => window.__hold("agent_resume"));
  await bannerButton(page).click({ timeout: 5000 });
  await parked(page, "agent_resume", 1);
  await tab(page, "Gone work").click();
  await tab(page, "Live work").click();
  await tab(page, "Gone work").click();
  await settle(page);
  expect(await resumes(page)).toEqual(["gone"]);
  await unhold(page, "agent_resume");
  await frontIs(page, "Gone work");
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(false);
  expect(await resumes(page)).toEqual(["gone"]);
  expect(await errorShown(page, "still running")).toBe(false);
});

scene("after a resume fails the banner's Resume works again", async (open) => {
  const page = await open({ ...pair(), resumeFails: true });
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  await tab(page, "Gone work").click();
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone"]);
  await expect.poll(() => errorShown(page, "could not start gone"), { timeout: 5000 }).toBe(true);
  await expect.poll(() => bannerButton(page).isEnabled(), { timeout: 5000 }).toBe(true);
  await page.evaluate(() => { window.__state.resumeFails = false; });
  await bannerButton(page).click({ timeout: 5000 });
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone", "gone"]);
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(false);
});

scene("a conversation whose banner offers Retry: a tab click and Retry start it once between them", async (open) => {
  const page = await open({ ...pair(), launchFailure });
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  // The tab, as the sidebar does, asks for a resume; Retry meanwhile asks for nothing.
  await page.evaluate(() => { window.__hold("agent_resume"); window.__hold("agent_retry"); });
  await tab(page, "Gone work").click();
  await parked(page, "agent_resume", 1);
  await expect.poll(() => bannerButton(page).textContent(), { timeout: 5000 }).toBe("Retry");
  await expect.poll(() => bannerButton(page).isDisabled(), { timeout: 5000 }).toBe(true);
  await bannerButton(page).evaluate((b) => b.click());
  await settle(page);
  expect(await starts(page)).toEqual(["resume gone"]);
  await unhold(page, "agent_resume");
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(false);
  expect(await starts(page)).toEqual(["resume gone"]);
});

scene("a tab click while the banner's Retry is on its way asks for nothing more", async (open) => {
  const page = await open({ ...pair(), launchFailure });
  await frontIs(page, "Gone work");
  await page.evaluate(() => { window.__hold("agent_resume"); window.__hold("agent_retry"); });
  await expect.poll(() => bannerButton(page).textContent(), { timeout: 5000 }).toBe("Retry");
  await bannerButton(page).click({ timeout: 5000 });
  await parked(page, "agent_retry", 1);
  await tab(page, "Gone work").click();
  await tab(page, "Live work").click();
  await tab(page, "Gone work").click();
  await settle(page);
  expect(await starts(page)).toEqual(["retry gone"]);
  await unhold(page, "agent_retry");
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(false);
  expect(await starts(page)).toEqual(["retry gone"]);
});

scene("a middle click or a Control-click on an exited conversation's tab or its × asks for no resume and collapses nothing", async (open) => {
  const page = await open(pair());
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  // Chromium sends neither as a click; WebKit may, so they are dispatched as clicks here.
  await tab(page, "Gone work").evaluate((el) => {
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 1 }));
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0, ctrlKey: true }));
  });
  // Neither modified click opens the close menu.
  await tab(page, "Gone work").locator(".dv-default-tab-action").evaluate((el) => {
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 1 }));
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0, ctrlKey: true }));
  });
  await settle(page);
  expect(await tab(page, "Gone work").count()).toBe(1);
  expect(await page.locator(".ctx-menu").count()).toBe(0);
  expect(await page.locator(".undo-notices > .undo-close").isVisible()).toBe(false);
  expect(await resumes(page)).toEqual([]);
  // A plain click on the same spot still does.
  await tab(page, "Gone work").evaluate((el) => el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 })));
  await expect.poll(() => resumes(page), { timeout: 5000 }).toEqual(["gone"]);
});

/** Every restart asked for, in order. */
const restarts = (page) => page.evaluate("(window.__calls.agent_restart ?? []).map((a) => a.name + (a.confirmed ? ' confirmed' : ''))");
/** The open right-click menu's item labelled `label` (its first line). */
const menuItem = (page, label) => page.locator(".ctx-menu .popup-item", { has: page.locator(`span:text-is("${label}")`) });
const menuLabels = (page) => page.evaluate("[...document.querySelectorAll('.ctx-menu .popup-item > span:first-child')].map((s) => s.textContent)");
/** A running conversation its saved id brings back (`restartable`). */
const restartable = (name, title, status = "running") => ({ ...agentView(name, title), status, session_id: "saved-" + name, restartable: true });

scene("Restart on a working conversation's tab takes two clicks and asks once; nothing starts it again meanwhile", async (open) => {
  const page = await open({ file: { current: "o", tasks: [task("o", "Orig", 1, ["live", "plain"])] },
    agents: [restartable("live", "Live work"), agentView("plain", "Plain work")] });
  await tab(page, "Live work").click();
  await frontIs(page, "Live work");
  await page.evaluate(() => window.__hold("agent_restart"));
  await tab(page, "Live work").click({ button: "right" });
  expect(await menuLabels(page)).toContain("Restart");
  const restart = menuItem(page, "Restart");
  expect(await restart.textContent()).toContain("Still working");
  await restart.click();
  expect(await menuItem(page, "Confirm Restart").textContent()).toContain("unsent text in its input box is lost");
  await settle(page, 100);
  expect(await restarts(page)).toEqual([]);
  await menuItem(page, "Confirm Restart").click();
  await parked(page, "agent_restart", 1);
  // While it is ended and started again the list says exited for a moment: neither a click on its tab or row, nor
  // another Restart from the row, asks for anything.
  await page.evaluate(() => { Object.assign(window.__state.agents[0], { exited: true, status: "exited" }); return window.__push(); });
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(true);
  await tab(page, "Plain work").click();
  await tab(page, "Live work").click();
  await page.locator('.task[data-task-id="o"] .task-disclosure').click();
  await page.locator('.sidebar [data-agent="live"]:visible').first().click();
  await page.evaluate(() => { Object.assign(window.__state.agents[0], { exited: false, status: "running" }); return window.__push(); });
  await page.locator('.sidebar [data-agent="live"]:visible').first().click({ button: "right" });
  await menuItem(page, "Restart").click();
  await menuItem(page, "Confirm Restart").click();
  await settle(page);
  expect(await restarts(page)).toEqual(["live confirmed"]);
  expect(await starts(page)).toEqual([]);
  await unhold(page, "agent_restart");
  await expect.poll(() => bannerShown(page), { timeout: 5000 }).toBe(false);
  await settle(page);
  expect(await restarts(page)).toEqual(["live confirmed"]);
  expect(await starts(page)).toEqual([]);
});

scene("Restart on a waiting conversation is one click; none is offered without a saved id or once it has exited", async (open) => {
  const page = await open({ file: { current: "o", tasks: [task("o", "Orig", 1, ["live", "plain", "gone"])] },
    agents: [restartable("live", "Live work", "needs_reply"), agentView("plain", "Plain work"), { ...agentView("gone", "Gone work", true), session_id: "s", restartable: true }] });
  for (const title of ["Plain work", "Gone work"]) {
    await tab(page, title).click({ button: "right" });
    expect(await menuLabels(page), title).not.toContain("Restart");
    await page.keyboard.press("Escape");
  }
  await tab(page, "Live work").click({ button: "right" });
  expect(await menuItem(page, "Restart").textContent()).toContain("Brings back the same conversation");
  await menuItem(page, "Restart").click();
  await expect.poll(() => restarts(page), { timeout: 5000 }).toEqual(["live"]);
});

scene("a Restart that fails says why and can be asked again", async (open) => {
  const page = await open({ file: { current: "o", tasks: [task("o", "Orig", 1, ["live", "plain"])] },
    agents: [restartable("live", "Live work", "idle"), agentView("plain", "Plain work")], restartFails: true });
  await tab(page, "Live work").click({ button: "right" });
  await menuItem(page, "Restart").click();
  await expect.poll(() => errorShown(page, "could not restart live"), { timeout: 5000 }).toBe(true);
  await page.evaluate(() => { window.__state.restartFails = false; });
  await tab(page, "Live work").click({ button: "right" });
  await menuItem(page, "Restart").click();
  await expect.poll(() => restarts(page), { timeout: 5000 }).toEqual(["live", "live"]);
});

const kumquat = { id: "tabby", name: "Kumquat", purpose: "Sorts your to-dos", dir: "/h/bots/tabby", joined: true,
  appearance: { coat: "orange", ears: "pointed", tail: "long", eyes: "green" } };
const botRow = (page) => page.locator(".resident-bots .resident-row");
const botSaves = (page) => page.evaluate("[...(window.__calls.bot_save ?? []), ...(window.__calls.bot_rename ?? [])]");

scene("a bot is renamed in its row: Esc cancels, Enter saves the name alone, a failed save shows the old name and why", async (open) => {
  const page = await open({ ...pair(), bots: [kumquat] });
  await expect.poll(() => botRow(page).textContent(), { timeout: 5000 }).toBe("Kumquat");
  const rename = async (text, key) => {
    await botRow(page).click({ button: "right" });
    expect((await menuLabels(page))[0]).toBe("Rename");
    await menuItem(page, "Rename").click();
    const input = page.locator(".resident-section input.task-edit");
    expect(await input.inputValue()).toBe(await page.evaluate(() => window.__state.bots[0].name));
    await input.fill(text);
    await input.press(key);
    await expect.poll(() => input.count(), { timeout: 5000 }).toBe(0);
  };
  await rename("Snowball", "Escape");
  await settle(page, 100);
  expect(await botSaves(page)).toEqual([]);
  expect(await botRow(page).textContent()).toBe("Kumquat");
  await rename("  Snowball ", "Enter");
  // The name alone: its role and look are the backend's to keep as saved.
  await expect.poll(() => botSaves(page), { timeout: 5000 }).toEqual([{ id: "tabby", name: "Snowball" }]);
  await expect.poll(() => botRow(page).textContent(), { timeout: 5000 }).toBe("Snowball");
  // Over 24 characters: refused before saving, as the editor does.
  await rename("A".repeat(25), "Enter");
  await expect.poll(() => errorShown(page, "Name must be 1–24 characters"), { timeout: 5000 }).toBe(true);
  expect((await botSaves(page)).length).toBe(1);
  expect(await botRow(page).textContent()).toBe("Snowball");
  await page.evaluate(() => { window.__state.botSaveFails = "disk full"; });
  await rename("Pumpkin", "Enter");
  await expect.poll(() => errorShown(page, "disk full"), { timeout: 5000 }).toBe(true);
  await expect.poll(() => botRow(page).textContent(), { timeout: 5000 }).toBe("Snowball");
});

scene("a Restart clicked once on a conversation that started working while its menu was open asks first", async (open) => {
  const page = await open({ file: { current: "o", tasks: [task("o", "Orig", 1, ["live", "plain"])] },
    agents: [restartable("live", "Live work", "idle"), agentView("plain", "Plain work")] });
  await tab(page, "Live work").click({ button: "right" });
  await page.evaluate(() => { Object.assign(window.__state.agents[0], { status: "running" }); return window.__push(); });
  await expect.poll(() => page.evaluate("window.__state.agents[0].status"), { timeout: 5000 }).toBe("running");
  await settle(page, 200);
  await menuItem(page, "Restart").click();
  await settle(page, 100);
  expect(await restarts(page)).toEqual([]);
  await menuItem(page, "Confirm Restart").click();
  await expect.poll(() => restarts(page), { timeout: 5000 }).toEqual(["live confirmed"]);
});
