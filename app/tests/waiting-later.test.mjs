// Run with SHIFU_TEST_CONNECTOR. Waiting for you, what is not answered now: Not now and its times, Done let it rest,
// a reply typed and not sent, sign-offs and the daily nudge; and a press just after a scroll or a closing menu put
// something else under the pointer (#457, #542). What is listed, read and answered: waiting-answers.test.mjs. How a
// row is laid out and keeps its place: waiting-rows.test.mjs.
import { expect } from "vitest";
import { openProjects } from "./open-bell.mjs";
import { agentView, answerCalls, asTab, asked, away, badge, centre, chip, drawerShows, emitAgents, leaves, listed,
  notices, nowSecs, openFinished, openReply, opener, pressQuiet, replyCalls, scene, settle, shot, state, tab, task,
  taskEl, twoFinished, waitRow, waitRows } from "./team-app.mjs";

/** Tab to the next control. WebKit on macOS passes over buttons unless Option is held, or Keyboard navigation is on in
 *  System Settings. */
const pressTab = (page) => page.keyboard.press(page.context().browser().browserType().name() === "webkit" ? "Alt+Tab" : "Tab");

// Decision queue step 5 (Eddie, 2026-12-16): "Not now" puts a wait aside until 1 hour, this evening or tomorrow morning;
// it leaves Waiting for you and the Dock badge, and comes back unseen when its time comes. Tasks awaiting the master's
// sign-off are listed read-only: Open shows the task, and the row says to sign in a terminal of one's own.
const snoozeCalls = (page) => page.evaluate("window.__calls.snooze_wait ?? []");

scene("Not now snoozes a wait for an hour: it leaves the list and the badge, and comes back unseen when the time passes", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await expect.poll(() => badge(page)).toBe(2);
  await settle(page);
  const row = waitRow(page, "Review release PR");
  await pressQuiet(row, "Not now");
  const choices = row.locator(".wait-snooze-menu [role=menuitem]");
  await shot(page, "snooze-menu");
  // Before 17:00 "This evening" is offered too; the hour and the morning always are.
  expect(await choices.allTextContents()).toEqual(expect.arrayContaining(["In an hour", "Tomorrow morning"]));
  // Opening the times does not move the rows (the menu lies over them), so the press on a time is not refused.
  await settle(page);
  const before = nowSecs();
  await row.getByRole("menuitem", { name: "In an hour" }).click();
  await expect.poll(() => snoozeCalls(page)).toHaveLength(1);
  const [call] = await snoozeCalls(page);
  expect(call).toMatchObject({ name: "codex-r", waitId: "wait-A" });
  expect(call.until).toBeGreaterThanOrEqual(before + 3600 - 2);
  expect(call.until).toBeLessThanOrEqual(nowSecs() + 3600 + 2);
  // The list is read again at once: the row leaves, and the badge counts one.
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await expect.poll(() => badge(page)).toBe(1);
  // ⌘J does not take it either: the next wait it would go to, from anywhere, is the other one.
  const nextJump = () => page.evaluate(`Promise.all([import("/src/store.ts"), import("/src/tasks.ts")]).then(([s, t]) => t.nextWaiting(s.getWaitingList(), "codex-r")?.agent.name ?? null)`);
  expect(await nextJump()).toBe("claude-s");
  await shot(page, "snoozed");

  // Time passes: the snooze's time is behind the clock (the backend has not dropped it yet), and the list is sent again.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, snoozed_until: ${nowSecs()} - 1 } : a`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await expect.poll(() => badge(page)).toBe(2);
  expect(await nextJump()).toBe("claude-s");
  // It comes back unseen, with its buttons; nothing was sent to it.
  expect((await waitRows(page))[0]).toEqual(["Review release PR", false]);
  await expect.poll(() => row.getByRole("button", { name: "Yes, go ahead", exact: true }).isVisible()).toBe(true);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a Not now press goes through the one-tap binding: a list change under it, or a wait that changed, snoozes nothing", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  // The upper row leaves just before the pointer comes to its Not now: the lower one's is there.
  const [x, y] = centre(await waitRow(page, "Review release PR").getByRole("button", { name: "Not now", exact: true }).boundingBox());
  await emitAgents(page, leaves("codex-r"));
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  const lower = waitRow(page, "Login bug");
  await page.mouse.click(x, y);
  await expect.poll(() => lower.locator(".wait-snooze-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await lower.locator(".wait-snooze-menu").isVisible()).toBe(false);

  // The times open; a new wait replaces the one shown before a time is pressed: the backend refuses, and the row says so.
  await settle(page);
  await pressQuiet(lower, "Not now");
  await settle(page);
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S2" } : a)`);
  await lower.getByRole("menuitem", { name: "Tomorrow morning" }).click();
  await expect.poll(() => lower.locator(".wait-snooze-status").textContent()).toMatch(/the wait changed\. nothing was snoozed/i);
  expect(await page.evaluate("window.__state.agents.find((a) => a.name === 'claude-s').snoozed_until")).toBe(undefined);
  expect(await listed(page)).toEqual(["Login bug"]);
});

scene("a times menu that closes because the wait changed lets no click through to the answer buttons it covered", async (open) => {
  // At 10:00 three times are offered (This evening too): the menu reaches down over answers.
  const page = await open({ ...twoFinished(), clock: new Date(2026, 11, 16, 10, 0).getTime() });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  const upper = waitRow(page, "Review release PR");
  await pressQuiet(upper, "Not now");
  await settle(page);
  // Aimed at a time that lies over an answer button, of its own row or the next; the wait is replaced just before the
  // click, which closes the menu and shows what was under it.
  const menu = await upper.locator(".wait-snooze-menu").boundingBox();
  const inside = ([x, y]) => x > menu.x && x < menu.x + menu.width && y > menu.y && y < menu.y + menu.height;
  const covered = [];
  for (const row of [upper, waitRow(page, "Login bug")]) for (const name of ["Yes, go ahead", "No…"]) {
    const at = centre(await row.getByRole("button", { name, exact: true }).boundingBox());
    if (inside(at)) covered.push([name, at]);
  }
  expect(covered.length).toBeGreaterThan(0);
  const [label, [x, y]] = covered[0];
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.getAttribute("role")`)).toBe("menuitem");
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-A2", status_since: 11 } : a`);
  await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(false);
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe(label);
  await page.mouse.click(x, y);
  await page.waitForTimeout(300);
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await page.locator(".wait-reply-form").count()).toBe(0);
  expect(await snoozeCalls(page)).toHaveLength(0);
});

scene("Not now keeps a reply typed and not sent: the row is not snoozed until it is sent or cancelled", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  await openReply(row);
  await row.getByRole("textbox", { name: "Reply text" }).fill("Build the beta first");
  await settle(page);
  await pressQuiet(row, "Not now");
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toMatch(/send or cancel the reply you started first/i);
  expect(await row.locator(".wait-snooze-menu").isVisible()).toBe(false);
  expect(await snoozeCalls(page)).toHaveLength(0);
  expect(await row.getByRole("textbox", { name: "Reply text" }).inputValue()).toBe("Build the beta first");
  // Cancelled, once the line that says so has stood there: Not now works again.
  await settle(page);
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await settle(page);
  await pressQuiet(row, "Not now");
  await settle(page);
  await row.getByRole("menuitem", { name: "Tomorrow morning" }).click();
  await expect.poll(() => snoozeCalls(page)).toHaveLength(1);
});

// "Done, let it rest" (#542, Eddie 2026-12-16): ends the wait of a finished turn that asks nothing, from the row's own
// Not now menu, so the row is as tall as before.
const restCalls = (page) => page.evaluate("window.__calls.rest_wait ?? []");
const REST = "Done, let it rest";

scene("Done, let it rest ends a finished turn's wait: the row leaves the list and the badge, its next wait shows, and the list does not jump", async (open) => {
  const page = await openFinished(open);
  await page.setViewportSize({ width: 1200, height: 420 });
  await roomBelow(page);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  const top = () => page.evaluate(`document.querySelector(".waiting").scrollTop`);
  await scrollTo(page, 10);
  await settle(page);
  const [height, scrolled] = [(await row.boundingBox()).height, await top()];
  // By keyboard alone: Not now, then on past the times.
  await row.getByRole("button", { name: "Not now", exact: true }).focus();
  await page.keyboard.press("Enter");
  const items = row.locator(".wait-snooze-menu [role=menuitem]");
  expect((await items.allTextContents()).at(-1)).toBe(REST);
  expect((await row.boundingBox()).height).toBe(height);
  for (let i = await items.count(); i > 0; i--) await pressTab(page);
  expect(await page.evaluate("document.activeElement?.textContent")).toBe(REST);
  await shot(page, "rest-menu");
  const at = await top();
  await page.keyboard.press("Enter");
  await expect.poll(() => restCalls(page)).toEqual([{ name: "codex-r", waitId: "wait-A" }]);
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await expect.poll(() => badge(page)).toBe(1);
  // Opening the menu may bring it into view; the row leaving moves nothing but what the shorter list has to.
  const most = await page.evaluate(`(() => { const s = document.querySelector(".waiting"); return s.scrollHeight - s.clientHeight; })()`);
  expect(scrolled).toBeGreaterThan(0);
  expect(await top()).toBe(Math.min(at, most));
  await shot(page, "rested");
  // Nothing was sent to it or put off.
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await snoozeCalls(page)).toHaveLength(0);
  // Its next turn ends: a new wait, with its own Done, let it rest.
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, rested: undefined, wait_id: "wait-A2", status_since: a.status_since + 5 } : a`);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await expect.poll(() => badge(page)).toBe(2);
});

scene("Done, let it rest is not offered on a question, an approval or a shifu ask --you, and a wait replaced under the press stays", async (open) => {
  for (const other of [
    { wait_kind: "turn_question", waiting_for: "Ship it?", last_message: "Ship it?" },
    { wait_kind: "approval", status: "needs_approval", waiting_for: "Bash：git push" },
    { ask: { id: "ask-you-1", question: "Ship it", options: ["Yes"] } },
  ]) {
    const page = await openFinished(open, other);
    const row = waitRow(page, "Login bug");
    await row.waitFor();
    await settle(page);
    await pressQuiet(row, "Not now");
    await expect.poll(() => row.getByRole("menuitem", { name: "In an hour" }).isVisible()).toBe(true);
    expect(await row.getByRole("menuitem", { name: REST }).count(), JSON.stringify(other)).toBe(0);
    await page.close();
  }
  const page = await openFinished(open);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  await settle(page);
  await pressQuiet(row, "Not now");
  await settle(page);
  await page.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S2" } : a)`);
  await row.getByRole("menuitem", { name: REST }).click();
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toBe("The wait changed. It was not let rest.");
  // The list with the new wait follows at once in the app: the row still says so.
  await emitAgents(page, "(a) => a");
  await page.waitForTimeout(100);
  expect(await row.locator(".wait-snooze-status").textContent()).toBe("The wait changed. It was not let rest.");
  expect(await page.evaluate("window.__state.agents.some((a) => a.rested)")).toBe(false);
  expect(await listed(page)).toEqual(["Review release PR", "Login bug"]);
  // The new list can also come before the refusal does.
  await settle(page);
  await pressQuiet(row, "Not now");
  await settle(page);
  await page.evaluate(`window.__hold("rest_wait")`);
  await row.getByRole("menuitem", { name: REST }).click();
  await emitAgents(page, `(a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S3" } : a`);
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toBe("");
  await page.evaluate(`window.__unhold("rest_wait")`);
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toBe("The wait changed. It was not let rest.");
  expect(await page.evaluate("window.__state.agents.some((a) => a.rested)")).toBe(false);
});

