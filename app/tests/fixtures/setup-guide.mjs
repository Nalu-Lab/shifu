// Run with SHIFU_TEST_CONNECTOR. The Setup Checklist and the Welcome Guide while their own work is still on its
// way (#322): the real main.ts in the browser, against a small backend whose commands the test holds back and
// lets go.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** A Vite server for the app that never loads the generated remote crypto module (not built in the browser job). */
async function appServer() {
  const unusedCrypto = "\0setup-guide-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "setup-guide-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

/** Claude installed but not signed in (a Sign In row), and Shifu's own Node.js installed (Update and Remove…). */
const clis = {
  agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com", login_command: "claude /login", signed_in: false }],
  tmux: "/bin/tmux", shell_read: true, npm: "/h/runtime/node/bin/npm",
  node: { supported: true, version: "v24.11.0", dir: "/h/runtime", agents: ["codex"] },
};
const mine = { id: "w", project: "/w/mine", name: "Mine", auto_name: false, created_at: 1, agents: [] };
/** A returning user in their own task: the checklist comes from the menu. */
const returning = () => ({ file: { current: "w", tasks: [mine] }, guideDone: true });
/** A first start: the Welcome Guide is up. */
const fresh = () => ({ file: { current: null, tasks: [] }, guideDone: false, pick: "/w/picked" });

/** Loads main.ts with a backend that keeps `state`. `__hold(cmd)` makes every later call of `cmd` wait before it
 *  does its work, `__parked(cmd)` counts the calls waiting, `__unhold(cmd)` lets them go and stops holding.
 *  `__fail = cmd` makes that command fail. */
async function start(browser, server, state) {
  const page = await browser.newPage();
  await page.route("**/setup-fixture", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
  await page.goto(server.resolvedUrls.local[0] + "setup-fixture");
  await page.evaluate(`(async () => {
    const state = ${JSON.stringify({ clis, agents: [], ...state })};
    window.__calls = {};
    window.__seq = [];
    const npm = state.clis.npm;
    window.__installNode = () => { state.clis.node.version = "v24.11.0"; state.clis.npm = npm; };
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const held = {};
    window.__hold = (cmd) => { held[cmd] ??= []; };
    window.__parked = (cmd) => held[cmd]?.length ?? 0;
    window.__unhold = (cmd) => { const waiting = held[cmd] ?? []; delete held[cmd]; waiting.forEach((go) => go()); };
    let seq = 0;
    let made = 0;
    const launch = (kind, cwd, title) => {
      const agent = { name: kind + "-" + (++made), kind, cwd, dir_name: "w", branch: null, title,
        status: "running", status_since: 1, last_message: null, exited: false };
      state.agents.push(agent);
      return agent.name;
    };
    const work = (cmd, args) => {
      switch (cmd) {
        case "agents_list": return { seq: ++seq, agents: copy(state.agents) };
        case "tasks_load": return copy(state.file);
        case "task_set_current": state.file.current = args.id; return copy(state.file);
        case "setup_run": {
          // The terminal joins the task it was asked in; with none, a task of its own.
          let owner = state.file.tasks.find((t) => t.id === args.task);
          if (!owner) {
            owner = { id: "s" + (made + 1), project: "/Users/me", name: args.label, auto_name: false, created_at: 50, agents: [], setup: true };
            state.file.tasks.push(owner);
            state.file.current = owner.id;
          }
          const agent = launch("terminal", owner.project, args.label);
          owner.agents.push(agent);
          return { file: copy(state.file), agent };
        }
        case "task_new": {
          const agent = launch(args.kind ?? "claude", args.project, "Work");
          const id = "t" + made;
          state.file.tasks.push({ id, project: args.project, name: "Task " + made, auto_name: true, created_at: 100 + made, agents: [agent] });
          state.file.current = id;
          return { file: copy(state.file), agent };
        }
        case "setup_node_remove": state.clis.node.version = null; state.clis.npm = null; return { version: "v24.11.0", kept: state.kept ?? [] };
        case "setup_extras": return { browser: true, computer: "missing" };
        case "setup_tab_idle": return false;
        case "clis_detect": return copy(state.clis);
        case "guide_done_get": return state.guideDone;
        case "show_team_daily_get": return state.showTeamDaily ?? null;
        case "plugin:dialog|open": return state.pick ?? null;
        case "pm_dir": return "/h/pm";
        case "daily_dir": return "/h/daily";
        case "bots_dir": return "/h/bots";
        case "roles_get": return { shown: [], present: [] };
        case "projects_scan": return { projects: [], protected_left: [], partial: false };
        case "permissions_get": return "own";
        case "permissions_chosen": return true;
        case "language_get": return "en";
        case "ui_chinese": return false;
        case "fullscreen_inset": return { fullscreen: false, top: 0 };
        case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
        case "goals_get": return { files: [], agents: {} };
        case "task_goals_get": return {};
        case "recent_dirs": case "search_conversations": case "bot_list": case "models_list": return [];
        default: return null;
      }
    };
    const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
    mockIPC(async (cmd, args) => {
      (window.__calls[cmd] ??= []).push(args);
      window.__seq.push(cmd);
      if (held[cmd]) await new Promise((go) => held[cmd].push(go));
      if (window.__fail === cmd) throw cmd + " failed";
      return work(cmd, args);
    }, { shouldMockEvents: true });
    await import("/src/main.ts");
  })()`);
  return page;
}

const emitMenu = (page, item) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "${item}"))`);

/** Runs `body` on a page started with `state`, in the shared browser, once the page listens to the menu (the last
 *  thing startup does): Edit → Find lands in the search box. */
function scene(name, state, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await appServer();
    try {
      await server.listen();
      const page = await start(browser, server, state);
      try {
        await expect.poll(async () => {
          await emitMenu(page, "search");
          return page.evaluate("document.activeElement?.classList.contains('side-search-input') ?? false");
        }, { timeout: 10000 }).toBe(true);
        await body(page);
      } finally { await page.close(); }
    } finally { await browser.close(); await server.close(); }
  }, 30000);
}

const hold = (page, cmd) => page.evaluate((c) => window.__hold(c), cmd);
const unhold = (page, cmd) => page.evaluate((c) => window.__unhold(c), cmd);
/** Waits until `count` calls of `cmd` are held back. */
const parked = (page, cmd, count = 1) => expect.poll(() => page.evaluate((c) => window.__parked(c), cmd), { timeout: 5000 }).toBe(count);
const calls = (page, cmd) => page.evaluate((c) => (window.__calls[c] ?? []).length, cmd);
const tabs = (page) => page.evaluate("[...document.querySelectorAll('.dv-tab')].map((t) => t.textContent)");
/** Lets every promise and timer already due in the page run. */
const settle = (page, ms = 300) => page.waitForTimeout(ms);
const checklist = (page) => page.locator(".setup-overlay");
const guide = (page) => page.locator(".welcome-guide");
const back = (page) => page.getByRole("button", { name: "Back to Setup" });
const signIn = (within) => within.getByRole("button", { name: "Sign In" });
/** How many of `locator`'s elements are on screen (an overlay waiting behind Back to Setup is in the page, hidden). */
const visible = (locator) => locator.evaluateAll((all) => all.filter((e) => !e.hidden).length);

async function openChecklist(page) {
  await emitMenu(page, "setup-check");
  await checklist(page).waitFor({ timeout: 5000 });
}

/** After a dismissal while Sign In's tab was still opening: the tab is there, and nothing of the checklist's wait
 *  for it is. Then the checklist opens again and Sign In works. */
async function nothingLeftBehind(page) {
  await unhold(page, "setup_run");
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Sign in to Claude");
  await settle(page);
  expect(await back(page).count()).toBe(0);
  // No detection every few seconds for a wait nobody sees.
  const detections = await calls(page, "clis_detect");
  await settle(page, 3500);
  expect(await calls(page, "clis_detect")).toBe(detections);
  // Reopened: the row is not "In progress…", and its button opens a tab again.
  await openChecklist(page);
  await expect.poll(() => visible(checklist(page))).toBe(1);
  expect(await checklist(page).getByText("In progress…").count()).toBe(0);
  await signIn(checklist(page)).click();
  await expect.poll(() => calls(page, "setup_run"), { timeout: 5000 }).toBe(2);
  await back(page).waitFor({ timeout: 5000 });
  await back(page).click();
  await expect.poll(() => visible(checklist(page))).toBe(1);
  expect(await back(page).count()).toBe(0);
}

for (const [how, dismiss] of [
  ["Escape", (page) => page.keyboard.press("Escape")],
  ["Close", (page) => checklist(page).getByRole("button", { name: "Close" }).click()],
]) {
  scene(`the Setup Checklist closed with ${how} while Sign In's tab is still opening leaves no Back to Setup button, polling or lock behind`, returning(), async (page) => {
    await openChecklist(page);
    await hold(page, "setup_run");
    await signIn(checklist(page)).click();
    await parked(page, "setup_run");
    await dismiss(page);
    await checklist(page).waitFor({ state: "detached" });
    await nothingLeftBehind(page);
  });
}

