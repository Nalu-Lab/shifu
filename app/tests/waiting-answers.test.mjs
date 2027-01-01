// Run with SHIFU_TEST_CONNECTOR. Waiting for you: what is listed and what counts as read, and answers from a row or
// the Answer drawer, which reach only the conversation and the wait they were meant for (#422, #450, #457). What is
// put off or not sent yet: waiting-later.test.mjs. How a row is laid out and keeps its place: waiting-rows.test.mjs.
import { expect } from "vitest";
import { openBell, openProjects } from "./open-bell.mjs";
import { agentView, agents, answerCalls, askState, asked, away, badge, centre, chip, drawerShows, emitAgents, frontIs,
  guardedState, inDrawer, lastKeyTo, leaves, listed, notices, nowSecs, openFinished, openReply, opener, pressQuiet,
  release, replyCalls, scene, settle, shot, solo, state, tab, tabTitles, tabsLayout, taskEl, twoFinished,
  typeInDrawer, waitRow, waitRows } from "./team-app.mjs";

// #386 made choosing a tab count as opening it, and an opened approval left Waiting for you. Since #422 (Eddie,
// 2026-12-12) an approval or a question stays listed until it is answered; a finished reply still leaves. A question
// leaves too with "Hide conversations I've read from Waiting for you" on in Appearance (Eddie, 2026-12-23), as it is
// unless turned off.
/** What of a conversation's waits was opened, as it is kept for the next start. */
const openedKeys = (page, name) => page.evaluate(`JSON.parse(localStorage.getItem("shifu.waiting-seen") ?? "{}")["${name}"]?.keys ?? []`);
const menuItem = (page, item) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "${item}"))`);
/** The badge and the list agree, row for row. */
const badgeMatches = (page) => expect.poll(async () => (await badge(page)) === (await waitRows(page)).length).toBe(true);

scene("choosing a tab counts as opening it: its approval stays in Waiting for you until approved (#386, #422)", async (open) => {
  const page = await open({ ...state(), layouts: { "t-release": tabsLayout(["claude-r", "codex-r"]) }, hideRead: true });
  await frontIs(page, "Release plan");
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => row.count()).toBe(1);
  // Restoring the layout alone opens nothing.
  await page.waitForTimeout(500);
  expect(await openedKeys(page, "codex-r")).toEqual([]);
  await tab(page, "Review release PR").click();
  await frontIs(page, "Review release PR");
  await expect.poll(() => openedKeys(page, "codex-r")).toHaveLength(1);
  expect(await waitRows(page)).toEqual([["Review release PR", false]]);
  await badgeMatches(page);
  // Approved: it leaves the list and the badge.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: 2, waiting_for: null } : a`);
  await expect.poll(() => row.count()).toBe(0);
  await badgeMatches(page);
  expect(await badge(page)).toBe(0);
});

scene("with read questions shown, Waiting for you keeps an opened question and drops an opened finished reply; the badge counts the list (#422)", async (open) => {
  const page = await open({ ...state(), hideRead: false });
  await chip(page, "Smoke tests").waitFor();
  // A finished reply waiting at start-up counts as seen on a first run; these two arrive afterwards.
  await emitAgents(page, `(a) => a.name === "qwen-r" ? { ...a, status: "needs_reply", status_since: 1001, last_message: "Smoke tests pass on macOS. Should I run them on Linux too?" }
    : a.name === "kimi-r" ? { ...a, status_since: 1002 } : a`);
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", false], ["Changelog", false]]);
  await badgeMatches(page);
  expect(await badge(page)).toBe(3);
  // The question, opened from its row: it stays.
  await waitRow(page, "Smoke tests").click();
  await inDrawer(page, "Smoke tests");
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", false], ["Changelog", false]]);
  await badgeMatches(page);
  expect(await badge(page)).toBe(3);
  await shot(page, "9g-waiting-opened");
  // The finished reply, opened from its row: it leaves, and the badge follows.
  await waitRow(page, "Changelog").click();
  await inDrawer(page, "Changelog");
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", false]]);
  await badgeMatches(page);
  expect(await badge(page)).toBe(2);
  // ⌘J from here goes to the row not looked at yet, then on to the one opened before.
  await menuItem(page, "jump");
  await inDrawer(page, "Review release PR");
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", false]]);
  await menuItem(page, "jump");
  await inDrawer(page, "Smoke tests");
  // Answered: the question leaves too.
  await emitAgents(page, `(a) => a.name === "qwen-r" ? { ...a, status: "running", status_since: 3, last_message: null } : a`);
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false]]);
  await badgeMatches(page);
});

scene("a question already waiting when Shifu first starts was not read: nobody has opened it yet (#422)", async (open) => {
  // No saved seen state (`seen_load` answers null): the first-run baseline.
  const asks = state();
  asks.agents = asks.agents.map((a) => a.name === "qwen-r"
    ? { ...a, status: "needs_reply", status_since: 2, last_message: "Smoke tests pass on macOS. Should I run them on Linux too?" } : a);
  const page = await open({ ...asks, hideRead: true });
  await chip(page, "Smoke tests").waitFor();
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Smoke tests", false]]);
  await badgeMatches(page);
  // Opened: now it was.
  await waitRow(page, "Smoke tests").click();
  await inDrawer(page, "Smoke tests");
  await away(page);
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false]]);
});

/** Two conversations that ask, the longer wait first, and the window behind another app's. With read questions hidden
 *  the first is in the tab in front: `openFirst` opens it as a click on its notification does, which leaves the pointer
 *  where it is, and the keyboard in a text field. */
const twoAsk = async (open, { hideRead = true, ...codex } = {}) => {
  const sample = guardedState({ status_since: 1, ...codex });
  if (hideRead) sample.file.tasks[0].agents = ["codex-r", "claude-r"];
  sample.agents.push({ ...agentView("claude-s", "Login bug", "needs_reply"), status_since: 5, wait_kind: "turn_question", wait_id: "wait-S", session_id: "session-S", pane_id: "%5", last_message: "Which branch?" });
  sample.file.tasks.push(solo);
  const page = await open({ ...sample, hideRead, behind: true });
  await expect.poll(() => waitRows(page)).toEqual([["Review release PR", false], ["Login bug", false]]);
  await settle(page);
  const forward = () => page.evaluate("delete document.hasFocus; window.dispatchEvent(new Event('focus'))");
  return { page, rows: [waitRow(page, "Review release PR"), waitRow(page, "Login bug")], forward,
    openFirst: async () => {
      await forward();
      await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "codex-r" }))`);
      await expect.poll(() => badge(page), { timeout: 5000 }).toBe(1);
    },
    leave: () => page.evaluate("window.dispatchEvent(new Event('blur'))") };
};
/** Where each row of Waiting for you is and how it is drawn, with everything in it. */
const drawn = (page) => page.evaluate(`[...document.querySelectorAll(".wait-row, .wait-row *")].map((e) => {
  const { x, y, width, height } = e.getBoundingClientRect(), { opacity, color, backgroundColor } = getComputedStyle(e);
  return [e.getAttribute("class"), e.textContent, x, y, width, height, opacity, color, backgroundColor].join(" ");
})`);

scene("an opened question keeps its look and its place in Waiting for you, with a draft in the next row too", async (open) => {
  const { page, rows, forward } = await twoAsk(open, { hideRead: false });
  // On the Mac the page gets no click until its window is in front.
  await forward();
  await openReply(rows[1]);
  await rows[1].getByRole("textbox", { name: "Reply text" }).fill("half a thought");
  await page.locator(".sidebar .new-task").focus();
  await away(page);
  // The colour of the row under the pointer fades out first, here and below.
  await settle(page);
  const before = await drawn(page);
  await rows[0].locator(".wait-task").click();
  await inDrawer(page, "Review release PR");
  expect(await openedKeys(page, "codex-r")).toContain("read:needs_reply:wait:wait-A");
  await away(page);
  await expect.poll(() => drawn(page), { timeout: 5000 }).toEqual(before);
});

scene("the switch in Appearance, on unless turned off, hides a question that was read from the list, the badge and ⌘J at once, until it asks something new; an approval stays", async (open) => {
  const sample = askState();
  sample.agents = sample.agents.map((a) => ({ ...a, status_since: nowSecs() - 600 }));
  sample.agents.push({ ...agentView("kimi-r", "Changelog", "needs_approval", "kimi"), status_since: nowSecs() - 900, waiting_for: "Bash：git push" });
  sample.file.tasks = [{ ...release, agents: ["claude-r", "codex-r", "kimi-r"] }];
  const page = await open(sample);
  const both = [["Changelog", false], ["Review release PR", false]];
  await expect.poll(() => waitRows(page)).toEqual(both);
  await openProjects(page);
  await taskEl(page, "t-release").locator(".task-disclosure").click();
  await openBell(page);
  for (const title of ["Changelog", "Review release PR"]) {
    await waitRow(page, title).locator(".wait-task").click();
    await inDrawer(page, title);
  }
  await away(page);
  await expect.poll(() => waitRows(page)).toEqual(both.slice(0, 1));
  const hide = page.getByRole("checkbox", { name: "Hide conversations I've read from Waiting for you" });
  await menuItem(page, "appearance");
  const stored = () => page.evaluate("localStorage.getItem('shifu.hideReadQuestions')");
  expect([await hide.isChecked(), await stored()]).toEqual([true, null]);
  await shot(page, "read-on");
  for (const on of [false, true, false, true]) {
    expect(await waitRows(page)).toEqual(on ? both : both.slice(0, 1));
    await hide.setChecked(on);
    await expect.poll(() => waitRows(page)).toEqual(on ? both.slice(0, 1) : both);
    await badgeMatches(page);
    if (!on) await shot(page, "read-off");
  }
  expect(await stored()).toBe("1");
  await page.keyboard.press("Escape");
  // Twice, for ⌘J goes on to the next one there is.
  for (let i = 0; i < 2; i++) {
    await menuItem(page, "jump");
    await page.waitForTimeout(300);
    await inDrawer(page, "Changelog");
  }
  // Its own row says that it asks, and opens it, to be answered above the drawer.
  const own = taskEl(page, "t-release").locator('[data-agent="codex-r"]');
  expect(await own.locator(".dot").getAttribute("class")).toContain("s-asked");
  await openProjects(page);
  await own.click();
  await inDrawer(page, "Review release PR");
  await settle(page);
  await page.locator(".agent-drawer-top .ask-reply").getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answers(page)).toEqual(["ask-you-7"]);
  await page.evaluate("window.dispatchEvent(new Event('blur'))");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B", ask: { ...a.ask, id: "ask-you-8" } } : a`);
  await expect.poll(() => waitRows(page)).toEqual(both);
});

