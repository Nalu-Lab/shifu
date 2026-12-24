// Run with SHIFU_TEST_CONNECTOR. "Show Team mode and the daily analysis" (Appearance): off, Shifu offers no way to turn on
// Team mode or to add the daily analysis; whatever of them is already on stays, works, and can still be turned off
// (src/teamdaily.ts). The real main.ts in the browser, against a small backend that keeps what is on. The Shifu menu's
// Team Mode… is the app's own (src-tauri/src/teamdaily.rs). SHIFU_SHOTS=<dir> saves pictures; SHIFU_WALK=<seeds>x<steps>
// takes a longer random walk.
import { createRequire } from "node:module";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;
const SWITCH = "Show Team mode and the daily analysis";

const view = (name, title) => ({ name, kind: "claude", cwd: "/w/mine", dir_name: "mine", branch: null, title, status: "idle", status_since: 1, last_message: null, exited: false });
const task = (id, name, agents) => ({ id, project: "/w/mine", name, auto_name: false, created_at: 1, agents, mode: "simple" });
/** Three tasks and nothing of either in use, so the app has the switch off. */
const unused = () => ({
  show: false, teamDefault: false, roles: [], introSeen: true, guideDone: true, answered: 0, failing: false,
  agents: [view("a1", "Release plan"), view("a2", "Changelog"), view("b1", "Docs outline"), view("b2", "Docs examples"), view("c1", "Login bug")],
  file: { current: "t-1", tasks: [task("t-1", "Ship the release", ["a1", "a2"]), task("t-2", "Rewrite the docs", ["b1", "b2"]), task("t-3", "Fix the login bug", ["c1"])] },
});
/** All of it in use: a Team task, new tasks starting in Team mode, the daily analysis in My Bots. */
const used = () => {
  const all = { ...unused(), teamDefault: true, roles: ["pm", "daily"] };
  all.file.tasks[0].mode = "team";
  return all;
};

/** In the page: what it offers, found as a person would, and the same controls to press. `window.__state` is what the
 *  backend has stored. */