scene("the Welcome Guide skipped while Sign In's tab is still opening leaves no Back to Setup button, polling or lock behind", fresh(), async (page) => {
  await guide(page).waitFor({ timeout: 5000 });
  await hold(page, "setup_run");
  await signIn(guide(page)).click();
  await parked(page, "setup_run");
  await guide(page).getByRole("button", { name: "Skip" }).click();
  await guide(page).waitFor({ state: "detached" });
  await nothingLeftBehind(page);
});

scene("the Welcome Guide closing after Start while it waits behind Back to Setup takes the button with it", fresh(), async (page) => {
  await guide(page).waitFor({ timeout: 5000 });
  await guide(page).getByRole("button", { name: "Choose Folder…" }).click();
  await hold(page, "task_new");
  await guide(page).getByRole("button", { name: "Start" }).click();
  await parked(page, "task_new");
  await signIn(guide(page)).click();
  await back(page).waitFor({ timeout: 5000 });
  await unhold(page, "task_new");
  await guide(page).waitFor({ state: "detached", timeout: 5000 });
  expect(await back(page).count()).toBe(0);
  // The Setup Checklist is not left "in progress" either.
  await openChecklist(page);
  expect(await checklist(page).getByText("In progress…").count()).toBe(0);
});

scene("the menu's Setup Checklist and Welcome Guide bring back a checklist waiting behind Back to Setup", returning(), async (page) => {
  await openChecklist(page);
  await signIn(checklist(page)).click();
  await back(page).waitFor({ timeout: 5000 });
  expect(await visible(checklist(page))).toBe(0);
  // Shifu → Setup Checklist: the same checklist again, and the wait is over.
  await emitMenu(page, "setup-check");
  await expect.poll(() => visible(checklist(page)), { timeout: 5000 }).toBe(1);
  expect(await checklist(page).count()).toBe(1);
  expect(await back(page).count()).toBe(0);
  expect(await checklist(page).getByText("In progress…").count()).toBe(0);
  // Help → Welcome Guide: the guide opens, with no Back to Setup button floating over it.
  await signIn(checklist(page)).click();
  await back(page).waitFor({ timeout: 5000 });
  await emitMenu(page, "welcome-guide");
  await guide(page).waitFor({ timeout: 5000 });
  expect(await back(page).count()).toBe(0);
  expect(await visible(checklist(page))).toBe(1);
  await guide(page).getByRole("button", { name: "Skip" }).click();
  expect(await signIn(checklist(page)).isEnabled()).toBe(true);
});