scene("a reply being typed outlives its wait being let rest or snoozed, here or in another window: kept, not sent to a rested turn, gone once cancelled", async (open) => {
  const text = "Build the beta first";
  const box = (row) => row.getByRole("textbox", { name: "Reply text" });
  const status = (row) => row.locator(".wait-reply-status").textContent();
  const refused = async (page, row) => {
    await expect.poll(() => status(row)).toMatch(/let rest\. your draft is kept/i);
    await box(row).press("End");
    await box(row).pressSequentially("!");
    await box(row).press("Enter");
    await expect.poll(() => status(row)).toMatch(/let rest\. your draft is kept/i);
    expect(await box(row).inputValue()).toBe(text + "!");
    expect(await replyCalls(page)).toHaveLength(0);
    // The draft holds the row, which is not waiting: the badge does not count it.
    await expect.poll(() => badge(page)).toBe(1);
    expect(await listed(page)).toHaveLength(2);
    await settle(page);
    await row.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.poll(() => listed(page)).toEqual(["Login bug"]);
    await expect.poll(() => badge(page)).toBe(1);
  };
  // Let rest in another window while the reply is typed here.
  const page = await openFinished(open);
  const row = waitRow(page, "Review release PR");
  await openReply(row);
  await box(row).fill(text);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, rested: true } : a`);
  await refused(page, row);

  // The reply is started here while this window's own rest is on its way.
  const own = await openFinished(open);
  const ownRow = waitRow(own, "Review release PR");
  await settle(own);
  await pressQuiet(ownRow, "Not now");
  await settle(own);
  await own.evaluate(`window.__hold("rest_wait")`);
  await ownRow.getByRole("menuitem", { name: REST }).click();
  await expect.poll(() => own.evaluate(`window.__parked("rest_wait")`)).toBe(1);
  await openReply(ownRow);
  await box(ownRow).fill(text);
  await own.evaluate(`window.__unhold("rest_wait")`);
  await expect.poll(() => own.evaluate(`window.__state.agents.some((a) => a.rested)`)).toBe(true);
  // The watcher's next list (`emitAgents` numbers its lists past the ones the fake `agents_list` answers with).
  await emitAgents(own, "(a) => a");
  await refused(own, ownRow);

  // The rest is in the home, but this window has not heard: the backend refuses, and the text stays.
  const late = await openFinished(open);
  const lateRow = waitRow(late, "Review release PR");
  await openReply(lateRow);
  await box(lateRow).fill(text);
  await late.evaluate(`window.__state.agents = window.__state.agents.map((a) => a.name === "codex-r" ? { ...a, rested: true } : a)`);
  await box(lateRow).press("Enter");
  await expect.poll(() => status(lateRow)).toMatch(/the waiting turn changed/i);
  expect(await box(lateRow).inputValue()).toBe(text);

  // Snoozed in another window: the wait is still on, so the reply can go to it.
  const snoozed = await openFinished(open);
  const snoozedRow = waitRow(snoozed, "Review release PR");
  await openReply(snoozedRow);
  await box(snoozedRow).fill(text);
  await emitAgents(snoozed, `(a) => a.name === "codex-r" ? { ...a, snoozed_until: ${nowSecs() + 3600} } : a`);
  await snoozed.waitForTimeout(100);
  expect(await box(snoozedRow).inputValue()).toBe(text);
  await box(snoozedRow).press("Enter");
  await expect.poll(() => replyCalls(snoozed)).toHaveLength(1);
  expect((await replyCalls(snoozed))[0]).toMatchObject({ name: "codex-r", waitId: "wait-A", text });
});

scene("a typed reply stays with its row whatever takes the row off the list, says why it cannot go, and goes to its own wait once it can", async (open) => {
  const text = "Build the beta first";
  const start = async (lower) => {
    const page = await openFinished(open, lower);
    const row = waitRow(page, "Review release PR");
    await openReply(row);
    await row.getByRole("textbox", { name: "Reply text" }).fill(text);
    return { page, row, box: row.getByRole("textbox", { name: "Reply text" }), send: row.getByRole("button", { name: "Send", exact: true }),
      says: () => row.locator(".wait-reply-status").textContent(),
      become: (change) => emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ...${JSON.stringify(change)} } : a`) };
  };

  // Snoozed elsewhere with its conversation in front, then its time comes: looked at, it counts as read and is off the
  // list, but not its text.
  const back = await start();
  await back.page.evaluate("document.querySelector('.wait-reply-form input').dataset.same = 'yes'");
  const until = nowSecs() + 8;
  await back.become({ snoozed_until: until });
  await expect.poll(() => badge(back.page)).toBe(1);
  await asTab(back.page, "Review release PR");
  expect(nowSecs()).toBeLessThan(until);
  // Past its time, and the moment a conversation in front takes to count as read.
  await back.page.waitForTimeout((until - nowSecs()) * 1000 + 3000);
  await emitAgents(back.page, "(a) => a");
  expect(await badge(back.page)).toBe(1);
  expect(await back.box.inputValue()).toBe(text);
  expect(await back.box.getAttribute("data-same")).toBe("yes");
  expect(await back.send.isDisabled()).toBe(false);
  await back.box.press("Enter");
  await expect.poll(() => replyCalls(back.page)).toHaveLength(1);
  expect((await replyCalls(back.page))[0]).toMatchObject({ waitId: "wait-A", text });
  await expect.poll(() => listed(back.page)).toEqual(["Login bug"]);

  // A question Codex asked is read from its transcript after the reply was begun, and answered; then its pane cannot
  // be read, it is in no list at all, and it is back.
  const { page, row, box, send, says, become } = await start();
  await box.focus();
  for (const [change, why] of [
    [{ pending_questions: ["Which branch?"], pending_question_ids: ["q-1"] }, /asks a question.*draft is kept/i],
    [{ pending_questions: [], pending_question_ids: [], exited: true }, /cannot be reached.*draft is kept/i],
  ]) {
    await become(change);
    await expect.poll(says).toMatch(why);
    expect(await box.inputValue()).toBe(text);
    expect(await send.isDisabled()).toBe(true);
    await page.evaluate("document.querySelector('.wait-reply-form').dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))");
    // It goes on being typed, with the keyboard where it was.
    expect(await box.evaluate((e) => e === document.activeElement)).toBe(true);
  }
  await page.evaluate(`window.__gone = window.__state.agents.find((a) => a.name === "codex-r"); window.__state.agents = window.__state.agents.filter((a) => a !== window.__gone)`);
  await emitAgents(page, "(a) => a");
  await page.waitForTimeout(100);
  expect(await box.inputValue()).toBe(text);
  expect(await send.isDisabled()).toBe(true);
  await page.evaluate("window.__state.agents.push({ ...window.__gone, exited: false })");
  await emitAgents(page, "(a) => a");
  await expect.poll(() => send.isDisabled()).toBe(false);
  expect(await says()).toBe("");
  expect(await replyCalls(page)).toHaveLength(0);
  // It went back to work: never sent, and gone from the sidebar once cancelled.
  await become({ status: "running", wait_id: undefined, wait_kind: "none" });
  await expect.poll(says).toMatch(/moved on\. your draft is kept/i);
  await expect.poll(() => badge(page)).toBe(1);
  await settle(page);
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a kept editor emptied and typed in again, with new lists in between, is still for its own wait; left empty, its row goes", async (open) => {
  const ask = { id: "ask-you-1", question: "Merge PR 12?", options: ["Yes, merge", "Not yet"] };
  for (const [label, over] of [["Reply text", {}], ["Other answer", { ask }]]) {
    const page = await openFinished(open);
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ...${JSON.stringify(over)} } : a`);
    const row = waitRow(page, "Review release PR");
    const box = row.getByRole("textbox", { name: label });
    if (label === "Reply text") await openReply(row);
    await box.fill("Yes");
    const away = (on) => emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, exited: ${on}, status: "${on ? "exited" : "needs_reply"}" } : a`);
    const again = async () => { await emitAgents(page, "(a) => a"); await page.waitForTimeout(100); };
    await away(true);
    await expect.poll(() => badge(page)).toBe(1);
    // Emptied, and a new list comes before the next key.
    await box.press("ControlOrMeta+a");
    await page.keyboard.press("Backspace");
    await again();
    await page.keyboard.type("No, wait");
    await again();
    expect(await box.inputValue(), label).toBe("No, wait");
    // Emptied as its wait comes back.
    await box.press("ControlOrMeta+a");
    await page.keyboard.press("Backspace");
    await away(false);
    await expect.poll(() => badge(page)).toBe(2);
    await page.keyboard.type("No, wait for CI");
    await again();
    expect(await box.inputValue(), label).toBe("No, wait for CI");
    expect(await row.getByRole("button", { name: "Send", exact: true }).isDisabled(), label).toBe(false);
    // Left empty while away, it holds nothing.
    await away(true);
    await expect.poll(() => badge(page)).toBe(1);
    await box.press("ControlOrMeta+a");
    await page.keyboard.press("Backspace");
    await box.evaluate((e) => e.blur());
    await expect.poll(() => listed(page), label).toEqual(["Login bug"]);
    expect(await page.evaluate("[window.__calls.reply_to_wait, window.__calls.answer_ask].flatMap((c) => c ?? [])")).toEqual([]);
  }
});