function installUi(SWITCH) {
  const state = window.__state;
  const emit = window.__emit;
  const $ = (at) => document.querySelector(at);
  const named = (at, text) => [...document.querySelectorAll(at)].find((e) => e.textContent === text);
  const visible = (e) => !!e && e.getClientRects().length > 0;
  const escape = () => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  const until = async (ready, what) => {
    for (const end = performance.now() + 3000; performance.now() < end; await new Promise((go) => setTimeout(go, 2))) {
      const got = ready();
      if (got) return got;
    }
    throw new Error(`never: ${what}`);
  };
  /** The items about Team mode on a task's menu, which is left open. */
  const teamItems = (id) => {
    const rows = document.querySelectorAll(`.task[data-task-id="${id}"] .task-row, .task[data-task-id="${id}"] .task-solo .row`);
    [...rows].find(visible).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 40 }));
    return [...document.querySelectorAll(".ctx-menu .popup-item")].filter((item) => /Team Mode|Choose Lead/.test(item.firstChild.textContent));
  };
  /** The mode choice of the new-task popover, which is left open; null when it is not there. */
  const modeChoice = async () => {
    $(".sidebar .new-task").click();
    const select = await until(() => $(".new-pop .mode-picker select:enabled"), "the default mode was read");
    return visible(select) ? select : null;
  };
  /** The daily analysis' Add or Remove in the bot picker, which is left open; null when it is on neither tab. */
  const dailyButton = async () => {
    $(".header-cat").click();
    await until(() => $(".bot-picker"), "the bot picker opened");
    for (const tab of ["My Bots", "Add Bots"]) {
      named(".bot-picker-tabs button", tab).click();
      const button = $('.bot-picker [data-bot="daily"] button');
      if (button) return button;
    }
    return null;
  };
  const look = async () => {
    const menus = state.file.tasks.map((t) => {
      const items = teamItems(t.id).map((item) => item.firstChild.textContent);
      escape();
      return items;
    });
    const mode = (await modeChoice())?.value ?? null;
    escape();
    const daily = (await dailyButton())?.getAttribute("aria-label") ?? null;
    escape();
    await emit("menu", "welcome-guide");
    const guide = visible($(".welcome-guide .guide-modes"));
    named(".welcome-guide button", "Skip").click();
    // Pressed although the Shifu menu has no such item with the switch off: nothing opens then.
    await emit("menu", "team-mode");
    const popUp = !!$(".team-intro");
    named(".team-intro button", "Not now")?.click();
    return { menus, mode, daily, guide, popUp };
  };
  /** The rule: each offer exactly while the switch is on; what is in use, with the control that turns it off, always. */
  const due = () => ({
    menus: state.file.tasks.map((t) => t.mode === "team" ? ["Turn Off Team Mode", ...(t.agents.length > 1 ? ["Choose Lead…"] : [])] : state.show ? ["Turn On Team Mode"] : []),
    mode: state.teamDefault ? "team" : state.show ? "simple" : null,
    daily: state.roles.includes("daily") ? "Remove Daily Analysis" : state.show ? "Add Daily Analysis" : null,
    guide: state.show,
    popUp: state.show,
  });
  /** Looks until the page has what is due: a change reaches it within moments. */
  const settled = async () => {
    let got, want;
    for (const end = performance.now() + 3000; performance.now() < end;) {
      got = JSON.stringify(await look());
      want = JSON.stringify(due());
      if (got === want) return;
    }
    throw new Error(`the page has ${got}, due is ${want}`);
  };
  /** Presses the switch in Appearance, opened over whatever is up. Once the backend has answered, the page has one turn
   *  of its event loop to follow: at once means that. */
  const press = async () => {
    await emit("menu", "appearance");
    const box = named(".theme-pop label", SWITCH).querySelector("input");
    const before = state.answered;
    box.click();
    await until(() => state.answered > before, "the choice was sent to be saved");
    await new Promise((go) => setTimeout(go));
    if (box.checked !== state.show) throw new Error(`the tick says ${box.checked}, stored is ${state.show}`);
    escape();
  };

  /** `steps` random things a person can do, in any order; after each, the page has what is due. Returns how often each
   *  was done and which states came up. */
  const walk = async (seed, steps) => {
    const random = () => {
      seed = (seed + 0x6d2b79f5) | 0;
      let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
    const pick = (list) => list[Math.floor(random() * list.length)];
    /** What can be done, each with how often it comes up. */
    const moves = [
      // The switch, with the welcome guide or the pop-up open beside Appearance, or neither; some saves fail.
      [4, async () => {
        const beside = pick([null, "welcome-guide", "team-mode"]);
        if (beside) await emit("menu", beside);
        const [guide, card] = [$(".welcome-guide"), $(".team-intro")];
        state.failing = random() < 0.25;
        const was = state.show;
        await press();
        const did = state.failing ? "switch refused" : state.show ? "switch on" : "switch off";
        if (state.failing !== (state.show === was)) throw new Error(`${did}, and the switch went from ${was} to ${state.show}`);
        state.failing = false;
        if (guide && visible(guide.querySelector(".guide-modes")) !== state.show) throw new Error(`${did}: the open guide did not follow`);
        if (card && card.isConnected !== state.show) throw new Error(`${did}: the open pop-up did not follow`);
        if (guide) named(".welcome-guide button", "Skip").click();
        named(".team-intro button", "Not now")?.click();
        return did;
      }],
      [2, async () => {
        const chosen = pick(state.file.tasks);
        const was = chosen.mode;
        const item = teamItems(chosen.id)[0];
        if (!item) return "Team not offered";
        item.click();
        await until(() => chosen.mode !== was, "the task changed its mode");
        return chosen.mode === "team" ? "Team on" : "Team off";
      }],
      [2, async () => {
        const select = await modeChoice();
        if (!select) return "default not offered";
        const team = select.value !== "team";
        select.value = team ? "team" : "simple";
        select.dispatchEvent(new Event("change"));
        await until(() => state.teamDefault === team, "the default was saved");
        return team ? "default Team" : "default Simple";
      }],
      [2, async () => {
        const button = await dailyButton();
        if (!button) return "daily not offered";
        const was = state.roles.includes("daily");
        button.click();
        await until(() => state.roles.includes("daily") !== was, "My Bots was saved");
        return was ? "daily removed" : "daily added";
      }],
      // The pop-up's All tasks, and new tasks from now on.
      [1, async () => {
        await emit("menu", "team-mode");
        const card = $(".team-intro");
        if (!card) return "pop-up not offered";
        const all = card.querySelector(".team-intro-all");
        if (!all.checked) all.click();
        named(".team-intro button", "Turn On Team Mode").click();
        await until(() => !card.isConnected, "the pop-up closed");
        if (!state.teamDefault || state.file.tasks.some((t) => t.mode !== "team")) throw new Error("the pop-up did not turn on every task and the default");
        return "all Team";
      }],
    ].flatMap(([often, move]) => Array(often).fill(move));
    const [did, states, trail] = [{}, {}, []];
    const count = (into, key) => { into[key] = (into[key] ?? 0) + 1; };
    for (let step = 1; step <= steps; step++) {
      try {
        const what = await pick(moves)();
        escape();
        trail.push(what);
        count(did, what);
        await settled();
      } catch (error) {
        throw new Error(`step ${step} of ${steps}, after ${trail.slice(-8).join(", ")}: ${error.message}`);
      }
      const team = state.file.tasks.filter((t) => t.mode === "team").length;
      count(states, [state.show ? "shown" : "hidden", `${team} Team`, state.teamDefault ? "default Team" : "default Simple", state.roles.includes("daily") ? "daily" : "no daily"].join(", "));
    }
    return { did, states };
  };
  window.__ui = { look, settled, walk };
}