scene("the menu's Welcome Guide and Setup Checklist bring back a guide waiting behind Back to Setup", fresh(), async (page) => {
  await guide(page).waitFor({ timeout: 5000 });
  await signIn(guide(page)).click();
  await back(page).waitFor({ timeout: 5000 });
  expect(await visible(guide(page))).toBe(0);
  // Help → Welcome Guide: the same guide again, not a second one.
  await emitMenu(page, "welcome-guide");
  await expect.poll(() => visible(guide(page)), { timeout: 5000 }).toBe(1);
  expect(await guide(page).count()).toBe(1);
  expect(await back(page).count()).toBe(0);
  // Shifu → Setup Checklist: the checklist opens with nothing "in progress", and the guide is back under it.
  await signIn(guide(page)).click();
  await back(page).waitFor({ timeout: 5000 });
  await emitMenu(page, "setup-check");
  await checklist(page).waitFor({ timeout: 5000 });
  expect(await back(page).count()).toBe(0);
  expect(await checklist(page).getByText("In progress…").count()).toBe(0);
  expect(await visible(guide(page))).toBe(1);
});

const nodeRow = (page) => checklist(page).locator(".setup-item", { hasText: "Node.js" });

scene("Remove for Shifu's Node.js does nothing while Update's tab is still opening, and Update nothing while it is being removed", returning(), async (page) => {
  await openChecklist(page);
  await hold(page, "setup_run");
  await nodeRow(page).getByRole("button", { name: "Update" }).click();
  await parked(page, "setup_run");
  await nodeRow(page).getByRole("button", { name: "Remove…" }).click();
  await nodeRow(page).getByRole("button", { name: "Confirm Remove" }).click();
  await settle(page);
  expect(await calls(page, "setup_node_remove")).toBe(0);
  await unhold(page, "setup_run");
  await back(page).waitFor({ timeout: 5000 });
  await back(page).click();
  // The other way round: no tab is opened for a Node.js that is on its way out.
  await hold(page, "setup_node_remove");
  await nodeRow(page).getByRole("button", { name: "Remove…" }).click();
  await nodeRow(page).getByRole("button", { name: "Confirm Remove" }).click();
  await parked(page, "setup_node_remove");
  await nodeRow(page).getByRole("button", { name: "Update" }).click();
  await settle(page);
  expect(await calls(page, "setup_run")).toBe(1);
  await unhold(page, "setup_node_remove");
  // Removed: the row offers to install it again.
  await nodeRow(page).getByRole("button", { name: "Install" }).waitFor({ timeout: 5000 });
  expect(await nodeRow(page).getByRole("button", { name: /Remove/ }).count()).toBe(0);
});

