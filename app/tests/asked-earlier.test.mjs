// Run with SHIFU_TEST_CONNECTOR. A question an agent ended its reply with, and a later turn covered (src/earlier.rs): its
// conversation's row says it, marked as asked earlier, until the person dismisses it there, but for what the conversation
// waits on now, which comes first. Waiting for you lists what it did. SHIFU_SHOTS=<dir> saves pictures; EARLIER_SEED=<n>
// walks the random walk another way.
import { expect } from "vitest";
import { openBell, openProjects } from "./open-bell.mjs";
import { agentView, scene, shot } from "./team-app.mjs";

const HOUR = 3600;
const ago = (hours) => Math.floor(Date.now() / 1000) - hours * HOUR;
const view = (name, title, hours, over) => ({ ...agentView(name, title), status_since: ago(hours), session_id: `s-${name}`, pane_id: `%${name}`, ...over });
const ended = (name, title, hours, said, over) => view(name, title, hours, { status: "needs_reply", wait_id: `w-${name}`, wait_kind: "turn_done",
  turn_done: true, waiting_for: said, last_message: said, ...over });
const earlier = (id, text, hours) => ({ asked_earlier: { id, text, at: ago(hours) } });
const task = (id, name, created_at, agents) => ({ id, project: "/w/mine", name, auto_name: false, created_at, agents, mode: "simple" });

/** Four conversations that asked something earlier, in each place a question can be covered in, and two that did not. */
const sample = () => ({
  agents: [
    ended("notes", "Release notes", 20, "The build is green.", earlier("q-1", "Shall I <b>merge</b> it?", 26)),
    ended("login", "Login bug", 20, "Fixed, with a test."),
    view("works", "Load test", 1, earlier("q-2", "Is 500 users enough?", 2)),
    view("approval", "Upgrade packages", 0, { status: "needs_approval", wait_id: "w-approval", wait_kind: "approval", waiting_for: "Bash\uff1anpm install",
      ...earlier("q-3", "Shall I drop the old Node version?", 3) }),
    ended("asks", "Invoice export", 2, "Which template do you mean?", { wait_kind: "turn_question", ...earlier("q-4", "Shall I add a CSV export too?", 5) }),
    view("quiet", "Import script", 30, { status: "idle" }),
  ],
  file: { current: "t-team", tasks: [task("t-notes", "Release notes", 9, ["notes"]), task("t-login", "Login bug", 8, ["login"]), task("t-works", "Load test", 7, ["works"]),
    task("t-team", "Autumn release", 6, ["approval", "asks", "quiet"])] },
});
const without = () => { const state = sample(); for (const agent of state.agents) delete agent.asked_earlier; return state; };

const row = (page, title) => page.locator(".sidebar .row", { has: page.locator(".row-name", { hasText: title }) });
const second = (page, title) => row(page, title).locator(".row-words:visible").allTextContents();
const dismiss = (page, title) => row(page, title).getByRole("button", { name: /^Dismiss: Asked earlier: / });
const calls = (page, cmd) => page.evaluate(`window.__calls.${cmd} ?? []`);
/** Where every row and heading under the projects is. */
const places = (page) => page.evaluate(`[...document.querySelectorAll(".sidebar .row, .sidebar .task-row, .sidebar .project-row")]
  .filter((e) => e.offsetParent).map((e) => { const b = e.getBoundingClientRect(); return [b.top, b.height]; })`);
/** Waiting for you as it is read: its headings and rows from top to bottom, the badge on the bell, and which rows are bold. */
const list = (page) => page.evaluate(`({
  rows: [...document.querySelectorAll(".waiting .wait-row:not(.gone)")].map((r) => [...r.querySelectorAll(".wait-task, .wait-what, .wait-age, button")].filter((e) => e.offsetParent).map((e) => e.textContent)),
  bell: document.querySelector(".waiting-bell")?.textContent, bold: [...document.querySelectorAll(".row.needs-you .row-name")].map((e) => e.textContent) })`);