scene("with read questions hidden, opening one moves nothing under the pointer: its row goes once the pointer has left the list, or another window is in front", async (open) => {
  const { page, rows, openFirst, leave } = await twoAsk(open);
  for (const row of rows) await openReply(row);
  await rows[1].getByRole("textbox", { name: "Reply text" }).fill("half a thought");
  await page.locator(".sidebar .new-task").focus();
  const [x, y] = centre(await rows[0].getByRole("button", { name: "Cancel", exact: true }).boundingBox());
  await page.mouse.move(x, y);
  await openFirst();
  // Had its row gone, the next one's Cancel would be exactly here. (In the first 0.6 s it would take no press.)
  await settle(page);
  await page.mouse.click(x, y);
  expect(await opener(rows[0]).isVisible()).toBe(true);
  expect(await rows[1].getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("half a thought");
  // On the way to the row below, which would move up.
  const below = rows[1].locator(".wait-task");
  const start = async () => { const { x, y } = await below.boundingBox(); return [x, y]; };
  const at = await start();
  await page.mouse.move(...centre(await below.boundingBox()));
  await page.waitForTimeout(300);
  expect(await start()).toEqual(at);
  await away(page);
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  // Its next question, opened under a pointer that rests.
  await leave();
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a`);
  await expect.poll(() => listed(page)).toHaveLength(2);
  await rows[0].locator(".wait-task").hover();
  await openFirst();
  await page.waitForTimeout(300);
  expect(await listed(page)).toHaveLength(2);
  await leave();
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
});

scene("with read questions hidden, the keyboard in a row keeps it, on a button or in the reply box, whose text goes to its own wait", async (open) => {
  const { page, rows: [row], openFirst, leave } = await twoAsk(open);
  await openReply(row);
  await away(page);
  await openFirst();
  await page.waitForTimeout(300);
  await page.keyboard.type("Build the beta");
  await page.keyboard.press("Enter");
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ name: "codex-r", waitId: "wait-A", text: "Build the beta" });
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await leave();
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a`);
  await expect.poll(() => listed(page)).toHaveLength(2);
  await settle(page);
  // Opened under the pointer, which keeps the row; then the keyboard goes from the terminal to one of its buttons.
  await row.locator(".wait-task").hover();
  await openFirst();
  await settle(page);
  await row.getByRole("button", { name: "Not now" }).press("Enter");
  await away(page);
  await page.waitForTimeout(300);
  expect(await row.getByRole("menu").isVisible()).toBe(true);
  await page.locator(".sidebar .new-task").focus();
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
});

/** The question of a conversation on screen, under its terminal (tabask.ts). */
const card = (page) => page.locator(".tab-ask .ask-reply").filter({ visible: true });
const cardButton = (page, name) => card(page).getByRole("button", { name, exact: true });
const inTerminal = (page) => page.evaluate("!!document.activeElement?.closest('.dock-area .xterm')");
/** codex-r at work in the tab in front, with claude-r's tab behind it, and the keyboard in codex-r's terminal. */
const chatInFront = async (open) => {
  const page = await open({ ...guardedState({ status: "running", wait_kind: "none", wait_id: null, last_message: null }), layouts: { "t-release": tabsLayout(["codex-r", "claude-r"]) }, hideRead: true });
  await frontIs(page, "Review release PR");
  await page.locator(".dock-area .xterm-screen:visible").click();
  await expect.poll(() => inTerminal(page)).toBe(true);
  const becomes = (over) => emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ...${JSON.stringify(over)} } : a`);
  const asks = (over = {}) => becomes({ status: "needs_reply", wait_kind: "turn_done", turn_done: true, wait_id: "wait-A", ask: asked, ...over });
  return { page, becomes, asks };
};

scene("a question asked in the chat in front has its buttons under the terminal, which keeps the keyboard and, until it is answered, its size; pressed twice, one answer goes", async (open) => {
  const { page, becomes, asks } = await chatInFront(open);
  const height = async () => (await page.locator(".dock-area .term-host").filter({ visible: true }).boundingBox()).height;
  const resizes = () => page.evaluate("(window.__calls.pty_resize ?? []).length");
  const before = await height();
  expect(await card(page).count()).toBe(0);
  await asks();
  await expect.poll(() => card(page).locator(".ask-question").textContent()).toBe(asked.question);
  expect(await card(page).locator(".ask-option").allTextContents()).toEqual(asked.options);
  expect([await cardButton(page, "Open").isVisible(), await inTerminal(page)]).toEqual([false, true]);
  await page.keyboard.type("k");
  await expect.poll(() => lastKeyTo(page)).toBe(2);
  // The same question told again, at work and after a later turn: the terminal over it does not move.
  await settle(page);
  const [under, sized] = [await height(), await resizes()];
  expect(under).toBeLessThan(before);
  for (const over of [{}, { status: "running", wait_id: null, wait_kind: "none" }, { status: "needs_reply", wait_id: "wait-B", wait_kind: "turn_done", last_message: "All green." }]) {
    await becomes(over);
    await page.waitForTimeout(300);
    expect([await height(), await resizes()]).toEqual([under, sized]);
  }
  await shot(page, "ask-in-chat");
  await cardButton(page, "Stable").dblclick();
  await expect.poll(() => card(page).locator(".ask-status").textContent()).toBe("Answer queued");
  expect((await answerCalls(page)).map(({ name, askId, text }) => [name, askId, text])).toEqual([["codex-r", "ask-you-7", "Stable"]]);
  expect([await height(), await resizes(), await inTerminal(page)]).toEqual([under, sized, true]);
  await shot(page, "ask-in-chat-answered");
  await becomes({ status: "running", wait_id: null, wait_kind: "none", ask: null });
  await expect.poll(height).toBe(before);
  expect([await card(page).isVisible(), await inTerminal(page)]).toEqual([false, true]);
});

scene("under the terminal, an answer half typed waits for its tab, is a draft meanwhile, gives way to an approval, and goes to its own question alone", async (open) => {
  const { page, becomes, asks } = await chatInFront(open);
  const typed = () => page.evaluate(`import("/src/store.ts").then((s) => s.drafts().map(({ field, of, text }) => [field, of, text]))`);
  const protectedNow = () => page.evaluate("(window.__calls.on_screen_set ?? []).at(-1)?.names ?? []");
  await asks();
  const box = card(page).getByRole("textbox", { name: "Other answer" });
  await box.click();
  await page.keyboard.type("The beta, ");
  await tab(page, "Release plan").click();
  await frontIs(page, "Release plan");
  await expect.poll(() => card(page).count()).toBe(0);
  // A row of the same question has a field of its own.
  expect(await typed()).toEqual([["tab", "codex-r", "The beta,"]]);
  expect(await protectedNow()).toContain("codex-r");
  await tab(page, "Review release PR").click();
  await expect.poll(() => box.inputValue()).toBe("The beta, ");
  await box.click();
  await page.keyboard.press("End");
  // What is typed at the approval is in no answer.
  await becomes({ status: "needs_approval", wait_kind: "approval", wait_id: "wait-P", waiting_for: "Bash：git push" });
  await expect.poll(() => card(page).isVisible()).toBe(false);
  await page.keyboard.type("yes");
  await page.keyboard.press("Enter");
  await asks({ wait_id: "wait-B", waiting_for: null });
  await expect.poll(() => box.inputValue()).toBe("The beta, ");
  expect(await answerCalls(page)).toEqual([]);
  await box.click();
  await page.keyboard.press("End");
  await page.keyboard.type("then stable");
  await page.keyboard.press("Enter");
  await expect.poll(() => answerCalls(page)).toEqual([expect.objectContaining({ name: "codex-r", askId: "ask-you-7", text: "The beta, then stable" })]);
  await expect.poll(typed).toEqual([]);
});

scene("a press begun under the terminal on one question sends nothing once another is there; a read question's buttons stay, and its row's answer that failed is told in a notice", async (open) => {
  const { page, rows: [row], openFirst } = await twoAsk(open, { turn_done: true, wait_kind: "turn_done", ask: asked });
  await page.evaluate("window.__hold('answer_ask'); window.__state.answerError = 'no luck'");
  await row.getByRole("button", { name: "Stable", exact: true }).hover();
  await openFirst();
  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  await away(page);
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await page.evaluate("window.__unhold('answer_ask')");
  await expect.poll(() => notices(page)).toEqual([expect.stringMatching(/^Your answer to “codex-r” was not sent \(no luck\)/)]);
  expect(await card(page).locator(".ask-question").textContent()).toBe(asked.question);
  await settle(page);
  await page.mouse.move(...centre(await cardButton(page, "Stable").boundingBox()));
  await page.mouse.down();
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B", ask: { ...a.ask, id: "ask-you-8", question: "And the notes?" } } : a`);
  await expect.poll(() => card(page).locator(".ask-question").textContent()).toBe("And the notes?");
  await page.mouse.up();
  await page.waitForTimeout(300);
  expect(await answerCalls(page)).toHaveLength(1);
});

/** Two splits: codex-r in front on the left, with kimi-r's tab behind it, and claude-r on the right; the keyboard in codex-r's
 *  terminal. Each has been on screen. Their terminals are 2, 3 and 1. */
const splitChats = async (open) => {
  const sample = guardedState({ status: "running", wait_kind: "none", wait_id: null, last_message: null });
  sample.agents.push(agentView("kimi-r", "Changelog", "running", "kimi"));
  sample.agents[0] = { ...sample.agents[0], wait_id: "wait-C", session_id: "session-C", pane_id: "%1" };
  sample.file.tasks = [{ ...release, mode: "simple", agents: ["claude-r", "codex-r", "kimi-r"] }];
  const leaf = (id, views) => ({ type: "leaf", size: 450, data: { id, views, activeView: views[0] } });
  const page = await open({ ...sample, hideRead: true, layouts: { "t-release": JSON.stringify({
    grid: { root: { type: "branch", data: [leaf("1", ["codex-r", "kimi-r"]), leaf("2", ["claude-r"])], size: 670 }, width: 900, height: 670, orientation: "HORIZONTAL" },
    panels: Object.fromEntries(["codex-r", "kimi-r", "claude-r"].map((id) => [id, { id, contentComponent: "terminal", tabComponent: "agent", params: { agent: id }, title: id, renderer: "always" }])),
    activeGroup: "1" }) } });
  await frontIs(page, "Review release PR");
  const pane = (name) => page.locator(".dock-area .term-panel").filter({ visible: true }).nth(name === "codex-r" ? 0 : 1);
  const click = async (name) => {
    const box = await pane(name).boundingBox();
    await page.mouse.click(box.x + box.width / 2, box.y + 200);
    await frontIs(page, name === "codex-r" ? "Review release PR" : "Release plan");
    // Of clicks a few milliseconds apart, as no hand makes them, dockview misses some.
    await page.waitForTimeout(100);
  };
  await click("codex-r");
  const becomes = (name, over) => emitAgents(page, `(a) => a.name === "${name}" ? { ...a, ...${JSON.stringify(over)} } : a`);
  const asks = (name, wait, ask = asked) => becomes(name, { status: "needs_reply", wait_kind: "turn_done", turn_done: true, wait_id: wait, waiting_for: null, ask });
  const works = (name) => becomes(name, { status: "running", wait_id: null, wait_kind: "none", ask: null });
  /** The terminals resized since it was last asked, by what tmux was told, once that has settled. */
  let told = 0;
  const resized = async () => {
    await page.waitForTimeout(400);
    const ids = await page.evaluate("(window.__calls.pty_resize ?? []).map((r) => r.id)");
    return ids.slice(told, told = ids.length);
  };
  await resized();
  return { page, pane, click, becomes, asks, works, resized };
};