scene("an armed Remove for Shifu's Node.js stays armed when the checklist repaints behind it", returning(), async (page) => {
  // Opening the checklist asks what browser use and Computer Use need; the answer repaints every row.
  await hold(page, "setup_extras");
  await openChecklist(page);
  await parked(page, "setup_extras");
  await nodeRow(page).getByRole("button", { name: "Remove…" }).click();
  await nodeRow(page).getByRole("button", { name: "Confirm Remove" }).waitFor({ timeout: 5000 });
  await unhold(page, "setup_extras");
  await checklist(page).locator(".setup-item", { hasText: "Browser use" }).getByText("Ready").waitFor({ timeout: 5000 });
  expect(await nodeRow(page).getByRole("button", { name: "Confirm Remove" }).count()).toBe(1);
  expect(await nodeRow(page).getByText("Remove it along with codex, installed with it?").count()).toBe(1);
  // The second click still removes it, once.
  await nodeRow(page).getByRole("button", { name: "Confirm Remove" }).click();
  // Removed: the row offers to install it again.
  await nodeRow(page).getByRole("button", { name: "Install" }).waitFor({ timeout: 5000 });
  expect(await nodeRow(page).getByRole("button", { name: /Remove/ }).count()).toBe(0);
  expect(await calls(page, "setup_node_remove")).toBe(1);
});

scene("removing Shifu's Node.js says in the checklist what was left, and shows it in the Finder", { ...returning(), kept: ["/Users/me/.shifu/runtime/node-v24.11.0", "/Users/me/.shifu/runtime/npm-global"] }, async (page) => {
  await openChecklist(page);
  expect(await checklist(page).getByText("Still there").count()).toBe(0);
  await nodeRow(page).getByRole("button", { name: "Remove…" }).click();
  await hold(page, "clis_detect");
  await nodeRow(page).getByRole("button", { name: "Confirm Remove" }).click();
  await parked(page, "clis_detect");
  // Painted once more from the old report before the new one is there: the permissions were looked at again.
  const looks = await calls(page, "setup_extras");
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect.poll(() => calls(page, "setup_extras")).toBeGreaterThan(looks);
  await settle(page);
  await unhold(page, "clis_detect");
  await checklist(page).getByText("Still there").waitFor({ timeout: 5000 });
  const paths = checklist(page).locator(".setup-kept");
  expect(await paths.allTextContents()).toEqual(["/Users/me/.shifu/runtime/node-v24.11.0", "/Users/me/.shifu/runtime/npm-global"]);
  // Whole, within the list's width.
  expect(await paths.evaluateAll((all) => all.filter((el) => el.getBoundingClientRect().right > el.closest(".setup-check").getBoundingClientRect().right + 1).length)).toBe(0);
  await paths.last().click();
  expect([await calls(page, "path_reveal"), await calls(page, "path_open")]).toEqual([1, 0]);
  // Installed again without closing the checklist: those folders are in use, and no longer offered for deleting.
  await nodeRow(page).getByRole("button", { name: "Install" }).click();
  await back(page).waitFor({ timeout: 5000 });
  await page.evaluate("window.__installNode()");
  // The checklist comes back by itself when it sees that.
  await nodeRow(page).getByRole("button", { name: "Remove…" }).waitFor({ timeout: 10000 });
  expect(await checklist(page).getByText("Still there").count()).toBe(0);
});

scene("the Welcome Guide's Skip is greyed while Start is still creating the task, and the guide is marked done once", fresh(), async (page) => {
  await guide(page).waitFor({ timeout: 5000 });
  const skip = guide(page).getByRole("button", { name: "Skip" });
  await guide(page).getByRole("button", { name: "Choose Folder…" }).click();
  expect(await skip.isEnabled()).toBe(true);
  await hold(page, "task_new");
  await guide(page).getByRole("button", { name: "Start" }).click();
  await parked(page, "task_new");
  expect(await skip.isDisabled()).toBe(true);
  await unhold(page, "task_new");
  await guide(page).waitFor({ state: "detached", timeout: 5000 });
  await expect.poll(() => tabs(page), { timeout: 5000 }).toContain("Work");
  await settle(page);
  expect(await calls(page, "guide_done_set")).toBe(1);
});