scene("the row of a conversation says the question it asked earlier, also a day after, and Waiting for you is what it was", async (open) => {
  const lists = [];
  for (const state of [without(), sample()]) {
    const page = await open(state);
    await expect.poll(() => page.locator(".wait-row:visible").count(), { timeout: 5000 }).toBe(2);
    lists.push(await list(page));
    if (state.agents[0].asked_earlier) await shot(page, "asked-earlier-waiting");
    // Said last, and only told: the buttons there answer the wait.
    expect(await page.locator(".wait-row .wait-earlier:visible").allTextContents()).toEqual(state.agents[0].asked_earlier
      ? ["Asked earlier: Shall I drop the old Node version?", "Asked earlier: Shall I add a CSV export too?"] : []);
    await openProjects(page);
    if (state.agents[0].asked_earlier) {
      expect(await second(page, "Release notes")).toEqual(["Asked earlier: Shall I <b>merge</b> it?"]);
      expect(await second(page, "Load test")).toEqual(["Asked earlier: Is 500 users enough?"]);
      // The approval it waits on comes first; what it asked is on hover.
      expect([await second(page, "Upgrade packages"), await dismiss(page, "Upgrade packages").count()]).toEqual([["Run: npm install"], 0]);
      expect(await second(page, "Invoice export")).toEqual(["Asked earlier: Shall I add a CSV export too?"]);
      // Its age, and what the row says without it, are on hover and read out.
      expect((await row(page, "Release notes").getAttribute("title")).split("\n").slice(0, 3)).toEqual(["Release notes", "The build is green.", "Asked earlier (1d): Shall I <b>merge</b> it?"]);
      expect((await row(page, "Upgrade packages").getAttribute("title")).split("\n").slice(1, 4)).toEqual(["Waiting for you", "Run: npm install", "Asked earlier (3h): Shall I drop the old Node version?"]);
      // As high as any row of two lines.
      expect(new Set(await page.locator(".row.two-line").evaluateAll((all) => all.map((e) => e.offsetHeight)))).toEqual(new Set([38]));
      await shot(page, "asked-earlier-rows");
    } else {
      expect([await second(page, "Release notes"), await second(page, "Load test")]).toEqual([[], ["Running"]]);
    }
    expect([await second(page, "Login bug"), await second(page, "Import script")]).toEqual([[], []]);
    expect(await page.locator(".row-dismiss:visible").count()).toBe(state.agents[0].asked_earlier ? 3 : 0);
  }
  expect(lists[1]).toEqual(lists[0]);
  expect(lists[1].rows.map(([title]) => title)).toEqual(["Upgrade packages", "Invoice export"]);
});

scene("a press on its cross takes that question off, opens nothing and moves no other row, by the pointer and by the keyboard", async (open) => {
  const page = await openProjects(await open(sample()));
  await expect.poll(() => second(page, "Release notes"), { timeout: 5000 }).toEqual(["Asked earlier: Shall I <b>merge</b> it?"]);
  const opened = (await calls(page, "task_set_current")).length;
  const before = await places(page);
  await dismiss(page, "Release notes").click();
  // What its last turn said, though that was long ago: the rows below stay under the pointer.
  await expect.poll(() => second(page, "Release notes")).toEqual(["The build is green."]);
  expect(await places(page)).toEqual(before);
  for (const [title, key, now] of [["Load test", "Enter", "Running"], ["Invoice export", "Space", "Which template do you mean?"]]) {
    await dismiss(page, title).focus();
    await page.keyboard.press(key);
    await expect.poll(() => second(page, title)).toEqual([now]);
  }
  expect(await places(page)).toEqual(before);
  expect(await calls(page, "dismiss_question")).toEqual([{ name: "notes", id: "q-1" }, { name: "works", id: "q-2" }, { name: "asks", id: "q-4" }]);
  expect([(await calls(page, "task_set_current")).length, await page.locator(".row-dismiss:visible").count()]).toEqual([opened, 0]);
  await openBell(page);
  expect(await page.locator(".wait-row .wait-earlier:visible").allTextContents()).toEqual(["Asked earlier: Shall I drop the old Node version?"]);
});