scene("in two splits, a question resizes its own terminal as it comes and as it goes, and no click between them, approval, answer or tab behind does; text can be selected right after a click", async (open) => {
  const { page, pane, click, becomes, asks, works, resized } = await splitChats(open);
  await page.evaluate(`window.__out(2, Array.from({ length: 20 }, (_, i) => "line " + i + " of some text").join("\\r\\n"))`);
  await asks("codex-r", "wait-A");
  await expect.poll(() => card(page).count()).toBe(1);
  expect(await resized()).toEqual([2]);
  for (let i = 0; i < 3; i++) { await click("claude-r"); await click("codex-r"); }
  await click("claude-r");
  expect([await resized(), await card(page).count()]).toEqual([[], 1]);
  // A drag over the text on the left, with the right one in front.
  const box = await pane("codex-r").boundingBox();
  const drag = async (x, y, width) => {
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.waitForTimeout(100);
    await page.mouse.move(x + width, y, { steps: 8 });
    await page.mouse.up();
  };
  await drag(box.x + 20, box.y + 50, 140);
  await expect.poll(() => pane("codex-r").locator(".xterm-selection > *").count()).toBeGreaterThan(0);
  expect(await resized()).toEqual([]);
  // A file dropped on the question is not for the terminal, as it is when dropped over that.
  const drop = async (on) => {
    await page.evaluate((selector) => {
      const files = new DataTransfer();
      files.items.add(new File(["x"], "notes.txt"));
      const at = [...document.querySelectorAll(selector)].find((e) => e.checkVisibility({ visibilityProperty: true }));
      for (const type of ["dragover", "drop"]) at.dispatchEvent(new DragEvent(type, { dataTransfer: files, bubbles: true, cancelable: true }));
    }, on);
    await page.waitForTimeout(100);
    return page.evaluate("(window.__calls.drop_save ?? []).length");
  };
  expect([await drop(".tab-ask .ask-other input"), await drop(".tab-ask .ask-question"), await drop(".term-host")]).toEqual([0, 0, 1]);
  // And over the words of the question.
  await click("claude-r");
  const words = await card(page).locator(".ask-question").boundingBox();
  await drag(words.x + 1, words.y + words.height / 2, 100);
  await page.waitForTimeout(100);
  expect(asked.question).toContain(await page.evaluate("String(getSelection()).trim() || 'nothing'"));
  await click("codex-r");
  // The other one asks too, each in its own pane.
  await asks("claude-r", "wait-C", { ...asked, id: "ask-you-8", question: "And the notes?" });
  await expect.poll(() => card(page).locator(".ask-question").allTextContents()).toEqual([asked.question, "And the notes?"]);
  expect(await resized()).toEqual([1]);
  await shot(page, "ask-in-splits");
  for (let i = 1; i <= 5; i++) {
    await becomes("codex-r", { status: "needs_approval", wait_kind: "approval", wait_id: `wait-P${i}`, waiting_for: "Bash：git push" });
    await expect.poll(() => card(page).locator(".ask-question").allTextContents()).toEqual(["And the notes?"]);
    // A press on the place the card left is none on the approval, and does not take the keyboard from it.
    await page.mouse.click(box.x + 40, box.y + box.height - 20);
    expect(await inTerminal(page)).toBe(true);
    await asks("codex-r", `wait-A${i}`);
    await expect.poll(() => card(page).count()).toBe(2);
  }
  expect(await resized()).toEqual([]);
  // Behind another tab it is answered and asked again: its terminal has the room it needs once it is shown.
  await tab(page, "Changelog").click();
  await frontIs(page, "Changelog");
  await works("codex-r");
  await asks("codex-r", "wait-B", { ...asked, id: "ask-you-9", options: [] });
  await works("codex-r");
  expect([await resized(), await card(page).locator(".ask-question").allTextContents()]).toEqual([[], ["And the notes?"]]);
  await tab(page, "Review release PR").click();
  await frontIs(page, "Review release PR");
  expect(await resized()).toEqual([2]);
  // Pressed in the pane beside: the answer is that one's, whatever is said of it, and the keyboard stays where it is.
  await settle(page);
  await card(page).getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => card(page).locator(".ask-status").textContent()).toBe("Answer queued");
  expect((await answerCalls(page)).map(({ name, askId }) => [name, askId])).toEqual([["claude-r", "ask-you-8"]]);
  await page.keyboard.type("k");
  await expect.poll(() => lastKeyTo(page)).toBe(2);
  expect(await resized()).toEqual([]);
  await works("claude-r");
  await expect.poll(() => card(page).count()).toBe(0);
  expect(await resized()).toEqual([1]);
});

/** The two splits of `splitChats`, and answers typed in Other… there. */
const typedChats = async (open) => {
  const on = await splitChats(open), { page } = on;
  const box = () => card(page).getByRole("textbox", { name: "Other answer" });
  /** Typed in the card and sent, with Enter still down: the backend has it, or not even that, and its call has not returned. */
  const answer = async (text, held = "answer_ask:return") => {
    await page.evaluate(`window.__state.answerStatus = null; window.__hold("${held}")`);
    await box().click();
    await page.keyboard.type(text);
    await page.keyboard.down("Enter");
    await expect.poll(() => page.evaluate(`window.__parked("${held}")`)).toBe(1);
  };
  const returns = (held = "answer_ask:return") => page.evaluate(`window.__unhold("${held}")`);
  /** What is said of the answers on their way from now on. */
  const says = (phase) => page.evaluate(`window.__state.answerStatus = "${phase}"`);
  const askedAfter = () => page.evaluate("(window.__calls.ask_answer_status ?? []).length");
  /** How often the list was looked at again, Codex transcripts and all, before the keyboard was to go to a terminal. */
  const looks = () => page.evaluate("(window.__calls.agents_list ?? []).filter((args) => args?.questions).length");
  const keys = () => page.evaluate("(window.__calls.pty_write ?? []).length");
  return { ...on, box, answer, returns, says, askedAfter, looks, keys };
};