/** The conversations with a text in one of their fields; a text that moved to a notice is looked for there. */
const drafts = (page) => page.evaluate(`import("/src/store.ts").then((s) => [...new Set(s.drafts().filter((d) => d.field !== "notice").map((d) => d.of))])`);
/** How often a text is written down for the next start of the window. */
const written = (page, text) => page.evaluate(`import("/src/keptdrafts.ts").then((kept) => { kept.saveDrafts();
  return Object.entries(localStorage).filter(([key, value]) => key.startsWith("shifu.unsentDrafts:") && value.includes(${JSON.stringify(text)})).length; })`);
/** The three fields a text is typed in, each with its call, where it is and where it says what became of the text. */
const typedFields = {
  "the sidebar's Reply": { cmd: "reply_to_wait", poll: "wait_reply_status", error: "replyError", status: "replyStatus", over: {}, name: "Reply text",
    at: (page) => waitRow(page, "Review release PR"), says: ".wait-reply-status" },
  "the sidebar's Other": { cmd: "answer_ask", poll: "ask_answer_status", error: "answerError", status: "answerStatus", over: { ask: { id: "ask-you-1", question: "Merge PR 12?", options: ["Yes, merge"] } }, name: "Other answer",
    at: (page) => waitRow(page, "Review release PR"), says: ".ask-status" },
  "the drawer's Other": { cmd: "answer_ask", poll: "ask_answer_status", error: "answerError", status: "answerStatus", over: { ask: { id: "ask-you-1", question: "Merge PR 12?", options: ["Yes, merge"] } }, name: "Other answer", drawer: true,
    at: (page) => page.locator(".agent-drawer-top .ask-reply"), says: ".ask-status" },
};
/** Opens `field` on codex-r's finished turn, and sends `text` from it (`send`) while the call's return or its poll is held back. */
const openField = async (open, field) => {
  const page = await openFinished(open);
  const become = async (change) => { await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, ask: null, ...${JSON.stringify(change)} } : a`); await page.waitForTimeout(100); };
  const waits = { status: "needs_reply", wait_id: "wait-A", wait_kind: "turn_done", turn_done: true, ...field.over };
  await become(waits);
  const row = waitRow(page, "Review release PR");
  if (field.drawer) {
    await chip(page, "Review release PR").click();
    // It gives the keyboard to its terminal as it opens: typed in the field after that.
    await expect.poll(() => page.evaluate(`!!document.activeElement?.closest(".agent-drawer-body")`)).toBe(true);
  } else if (field.cmd === "reply_to_wait") await openReply(row);
  const panel = field.at(page);
  const box = panel.getByRole("textbox", { name: field.name });
  return { page, row, panel, box, become, waits,
    send: async (text, held = field.poll) => {
      await box.fill(text);
      expect(await drafts(page)).toEqual(["codex-r"]);
      await page.evaluate(`window.__hold("${field.poll}"); window.__hold("${held}")`);
      await box.press("Enter");
      await expect.poll(() => page.evaluate(`window.__parked("${held}")`)).toBe(1);
    },
    works: () => become({ status: "running", wait_id: null, wait_kind: "none", turn_done: false }),
    another: () => become({ ...waits, ...field.over.ask ? { ask: { ...field.over.ask, id: "ask-you-2", question: "Merge PR 13?" } } : { wait_id: "wait-B" } }),
    calls: () => page.evaluate(`(window.__calls.${field.cmd} ?? []).length`),
    shown: () => field.drawer ? panel.isVisible() : listed(page).then((l) => l.includes("Review release PR")),
    sendOff: () => panel.getByRole("button", { name: "Send", exact: true }).isDisabled() };
};
for (const [where, field] of Object.entries(typedFields)) scene(`text sent from ${where} is no draft whichever comes first, the list or the call's return, and is one again when it was refused`, async (open) => {
  const text = "Build the beta first";
  for (const taken of [true, false]) for (const listFirst of [true, false]) {
    const label = `${taken ? "taken" : "refused"}, ${listFirst ? "list" : "return"} first`;
    const { page, panel, box, become, waits, send, works, calls, shown, sendOff } = await openField(open, field);
    if (!taken) await page.evaluate(`window.__state.${field.error} = "stale_wait"`);
    await send(text, field.cmd + ":return");
    // On its way: no draft, and not to be sent twice. Shifu may close before it is heard: it is still written down.
    if (listFirst) await works();
    expect([await drafts(page), await written(page, text)], label).toEqual([[], 1]);
    expect([await box.inputValue(), await box.isDisabled()], label).toEqual([text, true]);
    await box.evaluate((e) => e.form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
    expect(await calls(), label).toBe(1);
    await page.evaluate(`window.__unhold("${field.cmd}:return")`);
    if (!listFirst) { await page.waitForTimeout(100); await works(); }
    await expect.poll(() => badge(page)).toBe(1);
    await expect.poll(shown, label).toBe(!taken);
    expect([await drafts(page), await written(page, text)], label).toEqual(taken ? [[], 0] : [["codex-r"], 1]);
    if (taken) continue;
    expect(await box.inputValue(), label).toBe(text);
    expect(await panel.locator(field.says).textContent(), label).toMatch(/draft is kept/i);
    expect(await sendOff(), label).toBe(true);
    // Its wait is back: it can be sent, once more.
    await page.evaluate(`window.__state.${field.error} = null`);
    await become(waits);
    await expect.poll(sendOff, label).toBe(false);
    expect(await box.inputValue(), label).toBe(text);
    await box.press("Enter");
    await expect.poll(calls, label).toBe(2);
    await expect.poll(() => drafts(page), label).toEqual([]);
  }
});
/** What the screen may show by the time the backend says what became of a text sent from there. */
const byThen = {
  "its panel as it was": async () => {},
  "another question in its place": ({ another }) => another(),
  "its row or panel gone": ({ works }) => works(),
  "a sidebar search on, and another question": async ({ page, another }) => { await page.locator(".side-search-input").fill("Login"); await another(); },
};
for (const [where, field] of Object.entries(typedFields)) scene(`text sent from ${where}, queued and then cancelled is quoted in a notice whatever the screen shows by then, and never comes back into a field`, async (open) => {
  const text = "Build the beta first";
  for (const [label, change] of Object.entries(byThen)) {
    const on = await openField(open, field);
    const { page, row, box, become, waits, send } = on;
    await send(text);
    await change(on);
    expect(await notices(page), label).toEqual([]);
    await page.evaluate(`window.__state.${field.status} = "cancelled"; window.__unhold("${field.poll}")`);
    await expect.poll(() => notices(page), label).toEqual([expect.stringContaining(`“${text}” to “codex-r”`)]);
    expect(await drafts(page), label).toEqual([]);
    await page.locator(".side-search-input").fill("");
    // Asked again: answered with an empty field, as on a new wait.
    await become(waits);
    if (field.cmd === "reply_to_wait") {
      expect(await row.locator(".wait-reply-form").count(), label).toBe(0);
      await openReply(row);
    }
    expect([await box.inputValue(), await box.isDisabled()], label).toEqual(["", false]);
    expect(await notices(page), label).toHaveLength(1);
  }
});

scene("a queued reply whose row left and came back is quoted all the same when the new row hears that it was cancelled", async (open) => {
  const { page, row, box, become, waits, works } = await openField(open, typedFields["the sidebar's Reply"]);
  await box.fill("Build the beta first");
  await box.press("Enter");
  // Its row has asked once, and would ask again in ten seconds.
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/queued/i);
  await away(page);
  await works();
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  await page.evaluate(`window.__state.replyStatus = "cancelled"`);
  await become(waits);
  await expect.poll(() => notices(page)).toEqual([expect.stringContaining("“Build the beta first” to “codex-r”")]);
  await expect.poll(() => opener(row).isDisabled()).toBe(false);
});

for (const where of ["the sidebar's Other", "the drawer's Other"]) scene(`text sent from ${where} whose field another question took before the call failed is quoted in a notice`, async (open) => {
  const text = "Build the beta first";
  for (const [label, change] of Object.entries({
    "another question, then its row or panel gone": async ({ another, works }) => { await another(); await works(); },
    "a sidebar search on, and another question": byThen["a sidebar search on, and another question"],
  })) {
    const on = await openField(open, typedFields[where]);
    const { page, send, become, waits, box } = on;
    await page.evaluate(`window.__state.answerError = "no route"`);
    await send(text, "answer_ask:return");
    await change(on);
    await page.evaluate(`window.__unhold("answer_ask:return")`);
    await expect.poll(() => notices(page), label).toEqual([`Your answer “${text}” to “codex-r” was not sent (no route). Open the conversation to check.`]);
    await page.locator(".side-search-input").fill("");
    await become(waits);
    expect([await box.inputValue(), await box.isDisabled()], label).toEqual(["", false]);
  }
});

const draftQuoted = (text) => `Your draft “${text}” for “codex-r” was not sent.`;
for (const where of ["the sidebar's Other", "the drawer's Other"]) scene(`text in ${where} is quoted in a notice, once, when a new question takes the field: never sent, refused before, or refused after`, async (open) => {
  const text = "Build the beta first";
  const refused = async ({ page, send }) => { await page.evaluate(`window.__state.answerError = "stale_wait"`); await send(text, "answer_ask:return"); };
  const returns = (page) => page.evaluate(`window.__unhold("answer_ask:return")`);
  for (const [label, run, said] of [
    ["never sent", async ({ box, another }) => { await box.fill(text); await another(); }, draftQuoted(text)],
    ["refused, then the question", async (on) => {
      await refused(on);
      await returns(on.page);
      await expect.poll(() => drafts(on.page)).toEqual(["codex-r"]);
      expect(await notices(on.page)).toEqual([]);
      await on.another();
    }, draftQuoted(text)],
    ["the question, then refused", async (on) => {
      await refused(on);
      await on.another();
      expect(await notices(on.page)).toEqual([]);
      await returns(on.page);
    }, `Your answer “${text}” to “codex-r” was not sent (stale_wait). Open the conversation to check.`],
  ]) {
    const on = await openField(open, typedFields[where]);
    const { page, box, become, waits, calls } = on;
    await run(on);
    await expect.poll(() => notices(page), label).toEqual([said]);
    // The new question has the field, empty; its own question again brings nothing back, and nothing more is said.
    expect([await box.inputValue(), await box.isDisabled(), await drafts(page)], label).toEqual(["", false, []]);
    await become(waits);
    expect([await box.inputValue(), await notices(page), await calls()], label).toEqual(["", [said], label === "never sent" ? 0 : 1]);
  }
});