scene("a press that began on another question, or comes too late for it, takes nothing off", async (open) => {
  const page = await openProjects(await open(sample()));
  await expect.poll(() => second(page, "Load test"), { timeout: 5000 }).toEqual(["Asked earlier: Is 500 users enough?"]);
  /** The record says a newer question; `told`: the window has heard of it. */
  const newer = (id, text, told) => page.evaluate(`(async () => {
    window.__state.agents.find((a) => a.name === "works").asked_earlier = { id: "${id}", text: "${text}", at: 1 };
    if (${told}) (await import("/src/store.ts")).receiveAgents(await (await import("/src/api.ts")).agentsList());
  })()`);
  const box = await dismiss(page, "Load test").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await newer("q-5", "Shall I raise the limit?", true);
  await expect.poll(() => second(page, "Load test")).toEqual(["Asked earlier: Shall I raise the limit?"]);
  await page.mouse.up();
  await page.waitForTimeout(200);
  expect(await calls(page, "dismiss_question")).toEqual([]);
  // The window has not heard of the newest one: the backend leaves it, and the row says it at once.
  await newer("q-6", "Shall I stop the test?", false);
  await dismiss(page, "Load test").click();
  await expect.poll(() => second(page, "Load test")).toEqual(["Asked earlier: Shall I stop the test?"]);
  expect(await calls(page, "dismiss_question")).toEqual([{ name: "works", id: "q-5" }]);
});

/** What a conversation can be doing, as the backend sends it; `waits`: on the person, for something that comes before a
 *  question it asked earlier. `ask`: a question of `shifu ask --you` that is open. */
const ask = { ask: { id: "ask-you-1", question: "Which region?", options: ["Europe", "Asia"], at: ago(1) } };
const turn = (wait_kind, said) => ({ status: "needs_reply", wait_id: "w-1", wait_kind, turn_done: true, waiting_for: said, last_message: said });
const doing = {
  "at work": { status: "running" },
  "an approval": { status: "needs_approval", wait_id: "w-2", wait_kind: "approval", waiting_for: "Bash\uff1anpm install", waits: true },
  "a menu of its own": { status: "needs_reply", wait_id: "w-3", wait_kind: "question_tool", waiting_for: "Which branch?", waits: true },
  "a question of a Codex menu, at work": { kind: "codex", status: "running", pending_questions: ["Which size?"], pending_question_ids: ["p-1"], waits: true },
  "an open ask, at work": { status: "running", ...ask, waits: true },
  "an open ask, a turn over": { ...turn("turn_done", "I asked you."), ...ask, waits: true },
  "an open ask, asleep": { status: "exited", exited: true, asleep: true, ...ask, waits: true },
  "a turn over": turn("turn_done", "The build is green."),
  "a turn over on another's question": turn("turn_question", "Which branch do you mean?"),
  asleep: { status: "exited", exited: true, asleep: true },
  ended: { status: "exited", exited: true },
  idle: { status: "idle" },
};

scene("what a conversation waits on now comes first on its row, and the question it asked earlier is back when that is over", async (open) => {
  const page = await openProjects(await open(sample()));
  const now = async (what) => {
    const { waits, ...over } = doing[what];
    const agent = view("works", "Load test", 0, { ...over, ...earlier("q-2", "Is 500 users enough?", 2) });
    await page.evaluate(`(async () => {
      window.__state.agents = window.__state.agents.map((a) => a.name === "works" ? ${JSON.stringify(agent)} : a);
      (await import("/src/store.ts")).receiveAgents(await (await import("/src/api.ts")).agentsList());
    })()`);
  };
  const asked = "Asked earlier: Is 500 users enough?";
  await expect.poll(() => second(page, "Load test"), { timeout: 5000 }).toEqual([asked]);
  for (const [what, said] of [["an approval", "Run: npm install"], ["a menu of its own", "Which branch?"], ["an open ask, at work", "Which region?"]]) {
    await now(what);
    await expect.poll(() => second(page, "Load test"), what).toEqual([said]);
    expect([await dismiss(page, "Load test").count(), await row(page, "Load test").getAttribute("title")]).toEqual([0, expect.stringContaining("\nAsked earlier (2h): Is 500 users enough?\n")]);
    if (what === "an open ask, at work") await shot(page, "asked-earlier-behind-an-ask");
    await now("at work");
    await expect.poll(() => second(page, "Load test"), `${what}, over`).toEqual([asked]);
    expect(await dismiss(page, "Load test").count()).toBe(1);
  }
});