scene("the Welcome Guide's Skip works again when Start could not create the task", fresh(), async (page) => {
  await guide(page).waitFor({ timeout: 5000 });
  const skip = guide(page).getByRole("button", { name: "Skip" });
  await guide(page).getByRole("button", { name: "Choose Folder…" }).click();
  await page.evaluate("window.__fail = 'task_new'");
  await guide(page).getByRole("button", { name: "Start" }).click();
  await expect.poll(() => calls(page, "task_new"), { timeout: 5000 }).toBe(1);
  await expect.poll(() => guide(page).getByRole("button", { name: "Start" }).isEnabled(), { timeout: 5000 }).toBe(true);
  expect(await skip.isEnabled()).toBe(true);
  await skip.click();
  await guide(page).waitFor({ state: "detached", timeout: 5000 });
});

/** Claude and Codex installed and signed in: the Welcome Guide offers both as the lead. */
const twoAgents = {
  agents: ["claude", "codex"].map((kind) => ({ kind, name: kind === "claude" ? "Claude" : "Codex", path: "/bin/" + kind, install_url: "https://example.com", signed_in: true })),
  tmux: "/bin/tmux", shell_read: true,
};

scene("the Welcome Guide offers Simple and Team, Simple first; Team makes the agent step the lead of each task Start makes", { ...fresh(), clis: twoAgents, showTeamDaily: true }, async (page) => {
  await guide(page).waitFor({ timeout: 5000 });
  const modes = guide(page).getByRole("radiogroup", { name: "Mode" });
  expect(await modes.getByRole("radio", { checked: true }).locator(".guide-mode-name").textContent()).toBe("Simple");
  // Simple: the agent step is just the agent.
  await guide(page).getByRole("radiogroup", { name: "Agent" }).waitFor({ timeout: 5000 });
  expect(await guide(page).locator(".guide-step-note").count()).toBe(0);
  await modes.getByRole("radio", { name: /^Team/ }).click();
  const lead = guide(page).getByRole("radiogroup", { name: "Lead" });
  await lead.waitFor({ timeout: 5000 });
  expect(await guide(page).locator(".guide-lead-step").textContent()).toBe("LeadEach task starts with it: the other conversations report to it, and the task opens on it.");
  expect(await lead.getByRole("radio", { checked: true }).textContent()).toBe("Claude");
  await lead.getByRole("radio", { name: "Codex" }).click();
  await guide(page).getByRole("button", { name: "Choose Folder…" }).click();
  if (process.env.SHIFU_SHOTS) await page.screenshot({ path: `${process.env.SHIFU_SHOTS}/7-guide-team-lead.png` });
  await guide(page).getByRole("button", { name: "Start" }).click();
  await guide(page).waitFor({ state: "detached", timeout: 5000 });
  // Team is saved as the default before the task is made, so it starts in Team mode, led by the agent picked.
  expect(await page.evaluate("window.__seq.filter((c) => c === 'team_default_set' || c === 'task_new')")).toEqual(["team_default_set", "task_new"]);
  expect(await page.evaluate("window.__calls.team_default_set")).toEqual([{ team: true }]);
  expect(await page.evaluate("window.__calls.task_new.map((c) => c.kind)")).toEqual(["codex"]);
  await expect.poll(() => tabs(page), { timeout: 5000 }).toEqual(["Work"]);
  expect(await page.evaluate("localStorage.getItem('shifu.defaultKind')")).toBe("codex");
});

scene("the Welcome Guide's Start with Simple, as preselected, saves Simple as the default", { ...fresh(), clis: twoAgents, showTeamDaily: true }, async (page) => {
  await guide(page).waitFor({ timeout: 5000 });
  await guide(page).getByRole("button", { name: "Choose Folder…" }).click();
  if (process.env.SHIFU_SHOTS) await page.screenshot({ path: `${process.env.SHIFU_SHOTS}/8-guide-simple.png` });
  await guide(page).getByRole("button", { name: "Start" }).click();
  await guide(page).waitFor({ state: "detached", timeout: 5000 });
  expect(await page.evaluate("window.__calls.team_default_set")).toEqual([{ team: false }]);
});