/** What makes the drawer go, by the person's hand or not; only its × is a cancel. */
const drawerGoes = {
  "its ×": ({ page }) => page.locator(".agent-drawer-close").click(),
  "Open as tab": ({ page }) => page.locator(".agent-drawer-tab").click(),
  "another task on screen": ({ page }) => openProjects(page).then(() => taskEl(page, "t-solo").locator(".row-task").click()),
  "the tab under it chosen": ({ page }) => tab(page, "Release plan").click(),
  "its conversation gone": ({ page }) => page.evaluate(`window.__state.agents = window.__state.agents.filter((a) => a.name !== "codex-r"); import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("agents", { seq: Date.now(), agents: window.__state.agents }))`),
};
scene("text not sent in the drawer's Other is quoted in a notice when the drawer goes, but its × drops it without a word", async (open) => {
  for (const [label, goes] of Object.entries(drawerGoes)) {
    const on = await openField(open, typedFields["the drawer's Other"]);
    await on.box.fill("Build the beta first");
    await goes(on);
    await expect.poll(() => drawerShows(on.page), label).toBe(null);
    expect(await notices(on.page), label).toEqual(label === "its ×" ? [] : [draftQuoted("Build the beta first")]);
    expect(await drafts(on.page), label).toEqual([]);
  }
});

for (const [where, meanwhile] of Object.entries({
  "the sidebar's Other": { "another question": byThen["another question in its place"], "a search on, and another question": byThen["a sidebar search on, and another question"] },
  "the drawer's Other": { "another question": byThen["another question in its place"], "its ×": drawerGoes["its ×"], "another task on screen": drawerGoes["another task on screen"] },
})) scene(`text sent from ${where} that goes in gives no notice, whatever took its field before the call returned`, async (open) => {
  for (const [label, change] of Object.entries(meanwhile)) {
    const on = await openField(open, typedFields[where]);
    const { page, become, waits, send } = on;
    await send("Build the beta first", "answer_ask:return");
    await change(on);
    await page.evaluate(`window.__state.answerStatus = "received"; window.__unhold("answer_ask:return")`);
    // Taken: its outcome is asked for.
    await expect.poll(() => page.evaluate(`window.__parked("ask_answer_status")`), label).toBe(1);
    await page.evaluate(`window.__unhold("ask_answer_status")`);
    await page.locator(".side-search-input").fill("");
    await become(waits);
    expect(await notices(page), label).toEqual([]);
  }
});

scene("a reply whose editor was closed before its call failed is quoted in a notice", async (open) => {
  for (const [error, said] of [["stale_wait", "was cancelled"], ["already_answered", "was cancelled"], ["no route", "is unconfirmed"]]) {
    const { page, row, send, another } = await openField(open, typedFields["the sidebar's Reply"]);
    await page.evaluate(`window.__state.replyError = "${error}"`);
    await send("Build the beta first", "reply_to_wait:return");
    // Escape in the instant before the field, now off, loses the keyboard.
    await page.evaluate(`document.querySelector(".wait-reply-form").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
    await another();
    await page.evaluate(`window.__unhold("reply_to_wait:return")`);
    await expect.poll(() => notices(page), error).toEqual([expect.stringMatching(new RegExp(`your reply “Build the beta first” to “codex-r” ${said}`, "i"))]);
    // Nothing of it under the next wait.
    expect([await row.locator(".wait-reply-status").textContent(), await row.locator(".wait-reply-form").count()], error).toEqual(["", 0]);
    expect(await opener(row).isDisabled(), error).toBe(false);
  }
});

scene("a task awaiting the master's sign-off is listed read-only: Open shows the task, signing is in one's own terminal", async (open) => {
  const sample = twoFinished();
  sample.signoffs = [{ task_id: "t-solo", task: "Fix the login bug", at: nowSecs() - 7200, by: "claude-s", checked: "Logged in and out twice", commit: "abc1234" }];
  sample.file.current = "t-release";
  const page = await open(sample);
  const signoff = page.locator(".signoff-row");
  await expect.poll(() => signoff.count()).toBe(1);
  expect(await signoff.locator(".wait-task").textContent()).toBe("Fix the login bug");
  expect(await signoff.locator(".signoff-what").textContent()).toBe("claude-s signed: Logged in and out twice");
  // Where to sign is said once over the rows; the row's tooltip has its own command.
  expect(await page.locator(".waiting .signoff-how").allTextContents()).toEqual(["Sign in your own terminal: shifu sign --master --task TASK-ID WHAT-YOU-CHECKED"]);
  expect(await signoff.getAttribute("title")).toContain("shifu sign --master --task t-solo WHAT-YOU-CHECKED");
  // Read-only: Open is its one button, and nothing signs from the window.
  expect(await signoff.getByRole("button").allTextContents()).toEqual(["Open"]);
  expect(await page.evaluate("Object.keys(window.__calls).filter((c) => /sign/.test(c) && c !== 'signoffs_awaiting')")).toEqual([]);
  // After the waits that can be answered here, and not counted in the badge.
  const order = await page.evaluate("[...document.querySelectorAll('.waiting > *')].map((e) => e.classList.contains('signoff-row') ? 'signoff' : e.classList.contains('wait-row') ? 'wait' : 'label')");
  expect(order.lastIndexOf("wait")).toBeLessThan(order.indexOf("signoff"));
  await expect.poll(() => badge(page)).toBe(2);
  // In a narrow sidebar or with large sidebar text the task and who signed both keep room, and Open stays on the
  // first line: one line where they fit, two where they do not.
  const detail = () => signoff.evaluate((r) => {
    const box = (sel) => r.querySelector(sel).getBoundingClientRect();
    const mid = (sel) => box(sel).top + box(sel).height / 2;
    // Which line each part is on: the parts whose middles lie within a few pixels share one.
    const rows = [];
    const line = (sel) => { const y = mid(sel); let i = rows.findIndex((m) => Math.abs(m - y) < 4); if (i < 0) i = rows.push(y) - 1; return i; };
    const on = [".wait-task", ".signoff-open", ".signoff-what", ".wait-age"].map(line);
    return { task: box(".wait-task").width, what: box(".signoff-what").width, open: box(".signoff-open").top - r.getBoundingClientRect().top, height: r.getBoundingClientRect().height, on };
  });
  const line = (await detail()).height;
  for (const [sidebarWidth, sidebar, lines] of [[248, 100, 1], [220, 100, 1], [180, 100, 2], [200, 130, 2], [248, 150, 2], [180, 150, 2]]) {
    await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: ${sidebarWidth}, sidebar: ${sidebar} }))`);
    const got = await detail();
    const zoom = sidebar / 100;
    const at = JSON.stringify([sidebarWidth, sidebar]);
    expect(got.task, at).toBeGreaterThanOrEqual(30);
    expect(got.what, at).toBeGreaterThanOrEqual(30);
    expect(got.open, at).toBeLessThan(line * zoom * 0.6);
    // Task, Open, who signed, age: all on one line, or the first two on the first and the others on the second.
    expect(got.on, at).toEqual(lines === 1 ? [0, 0, 0, 0] : [0, 0, 1, 1]);
    // The sign line above: nothing past the sidebar's edge, and no option broken across lines.
    const hint = await page.locator(".waiting .signoff-how").evaluate((h) => ({
      right: Math.max(...[...h.querySelectorAll("span")].map((w) => w.getBoundingClientRect().right)) - document.querySelector(".waiting").getBoundingClientRect().right,
      flags: [...h.querySelectorAll(".signoff-flag")].map((f) => f.getClientRects().length),
    }));
    expect(hint.right, at).toBeLessThanOrEqual(1);
    expect(hint.flags, at).toEqual([1, 1]);
  }
  // A fresh one says "just now", the longest age: still two lines at the narrowest size with the largest text.
  await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: 180, sidebar: 150 }))`);
  await page.evaluate(`window.__state.signoffs[0].at = Math.floor(Date.now() / 1000); import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await expect.poll(() => signoff.locator(".wait-age").textContent()).toBe("just now");
  expect((await detail()).on).toEqual([0, 0, 1, 1]);
  await page.evaluate(`window.__state.signoffs[0].at = Math.floor(Date.now() / 1000) - 7200; import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await expect.poll(() => signoff.locator(".wait-age").textContent()).toBe("2h");
  await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: 248, sidebar: 100 }))`);
  await shot(page, "signoff");
  await signoff.getByRole("button", { name: "Open task Fix the login bug" }).click();
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`)).toBe("t-solo");
  // The master signed in their own terminal: the row leaves when the backend says the sign-offs changed.
  await away(page);
  await page.evaluate(`window.__state.signoffs = []; import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await expect.poll(() => signoff.count()).toBe(0);
});

// Found by the headless check of 0.4.30 (Eddie asked for these fixes directly, 2026-12-16).
const scrollBy = (page, dy) => page.evaluate(`new Promise((done) => { const s = document.querySelector(".waiting"); s.addEventListener("scroll", () => requestAnimationFrame(() => done(s.scrollTop)), { once: true }); s.scrollTop += ${dy}; })`);
const scrollTo = (page, top) => page.evaluate(`document.querySelector(".waiting").scrollTop = ${top}`);
/** Room to scroll under the last row, as more rows after it would give. */
const roomBelow = (page) => page.addStyleTag({ content: '.waiting::after { content: ""; display: block; height: 400px; }' });