scene("once a typed answer has gone in the keyboard is in the terminal of its conversation, unless the person has put it elsewhere; one that was refused keeps its text, its field and the terminal's size", async (open) => {
  const { page, click, asks, resized, box, answer, returns, says, askedAfter, keys } = await typedChats(open);
  await asks("codex-r", "wait-A");
  await answer("The beta");
  const before = await keys();
  await returns();
  // Queued: what is typed now would hold it back in the agent's box, and goes nowhere.
  await expect.poll(askedAfter).toBeGreaterThan(1);
  await page.keyboard.type("x");
  expect([await inTerminal(page), await keys()]).toEqual([false, before]);
  await page.keyboard.down("Enter");
  await says("written");
  await expect.poll(() => inTerminal(page)).toBe(true);
  // Enter is held down still: what it repeats is not for the terminal, where it would send a line or take a menu's choice,
  // whatever other key is pressed meanwhile.
  for (let i = 0; i < 3; i++) { await page.keyboard.down("Enter"); await page.keyboard.press("Shift"); }
  await page.waitForTimeout(100);
  expect(await keys()).toBe(before);
  await page.keyboard.up("Enter");
  await page.keyboard.type("k");
  await expect.poll(async () => [await lastKeyTo(page), await keys()]).toEqual([2, before + 1]);
  await page.keyboard.press("Enter");
  await expect.poll(keys).toBe(before + 2);
  // Another question, while the pane beside is in front: the first answer to it is refused.
  await click("claude-r");
  await asks("codex-r", "wait-B", { ...asked, id: "ask-you-8", question: "Which notes should I build?" });
  await expect.poll(() => card(page).locator(".ask-question").allTextContents()).toEqual(["Which notes should I build?"]);
  await resized();
  await answer("The long ones", "answer_ask");
  await page.keyboard.up("Enter");
  // What is said of it is longer than its line.
  await page.evaluate("window.__state.answerError = 'there is no way to the terminal of this conversation now'");
  await returns("answer_ask");
  await expect.poll(() => card(page).locator(".ask-status").textContent()).toContain("no way to the terminal");
  expect([await box().inputValue(), await box().isEnabled(), await resized(), await notices(page)]).toEqual(["The long ones", true, [], []]);
  await shot(page, "ask-in-splits-refused");
  // Sent again, and refused again with its tab behind another one: told where errors are, and its text is there still.
  await answer("", "answer_ask");
  await page.keyboard.up("Enter");
  await tab(page, "Changelog").click();
  await frontIs(page, "Changelog");
  await returns("answer_ask");
  await expect.poll(() => notices(page)).toEqual([expect.stringMatching(/^Your answer “The long ones” to “codex-r” was not sent \(there is no way/)]);
  await tab(page, "Review release PR").click();
  await frontIs(page, "Review release PR");
  expect([await box().inputValue(), await resized()]).toEqual(["The long ones", []]);
  // Once more, and the person goes on in the pane beside while it is on its way.
  await page.evaluate("window.__state.answerError = null");
  await answer("");
  await page.keyboard.up("Enter");
  await click("claude-r");
  await says("written");
  await returns();
  await expect.poll(() => card(page).locator(".ask-status").textContent()).toBe("Submitted. Waiting for confirmation.");
  await page.keyboard.type("k");
  await expect.poll(() => lastKeyTo(page)).toBe(1);
  expect((await answerCalls(page)).map(({ name, askId, text }) => [name, askId, text])).toEqual([["codex-r", "ask-you-7", "The beta"], ...Array(3).fill(["codex-r", "ask-you-8", "The long ones"])]);
  expect(await resized()).toEqual([]);
});

/** What takes the next key for its answer, and another conversation that took the name. */
const inTheWay = {
  "an approval": { status: "needs_approval", wait_kind: "approval", wait_id: "wait-P", waiting_for: "Bash：git push" },
  "a menu": { status: "needs_reply", wait_kind: "question_tool", wait_id: "wait-M" },
  "a menu only its transcript tells of": { status: "running", wait_id: null, wait_kind: "question_tool", pending_questions: ["Which one?"], pending_question_ids: ["call-1:0"] },
  "another conversation": { status: "running", wait_id: null, wait_kind: "none", session_id: "session-new", ask: null },
};
for (const [what, over] of Object.entries(inTheWay)) scene(`after a typed answer no key goes by itself to ${what} that is there by the time the answer has gone in, whether the list has heard of it or not`, async (open) => {
  const { page, click, becomes, asks, works, answer, returns, says, askedAfter, looks, keys } = await typedChats(open);
  let n = 20;
  for (const when of ["before the call returns", "while the answer is queued", "unheard of"]) {
    await becomes("codex-r", { session_id: "session-A", pending_questions: [], pending_question_ids: [] });
    await asks("codex-r", `wait-${++n}`, { ...asked, id: `ask-you-${n}` });
    await answer("The beta");
    await page.keyboard.up("Enter");
    const [before, looked] = [await keys(), await looks()];
    if (when.startsWith("before")) await becomes("codex-r", over);
    const told = await askedAfter();
    await returns();
    await expect.poll(askedAfter, when).toBeGreaterThan(told);
    if (when.startsWith("while")) await becomes("codex-r", over);
    // The next list that is asked for has it, numbered past the ones that came by themselves.
    if (when.startsWith("unheard")) await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "codex-r" ? { ...a, ...${JSON.stringify(over)} } : a); window.__state.listedAt = Date.now() + 1`);
    await says("written");
    await expect.poll(looks, when).toBe(looked + 1);
    await page.waitForTimeout(100);
    for (const key of ["Enter", "1", "y", "n"]) await page.keyboard.press(key);
    await page.waitForTimeout(100);
    expect([await keys(), await inTerminal(page)], when).toEqual([before, false]);
    await works("codex-r");
  }
  // A click puts it there.
  await click("codex-r");
  await page.keyboard.type("k");
  await expect.poll(() => lastKeyTo(page)).toBe(2);
});

scene("the drawer over a question in the tab under it hides its card, and resizes no terminal as it opens or closes", async (open) => {
  const sample = guardedState({ status: "running", wait_kind: "none", wait_id: null, last_message: null });
  const page = await open({ ...sample, hideRead: true });
  await frontIs(page, "Release plan");
  await emitAgents(page, `(a) => a.name === "claude-r" ? { ...a, status: "needs_reply", wait_kind: "turn_done", turn_done: true, wait_id: "wait-C", session_id: "session-C", pane_id: "%1", ask: ${JSON.stringify(asked)} } : a`);
  await expect.poll(() => card(page).count()).toBe(1);
  await page.waitForTimeout(400);
  const resizes = () => page.evaluate("(window.__calls.pty_resize ?? []).filter((r) => r.id === 1).length");
  const before = await resizes();
  await chip(page, "Review release PR").click();
  await inDrawer(page, "Review release PR");
  await expect.poll(() => card(page).count()).toBe(0);
  await page.locator(".agent-drawer-close").click();
  await expect.poll(() => card(page).count()).toBe(1);
  await page.waitForTimeout(400);
  expect(await resizes()).toBe(before);
});

// With read questions hidden, a question leaves the list once the person opens its conversation while it waits, or another
// one after having it in front of them, and by nothing else: being in front does not count by itself.
/** A team that asks nothing, its lead's tab in front. */
const quietTeam = () => ({ ...state(), agents: agents().map((a) => a.name === "codex-r" ? { ...a, status: "running" } : a), hideRead: true });
/** The same, with a teammate in the drawer over the lead. */
const teammateOpen = async (open) => {
  const page = await open(quietTeam());
  await chip(page, "Review release PR").click();
  await inDrawer(page, "Review release PR");
  return page;
};
/** The one question, `title`'s, stays in the list and on the badge for longer than it takes to count as in front
 *  (store.ts VIEW_SETTLE_MS), with no pointer that would keep its row there. */
const staysListed = async (page, title) => {
  await away(page);
  await page.waitForTimeout(2000);
  expect([await listed(page), await badge(page)]).toEqual([[title], 1]);
};
scene("a drawer that opens leaves the keyboard in a field that the person went to meanwhile, and else takes it", async (open) => {
  const page = await open(quietTeam());
  const keyboard = () => page.evaluate(`document.activeElement?.closest(".agent-drawer") ? "drawer" : document.activeElement?.tagName`);
  await chip(page, "Review release PR").waitFor();
  const search = page.getByPlaceholder("Search conversations");
  // In the frame between the drawer and its terminal's turn.
  await search.evaluate(async (field) => {
    document.querySelector(".team-chip").click();
    for (let i = 0; i < 1000 && document.querySelector(".agent-drawer").hidden; i++) await null;
    field.focus();
  });
  await expect.poll(() => drawerShows(page)).not.toBe(null);
  await page.waitForTimeout(300);
  expect(await keyboard()).toBe("INPUT");
  await page.locator(".agent-drawer-close").click();
  await search.focus();
  await chip(page, "Review release PR").click();
  await expect.poll(keyboard).toBe("drawer");
});

const asks = async (page, name, title) => {
  await emitAgents(page, `(a) => a.name === "${name}" ? { ...a, status: "needs_reply", status_since: 2, wait_kind: "turn_question", wait_id: "wait-Q", session_id: "session-Q", last_message: "Which branch?" } : a`);
  await staysListed(page, title);
};
/** The setting as it is for someone who never touched it. */
const untouched = (over) => ({ ...quietTeam(), hideRead: undefined, ...over });
/** To another task by its row in the projects; then Waiting for you again, whose rows the scenes check. */
const otherTask = async (page) => {
  await openProjects(page);
  await taskEl(page, "t-solo").locator(".row-task").click();
  await openBell(page);
};
/** Opened: off the badge at once, and off the list once the pointer has left it. */
const leavesOnceAway = async (page) => {
  await expect.poll(() => badge(page)).toBe(0);
  await away(page);
  await expect.poll(() => listed(page)).toEqual([]);
};

scene("with read questions hidden, a question that comes while the Progress page covers its tab stays listed, after a restart too, until it is opened", async (open) => {
  const page = await open(quietTeam());
  await frontIs(page, "Release plan");
  await page.locator(".tool-rail").getByRole("button", { name: "Progress" }).click();
  expect(await page.evaluate("!!document.elementFromPoint(700, 400).closest('.progress-page')")).toBe(true);
  await asks(page, "claude-r", "Release plan");
  // The next start, with its tab in front and nothing over it.
  await open(await page.evaluate("window.__state"), page);
  await frontIs(page, "Release plan");
  await staysListed(page, "Release plan");
  await waitRow(page, "Release plan").locator(".wait-task").click();
  await leavesOnceAway(page);
  await open(await page.evaluate("window.__state"), page);
  await frontIs(page, "Release plan");
  await page.waitForTimeout(300);
  expect([await waitRows(page), await badge(page)]).toEqual([[], 0]);
});

for (const [how, go] of Object.entries({ "from a teammate's chip": (page) => chip(page, "Review release PR").click(),
  "its tab": (page) => tab(page, "Smoke tests").click(), "in another task": otherTask }))
  scene(`by default, a question that came while the person was in its conversation leaves the list and the badge as they open another one, ${how}`, async (open) => {
    const page = await open(untouched({ layouts: { "t-release": tabsLayout(["claude-r", "qwen-r"]) } }));
    await frontIs(page, "Release plan");
    await asks(page, "claude-r", "Release plan");
    await go(page);
    await leavesOnceAway(page);
  });

const farMac = { name: "Far Mac", relay: "https://relay.example", host: "1".repeat(32), credential: { id: "2".repeat(32), key: "3".repeat(64) } };
for (const [where, { hide, show, go = otherTask }] of Object.entries({
  "under the Progress page": { hide: (page) => page.locator(".tool-rail").getByRole("button", { name: "Progress" }).click() },
  "under the Setup Checklist": {
    hide: (page) => menuItem(page, "setup-check"),
    show: (page) => page.locator(".setup-overlay").getByRole("button", { name: "Close", exact: true }).click(),
  },
  "under a remote Mac": {
    hide: async (page) => { await page.locator(".remote-button").click(); await page.getByRole("button", { name: "Far Mac" }).first().click(); },
    show: (page) => page.getByRole("button", { name: "Collapse, Use This Mac" }).click(),
  },
  // Back by a click on another conversation's notification.
  "while another app was in front": {
    hide: (page) => page.evaluate("window.dispatchEvent(new Event('blur'))"),
    show: (page) => page.evaluate("window.dispatchEvent(new Event('focus'))"),
    go: (page) => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "claude-s" }))`),
  },
}))
  scene(`by default, a question that came ${where} stays listed when the person goes straight to another conversation; the next one, in front of them, leaves`, async (open) => {
    const page = await open(untouched({ remoteMacs: [farMac] }));
    await frontIs(page, "Release plan");
    await hide(page);
    await asks(page, "claude-r", "Release plan");
    await show?.(page);
    await go(page);
    await frontIs(page, "Login bug");
    await away(page);
    expect([await listed(page), await badge(page)]).toEqual([["Release plan"], 1]);
    await waitRow(page, "Release plan").locator(".wait-task").click();
    await frontIs(page, "Release plan");
    await emitAgents(page, `(a) => a.name === "claude-r" ? { ...a, wait_id: "wait-R" } : a`);
    await staysListed(page, "Release plan");
    await otherTask(page);
    await leavesOnceAway(page);
  });

scene("with read questions hidden, a conversation that was read and collapsed opens from its own row in the sidebar", async (open) => {
  const page = await open({ ...quietTeam(), file: { current: "t-solo", tasks: [release, { ...solo, mode: "simple" }] } });
  await frontIs(page, "Login bug");
  await asks(page, "claude-s", "Login bug");
  await waitRow(page, "Login bug").locator(".wait-task").click();
  await leavesOnceAway(page);
  await tab(page, "Login bug").locator(".dv-default-tab-action").click();
  await page.getByRole("menuitem", { name: /Collapse, Keep Running/ }).click();
  await expect.poll(() => tabTitles(page)).toEqual([]);
  await openProjects(page);
  await taskEl(page, "t-solo").locator(".row-task").click();
  await frontIs(page, "Login bug");
});

for (const [how, press] of Object.entries({ "its row is clicked": ".wait-row .wait-task", "Open as tab is pressed": ".agent-drawer-tab" }))
  scene(`with read questions hidden, a question that comes in the conversation open in the drawer stays listed until ${how}`, async (open) => {
    const page = await teammateOpen(open);
    await asks(page, "codex-r", "Review release PR");
    await page.locator(press).click();
    await leavesOnceAway(page);
  });

scene("with read questions hidden, Answer on the team bar opens the question of a conversation that has a tab", async (open) => {
  const page = await open({ ...quietTeam(), layouts: { "t-release": tabsLayout(["claude-r", "codex-r"]) } });
  await asks(page, "codex-r", "Review release PR");
  await page.locator(".team-ask-answer").click();
  await frontIs(page, "Review release PR");
  await leavesOnceAway(page);
});

scene("opening the lead from the expanded task closes its drawer, clears a read question and resumes an ended lead", async (open) => {
  const page = await teammateOpen(open);
  await asks(page, "claude-r", "Release plan");
  await openProjects(page);
  const task = taskEl(page, "t-release");
  await task.locator(".task-disclosure").click();
  const line = task.locator('.task-agents .row[data-agent="claude-r"]');
  await line.click();
  await expect.poll(() => drawerShows(page)).toBe(null);
  await frontIs(page, "Release plan");
  await openBell(page);
  await leavesOnceAway(page);
  await chip(page, "Review release PR").click();
  await inDrawer(page, "Review release PR");
  await emitAgents(page, `(a) => a.name === "claude-r" ? { ...a, status: "exited", exited: true } : a`);
  await openProjects(page);
  await line.click();
  await expect.poll(() => page.evaluate("(window.__calls.agent_resume ?? []).map((c) => c.name)")).toEqual(["claude-r"]);
});

scene("guarded reply sends the typed answer to the exact live wait once, even while delivery is pending", async (open) => {
  const page = await open(guardedState());
  const row = waitRow(page, "Review release PR");
  await openReply(row);
  await row.getByRole("textbox", { name: "Reply text" }).fill("Cancelled draft");
  await page.evaluate("window.__cancelledReplyForm = document.querySelector('.wait-reply-form')");
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await openReply(row);
  await row.getByRole("textbox", { name: "Reply text" }).fill("Build the stable release.");
  await page.evaluate("window.__cancelledReplyForm.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))");
  expect(await replyCalls(page)).toHaveLength(0);
  await page.evaluate("window.__hold('reply_to_wait'); window.__replyForm = document.querySelector('.wait-reply-form')");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  const [sent] = await replyCalls(page);
  expect(sent).toMatchObject({ name: "codex-r", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Build the stable release." });
  expect(sent.requestId).toEqual(expect.any(String));
  // A second form submission cannot race the first invoke.
  await page.evaluate("window.__replyForm.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))");
  expect(await replyCalls(page)).toHaveLength(1);
  await page.evaluate("window.__unhold('reply_to_wait')");
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/queued|sending/i);
  await shot(page, "guarded-reply-queued");
});

scene("a replacement wait with the same timestamp cannot receive the old draft", async (open) => {
  const page = await open(guardedState());
  const row = waitRow(page, "Review release PR");
  await openReply(row);
  await row.getByRole("textbox", { name: "Reply text" }).fill("Answer for wait A");
  await page.evaluate("window.__oldReplyForm = document.querySelector('.wait-reply-form')");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B", last_message: "A different question?" } : a`);
  // The text stays, for the person to send elsewhere or cancel; it goes to no other wait.
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/moved on\. your draft is kept/i);
  expect(await row.getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("Answer for wait A");
  expect(await row.getByRole("button", { name: "Send", exact: true }).isDisabled()).toBe(true);
  await page.evaluate("window.__oldReplyForm.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))");
  expect(await replyCalls(page)).toHaveLength(0);
  // Another wait in the row counts as the list moving: Cancel takes no press for 0.6 s.
  await settle(page);
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await openReply(row);
  expect(await row.getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("");
  await row.getByRole("textbox", { name: "Reply text" }).fill("Answer for wait B");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ waitId: "wait-B", text: "Answer for wait B" });
});