scene("a random walk: the row says the question asked earlier whenever nothing else waits, and is else the row of a conversation that asked none", async (open) => {
  const twins = [["walks", "Load test A"], ["twin", "Load test B"]];
  // Another conversation is in front: a turn that ends in front is read.
  const front = view("front", "Release notes", 1);
  const page = await openProjects(await open({ agents: [...twins.map(([name, title]) => view(name, title, 1)), front],
    file: { current: "t-front", tasks: [...twins, ["front", "Release notes"]].map(([name, title], i) => task(`t-${name}`, title, 9 - i, [name])) } }));
  await expect.poll(() => page.locator(".sidebar .row").count(), { timeout: 5000 }).toBe(3);
  const first = Number(process.env.EARLIER_SEED ?? 1);
  let seed = first, question = null, n = 0, dismissed = false;
  const below = (max) => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) % max;
  };
  const reached = {};
  for (let step = 0; step < 220; step++) {
    const what = Object.keys(doing)[below(Object.keys(doing).length)];
    const { waits = false, ...over } = doing[what];
    const hours = [0, 3, 20][below(3)];
    if (below(4) === 0) question = below(3) === 0 ? null : `Question ${++n}?`;
    const press = below(6) === 0;
    const [walks, twin] = twins.map(([name, title]) => view(name, title, hours, over));
    if (question) walks.asked_earlier = { id: `q-${n}`, text: question, at: ago(5) };
    // A press on its cross, when there is one, then the rows as they are drawn.
    const [did, a, b] = await page.evaluate(`(async () => {
      const [{ receiveAgents }, { agentsList }] = [await import("/src/store.ts"), await import("/src/api.ts")];
      const drawn = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      window.__state.agents = ${JSON.stringify([walks, twin, front])};
      receiveAgents(await agentsList());
      await drawn();
      const rows = [...document.querySelectorAll(".sidebar .row")].slice(0, 2);
      const cross = rows[0].querySelector(".row-dismiss");
      const press = ${press} && !!cross.offsetParent;
      if (press) {
        cross.click();
        for (let i = 0; i < 100 && window.__state.agents[0].asked_earlier; i++) await drawn();
        await drawn();
      }
      return [press, ...rows.map((row) => {
        const words = row.querySelector(".row-words");
        return { says: words.textContent, two: !!words.offsetParent, height: row.offsetHeight, bold: row.classList.contains("needs-you"),
          dot: row.querySelector(".dot").className, cross: !!row.querySelector(".row-dismiss").offsetParent, hover: /^Asked earlier \\(5h\\): (.*)$/m.exec(row.title)?.[1] ?? null };
      })];
    })()`);
    if (did) { question = null; dismissed = true; }
    const says = question && !waits;
    // For 12 hours after a press the row keeps its two lines, so that the press moves no other row.
    const two = !!says || b.two || dismissed;
    expect(a, `EARLIER_SEED=${first}, step ${step}: ${what}, ${hours}h, ${question}`).toEqual({ ...b, says: says ? `Asked earlier: ${question}` : b.says, two, height: two ? 38 : 25, cross: !!says, hover: question });
    expect([b.two, b.cross, b.hover]).toEqual([hours < 12, false, null]);
    const state = did ? "dismissed" : question ? `${what}, after a question` : what;
    reached[state] = (reached[state] ?? 0) + 1;
  }
  expect(Object.keys(reached).length, JSON.stringify(reached)).toBe(2 * Object.keys(doing).length + 1);
});