scene("a scroll that leaves Not now under the pointer does not refuse the next pick in its times; one that brings another row under it does", async (open) => {
  const page = await open(twoFinished());
  await page.setViewportSize({ width: 1200, height: 420 });
  await roomBelow(page);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  // The row high in the list, with room to scroll back: its times open below it, in view.
  const lift = await notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 10);
  await scrollTo(page, lift);
  await settle(page);
  const [x, y] = centre(await notNow.boundingBox());
  await page.mouse.move(x, y);
  await settle(page);
  await page.mouse.click(x, y);
  await expect.poll(() => row.locator(".wait-snooze-menu").isVisible()).toBe(true);
  // The list scrolls a few pixels under the still pointer, as a browser does to bring a focused button into view: the
  // pointer is still on Not now, so the pick right after it is not refused.
  const before = await page.evaluate(`document.querySelector(".waiting").scrollTop`);
  expect(await scrollBy(page, -4)).toBe(before - 4);
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe("Not now");
  await row.getByRole("menuitem", { name: "In an hour" }).click();
  await expect.poll(() => snoozeCalls(page)).toHaveLength(1);
  expect((await snoozeCalls(page))[0]).toMatchObject({ name: "codex-r", waitId: "wait-A" });

  // A scroll that brings another row's button under the pointer is the rows moving: a click right after it sends
  // nothing, and one after a moment answers the row now there.
  const again = await open(twoFinished());
  await again.setViewportSize({ width: 1200, height: 300 });
  await roomBelow(again);
  await expect.poll(() => listed(again)).toEqual(["Review release PR", "Login bug"]);
  const upperYes = waitRow(again, "Review release PR").getByRole("button", { name: "Yes, go ahead", exact: true });
  const lowerYes = waitRow(again, "Login bug").getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(again, await upperYes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 20));
  await settle(again);
  const [ux, uy] = centre(await upperYes.boundingBox());
  const gap = (await lowerYes.boundingBox()).y - (await upperYes.boundingBox()).y;
  await again.mouse.move(ux, uy);
  const from = await again.evaluate(`document.querySelector(".waiting").scrollTop`);
  // WebKit scrolls by whole pixels.
  expect(Math.abs(await scrollBy(again, gap) - from - gap)).toBeLessThanOrEqual(1);
  expect(await again.evaluate(`document.elementFromPoint(${ux}, ${uy})?.closest(".wait-row")?.querySelector(".wait-task")?.textContent`)).toBe("Login bug");
  await again.mouse.click(ux, uy);
  await expect.poll(() => waitRow(again, "Login bug").locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(again)).toHaveLength(0);
  await settle(again);
  await again.mouse.click(ux, uy);
  await expect.poll(() => replyCalls(again)).toHaveLength(1);
  expect((await replyCalls(again))[0]).toMatchObject({ name: "claude-s", waitId: "wait-S", text: "Yes, go ahead" });
});

scene("a press after a scroll and before the scroll's event, on the row the scroll brought under the pointer, sends nothing", async (open) => {
  const page = await open(twoFinished());
  await roomBelow(page);
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const upperYes = waitRow(page, "Review release PR").getByRole("button", { name: "Yes, go ahead", exact: true });
  const lowerYes = waitRow(page, "Login bug").getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(page, await upperYes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 20));
  await settle(page);
  const [ux, uy] = centre(await upperYes.boundingBox());
  const gap = (await lowerYes.boundingBox()).y - (await upperYes.boundingBox()).y;
  await page.mouse.move(ux, uy);
  await settle(page);
  // The scroll and the press in one go: the browser sends the scroll's event at its next frame, after the press (Codex
  // saw this in WebKit, where the reply went to Login bug).
  const pressed = await page.evaluate(`(() => {
    const s = document.querySelector(".waiting");
    let scrolledFirst = false;
    s.addEventListener("scroll", () => { scrolledFirst = true; }, { once: true });
    s.scrollTop += ${gap};
    const b = document.elementFromPoint(${ux}, ${uy});
    const init = { bubbles: true, cancelable: true, composed: true, clientX: ${ux}, clientY: ${uy}, button: 0, detail: 1, pointerId: 1, pointerType: "mouse", isPrimary: true };
    b.dispatchEvent(new PointerEvent("pointerdown", { ...init, buttons: 1 }));
    b.dispatchEvent(new PointerEvent("pointerup", init));
    b.dispatchEvent(new MouseEvent("click", init));
    return [b.closest(".wait-row")?.querySelector(".wait-task")?.textContent, b.textContent, scrolledFirst];
  })()`);
  expect(pressed).toEqual(["Login bug", "Yes, go ahead", false]);
  await expect.poll(() => waitRow(page, "Login bug").locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
  // Its event, when it comes, changes nothing: once settled, a press there answers Login bug.
  await settle(page);
  await page.mouse.click(ux, uy);
  await expect.poll(() => replyCalls(page)).toHaveLength(1);
  expect((await replyCalls(page))[0]).toMatchObject({ name: "claude-s", waitId: "wait-S", text: "Yes, go ahead" });
});

scene("a scroll under a pointer resting beside a row's buttons is the rows moving: a press just after, on the button it brought there, sends nothing", async (open) => {
  const page = await open(twoFinished({ lower: { ask: { ...asked, options: [asked.options[0], asked.options[2]] } } }));
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const [yes, stop] = [0, 1].map((i) => row.locator(".ask-option").nth(i));
  await scrollTo(page, await stop.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 60));
  await settle(page);
  // The long option starts the line under Stable.
  const [s, y] = [await stop.boundingBox(), await yes.boundingBox()];
  expect(Math.abs(s.x - y.x)).toBeLessThan(2);
  const gap = Math.round(s.y - y.y);
  expect(gap).toBeGreaterThan(10);
  expect(await page.evaluate(`document.querySelector(".waiting").scrollTop`)).toBeGreaterThanOrEqual(gap);
  // The pointer rests just left of the long option, on the row and on no button.
  const sy = s.y + s.height / 2;
  await page.mouse.move(s.x - 1, sy);
  expect(await page.evaluate(`!!document.elementFromPoint(${s.x - 1}, ${sy})?.closest("button")`)).toBe(false);
  await settle(page);
  // The list scrolls back a line: Stable comes where the long option was, a few pixels right of the pointer.
  await scrollBy(page, -gap);
  expect(await page.evaluate(`document.elementFromPoint(${s.x + 3}, ${sy})?.textContent`)).toBe("Stable");
  await page.mouse.click(s.x + 3, sy);
  await expect.poll(() => row.locator(".ask-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await answerCalls(page)).toHaveLength(0);
});

scene("a scroll that leaves an option under the pointer is the rows moving: the one above, pressed just after beside it, sends nothing", async (open) => {
  const page = await open(twoFinished({ lower: { ask: { ...asked, options: [asked.options[0], asked.options[2]] } } }));
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const stop = row.locator(".ask-option").nth(1);
  await scrollTo(page, await stop.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 60));
  await settle(page);
  // The pointer rests low on the long option; the list scrolls back far enough to leave it there, and Stable comes where
  // its top was.
  const s = await stop.boundingBox();
  const [px, py] = [s.x + 8, s.y + s.height - 3];
  const d = Math.round(s.height - 6);
  await page.mouse.move(px, py);
  await settle(page);
  await scrollBy(page, -d);
  const at = (x, y) => page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`);
  expect(await at(px, py)).toBe(asked.options[2]);
  expect(await at(px, py - 10)).toBe("Stable");
  await page.mouse.click(px, py - 10);
  await expect.poll(() => row.locator(".ask-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await answerCalls(page)).toHaveLength(0);
});

scene("an answer button spares no scroll: Yes, kept under the pointer by a small scroll and pressed at once, sends nothing", async (open) => {
  const page = await open(twoFinished());
  await roomBelow(page);
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const yes = row.getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(page, await yes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 60));
  await settle(page);
  const [x, y] = centre(await yes.boundingBox());
  await page.mouse.move(x, y);
  await settle(page);
  await scrollBy(page, -4);
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe("Yes, go ahead");
  await page.mouse.click(x, y);
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a scroll spared for Not now is not spared once its row shows another wait: Not now pressed just after says the list changed", async (open) => {
  const page = await open(twoFinished());
  await roomBelow(page);
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  await scrollTo(page, await notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 60));
  await settle(page);
  const [x, y] = centre(await notNow.boundingBox());
  await page.mouse.move(x, y);
  await settle(page);
  await scrollBy(page, -4);
  // Another wait in the same row, drawn the same, before the press.
  await emitAgents(page, `(a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S2" } : a`);
  await page.waitForTimeout(100);
  await page.mouse.click(x, y);
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await row.locator(".wait-snooze-menu").isVisible()).toBe(false);
});

scene("Not now pressed again just after a scroll that moved the rows says so and closes its times, as a second press would", async (open) => {
  const page = await open(twoFinished());
  await roomBelow(page);
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  await scrollTo(page, await notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 60));
  await settle(page);
  await pressQuiet(row, "Not now");
  await expect.poll(() => row.locator(".wait-snooze-menu").isVisible()).toBe(true);
  // The pointer leaves Not now and the list scrolls a little under it: the rows moved, for Not now too.
  await page.mouse.move(...centre(await row.locator(".wait-task").boundingBox()));
  await settle(page);
  await scrollBy(page, -4);
  await page.mouse.click(...centre(await notNow.boundingBox()));
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await row.locator(".wait-snooze-menu").isVisible()).toBe(false);
  expect(await snoozeCalls(page)).toHaveLength(0);
});

for (const [press, kept] of [["Send", "sends nothing"], ["Cancel", "keeps the draft"]]) {
  scene(`a press on the next row's draft ${press} just as a menu above closes (its wait replaced) or leaves with its row ${kept}`, async (open) => {
    const page = await open(twoFinished());
    await page.setViewportSize({ width: 1200, height: 600 });
    await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
    const [upper, lower] = [waitRow(page, "Review release PR"), waitRow(page, "Login bug")];
    await scrollTo(page, await upper.evaluate((r) => r.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 10));
    await openReply(lower);
    await lower.getByRole("textbox").fill("half a thought");
    const target = lower.getByRole("button", { name: press, exact: true });
    const notNow = upper.getByRole("button", { name: "Not now", exact: true });
    await notNow.scrollIntoViewIfNeeded();
    await settle(page);
    await pressQuiet(upper, "Not now");
    await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(true);
    // The upper row's times open over the rows below; in a narrow sidebar, at some hours, over this button. A click
    // aimed at one of them as they close lands here: the menu closing counts as the rows moving, for Send and Cancel
    // too, wherever the times lay.
    const [x, y] = centre(await target.boundingBox());
    await page.mouse.move(x, y);
    await settle(page);
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, wait_id: "wait-A2" } : a`);
    await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(false);
    await page.mouse.click(x, y);
    await expect.poll(() => lower.locator(".wait-reply-status").allTextContents()).toContainEqual(expect.stringMatching(/list just changed\. nothing was sent/i));
    expect(await replyCalls(page)).toHaveLength(0);
    expect(await lower.getByRole("textbox").inputValue()).toBe("half a thought");
    // The menu opened again, then its whole row leaves the list (snoozed elsewhere): the menu goes with it and uncovers
    // what lay under it, while the rows below keep their places.
    await settle(page);
    await pressQuiet(upper, "Not now");
    await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(true);
    await page.mouse.move(...centre(await target.boundingBox()));
    await settle(page);
    await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, snoozed_until: ${nowSecs()} + 3600 } : a`);
    await expect.poll(() => listed(page)).toEqual(["Login bug"]);
    await page.mouse.click(...centre(await target.boundingBox()));
    await expect.poll(() => replyCalls(page)).toHaveLength(0);
    await page.waitForTimeout(200);
    expect(await replyCalls(page)).toHaveLength(0);
    expect(await lower.getByRole("textbox").inputValue()).toBe("half a thought");
    if (press !== "Send") return;
    // Kept, the draft is sent by a press once the rows have settled.
    await settle(page);
    await page.mouse.click(...centre(await target.boundingBox()));
    await expect.poll(() => replyCalls(page)).toHaveLength(1);
    expect((await replyCalls(page))[0]).toMatchObject({ name: "claude-s", text: "half a thought" });
  });
}