scene("Reply is limited to identified Claude and Codex turn waits, excluding native tools and old waits", async (open) => {
  for (const overrides of [
    { status: "needs_approval", wait_kind: "approval" },
    { wait_kind: "question_tool", pending_questions: ["Which option?"], pending_question_ids: ["tool-1"] },
    { wait_kind: undefined, wait_id: undefined }, { session_id: null }, { pane_id: undefined },
    { kind: "kimi" }, { exited: true },
  ]) {
    const page = await open(guardedState(overrides));
    await chip(page, "Review release PR").waitFor();
    expect(await opener(page).count()).toBe(0);
  }
  // A question that Yes answers has No…; every other turn, an interrupted one too, has Reply….
  const finished = { wait_kind: "turn_done", last_message: "Built both.", status_since: nowSecs() };
  for (const kind of ["claude", "codex"]) {
    const page = await open(guardedState({ kind, turn_done: true }));
    await expect.poll(() => opener(page).allTextContents(), kind).toEqual(["No…"]);
    for (const over of [{ turn_done: false }, { ...finished, turn_done: true }, { ...finished, turn_done: false }]) {
      await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ...${JSON.stringify(over)} } : a`);
      await expect.poll(() => opener(page).allTextContents(), JSON.stringify([kind, over])).toEqual(["Reply…"]);
    }
  }
});

scene("confirmed cancellation and stale rejection permit retry; unknown stays reserved", async (open) => {
  const page = await open({ ...guardedState(), replyStatus: "cancelled" });
  const row = waitRow(page, "Review release PR");
  const send = async (text) => {
    await openReply(row);
    await row.getByRole("textbox", { name: "Reply text" }).fill(text);
    // What the row said of the last one went with the first letter: Send can have moved for it.
    await settle(page);
    await row.getByRole("button", { name: "Send", exact: true }).click();
  };
  await send("First attempt");
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/cancelled/i);
  await expect.poll(() => opener(row).isDisabled()).toBe(false);
  expect(await notices(page)).toEqual(["Your reply “First attempt” to “codex-r” was cancelled. Open the original conversation to check."]);
  await page.evaluate("window.__state.replyError = 'stale_wait'");
  await send("Explicit retry");
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/waiting turn changed/i);
  const draft = row.getByRole("textbox", { name: "Reply text" });
  expect(await draft.inputValue()).toBe("Explicit retry");
  expect(await draft.isDisabled()).toBe(false);
  await page.evaluate("window.__state.replyError = null; window.__state.replyStatus = 'unknown'");
  // The line that told of it took its room.
  await settle(page);
  await row.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/unconfirmed/i);
  expect(await opener(row).isDisabled()).toBe(true);
  expect(await replyCalls(page)).toHaveLength(3);
});

scene("a cancelled queued reply still warns for its original conversation after the wait changes", async (open) => {
  const page = await open(guardedState());
  const row = waitRow(page, "Review release PR");
  await page.evaluate("window.__hold('wait_reply_status')");
  await openReply(row);
  await row.getByRole("textbox", { name: "Reply text" }).fill("Reply to A");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => page.evaluate("window.__parked('wait_reply_status')")).toBe(1);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a`);
  await page.evaluate("window.__state.replyStatus = 'cancelled'; window.__unhold('wait_reply_status')");
  await expect.poll(() => notices(page)).toEqual(["Your reply “Reply to A” to “codex-r” was cancelled. Open the original conversation to check."]);
  expect(await replyCalls(page)).toHaveLength(1);
  // Not back in a field: B gets a reply of its own.
  expect(await row.locator(".wait-reply-form").count()).toBe(0);
  expect(await opener(row).isDisabled()).toBe(false);
});

scene("a notice that quotes the person's own words outlives the time of an error and four later errors, and goes with its ×", async (open) => {
  const page = await open({ ...guardedState(), replyStatus: "cancelled", clock: Date.now() });
  const row = waitRow(page, "Review release PR");
  await openReply(row);
  await row.getByRole("textbox", { name: "Reply text" }).fill("Build the beta first");
  await row.getByRole("button", { name: "Send", exact: true }).click();
  const kept = "Your reply “Build the beta first” to “codex-r” was cancelled. Open the original conversation to check.";
  await expect.poll(() => notices(page)).toEqual([kept]);
  // No notice goes while the pointer is over the list, which would move into the room it leaves.
  await away(page);
  await page.clock.fastForward(60_000);
  expect(await notices(page)).toEqual([kept]);
  await page.evaluate(`import("/src/store.ts").then((s) => { for (const e of ["one", "two", "three", "four", "five"]) s.reportError(e); })`);
  expect(await notices(page)).toEqual([kept, "two", "three", "four", "five"]);
  await shot(page, "kept-notice");
  await page.clock.fastForward(60_000);
  expect(await notices(page)).toEqual([kept]);
  await page.locator(".sidebar-errors").getByRole("button", { name: "Close", exact: true }).click();
  expect(await notices(page)).toEqual([]);
  expect(await page.locator(".sidebar-errors").isVisible()).toBe(false);
});

scene("an inline reply editor keeps its conversation on screen until cancelled or its wait is replaced", async (open) => {
  const page = await open(guardedState());
  const row = waitRow(page, "Review release PR");
  const names = () => page.evaluate("(window.__calls.on_screen_set ?? []).at(-1)?.names ?? []");
  await expect.poll(names).not.toContain("codex-r");
  await openReply(row);
  await expect.poll(names).toContain("codex-r");
  await row.getByRole("textbox", { name: "Reply text" }).fill("Keep this draft");
  await page.evaluate("document.body.classList.add('side-hidden')");
  await emitAgents(page, "(a) => a");
  expect(await names()).toContain("codex-r");
  await page.evaluate("document.body.classList.remove('side-hidden')");
  expect(await row.getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("Keep this draft");
  // The list has just come back: Cancel takes no press for 0.6 s.
  await settle(page);
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect.poll(names).not.toContain("codex-r");
  await openReply(row);
  await expect.poll(names).toContain("codex-r");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a`);
  await expect.poll(names).not.toContain("codex-r");
});

// Decision queue step 2 (Eddie, 2026-12-16): one tap for "Yes, go ahead" on a question and "Continue" on a finished turn;
// "No" opens the reply field, so a refusal carries a reason.
const quickShown = (page) => page.locator(".wait-reply button:visible", { hasNotText: "Reply…" }).count();

scene("one tap sends Yes to a question, or Continue to a finished turn, at once to the wait the row shows", async (open) => {
  const done = await openFinished(open);
  await settle(done);
  await pressQuiet(waitRow(done, "Review release PR"), "Continue");
  await expect.poll(() => replyCalls(done)).toHaveLength(1);
  expect((await replyCalls(done))[0]).toMatchObject({ name: "codex-r", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Continue" });
  expect(await done.locator(".wait-reply button:visible").allTextContents()).toEqual(["Continue", "Reply…", "Continue", "Reply…"]);

  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(2);
  await settle(page);
  await shot(page, "one-tap-row");
  await row.getByRole("button", { name: "Yes, go ahead", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ name: "codex-r", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Yes, go ahead" });
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/queued|sending/i);
  // Taken: the answers wait for the outcome, so a second tap cannot answer the same wait twice.
  expect(await opener(row).isDisabled()).toBe(true);
  await row.getByRole("button", { name: "Yes, go ahead", exact: true }).click({ force: true });
  expect(await replyCalls(page)).toHaveLength(1);
});

scene("a tap whose wait changed only by its id sends nothing, and the row says so", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(2);
  await settle(page);
  // The backend already has the next wait (same session, pane, timestamp and text); the window has not heard yet.
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a)`);
  await row.getByRole("button", { name: "Yes, go ahead", exact: true }).click();
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/changed/i);
  expect(await page.evaluate("Object.keys(window.__state.replies ?? {})")).toEqual([]);
  // Once the window hears of wait B, its buttons answer B, and the row still says the earlier tap was not sent.
  await emitAgents(page, "(a) => a");
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/nothing was sent/i);
  await settle(page);
  await row.getByRole("button", { name: "Yes, go ahead", exact: true }).click();
  await expect.poll(() => page.evaluate("Object.keys(window.__state.replies ?? {})")).toEqual(["wait-B"]);
  expect((await replyCalls(page)).map((c) => c.waitId)).toEqual(["wait-A", "wait-B"]);
});

scene("a new wait that replaces the old one between pressing and releasing a button gets nothing", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(2);
  await settle(page);
  for (const label of ["Yes, go ahead", "No…"]) {
    const box = await row.getByRole("button", { name: label, exact: true }).boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    const next = label === "No…" ? "wait-C" : "wait-B";
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "${next}", last_message: "Question ${next}?" } : a`);
    await expect.poll(() => row.textContent()).toContain(`Question ${next}?`);
    // The same button, now drawn for the new wait, is released: the click lands on it.
    await page.mouse.up();
    await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/wait changed\. nothing was sent/i);
    expect(await row.locator(".wait-reply-form").count()).toBe(0);
  }
  expect(await replyCalls(page)).toHaveLength(0);
  // A press and release on the same wait answers it.
  await settle(page);
  await row.getByRole("button", { name: "Yes, go ahead", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ waitId: "wait-C", text: "Yes, go ahead" });
});

scene("Stop or «No» typed over the No start is still no reason", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  await expect.poll(() => quickShown(page)).toBe(2);
  await settle(page);
  await row.getByRole("button", { name: "No…", exact: true }).click();
  const box = row.getByRole("textbox", { name: "Reply text" });
  const send = row.getByRole("button", { name: "Send", exact: true });
  for (const bare of ["Stop", "«No»", "no!"]) {
    await box.fill("");
    await box.pressSequentially(bare);
    expect(await send.isDisabled()).toBe(true);
  }
  await box.pressSequentially(" the notes are wrong");
  expect(await send.isDisabled()).toBe(false);
  await settle(page);
  await send.click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ waitId: "wait-A", text: "no! the notes are wrong" });
});

scene("No opens the reply field with its start filled in, and sends only with a reason", async (open) => {
  const page = await open(guardedState({ turn_done: true }));
  const row = waitRow(page, "Review release PR");
  const box = row.getByRole("textbox", { name: "Reply text" });
  const send = row.getByRole("button", { name: "Send", exact: true });
  for (const round of ["cancelled", "sent"]) {
    await openReply(row);
    expect(await box.inputValue(), round).toBe("No, ");
    expect(await quickShown(page), round).toBe(0);
    expect(await send.isDisabled(), round).toBe(true);
    expect(await replyCalls(page), round).toHaveLength(0);
    if (round === "cancelled") await row.getByRole("button", { name: "Cancel", exact: true }).click();
  }
  await box.pressSequentially("the release notes are wrong");
  await shot(page, "one-tap-no-reason");
  await send.click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ waitId: "wait-A", text: "No, the release notes are wrong" });
});

scene("no one-tap answers for Antigravity, approvals, question tools, interrupted turns, shifu ask --you questions or waits without an id", async (open) => {
  for (const overrides of [
    { kind: "antigravity", turn_done: true },
    { status: "needs_approval", wait_kind: "approval", turn_done: true },
    { wait_kind: "question_tool", pending_questions: ["Which option?"], pending_question_ids: ["tool-1"], turn_done: true },
    { turn_done: false },
    { wait_kind: undefined, wait_id: undefined, turn_done: true },
    { turn_done: true, ask: { id: "ask-1", question: "Merge it?", options: ["Yes", "No"] } },
  ]) {
    const page = await open(guardedState(overrides));
    await chip(page, "Review release PR").waitFor();
    expect(await quickShown(page)).toBe(0);
    await page.close();
  }
  // Esc on a finished turn keeps its wait id but leaves the turn unfinished: the buttons go at once.
  const page = await open(guardedState({ turn_done: true }));
  await expect.poll(() => quickShown(page)).toBe(2);
  await settle(page);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, turn_done: false } : a`);
  await expect.poll(() => quickShown(page)).toBe(0);
  expect(await replyCalls(page)).toHaveLength(0);
});