describe.skipIf(!connector)("the switch for Team mode and the daily analysis", () => {
  let browser, server;
  beforeAll(async () => {
    browser = await createRequire(import.meta.url)(connector).connect();
    // The generated remote crypto module is not built in the browser job, and nothing here connects to a remote Mac.
    server = await createServer({
      configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
      plugins: [{
        name: "team-daily-unused-crypto",
        resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0team-daily-unused-crypto" : undefined),
        load: (id) => (id === "\0team-daily-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
      }],
    });
    await server.listen();
  }, 30000);
  afterAll(async () => {
    await browser?.close();
    await server?.close();
  });

  /** What went wrong on the pages with nobody to catch it. */
  const uncaught = [];
  /** Starts the app on a new page, with `stored` as what the backend keeps. */
  async function open(stored) {
    const page = await browser.newPage();
    page.on("pageerror", (error) => uncaught.push(error.message));
    await page.setViewportSize({ width: 1200, height: 800 });
    await page.route("**/team-daily-fixture", (route) => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
    await page.goto(server.resolvedUrls.local[0] + "team-daily-fixture");
    await page.evaluate(`(async () => {
      const state = window.__state = ${JSON.stringify(stored)};
      const calls = window.__calls = {};
      const copy = (v) => JSON.parse(JSON.stringify(v));
      let seq = 0;
      const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
      window.__emit = (await import("/node_modules/@tauri-apps/api/event.js")).emit;
      mockIPC(async (cmd, args) => {
        (calls[cmd] ??= []).push(args);
        switch (cmd) {
          case "show_team_daily_get": return state.show;
          case "show_team_daily_set":
            state.answered++;
            if (state.failing) throw "settings.json is not valid JSON; left unchanged";
            state.show = args.on;
            return null;
          case "team_default_get": return state.teamDefault;
          case "team_default_set": state.teamDefault = args.team; return null;
          case "task_set_team": state.file.tasks.find((t) => t.id === args.task).mode = args.team ? "team" : "simple"; return copy(state.file);
          case "roles_get": return { shown: copy(state.roles), present: [] };
          case "roles_set": state.roles = args.roles; return null;
          case "team_intro_seen_get": return state.introSeen;
          case "team_intro_seen_set": state.introSeen = true; return null;
          case "agents_list": return { seq: ++seq, agents: copy(state.agents) };
          case "tasks_load": return copy(state.file);
          case "task_new": {
            state.agents.push({ ...state.agents[0], name: "n1", title: "Work", cwd: args.project });
            state.file.tasks.push({ id: "t-new", project: args.project, name: "Task 1", auto_name: true, created_at: 9, agents: ["n1"], mode: state.teamDefault ? "team" : "simple" });
            state.file.current = "t-new";
            return { file: copy(state.file), agent: "n1" };
          }
          case "guide_done_get": return state.guideDone;
          case "pm_dir": return "/h/pm";
          case "daily_dir": return "/h/daily";
          case "bots_dir": return "/h/bots";
          case "projects_scan": return { projects: [{ path: "/w/new", name: "new", git: true, modified: 1 }], protected_left: [], partial: false };
          case "permissions_get": return "own";
          case "permissions_chosen": return true;
          case "clis_detect": return { agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com", signed_in: true }], tmux: "/bin/tmux", shell_read: true };
          case "language_get": return "en";
          case "ui_chinese": return !!state.chinese;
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
    await page.evaluate(installUi, SWITCH);
    return page;
  }
  const scene = (name, stored, body, timeout = 30000) => it(name, async () => {
    const page = await open(stored);
    try { await body(page); } finally { await page.close(); }
    expect(uncaught.splice(0)).toEqual([]);
  }, timeout);
  const stored = (page) => page.evaluate("window.__state");
  const settled = (page) => page.evaluate("window.__ui.settled()");
  const look = (page) => page.evaluate("window.__ui.look()");
  const menu = (page, item) => page.evaluate(`window.__emit("menu", "${item}")`);
  const press = async (page) => {
    await menu(page, "appearance");
    await page.getByLabel(SWITCH).click();
  };
  const taskMenu = async (page, id) => {
    await page.locator(`.task[data-task-id="${id}"]`).locator(".task-row:visible, .task-solo .row:visible").first().click({ button: "right" });
    await page.locator(".ctx-menu .popup-item").first().waitFor({ timeout: 5000 });
  };
  const nothing = { menus: [[], [], []], mode: null, daily: null, guide: false, popUp: false };
  const everything = { menus: [["Turn On Team Mode"], ["Turn On Team Mode"], ["Turn On Team Mode"]], mode: "simple", daily: "Add Daily Analysis", guide: true, popUp: true };

  scene("pressed, a task's menu, the new-task popover and the bot picker follow at once", unused(), async (page) => {
    /** What the three have, opened and read with the mouse as a person does. */
    const offers = async () => {
      await taskMenu(page, "t-2");
      const team = await page.getByRole("menuitem", { name: /Team Mode/ }).count();
      await page.keyboard.press("Escape");
      await page.locator(".sidebar .new-task").click();
      await expect.poll(() => page.locator(".mode-picker select").isEnabled(), { timeout: 5000 }).toBe(true);
      const [mode, label] = [await page.getByLabel("Mode for new tasks").isVisible(), await page.getByText("Mode (new tasks)").isVisible()];
      expect(label).toBe(mode);
      await page.keyboard.press("Escape");
      await page.locator(".header-cat").click();
      await page.getByRole("button", { name: "Add Bots" }).first().click();
      const daily = await page.getByRole("button", { name: "Add Daily Analysis" }).count();
      // The Project Manager is another role: it is there either way.
      expect(await page.getByRole("button", { name: "Add Project Manager" }).count()).toBe(1);
      await page.keyboard.press("Escape");
      return [team, mode, daily];
    };
    expect(await offers()).toEqual([0, false, 0]);
    await menu(page, "appearance");
    const box = page.getByLabel(SWITCH);
    expect(await box.isChecked()).toBe(false);
    await box.click();
    await expect.poll(async () => (await stored(page)).show).toBe(true);
    expect(await box.isChecked()).toBe(true);
    if (process.env.SHIFU_SHOTS) await page.screenshot({ path: `${process.env.SHIFU_SHOTS}/appearance-switch.png` });
    expect(await offers()).toEqual([1, true, 1]);
    // What it offers works: Team mode on for a task, and the daily analysis in My Bots.
    await taskMenu(page, "t-2");
    await page.getByRole("menuitem", { name: /Turn On Team Mode/ }).click();
    await page.locator(".header-cat").click();
    await page.getByRole("button", { name: "Add Bots" }).first().click();
    await page.getByRole("button", { name: "Add Daily Analysis" }).click();
    await expect.poll(async () => [(await stored(page)).file.tasks[1].mode, (await stored(page)).roles]).toEqual(["team", ["daily"]]);
    await page.keyboard.press("Escape");
    // Off again: both stay, and what is not in use is offered no more.
    await press(page);
    await expect.poll(async () => (await stored(page)).show).toBe(false);
    await page.keyboard.press("Escape");
    expect(await look(page)).toEqual({ ...nothing, menus: [[], ["Turn Off Team Mode", "Choose Lead…"], []], daily: "Remove Daily Analysis" });
  });

  scene("with it off, what is on stays and can be turned off; then it is offered no more", used(), async (page) => {
    expect(await look(page)).toEqual({ menus: [["Turn Off Team Mode", "Choose Lead…"], [], []], mode: "team", daily: "Remove Daily Analysis", guide: false, popUp: false });
    await taskMenu(page, "t-1");
    await page.getByRole("menuitem", { name: /Turn Off Team Mode/ }).click();
    await page.locator(".sidebar .new-task").click();
    const mode = page.getByLabel("Mode for new tasks");
    await mode.waitFor({ timeout: 5000 });
    await mode.selectOption("simple");
    // Saved: the choice goes, and the rest of the form stays.
    await mode.waitFor({ state: "hidden", timeout: 5000 });
    expect(await page.getByText("Mode (new tasks)").isVisible()).toBe(false);
    expect(await page.locator(".new-pop .pop-foot .btn").isVisible()).toBe(true);
    await page.keyboard.press("Escape");
    await page.locator(".header-cat").click();
    await page.getByRole("button", { name: "Remove Daily Analysis" }).click();
    await expect.poll(async () => (await stored(page)).roles).toEqual(["pm"]);
    await page.getByRole("button", { name: "Add Bots" }).first().click();
    expect(await page.getByRole("button", { name: "Add Daily Analysis" }).count()).toBe(0);
    await page.keyboard.press("Escape");
    await settled(page);
    expect(await look(page)).toEqual(nothing);
    expect((await stored(page)).file.tasks.map((t) => t.mode)).toEqual(["simple", "simple", "simple"]);
  });

  scene("the welcome guide and the pop-up, open beside Appearance, follow it too", { ...unused(), show: true }, async (page) => {
    expect(await look(page)).toEqual(everything);
    await menu(page, "team-mode");
    await menu(page, "welcome-guide");
    const [guide, card] = [page.locator(".welcome-guide"), page.locator(".team-intro")];
    // Team picked in the guide: its agent step is the lead's.
    await guide.getByRole("radio", { name: /^Team/ }).click();
    expect(await guide.locator(".guide-lead-step").textContent()).toMatch(/^Lead/);
    expect(await card.count()).toBe(1);
    await press(page);
    await card.waitFor({ state: "detached", timeout: 5000 });
    await expect.poll(() => guide.getByRole("radiogroup", { name: "Mode" }).isVisible()).toBe(false);
    expect(await guide.getByText("Mode", { exact: true }).isVisible()).toBe(false);
    expect(await guide.locator(".guide-lead-step").textContent()).toBe("Agent");
    // On again: offered again, with Simple picked as at first.
    await page.getByLabel(SWITCH).click();
    await guide.getByRole("radio", { name: /^Simple/, checked: true }).waitFor({ timeout: 5000 });
  });

  scene("Start in the welcome guide leaves new tasks starting as they did while Team mode is not offered", { ...unused(), teamDefault: true, guideDone: false, file: { current: null, tasks: [] }, agents: unused().agents.slice(0, 1) }, async (page) => {
    // Shown by itself at a first start, with no mode to choose.
    const guide = page.locator(".welcome-guide");
    await guide.waitFor({ timeout: 5000 });
    expect(await guide.getByRole("radiogroup", { name: "Mode" }).isVisible()).toBe(false);
    if (process.env.SHIFU_SHOTS) await page.screenshot({ path: `${process.env.SHIFU_SHOTS}/guide-without-mode.png` });
    await guide.getByRole("button", { name: "Start" }).click();
    await guide.waitFor({ state: "detached", timeout: 5000 });
    const { teamDefault, file } = await stored(page);
    expect([teamDefault, file.tasks.map((t) => t.mode)]).toEqual([true, ["team"]]);
    expect(await page.evaluate("window.__calls.team_default_set")).toBeUndefined();
  });

  scene("the pop-up after an update comes only while Team mode is offered, and without it nothing is marked seen", { ...unused(), introSeen: false }, async (page) => {
    // The start has gone past it: the conversations are watched after that.
    await settled(page);
    expect(await page.locator(".team-intro").count()).toBe(0);
    expect((await stored(page)).introSeen).toBe(false);
    const offered = await open({ ...unused(), show: true, introSeen: false });
    try {
      await offered.locator(".team-intro").waitFor({ timeout: 5000 });
      await expect.poll(async () => (await stored(offered)).introSeen).toBe(true);
    } finally { await offered.close(); }
  });

  scene("a choice that cannot be saved changes nothing, and the tick goes back", { ...unused(), failing: true }, async (page) => {
    await press(page);
    await expect.poll(() => page.locator(".sidebar-error").filter({ hasText: "not valid JSON" }).count(), { timeout: 5000 }).toBe(1);
    expect(await page.getByLabel(SWITCH).isChecked()).toBe(false);
    await page.keyboard.press("Escape");
    expect(await look(page)).toEqual(nothing);
  });

  const [seeds, steps] = (process.env.SHIFU_WALK ?? "3x100").split("x").map(Number);
  scene("a random walk: after every step each offer is there exactly while the switch is on, and all in use can be turned off", unused(), async (page) => {
    const [did, states] = [{}, {}];
    const add = (into, from) => { for (const [key, n] of Object.entries(from)) into[key] = (into[key] ?? 0) + n; };
    await settled(page);
    for (let seed = 1; seed <= seeds; seed++) {
      const walked = await page.evaluate(`window.__ui.walk(${seed}, ${steps})`).catch((e) => { throw new Error(`seed ${seed}: ${e.message}`); });
      add(did, walked.did);
      add(states, walked.states);
    }
    if (process.env.SHIFU_WALK) console.log(JSON.stringify({ seeds, steps, did, states }, null, 1));
    // It went everywhere: each thing was done, and refused where it is not offered, …
    expect(Object.keys(did).sort()).toEqual(["Team not offered", "Team off", "Team on", "all Team", "daily added", "daily not offered", "daily removed",
      "default Simple", "default Team", "default not offered", "pop-up not offered", "switch off", "switch on", "switch refused"].sort());
    // … and with the switch on and off, each of the three was in use and not in use, in every combination.
    const kinds = new Set(Object.keys(states).map((key) => key.replace(/\b[1-3] Team/, "some Team")));
    expect(kinds.size, [...kinds].sort().join("; ")).toBe(16);
  }, 30000 + seeds * steps * 1000);
});