scene("a menu whose row was reordered and then leaves the list is still a menu going: the next row's draft Send pressed at once sends nothing", async (open) => {
  const sample = twoFinished();
  sample.agents.push({ ...agentView("codex-m", "Middle", "needs_reply"), status_since: 15, turn_done: true, wait_kind: "turn_done",
    wait_id: "wait-M", session_id: "session-M", pane_id: "%15", last_message: "Should I keep going?" });
  sample.file.tasks = sample.file.tasks.map((t) => t.id === "t-solo" ? { ...t, agents: ["claude-s", "codex-m"] } : t);
  const page = await open(sample);
  await page.setViewportSize({ width: 1200, height: 700 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Middle", "Login bug"]);
  const [middle, lower] = [waitRow(page, "Middle"), waitRow(page, "Login bug")];
  await openReply(lower);
  await lower.getByRole("textbox").fill("half a thought");
  const notNow = middle.getByRole("button", { name: "Not now", exact: true });
  await notNow.scrollIntoViewIfNeeded();
  await settle(page);
  await pressQuiet(middle, "Not now");
  await expect.poll(() => middle.locator(".wait-snooze-menu").isVisible()).toBe(true);
  // The first wait moves to the end: with the pointer elsewhere the rows are reordered, the menu open, and settle.
  await away(page);
  await emitAgents(page, `(a) => a.name === "codex-r" ? { ...a, status_since: 30 } : a`);
  await expect.poll(() => listed(page)).toEqual(["Middle", "Login bug", "Review release PR"]);
  expect(await middle.locator(".wait-snooze-menu").isVisible()).toBe(true);
  await settle(page);
  const send = lower.getByRole("button", { name: "Send", exact: true });
  await page.mouse.move(...centre(await send.boundingBox()));
  await settle(page);
  // Then the menu's row leaves the list, open, and Send is pressed at once where it now is.
  await emitAgents(page, leaves("codex-m"));
  await expect.poll(() => listed(page)).toEqual(["Login bug", "Review release PR"]);
  await page.mouse.click(...centre(await send.boundingBox()));
  await page.waitForTimeout(200);
  expect(await replyCalls(page)).toHaveLength(0);
  expect(await lower.getByRole("textbox").inputValue()).toBe("half a thought");
});

for (const width of [248, 180]) {
  scene(`at ${width} px, Tab out of the times opened from the keyboard closes them: focus never rests on the next row's answer under them`, async (open) => {
    const page = await open(twoFinished());
    await page.setViewportSize({ width: 1200, height: 700 });
    await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: ${width}, sidebar: 100 }))`);
    await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
    const upper = waitRow(page, "Review release PR");
    await upper.getByRole("button", { name: "Not now", exact: true }).focus();
    await settle(page);
    await page.keyboard.press("Enter");
    await expect.poll(() => upper.locator(".wait-snooze-menu").isVisible()).toBe(true);
    // Through the times and on: once focus is past them they are closed, and what has it is in sight.
    const where = () => page.evaluate(() => {
      const a = document.activeElement;
      const b = a.getBoundingClientRect();
      const top = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
      return { row: a.closest(".wait-row")?.querySelector(".wait-task")?.textContent ?? null, inNotNow: !!a.closest(".wait-snooze"),
        button: a.tagName === "BUTTON", text: a.textContent, covered: !a.contains(top),
        open: !!document.querySelector(".wait-snooze-menu:not([hidden])") };
    });
    let at = await where();
    for (let i = 0; i < 12 && !(at.row === "Login bug" && at.button); i++) {
      await pressTab(page);
      at = await where();
      if (!at.inNotNow) {
        expect(at.open, `focus on ${at.text}`).toBe(false);
        expect(at.covered, `focus on ${at.text}`).toBe(false);
      }
    }
    expect(at.row).toBe("Login bug");
    // Return answers the row whose button is in sight and has the focus.
    await page.keyboard.press("Enter");
    await expect.poll(() => replyCalls(page)).toHaveLength(1);
    expect((await replyCalls(page))[0]).toMatchObject({ name: "claude-s", waitId: "wait-S", text: at.text });
  });
}

for (const [width, size] of [[180, 100], [180, 150], [248, 150]]) {
  scene(`at ${width} px and ${size} % text the reply editor fits the sidebar: opening it makes nothing scroll sideways`, async (open) => {
    const page = await open(twoFinished());
    await page.setViewportSize({ width: 1200, height: 700 });
    await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: ${width}, sidebar: ${size} }))`);
    await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
    const lower = waitRow(page, "Login bug");
    const reply = opener(lower);
    const side = page.locator(".waiting");
    const sideways = () => side.evaluate((s) => s.scrollWidth - s.clientWidth);
    // At 180 px and 150 % a task row's state already reaches 2 px past the edge, before any editor opens.
    const before = await sideways();
    if (size === 100) expect(before).toBe(0);
    await reply.scrollIntoViewIfNeeded();
    await settle(page);
    await reply.click();
    await expect.poll(() => lower.locator(".wait-reply-form").isVisible()).toBe(true);
    expect(await sideways()).toBeLessThanOrEqual(before);
    const [box, form] = [await side.boundingBox(), await lower.locator(".wait-reply-form").boundingBox()];
    expect(form.x + form.width).toBeLessThanOrEqual(box.x + box.width + 1);
  });
}

scene("Show all from the keyboard takes it to the first sign-off it shows; Show fewer stays in view", async (open) => {
  const sample = twoFinished();
  const many = Array.from({ length: 30 }, (_, n) => task(`t-many-${n}`, `Signed task ${n}`, 10 + n, []));
  sample.file.tasks.push(...many);
  sample.signoffs = many.map((t, i) => ({ task_id: t.id, task: t.name, at: nowSecs() - 3600 * (40 - i), by: `claude-${i}`, checked: "Ran the tests" }));
  const page = await open(sample);
  await page.setViewportSize({ width: 1200, height: 400 });
  const rows = page.locator(".signoff-row");
  await expect.poll(() => rows.count()).toBe(3);
  // The terminal in front takes the keyboard once, as it starts: before that, the Enter below could go to it.
  await expect.poll(() => page.evaluate("document.activeElement?.className")).toContain("xterm-helper-textarea");
  const more = page.locator(".signoff-more");
  await more.focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => rows.count()).toBe(30);
  expect(await page.evaluate(`document.activeElement?.closest(".signoff-row")?.querySelector(".wait-task")?.textContent`)).toBe("Signed task 26");
  // At the foot of all thirty, folded from the keyboard: the toggle, now under the newest three, is in view. As in
  // WebKit, the list does not hold the toggle in place when the rows above it go.
  await page.evaluate(`document.querySelector(".waiting").style.overflowAnchor = "none"`);
  await more.focus();
  expect(await more.textContent()).toBe("Show fewer");
  await page.keyboard.press("Enter");
  await expect.poll(() => rows.count()).toBe(3);
  await settle(page);
  const [side, toggle] = [await page.locator(".waiting").boundingBox(), await more.boundingBox()];
  expect(toggle.y).toBeGreaterThanOrEqual(side.y - 1);
  expect(toggle.y + toggle.height).toBeLessThanOrEqual(side.y + side.height + 1);
});

scene("in the narrowest sidebar at the largest text the times stay inside the sidebar, their labels whole", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebarWidth: 180, sidebar: 150 }))`);
  const row = waitRow(page, "Review release PR");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  await notNow.scrollIntoViewIfNeeded();
  await settle(page);
  await pressQuiet(row, "Not now");
  const items = row.getByRole("menuitem");
  await expect.poll(() => items.count()).toBeGreaterThan(1);
  const side = await page.locator(".waiting").boundingBox();
  for (const item of await items.all()) {
    const [box, whole] = [await item.boundingBox(), await item.evaluate((i) => i.scrollWidth <= i.clientWidth)];
    expect(box.x, await item.textContent()).toBeGreaterThanOrEqual(side.x - 1);
    expect(box.x + box.width, await item.textContent()).toBeLessThanOrEqual(side.x + side.width + 1);
    expect(whole, await item.textContent()).toBe(true);
    // On top: the row below does not cover it.
    expect(await item.evaluate((i) => { const b = i.getBoundingClientRect(); return i.contains(document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2)); }), await item.textContent()).toBe(true);
  }
});

scene("a scroll that leaves Yes under the pointer after its row's wait was replaced spares nothing: the press right after sends nothing", async (open) => {
  const page = await open(twoFinished());
  await roomBelow(page);
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Login bug");
  const yes = row.getByRole("button", { name: "Yes, go ahead", exact: true });
  await scrollTo(page, await yes.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 60));
  await settle(page);
  const [x, y] = centre(await yes.boundingBox());
  await page.mouse.move(x, y);
  await settle(page);
  // Another wait in the same row, drawn the same: the buttons stay, nothing moves.
  const button = await yes.elementHandle();
  await emitAgents(page, `(a) => a.name === "claude-s" ? { ...a, wait_id: "wait-S2" } : a`);
  await settle(page);
  expect(await button.evaluate((b) => b.isConnected)).toBe(true);
  await scrollBy(page, -4);
  expect(await page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`)).toBe("Yes, go ahead");
  await page.mouse.click(x, y);
  await expect.poll(() => row.locator(".wait-reply-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await replyCalls(page)).toHaveLength(0);
});

scene("a scroll that leaves one of the times under the pointer spares nothing: the one beside it, picked just after, snoozes nothing", async (open) => {
  const page = await open(twoFinished());
  await roomBelow(page);
  await page.setViewportSize({ width: 1200, height: 300 });
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  await scrollTo(page, await notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top - 20));
  await settle(page);
  await pressQuiet(row, "Not now");
  const hour = row.getByRole("menuitem", { name: "In an hour" });
  await expect.poll(() => hour.isVisible()).toBe(true);
  const h = await hour.boundingBox();
  const x = h.x + h.width / 2;
  await page.mouse.move(x, h.y + 2);
  await settle(page);
  // The list scrolls under the pointer, which stays on In an hour; where the rest of it was is now the next time.
  const d = Math.round(h.height - 4);
  const from = await page.evaluate(`document.querySelector(".waiting").scrollTop`);
  expect(await scrollBy(page, d)).toBe(from + d);
  const at = (y) => page.evaluate(`document.elementFromPoint(${x}, ${y})?.textContent`);
  expect(await at(h.y + 2)).toBe("In an hour");
  const next = await at(h.y + h.height - 2);
  expect(next).not.toBe("In an hour");
  expect(await row.getByRole("menuitem").allTextContents()).toContain(next);
  await page.mouse.click(x, h.y + h.height - 2);
  await expect.poll(() => row.locator(".wait-snooze-status").textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await snoozeCalls(page)).toHaveLength(0);
});