// Decision queue step 4 (Eddie, 2026-12-16): a turn that ended on a `shifu ask --you` question shows it with one button
// per option, a free-text answer and Open, on its Waiting row and above the Answer drawer.
const answers = (page) => page.evaluate("Object.keys(window.__state.answers ?? {})");

scene("a shifu ask --you question is answered in one tap from its Waiting row", async (open) => {
  const page = await open(askState());
  const row = waitRow(page, "Review release PR");
  const panel = row.locator(".ask-reply");
  await expect.poll(() => panel.isVisible()).toBe(true);
  await settle(page);
  // The row's line is the question; the plain Reply and the step-2 answers give way to its own buttons.
  expect(await row.locator(".wait-what").textContent()).toBe("Which release should I build?");
  expect(await row.locator(".wait-reply").isVisible()).toBe(false);
  expect(await panel.locator(".ask-option").allTextContents()).toEqual(asked.options);
  // A long label is cut on screen, whole in its tooltip.
  const long = panel.locator(".ask-option").nth(2);
  expect(await long.getAttribute("title")).toBe(asked.options[2]);
  expect(await long.evaluate((b) => b.scrollWidth > b.clientWidth)).toBe(true);
  expect(await panel.getByRole("textbox", { name: "Other answer" }).isVisible()).toBe(true);
  expect(await panel.getByRole("button", { name: "Open", exact: true }).isVisible()).toBe(true);
  await shot(page, "ask-row");
  await panel.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  expect((await answerCalls(page))[0]).toEqual({ name: "codex-r", askId: "ask-you-7", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Stable" });
  await expect.poll(() => row.locator(".ask-status").textContent()).toMatch(/answer queued/i);
  // Taken: a second tap sends nothing more; nothing went the plain reply way.
  await panel.getByRole("button", { name: "Beta", exact: true }).click({ force: true });
  expect(await answerCalls(page)).toHaveLength(1);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a shifu ask --you question is answered in free text above the Answer drawer", async (open) => {
  const page = await open(askState({ waiting_for: "Which release should I build?" }));
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  await expect.poll(() => top.isVisible()).toBe(true);
  expect(await top.locator(".ask-question").textContent()).toBe("Which release should I build?");
  expect(await top.locator(".ask-option").count()).toBe(3);
  await shot(page, "ask-drawer");
  const other = top.getByRole("textbox", { name: "Other answer" });
  await other.fill("Neither yet: wait for the fix in #12");
  await other.press("Enter");
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  expect((await answerCalls(page))[0]).toMatchObject({ askId: "ask-you-7", waitId: "wait-A", text: "Neither yet: wait for the fix in #12" });
  await expect.poll(() => top.locator(".ask-status").textContent()).toMatch(/answer queued/i);
  // Open, from the drawer, gives the keyboard to its terminal.
  await top.getByRole("button", { name: "Open", exact: true }).click();
  expect(await drawerShows(page)).toBe("Review release PR");
});

scene("a stale or already answered question sends nothing, says so, and stays on the list", async (open) => {
  const page = await open(askState());
  const row = waitRow(page, "Review release PR");
  const panel = row.locator(".ask-reply");
  await expect.poll(() => panel.isVisible()).toBe(true);
  await settle(page);
  // The backend already has the next wait; the window has not heard yet.
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "codex-r" ? { ...a, wait_id: "wait-B" } : a)`);
  await panel.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => row.locator(".ask-status").textContent()).toMatch(/wait changed\. nothing was sent/i);
  expect(await answers(page)).toEqual([]);
  // Once the window hears of wait B the row is still listed, still says the tap was not sent, and answers B.
  await emitAgents(page, "(a) => a");
  await expect.poll(() => row.locator(".ask-status").textContent()).toMatch(/nothing was sent/i);
  expect((await waitRows(page)).map(([title]) => title)).toContain("Review release PR");
  // A press whose question a newer one replaced before its release gets nothing either.
  const box = await panel.getByRole("button", { name: "Beta", exact: true }).boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-C", ask: { ...a.ask, id: "ask-you-8" } } : a`);
  await page.waitForTimeout(300);
  await page.mouse.up();
  await expect.poll(() => row.locator(".ask-status").textContent()).toMatch(/wait changed\. nothing was sent/i);
  expect(await answers(page)).toEqual([]);
  // Answered meanwhile somewhere else (shifu reply, or the drawer): nothing sent, said, and the row stays.
  await page.evaluate(`window.__state.answers = { "ask-you-8": { text: "from the terminal" } }`);
  await settle(page);
  await panel.getByRole("button", { name: "Beta", exact: true }).click();
  await expect.poll(() => row.locator(".ask-status").textContent()).toMatch(/already answered\. nothing was sent/i);
  expect(await page.evaluate(`window.__state.answers["ask-you-8"].text`)).toBe("from the terminal");
  expect((await waitRows(page)).map(([title]) => title)).toContain("Review release PR");
  await shot(page, "ask-stale");
});

scene("a question from a kind Shifu cannot answer shows the question and Open only", async (open) => {
  const page = await open(askState({ kind: "kimi" }));
  const row = waitRow(page, "Review release PR");
  const panel = row.locator(".ask-reply");
  await expect.poll(() => panel.isVisible()).toBe(true);
  await settle(page);
  expect(await panel.locator(".ask-option:visible").count()).toBe(0);
  expect(await panel.getByRole("textbox", { name: "Other answer" }).isVisible()).toBe(false);
  await panel.getByRole("button", { name: "Open", exact: true }).click();
  await inDrawer(page, "Review release PR");
  expect(await answerCalls(page)).toHaveLength(0);
});

// Answers by button count for the Answer drawer as an answer typed in its terminal (#393): once the conversation goes
// to work on one, the drawer closes by itself; a report delivered meanwhile does not wipe a draft in Other.
const working = `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), wait_id: undefined, ask: null, turn_done: false } : a`;

scene("an ask's option or Other above the drawer answers it: the drawer closes once it goes to work (#393)", async (open) => {
  for (const how of ["option", "other"]) {
    const page = await open(askState({ waiting_for: "Which release should I build?" }));
    await page.locator(".team-ask-answer").click();
    await inDrawer(page, "Review release PR");
    const top = page.locator(".agent-drawer-top .ask-reply");
    await expect.poll(() => top.isVisible()).toBe(true);
    await settle(page);
    if (how === "option") await top.getByRole("button", { name: "Stable", exact: true }).click();
    else {
      const other = top.getByRole("textbox", { name: "Other answer" });
      await other.fill("Neither yet");
      await other.press("Enter");
    }
    await expect.poll(() => answerCalls(page)).toHaveLength(1);
    await emitAgents(page, working);
    await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
    await page.close();
  }
});

scene("Yes on the same wait in Waiting for you answers the drawer's question: it closes once it goes to work (#393)", async (open) => {
  // Open in the drawer and in the list at once: with read questions shown.
  const page = await open({ ...guardedState({ turn_done: true, wait_kind: "turn_done" }), hideRead: false });
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const row = waitRow(page, "Review release PR");
  await settle(page);
  await row.getByRole("button", { name: "Yes, go ahead", exact: true }).click();
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect(await drawerShows(page)).toBe("Review release PR");
  await emitAgents(page, working);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
});

scene("a report delivered while someone types in Other above the drawer keeps the drawer, the draft and the keyboard (#393)", async (open) => {
  const page = await open(askState({ waiting_for: "Which release should I build?" }));
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  const other = top.getByRole("textbox", { name: "Other answer" });
  await other.click();
  await page.keyboard.type("Neither yet: wait");
  // The terminal's input box is empty, so the inbox delivers a report: it goes to work, with no question.
  await emitAgents(page, working);
  await page.waitForTimeout(3000);
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await other.inputValue()).toBe("Neither yet: wait");
  expect(await page.evaluate("document.activeElement?.getAttribute('aria-label')")).toBe("Other answer");
  await page.keyboard.type(" for the fix");
  expect(await other.inputValue()).toBe("Neither yet: wait for the fix");
  expect(await top.getByRole("button", { name: "Send", exact: true }).isDisabled()).toBe(true);
  expect(await top.locator(".ask-status").textContent()).toMatch(/draft is kept/i);
  // It is not sent to a wait that is gone.
  await other.press("Enter");
  await page.waitForTimeout(300);
  expect(await answerCalls(page)).toHaveLength(0);
});