scene("at the largest sidebar text the times open where they fit as drawn, or else on the side with more room, where they scroll; the list does not", async (open) => {
  const page = await open(twoFinished());
  await roomBelow(page);
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await page.evaluate(`import("/src/fontsize.ts").then((m) => m.setFontSizes({ sidebar: 150 }))`);
  const row = waitRow(page, "Login bug");
  const notNow = row.getByRole("button", { name: "Not now", exact: true });
  const menu = row.locator(".wait-snooze-menu");
  // In view and settled first: a press right after the list scrolled is refused (onetap.ts).
  await notNow.scrollIntoViewIfNeeded();
  await settle(page);
  await pressQuiet(row, "Not now");
  await expect.poll(() => menu.isVisible()).toBe(true);
  // Drawn half as tall again as its own size says.
  const [drawn, own] = await menu.evaluate((m) => [m.getBoundingClientRect().height, m.offsetHeight]);
  expect(drawn).toBeGreaterThan(own * 1.3);
  await settle(page);
  await notNow.click();
  await expect.poll(() => menu.isVisible()).toBe(false);
  // Room above between the two, and almost none below (a short window first, so that the list can scroll that far).
  await page.setViewportSize({ width: 1200, height: 400 });
  const above = () => notNow.evaluate((b) => b.getBoundingClientRect().top - document.querySelector(".waiting").getBoundingClientRect().top);
  const want = (drawn + own) / 2;
  for (let i = 0; i < 3; i++) await scrollTo(page, await page.evaluate(`document.querySelector(".waiting").scrollTop`) + (await above() - want) * own / drawn);
  expect(await above()).toBeGreaterThan(own + 4);
  expect(await above()).toBeLessThan(drawn - 4);
  const room = await notNow.evaluate((b) => document.querySelector(".waiting").getBoundingClientRect().bottom - b.getBoundingClientRect().bottom);
  await page.setViewportSize({ width: 1200, height: Math.round(400 - room + 4) });
  expect(await above()).toBeLessThan(drawn - 4);
  await settle(page);
  const scrolled = await page.evaluate(`document.querySelector(".waiting").scrollTop`);
  await pressQuiet(row, "Not now");
  await expect.poll(() => menu.isVisible()).toBe(true);
  expect(await menu.getAttribute("class")).toContain("up");
  const [side, times] = [await page.locator(".waiting").boundingBox(), await menu.boundingBox()];
  expect(times.y).toBeGreaterThanOrEqual(side.y - 1);
  // Its first and last times are both reached there.
  for (const item of [menu.getByRole("menuitem").last(), menu.getByRole("menuitem").first()]) {
    await item.scrollIntoViewIfNeeded();
    const at = await item.boundingBox();
    expect(at.y).toBeGreaterThanOrEqual(times.y - 1);
    expect(at.y + at.height).toBeLessThanOrEqual(times.y + times.height + 1);
  }
  expect(await page.evaluate(`document.querySelector(".waiting").scrollTop`)).toBe(scrolled);
});

scene("a Not now pick refused because the rows moved closes the times, so the row's message is in sight", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  await settle(page);
  const row = waitRow(page, "Review release PR");
  await pressQuiet(row, "Not now");
  await settle(page);
  // The other row leaves while the times are open and the pointer is elsewhere: a pick right after it sends nothing.
  await away(page);
  await emitAgents(page, leaves("claude-s"));
  await expect.poll(() => listed(page)).toEqual(["Review release PR"]);
  await row.getByRole("menuitem", { name: "In an hour" }).click();
  const status = row.locator(".wait-snooze-status");
  await expect.poll(() => status.textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await row.locator(".wait-snooze-menu").isVisible()).toBe(false);
  // Nothing lies over it.
  const [sx, sy] = centre(await status.boundingBox());
  expect(await page.evaluate(`!!document.elementFromPoint(${sx}, ${sy})?.closest(".wait-snooze-status")`)).toBe(true);
  expect(await snoozeCalls(page)).toHaveLength(0);

  // At the foot of a short sidebar the times open upwards; the message is in sight there too, over the row's own words and
  // title. The window is just tall enough to show the row down to the first line of its words.
  const atFoot = async (page, row) => {
    await page.setViewportSize({ width: 1200, height: 480 });
    await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
    const below = await row.locator(".wait-what").evaluate((e) => document.querySelector(".waiting").getBoundingClientRect().bottom - e.getBoundingClientRect().top - 19);
    await page.setViewportSize({ width: 1200, height: Math.round(480 - below) });
    await settle(page);
  };
  const three = twoFinished();
  three.agents.push(agentView("qwen-r", "Smoke tests", "idle", "qwen"));
  three.file.tasks[0].agents.push("qwen-r");
  const low = await open(three);
  const lowRow = waitRow(low, "Login bug");
  await atFoot(low, lowRow);
  await pressQuiet(lowRow, "Not now");
  await expect.poll(() => lowRow.locator(".wait-snooze-menu").getAttribute("class")).toContain("up");
  await settle(low);
  await away(low);
  await emitAgents(low, `(a) => a.name === "qwen-r" ? { ...a, status: "needs_reply", status_since: 30, turn_done: true, wait_kind: "turn_done", wait_id: "wait-Q", session_id: "session-Q", pane_id: "%9", last_message: "They pass." } : a`);
  await expect.poll(() => listed(low)).toEqual(["Review release PR", "Login bug", "Smoke tests"]);
  await lowRow.getByRole("menuitem", { name: "In an hour" }).click();
  const lowStatus = lowRow.locator(".wait-snooze-status");
  await expect.poll(() => lowStatus.textContent()).toMatch(/list just changed\. nothing was sent/i);
  const side = await low.locator(".waiting").boundingBox();
  await expect.poll(async () => { const b = await lowStatus.boundingBox(); return b.y >= side.y && b.y + b.height <= side.y + side.height + 1; }).toBe(true);

  // So is the backend's own refusal, when the wait changed before the list heard of it.
  const late = await open({ ...twoFinished(), snoozeError: "stale_wait" });
  const lateRow = waitRow(late, "Login bug");
  await atFoot(late, lateRow);
  await pressQuiet(lateRow, "Not now");
  await expect.poll(() => lateRow.locator(".wait-snooze-menu").getAttribute("class")).toContain("up");
  await settle(late);
  await lateRow.getByRole("menuitem", { name: "In an hour" }).click();
  const lateStatus = lateRow.locator(".wait-snooze-status");
  await expect.poll(() => lateStatus.textContent()).toMatch(/the wait changed\. nothing was snoozed/i);
  expect(await snoozeCalls(late)).toHaveLength(1);
  const lateSide = await late.locator(".waiting").boundingBox();
  await expect.poll(async () => { const b = await lateStatus.boundingBox(); return b.y >= lateSide.y && b.y + b.height <= lateSide.y + lateSide.height + 1; }).toBe(true);

  // And a failure: the sidebar's footer says it in full, and the rows stay where they are when it takes its room.
  const failed = await open({ ...twoFinished(), snoozeError: "disk full" });
  await failed.setViewportSize({ width: 1200, height: 480 });
  await expect.poll(() => listed(failed)).toEqual(["Review release PR", "Login bug"]);
  const failedRow = waitRow(failed, "Login bug");
  const failedNotNow = failedRow.getByRole("button", { name: "Not now", exact: true });
  await failedNotNow.scrollIntoViewIfNeeded();
  const failedRoom = await failedNotNow.evaluate((b) => document.querySelector(".waiting").getBoundingClientRect().bottom - b.getBoundingClientRect().bottom);
  await failed.setViewportSize({ width: 1200, height: Math.round(480 - failedRoom + 4) });
  await settle(failed);
  await pressQuiet(failedRow, "Not now");
  await expect.poll(() => failedRow.locator(".wait-snooze-menu").isVisible()).toBe(true);
  await settle(failed);
  // Not its width, as Not now leaves the age's place when the pointer goes.
  const failedAt = async () => { const { x, y } = await failedRow.locator(".wait-task").boundingBox(); return { x, y }; };
  const stood = await failedAt();
  await failedRow.getByRole("menuitem", { name: "In an hour" }).click();
  const failedStatus = failedRow.locator(".wait-snooze-status");
  await expect.poll(() => failedStatus.textContent()).toMatch(/could not snooze it/i);
  await expect.poll(() => failed.locator(".sidebar-error", { hasText: "disk full" }).isVisible()).toBe(true);
  await failed.waitForTimeout(100);
  expect(await failedAt()).toEqual(stood);

  // So is Not now's own refusal, for a reply typed and not sent.
  const drafted = await open(twoFinished());
  await drafted.setViewportSize({ width: 1200, height: 480 });
  await expect.poll(() => listed(drafted)).toEqual(["Review release PR", "Login bug"]);
  const draftRow = waitRow(drafted, "Review release PR");
  await openReply(draftRow);
  await draftRow.getByRole("textbox", { name: "Reply text" }).fill("Build the beta first");
  // The window just tall enough for the field and the message under it, once they lie over the row's words.
  const draftRoom = await draftRow.locator(".wait-words").evaluate((b) => document.querySelector(".waiting").getBoundingClientRect().bottom - b.getBoundingClientRect().top - 109);
  await drafted.setViewportSize({ width: 1200, height: Math.round(480 - draftRoom + 4) });
  await settle(drafted);
  await pressQuiet(draftRow, "Not now");
  const draftStatus = draftRow.locator(".wait-snooze-status");
  await expect.poll(() => draftStatus.textContent()).toMatch(/send or cancel the reply you started first/i);
  const draftSide = await drafted.locator(".waiting").boundingBox();
  await expect.poll(async () => { const b = await draftStatus.boundingBox(); return b.y >= draftSide.y && b.y + b.height <= draftSide.y + draftSide.height + 1; }).toBe(true);
  expect(await snoozeCalls(drafted)).toHaveLength(0);

  // And Not now's own refusal when the rows just moved.
  const moved = await open(twoFinished());
  const movedRow = waitRow(moved, "Review release PR");
  await atFoot(moved, movedRow);
  await emitAgents(moved, leaves("claude-s"));
  await expect.poll(() => listed(moved)).toEqual(["Review release PR"]);
  await pressQuiet(movedRow, "Not now");
  const movedStatus = movedRow.locator(".wait-snooze-status");
  await expect.poll(() => movedStatus.textContent()).toMatch(/list just changed\. nothing was sent/i);
  expect(await movedRow.locator(".wait-snooze-menu").isVisible()).toBe(false);
  const movedSide = await moved.locator(".waiting").boundingBox();
  await expect.poll(async () => { const b = await movedStatus.boundingBox(); return b.y >= movedSide.y && b.y + b.height <= movedSide.y + movedSide.height + 1; }).toBe(true);
});