for (const how of ["Other", "an option"]) scene(`an answer by ${how} that did not go in does not close the drawer on what is typed next in its terminal, whether the list or the poll says so first (#393)`, async (open) => {
  for (const listFirst of [true, false]) {
    const label = listFirst ? "list first" : "poll first";
    const page = await open(askState({ waiting_for: "Which release should I build?" }));
    await page.locator(".team-ask-answer").click();
    await inDrawer(page, "Review release PR");
    const top = page.locator(".agent-drawer-top .ask-reply");
    const other = top.getByRole("textbox", { name: "Other answer" });
    await settle(page);
    await page.evaluate(`window.__hold("ask_answer_status")`);
    if (how === "Other") { await other.fill("Neither yet"); await other.press("Enter"); }
    else await top.getByRole("button", { name: "Stable", exact: true }).click();
    await expect.poll(() => page.evaluate(`window.__parked("ask_answer_status")`)).toBe(1);
    const question = (on) => emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ask: ${on ? JSON.stringify(asked) : null} } : a`);
    const cancelled = async () => {
      await page.evaluate(`window.__state.answerStatus = "cancelled"; window.__unhold("ask_answer_status")`);
      if (how === "Other") await expect.poll(() => notices(page), label).toEqual(["Your answer “Neither yet” to “codex-r” did not go in. Open the conversation to check."]);
      else await page.waitForTimeout(100);
    };
    await question(false);
    if (!listFirst) await cancelled();
    await question(true);
    await expect.poll(() => other.isDisabled(), label).toBe(false);
    // Not in Other…, whose text keeps the drawer by itself.
    await page.locator(".agent-drawer-body").click();
    await typeInDrawer(page, "Wait");
    // It goes to work on something else: a report, or a message in its terminal.
    await emitAgents(page, working);
    await page.waitForTimeout(2000);
    if (listFirst) await cancelled();
    expect(await drawerShows(page), label).toBe("Review release PR");
    await page.keyboard.type("k");
    await expect.poll(() => lastKeyTo(page), label).toBe(2);
    expect(await answerCalls(page), label).toHaveLength(1);
  }
});

scene("an unsent Other draft does not follow the drawer to another conversation (#393)", async (open) => {
  const sample = askState({ waiting_for: "Which release should I build?" });
  // A third member with nothing asked, to open in the drawer next.
  sample.agents.push(agentView("qwen-r", "Smoke tests", "idle", "qwen"));
  sample.file.tasks = [{ ...release, agents: ["claude-r", "codex-r", "qwen-r"] }];
  const page = await open(sample);
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  const other = top.getByRole("textbox", { name: "Other answer" });
  await other.click();
  await page.keyboard.type("Half an answer");
  await emitAgents(page, working);
  await page.waitForTimeout(500);
  expect(await other.inputValue()).toBe("Half an answer");
  await chip(page, "Smoke tests").click();
  await inDrawer(page, "Smoke tests");
  await page.waitForTimeout(300);
  expect(await top.isVisible()).toBe(false);
  // The field (hidden now, so found by its tag) holds nothing of the other conversation's draft: a notice has it.
  expect(await top.locator("input").inputValue()).toBe("");
  expect(await notices(page)).toEqual(["Your draft “Half an answer” for “codex-r” was not sent."]);
});

scene("the Answer drawer does not close by itself over text left in Other when an option was chosen: it stays with the draft, and closes once that is emptied", async (open) => {
  const page = await open(askState({ waiting_for: "Which release should I build?" }));
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  const other = top.getByRole("textbox", { name: "Other answer" });
  await settle(page);
  await other.fill("Wait for the fix in #12");
  await top.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  await emitAgents(page, working);
  // Well past the moment it closes after an answer (drawer.ts ANSWERED_CLOSE_MS).
  await page.waitForTimeout(2500);
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await other.inputValue()).toBe("Wait for the fix in #12");
  expect(await top.locator(".ask-status").textContent()).toBe("The conversation moved on. Your draft is kept and will not be sent.");
  // Emptied, and typed in again before it closes: it stays.
  await other.fill("");
  await page.waitForTimeout(500);
  await other.fill("After #12");
  await page.waitForTimeout(1800);
  expect(await drawerShows(page)).toBe("Review release PR");
  // Left empty, it closes as usual. Nothing is said of text the person cleared.
  await other.fill("");
  await expect.poll(() => drawerShows(page), { timeout: 5000 }).toBe(null);
  expect(await notices(page)).toEqual([]);
  expect((await answerCalls(page)).map(({ text }) => text)).toEqual(["Stable"]);
});

scene("pending sign-offs stay hidden until enabled in Appearance without hiding replies or approvals", async (open) => {
  const sample = twoFinished({ turn_done: false, status: "needs_approval", wait_kind: "approval", lower: { turn_done: false, wait_kind: "turn_question" } });
  sample.freshProfile = true;
  sample.signoffs = [{ task_id: "t-solo", task: "Fix the login bug", at: nowSecs() - 7200, by: "claude-s", checked: "Logged in" }];
  const page = await open(sample);
  const rows = page.locator(".signoff-row");
  const changed = () => page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await page.setViewportSize({ width: 720, height: 480 }); // The smallest desktop window.
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "appearance"))`);
  const toggle = page.getByRole("checkbox", { name: "Show sign-offs in the sidebar" });
  expect(await toggle.isChecked()).toBe(false);
  const pop = page.locator(".theme-pop");
  expect(await pop.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight)).toBe(true);
  await pop.locator(".pop-foot button").scrollIntoViewIfNeeded();
  expect(await pop.locator(".pop-foot button").evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight)).toBe(true);
  await changed();
  expect(await page.evaluate("window.__calls.signoffs_awaiting ?? []")).toHaveLength(0);
  expect(await rows.count()).toBe(0);
  await toggle.check();
  await expect.poll(() => rows.count()).toBe(1);
  await toggle.uncheck();
  await changed();
  await expect.poll(() => rows.count()).toBe(0);
  expect(await page.evaluate("window.__calls.signoffs_awaiting")).toHaveLength(1);
  expect(await listed(page)).toEqual(["Review release PR", "Login bug"]);
  await badgeMatches(page);
});

// #457: a one-tap answer goes only to the conversation and the wait that were under the pointer when the press began.
scene("a row that slides under the pointer gets nothing from a press aimed at the row before it (#457)", async (open) => {
  // The regression hunt's scene: the upper row leaves the list, the lower one slides into its place, and a click at the
  // same point went to the lower one, in another task.
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  const [x, y] = centre(await waitRow(page, "Review release PR").getByRole("button", { name: "Yes, go ahead", exact: true }).boundingBox());
  await emitAgents(page, leaves("codex-r"));
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  const lower = waitRow(page, "Login bug");
  await page.mouse.click(x, y);
  await expect.poll(() => lower.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);

  // Pressed on the upper row, which leaves before the release: with the pointer over the list nothing slides, and the
  // press is that row's alone. A browser that sends the click to another row's button still sends nothing.
  await away(page);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "needs_reply", status_since: 10, wait_id: "wait-A2", turn_done: true } : a`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  await page.mouse.move(x, y);
  await page.mouse.down();
  const place = await lower.boundingBox();
  await emitAgents(page, leaves("codex-r"));
  await page.waitForTimeout(300);
  expect(await lower.boundingBox()).toEqual(place);
  await lower.locator(".wait-reply-status").evaluate((s) => { s.textContent = ""; });
  await lower.getByRole("button", { name: "Yes, go ahead", exact: true }).evaluate((b) => b.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 })));
  await expect.poll(() => lower.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  await page.mouse.up();
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  expect((await replyCalls(page)).filter((c) => c.waitId !== "wait-A2")).toEqual([]);

  // Once the pointer has left, the lower row takes the free place; a press there, after a moment, answers that row.
  await away(page);
  await expect.poll(async () => (await lower.boundingBox()).y).toBeLessThan(place.y);
  await settle(page);
  await page.evaluate("window.__calls.reply_to_wait = []");
  await page.mouse.click(x, y);
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ name: "claude-s", waitId: "wait-S", text: "Yes, go ahead" });
});

/** A teammate that asks in the text of its turn, in a question tool's picker, or for an approval, with nobody else asking. */
const drawerAsks = (asks) => {
  const asking = state();
  asking.agents = asking.agents.map((a) => a.name === "codex-r" ? { ...a, mark: "new", wait_id: "w-1", ...(asks === "an approval"
    ? { status: "needs_approval", wait_kind: "approval", approval: "Bash: ls" }
    : asks === "a picker" ? { status: "needs_reply", wait_kind: "question_tool", waiting_for: null, last_message: "Which branch?" }
    : { status: "needs_reply", wait_kind: "turn_done", turn_done: true, waiting_for: null, last_message: "Shall I merge?" }) }
    : a.name === "kimi-r" ? { ...a, mark: "parked" } : a);
  return asking;
};
/** A click that the program in the drawer takes (tmux turns mouse reports on). */
const clickInDrawer = async (page) => {
  const writes = () => page.evaluate("(window.__calls.pty_write ?? []).filter((w) => w.id === 2).map((w) => w.data).join('')");
  await page.evaluate(`import("/tests/pty-output.mjs").then((output) => { void output.send(2, "\\x1b[?1000h\\x1b[?1006h"); })`);
  await page.waitForTimeout(100);
  await page.locator(".agent-drawer .xterm-screen").click({ position: { x: 40, y: 40 } });
  await expect.poll(writes).toMatch(/\x1b\[<0;/);
};
const openDrawer = async (page) => {
  await chip(page, "Smoke tests").waitFor();
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
};

scene("a question tool's picker answered with a number or Space closes the Answer drawer; arrows and an erased draft, even with a number in it, do not (#457)", async (open) => {
  for (const step of ["1", " ", "arrows", "draft", "numbered draft"]) {
    const asking = state();
    // Claude's AskUserQuestion (or Codex's question tool): a picker, answered with an option's number or Space.
    asking.agents = asking.agents.map((a) => a.name === "codex-r" ? { ...a, status: "needs_reply", mark: "new", wait_id: "q-1", wait_kind: "question_tool", waiting_for: null, last_message: "Which branch?" }
      : a.name === "kimi-r" ? { ...a, mark: "parked" } : a);
    const page = await open(asking);
    await chip(page, "Smoke tests").waitFor();
    await page.locator(".team-ask-answer").click();
    await inDrawer(page, "Review release PR");
    if (step === "arrows") {
      await expect.poll(() => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')"), { timeout: 5000 }).toBe(true);
      const writes = () => page.evaluate("(window.__calls.pty_write ?? []).filter((w) => w.id === 2).map((w) => w.data).join('')");
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("ArrowUp");
      await expect.poll(writes).toMatch(/\x1b(\[|O)B.*\x1b(\[|O)A/s);
    } else if (step === "draft") {
      await typeInDrawer(page, "main");
      for (let i = 0; i < 4; i++) await page.keyboard.press("Backspace");
    } else if (step === "numbered draft") {
      // Typed into the picker's free-text field: its space and number are text, not a choice.
      await typeInDrawer(page, "release 2");
      for (let i = 0; i < 9; i++) await page.keyboard.press("Backspace");
    } else {
      await typeInDrawer(page, step);
    }
    await page.waitForTimeout(200);
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "running", status_since: Math.floor(Date.now() / 1000), wait_id: undefined, wait_kind: "none", last_message: null } : a`);
    if (step === "1" || step === " ") {
      await expect.poll(() => drawerShows(page), { timeout: 8000, message: JSON.stringify(step) }).toBe(null);
    } else {
      await page.waitForTimeout(3000);
      expect(await drawerShows(page), step).toBe("Review release PR");
    }
    await page.close();
  }
});

// What answers it, and what is typed next: before the conversation is seen to go back to work, or after.
for (const [asks, answer, next, before] of [
  ["a question in text", "Enter", "and then", false], ["a question in text", "Enter", "654", false], ["a question in text", "Enter", "and then", true],
  ["an approval", "Enter", "继续", true], ["an approval", "y", "and then", true], ["an approval", "2", "654", false], ["an approval", "click", "/", true],
  ["a picker", "Enter", "v2", true], ["a picker", "Enter", "654", true], ["a picker", "1", "654", false], ["a picker", "1", "release 2", true],
]) scene(`the Answer drawer stays while “${next}” is typed ${before ? "right" : "some time"} after ${answer} answered ${asks}, and after it is sent (#654)`, async (open) => {
  const page = await open(drawerAsks(asks));
  await openDrawer(page);
  if (asks === "a question in text") await typeInDrawer(page, "yes");
  if (answer === "click") await clickInDrawer(page);
  else await page.keyboard.press(answer);
  await page.waitForTimeout(200);
  if (!before) await emitAgents(page, working);
  // One key at a time, or whole as an input method commits it.
  if (next === "继续") await page.keyboard.insertText(next);
  else await page.keyboard.type(next, { delay: 20 });
  if (before) { await page.waitForTimeout(300); await emitAgents(page, working); }
  // Well past the moment it closes after an answer (drawer.ts ANSWERED_CLOSE_MS).
  await page.waitForTimeout(3000);
  expect(await drawerShows(page)).toBe("Review release PR");
  await page.keyboard.type("k");
  await expect.poll(() => lastKeyTo(page)).toBe(2);
  await page.keyboard.press("Enter");
  await page.waitForTimeout(1500);
  expect(await drawerShows(page)).toBe("Review release PR");
});

for (const keys of [["y"], ["2"], ["Enter"], ["Escape"], ["Tab", "y"], ["ArrowDown", "Enter"]]) scene(`the Answer drawer closes after ${keys.join(", ")} answered an approval (#654)`, async (open) => {
  const page = await open(drawerAsks("an approval"));
  await openDrawer(page);
  for (const key of keys) await page.keyboard.press(key);
  await page.waitForTimeout(200);
  await emitAgents(page, working);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
});

const asksAgain = `(a) => a.name === "codex-r" ? { ...a, status: "needs_approval", wait_kind: "approval", approval: "Bash: pwd", wait_id: "w-2" } : a`;
// A second approval, seen before its key or only after it, with nothing typed before it or a message begun.
for (const [draft, key, seen] of [["", "y", true], ["", "Enter", true], ["and", "y", true], ["and", "Enter", true], ["and", "Enter", false]])
  scene(`the Answer drawer ${draft ? "stays" : "closes"} after ${key} answered a second approval ${draft ? "in the middle of a message" : "too"}${seen ? "" : ", seen only later"} (#654)`, async (open) => {
    const page = await open(drawerAsks("an approval"));
    await openDrawer(page);
    await page.keyboard.press("y");
    await page.waitForTimeout(200);
    await emitAgents(page, working);
    if (draft) await page.keyboard.type(draft, { delay: 20 });
    await page.waitForTimeout(200);
    if (seen) await emitAgents(page, asksAgain);
    await page.waitForTimeout(200);
    await page.keyboard.press(key);
    await page.waitForTimeout(200);
    if (!seen) await emitAgents(page, asksAgain);
    await emitAgents(page, working);
    if (draft) {
      await page.waitForTimeout(3000);
      expect(await drawerShows(page)).toBe("Review release PR");
    } else await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
  });

scene("the Answer drawer opened again for the same conversation closes after its answer too (#654)", async (open) => {
  const page = await open(drawerAsks("an approval"));
  await openDrawer(page);
  await page.keyboard.press("y");
  await page.waitForTimeout(200);
  await emitAgents(page, working);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status: "needs_reply", mark: "new", wait_kind: "question_tool", approval: null, last_message: "Which branch?", wait_id: "w-3" } : a`);
  await openDrawer(page);
  await page.keyboard.press("2");
  await page.waitForTimeout(200);
  await emitAgents(page, working);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
});

scene("the Answer drawer stays while an input method is composing, and closes once that is cancelled (#654)", async (open) => {
  const page = await open(drawerAsks("an approval"));
  await openDrawer(page);
  await page.keyboard.press("Enter");
  await page.waitForTimeout(200);
  await emitAgents(page, working);
  const compose = (type, data) => page.evaluate(([type, data]) => document.activeElement.dispatchEvent(new CompositionEvent(type, { data, bubbles: true })), [type, data]);
  await compose("compositionstart", "");
  await compose("compositionupdate", "ji");
  await page.waitForTimeout(3000);
  expect(await drawerShows(page)).toBe("Review release PR");
  await compose("compositionupdate", "");
  await compose("compositionend", "");
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
});

scene("a question's buttons and Other… are out of use while its answer is on its way, and offered again if it fails", async (open) => {
  const page = await open(askState());
  const panel = waitRow(page, "Review release PR").locator(".ask-reply");
  await expect.poll(() => panel.isVisible()).toBe(true);
  // Focusing the empty Other… field moves nothing: leaving it for Not now must not move Not now from the pointer.
  const notNow = waitRow(page, "Review release PR").getByRole("button", { name: "Not now", exact: true });
  const still = await notNow.boundingBox();
  await panel.getByRole("textbox", { name: "Other answer" }).focus();
  expect(await notNow.boundingBox()).toEqual(still);
  await panel.getByRole("textbox", { name: "Other answer" }).blur();
  await settle(page);
  // Typing moves nothing either: the row keeps its size, so Send pressed right after is not refused.
  const typed = await open(askState());
  const typedRow = waitRow(typed, "Review release PR");
  await expect.poll(() => typedRow.locator(".ask-reply").isVisible()).toBe(true);
  await settle(typed);
  const send = typedRow.getByRole("button", { name: "Send", exact: true });
  const [rowBefore, sendBefore] = [await typedRow.boundingBox(), await send.boundingBox()];
  await typedRow.getByRole("textbox", { name: "Other answer" }).fill("OK");
  expect([await typedRow.boundingBox(), await send.boundingBox()]).toEqual([rowBefore, sendBefore]);
  await typed.waitForTimeout(200);
  await send.click();
  await expect.poll(() => answerCalls(typed)).toHaveLength(1);
  expect((await answerCalls(typed))[0]).toMatchObject({ askId: "ask-you-7", text: "OK" });

  await panel.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => waitRow(page, "Review release PR").locator(".ask-status").textContent()).toMatch(/answer queued/i);
  const looks = () => panel.evaluate((p) => [...p.querySelectorAll(".ask-option, .ask-other input")].map((e) =>
    [e.textContent || e.placeholder, e.disabled, e.classList.contains("ask-chosen"), Number(getComputedStyle(e).opacity) < 0.5]));
  expect(await looks()).toEqual([["Stable", true, true, false], ["Beta", true, false, true], [asked.options[2], true, false, true], ["Other…", true, false, true]]);
  await shot(page, "ask-queued");

  // Another answer already won: nothing is sent, the buttons stay out of use, and this one is not ticked.
  const won = await open({ ...askState(), answers: { "ask-you-7": { text: "Beta" } } });
  const lost = waitRow(won, "Review release PR").locator(".ask-reply");
  await expect.poll(() => lost.isVisible()).toBe(true);
  await settle(won);
  await lost.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => waitRow(won, "Review release PR").locator(".ask-status").textContent()).toMatch(/already answered/i);
  expect(await lost.locator(".ask-chosen").count()).toBe(0);
  expect(await lost.locator(".ask-option").evaluateAll((all) => all.every((b) => b.disabled))).toBe(true);

  const failing = await open({ ...askState(), answerError: "no route to the pane" });
  const again = waitRow(failing, "Review release PR").locator(".ask-reply");
  await expect.poll(() => again.isVisible()).toBe(true);
  await settle(failing);
  await again.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => waitRow(failing, "Review release PR").locator(".ask-status").textContent()).toMatch(/the answer was not sent: no route to the pane/i);
  expect(await again.evaluate((p) => [p.classList.contains("ask-answered"), ...[...p.querySelectorAll(".ask-option, .ask-other input")].map((e) => e.disabled || e.classList.contains("ask-chosen"))]))
    .toEqual([false, false, false, false, false]);
});

// THE DECISION-QUEUE SCENE (#457). Future pull requests that touch Waiting for you, the one-tap answers (waitreply.ts,
// askreply.ts, onetap.ts) or the Answer drawer (drawer.ts) must keep this scene green: it runs the whole flow with fake
// agents. A question with buttons is open in the Answer drawer; reports arrive, one to the lead (it works in the
// background) and one to the conversation whose question the pointer rests on, which leaves the list: its place stays
// empty, no row slides under the pointer, and a click there sends nothing; nothing else on screen moves; an option button
// answers the drawer's question, and the drawer closes once it goes to work; the task and the window under the drawer
// stay.
scene("decision queue end to end: reports, a list change under the pointer and a button answer in the Answer drawer (#457)", async (open) => {
  const sample = askState({ status_since: 10, waiting_for: "Which release should I build?" });
  // Another task with two finished turns that end on a question, listed under the drawer's: the older first, the other
  // right under it.
  const finished = (name, title, since, wait, said) => ({ ...agentView(name, title, "needs_reply"), status_since: since, turn_done: true,
    wait_kind: "turn_done", wait_id: wait, session_id: "session-" + wait, pane_id: "%" + since, last_message: said });
  sample.agents.push(finished("codex-s", "Session refactor", 15, "wait-T", "Merge the refactor?"), finished("claude-s", "Login bug", 20, "wait-S", "Fix the logout too?"));
  sample.file.tasks.push({ ...solo, agents: ["claude-s", "codex-s"] });
  // With read questions shown, the one open in the drawer stays in the list.
  const page = await open({ ...sample, hideRead: false });
  // Tall enough that the sidebar does not scroll.
  await page.setViewportSize({ width: 1200, height: 1000 });
  const active = () => page.evaluate(`import("/src/store.ts").then((m) => m.getActiveAgent())`);
  const current = () => page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`);
  const inDrawerTerminal = () => page.evaluate("!!document.activeElement?.closest('.agent-drawer .xterm')");
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Session refactor", "Login bug"]);

  // The question with buttons, open in the Answer drawer; the keyboard is in its terminal.
  await page.locator(".team-ask-answer").click();
  await inDrawer(page, "Review release PR");
  const top = page.locator(".agent-drawer-top .ask-reply");
  await expect.poll(() => top.locator(".ask-option").allTextContents()).toEqual(asked.options);
  await expect.poll(inDrawerTerminal).toBe(true);
  // Opened, its question stays where it was.
  expect(await listed(page)).toEqual(["Review release PR", "Session refactor", "Login bug"]);
  const task = await current();
  const looked = await active();

  // A report reaches the lead: it works in the background.
  await emitAgents(page, `(a) => a.name === "claude-r" ? { ...a, status: "running", status_since: 2000, last_message: null } : a`);
  // The pointer rests on Yes, go ahead in the next row when a report reaches that conversation: its turn starts and its
  // row leaves the list.
  await settle(page);
  const [x, y] = centre(await waitRow(page, "Session refactor").getByRole("button", { name: "Yes, go ahead", exact: true }).boundingBox());
  await page.mouse.move(x, y);
  const below = await waitRow(page, "Login bug").boundingBox();
  await emitAgents(page, `(a) => a.name === "codex-s" ? { ...a, status: "running", status_since: 2001, wait_id: undefined, turn_done: false } : a`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  // Nothing moved: the row under it, the drawer, its question, the task, the conversation looked at, the keyboard.
  expect(await waitRow(page, "Login bug").boundingBox()).toEqual(below);
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await top.locator(".ask-option").allTextContents()).toEqual(asked.options);
  expect(await current()).toBe(task);
  expect(await active()).toBe(looked);
  expect(await inDrawerTerminal()).toBe(true);
  // The click meant for the row that left lands on its empty place: nothing is sent, and nothing is opened.
  await page.mouse.click(x, y);
  await page.waitForTimeout(300);
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await drawerShows(page)).toBe("Review release PR");
  expect(await current()).toBe(task);

  // An option button answers the drawer's question, exactly that question and wait.
  await top.getByRole("button", { name: "Stable", exact: true }).click();
  await expect.poll(() => answerCalls(page)).toHaveLength(1);
  expect((await answerCalls(page))[0]).toEqual({ name: "codex-r", askId: "ask-you-7", sessionId: "session-A", paneId: "%2", waitId: "wait-A", text: "Stable" });
  await emitAgents(page, working);
  await expect.poll(() => drawerShows(page), { timeout: 8000 }).toBe(null);
  // The task and the lead's window stay; the other task's turn is still waiting, unanswered.
  expect(await current()).toBe(task);
  expect(await active()).toBe("claude-r");
  await frontIs(page, "Release plan");
  expect(await listed(page)).toEqual(["Login bug"]);
  expect(await replyCalls(page)).toHaveLength(0);
});