scene("a Waiting row's title shares its line with the dot and the age alone, which Not now lies over; it comes after the answers, also from the keyboard", async (open) => {
  const page = await open(twoFinished());
  await expect.poll(() => listed(page)).toEqual(["Review release PR", "Login bug"]);
  const row = waitRow(page, "Review release PR");
  expect(await row.locator(".wait-head").getByRole("button").count()).toBe(0);
  // Reading and Tab order: the answers, then Not now.
  expect(await row.getByRole("button").allTextContents()).toEqual(["Yes, go ahead", "No…", "Not now"]);
  await row.hover();
  await settle(page);
  const [title, age, head, notNow] = await Promise.all([".wait-task", ".wait-age", ".wait-head", ".wait-snooze-open"].map((part) => row.locator(part).boundingBox()));
  expect(notNow.x).toBeGreaterThanOrEqual(title.x + title.width);
  expect(Math.abs(centre(notNow)[1] - centre(age)[1])).toBeLessThan(2);
  expect(title.width).toBeGreaterThan(head.width - 100);
  expect(await row.locator(".wait-task").evaluate((t) => t.scrollWidth <= t.clientWidth)).toBe(true);
  await shot(page, "waiting-title-line");
  await opener(row).focus();
  await pressTab(page);
  expect(await page.evaluate("document.activeElement?.textContent")).toBe("Not now");
  await settle(page);
  await page.keyboard.press("Enter");
  await expect.poll(() => row.locator(".wait-snooze-menu").isVisible()).toBe(true);
  // An approval has no answers here: Not now alone.
  const approving = state();
  approving.agents = approving.agents.map((a) => a.name === "codex-r" ? { ...a, wait_id: "wait-P" } : a);
  const approval = await open(approving);
  const asks = waitRow(approval, "Review release PR");
  await expect.poll(() => asks.getByRole("button").allTextContents()).toEqual(["Not now"]);
});

scene("tasks awaiting a sign-off take one line each, newest first, three until Show all, with where to sign said once", async (open) => {
  const sample = twoFinished();
  const old = [1, 2, 3, 4, 5].map((n) => task(`t-old-${n}`, `Old task number ${n} with a long name`, 10 + n, []));
  sample.file.tasks.push(...old);
  sample.signoffs = old.map((t, i) => ({ task_id: t.id, task: t.name, at: nowSecs() - 86400 * (9 - i), by: `claude-${i}`,
    checked: "Built the iOS target, ran the login flow on two simulators and checked the crash log stayed empty" }));
  const page = await open(sample);
  const rows = page.locator(".signoff-row");
  await expect.poll(() => rows.count()).toBe(3);
  expect(await rows.locator(".wait-task").allTextContents()).toEqual(["Old task number 5 with a long name", "Old task number 4 with a long name", "Old task number 3 with a long name"]);
  for (const box of await rows.evaluateAll((all) => all.map((r) => r.getBoundingClientRect().height))) expect(box).toBeLessThan(30);
  expect(await page.locator(".waiting .signoff-how").count()).toBe(1);
  expect(await rows.first().getAttribute("title")).toContain("shifu sign --master --task t-old-5 WHAT-YOU-CHECKED");
  // Still read-only: Open is each row's one button.
  expect(await rows.first().getByRole("button").allTextContents()).toEqual(["Open"]);
  const more = page.locator(".signoff-more");
  expect(await more.textContent()).toBe("Show all 5");
  await shot(page, "signoffs-three");
  await more.click();
  await expect.poll(() => rows.count()).toBe(5);
  expect(await rows.locator(".wait-task").last().textContent()).toBe("Old task number 1 with a long name");
  expect(await more.textContent()).toBe("Show fewer");
  expect(await more.getAttribute("aria-expanded")).toBe("true");
  await more.click();
  await expect.poll(() => rows.count()).toBe(3);
  expect(await page.evaluate("Object.keys(window.__calls).filter((c) => /sign/.test(c) && c !== 'signoffs_awaiting')")).toEqual([]);

  // Hidden again in Appearance (#471, the default) while all five show: the heading, the sign line and Show all go
  // with the rows, and a change of the sign-offs reads nothing. Shown again, the newest three come back, folded.
  await more.click();
  await expect.poll(() => rows.count()).toBe(5);
  // The heading, the sign line, five rows and Show fewer.
  const signoffParts = () => page.evaluate(`[...document.querySelectorAll(".waiting > *")]
    .filter((e) => e.matches(".signoff-row, .signoff-how, .signoff-more") || (e.matches(".wait-group") && /sign-off/.test(e.textContent))).length`);
  expect(await signoffParts()).toBe(8);
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "appearance"))`);
  const toggle = page.getByRole("checkbox", { name: "Show sign-offs in the sidebar" });
  await toggle.uncheck();
  await expect.poll(signoffParts).toBe(0);
  expect(await listed(page)).toEqual(["Review release PR", "Login bug"]);
  const reads = await page.evaluate("window.__calls.signoffs_awaiting.length");
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("signoffs-changed", null))`);
  await settle(page);
  expect(await page.evaluate("window.__calls.signoffs_awaiting.length")).toBe(reads);
  expect(await signoffParts()).toBe(0);
  await toggle.check();
  await expect.poll(() => rows.count()).toBe(3);
  expect(await more.textContent()).toBe("Show all 5");
  expect(await page.locator(".waiting .signoff-how").count()).toBe(1);
  // The same while a search hides the list: once it is cleared, the newest three, folded.
  await more.evaluate((b) => b.click());
  await expect.poll(() => rows.count()).toBe(5);
  const search = page.locator(".side-search-input");
  await search.fill("Login");
  await expect.poll(() => page.locator(".waiting").isVisible()).toBe(false);
  await toggle.uncheck();
  await toggle.check();
  await expect.poll(() => page.evaluate("window.__calls.signoffs_awaiting.length")).toBe(reads + 2);
  await search.fill("");
  await expect.poll(() => rows.count()).toBe(3);
  expect(await more.textContent()).toBe("Show all 5");
});

// Decision queue step 6 (Eddie, 2026-12-16): one daily summary at 09:00 of the waits over a day old; its click opens the
// oldest. The fixtures' waits began in 1970, so both are over a day old at the fixed clock (10:00, a start after 09:00).
const nudgeSends = (page) => page.evaluate("(window.__calls.notify_send ?? []).filter((c) => c.agent === '@nudge')");
const nudgeRemoves = (page) => page.evaluate("(window.__calls.notify_remove ?? []).filter((c) => c.agents.includes('@nudge'))");
/** The first check comes a minute after start: the clock is moved on a minute at a time until it has run (the page
 *  may still be setting up when it is first moved). */
const aMinuteOn = (page) => expect.poll(async () => {
  await page.clock.fastForward(61_000);
  return page.evaluate("(window.__calls.nudge_claim ?? []).length");
}).toBeGreaterThan(0);
const nudged = (day, current = "t-solo") => {
  const sample = twoFinished();
  sample.clock = new Date(2026, 11, 16, 10, 0).getTime();
  sample.nudgeHome = { day };
  sample.file.current = current;
  return sample;
};

scene("the daily nudge: a start after 09:00 sends the day's summary, and its click opens the oldest wait listed then", async (open) => {
  const page = await open(nudged("", "t-release"));
  expect(await nudgeSends(page)).toEqual([]);
  await aMinuteOn(page);
  await expect.poll(() => nudgeSends(page)).toEqual([{ agent: "@nudge", title: "Waiting for you · Dec 16", body: "2 waits over a day old" }]);
  expect(await page.evaluate("window.__state.nudgeHome.day")).toBe("2026-12-16");
  // The oldest is answered before the click: the click goes to the oldest still waiting, in another task.
  await emitAgents(page, leaves("codex-r"));
  await expect.poll(() => listed(page)).toEqual(["Login bug"]);
  expect(await nudgeRemoves(page)).toEqual([]);
  expect(await page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`)).toBe("t-release");
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "@nudge" }))`);
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((m) => [m.getCurrentId(), m.getActiveAgent()])`)).toEqual(["t-solo", "claude-s"]);
  expect(await nudgeSends(page)).toHaveLength(1);
});

scene("the daily nudge leaves Notification Center once no wait over a day old is left, and is sent once a day", async (open) => {
  const page = await open(nudged(""));
  expect(await nudgeSends(page)).toEqual([]);
  await aMinuteOn(page);
  await expect.poll(() => nudgeSends(page)).toHaveLength(1);
  await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("notify-jump", { agent: "@nudge" }))`);
  // The oldest is in a team task: its task comes up and the Answer drawer is given that conversation, as ⌘J does.
  await expect.poll(() => page.evaluate(`import("/src/store.ts").then((m) => m.getCurrentId())`)).toBe("t-release");
  await expect.poll(() => page.locator(".agent-drawer .agent-drawer-name").textContent()).toBe("Review release PR");
  // Sent again by a second window, or after a restart, the same day: nothing.
  const again = await open(nudged("2026-12-16"));
  await aMinuteOn(again);
  await expect.poll(() => again.evaluate("(window.__calls.nudge_claim ?? []).length")).toBe(1);
  expect(await nudgeSends(again)).toEqual([]);
  // A window that sent it: both waits are answered, and it is taken out.
  const third = await open(nudged("2026-12-15"));
  await aMinuteOn(third);
  await expect.poll(() => nudgeSends(third)).toHaveLength(1);
  await emitAgents(third, leaves("codex-r"));
  await expect.poll(() => listed(third)).toEqual(["Login bug"]);
  // As in WebKit, the list does not hold the row in place when one comes back above it.
  await third.evaluate(`document.querySelector(".waiting").style.overflowAnchor = "none"`);
  expect(await nudgeRemoves(third)).toEqual([]);
  await emitAgents(third, leaves("claude-s"));
  await expect.poll(() => nudgeRemoves(third)).toEqual([{ agents: ["@nudge"] }]);
});
