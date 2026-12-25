import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";
import { nextWaiting, waitingGroup, waitingList, waitingPresentation, waitingSummary, type Task } from "./tasks";
import { loadWaitingSeen, recordWaitingOpened, unseenWaitingAgent, WAITING_SEEN_KEY, type WaitingSeen } from "./waitingseen";

const agent = (name: string, overrides: Partial<AgentView> = {}): AgentView => ({
  name, kind: "codex", cwd: "/w", dir_name: "w", branch: null, title: null,
  status: "running", status_since: 1, last_message: null, exited: false, session_id: "s1", ...overrides,
});
const task: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a", "b"] };

describe("opening a waiting conversation", () => {
  // Until #422 an opened question left the list; it now stays, seen, until it is answered.
  it("keeps an opened question listed as seen, and the other conversation unseen", () => {
    const a = agent("a", { status: "needs_reply", mark: "parked", last_message: "继续吗？" });
    const b = agent("b", { status: "needs_approval", waiting_for: "允许执行吗？" });
    const seen = recordWaitingOpened({}, a);
    const rows = (list: ReturnType<typeof waitingList>) => list.map((row) => [row.agent.name, !!row.seen]);
    expect(rows(waitingList([task], [a, b], seen))).toEqual([["b", false], ["a", true]]);
    expect(a.last_message).toBe("继续吗？");
    expect(a.status).toBe("needs_reply");
    // A new turn that asks again is unseen.
    expect(rows(waitingList([task], [{ ...a, status_since: 2, mark: "new" }, b], seen))).toEqual([["b", false], ["a", false]]);
    // Answered: it leaves.
    expect(rows(waitingList([task], [{ ...a, status: "running", status_since: 3 }, b], seen))).toEqual([["b", false]]);
  });

  it("keeps opened async questions hidden through partial answers and shows a same-text new call", () => {
    const a = agent("a", { pending_questions: ["问题？", "另一问？"], pending_question_ids: ["call-a:0", "call-a:1"] });
    const seen = recordWaitingOpened({}, a);
    const partial = { ...a, pending_questions: ["另一问？"], pending_question_ids: ["call-a:1"] };
    expect(unseenWaitingAgent(partial, seen)).toBeNull();
    const fresh = { ...partial, pending_questions: ["另一问？", "问题？"], pending_question_ids: ["call-a:1", "call-b:0"] };
    const row = waitingList([task], [fresh], seen)[0];
    expect(row.agent.pending_questions).toEqual(["问题？"]);
    expect(row.agent.pending_question_ids).toEqual(["call-b:0"]);
  });

  it("persists identifiers across reload and separates a new session with the same name", () => {
    const a = agent("a", { pending_questions: ["private question text"], pending_question_ids: ["call-a:0"] });
    const stored = JSON.stringify(recordWaitingOpened({}, a));
    expect(stored).not.toContain("private question text");
    const recovered = loadWaitingSeen({ getItem: (key) => key === WAITING_SEEN_KEY ? stored : null });
    expect(unseenWaitingAgent(a, recovered)).toBeNull();
    expect(unseenWaitingAgent({ ...a, session_id: "s2" }, recovered)).not.toBeNull();
  });

  it("dismisses an opened finished reply, keeps an opened approval as seen, and changes no attention mark", () => {
    const done = agent("a", { status: "needs_reply", mark: "new", last_message: "已完成。" });
    expect(waitingList([task], [done], recordWaitingOpened({}, done))).toEqual([]);
    expect(done.mark).toBe("new");
    const approval = agent("a", { status: "needs_approval", waiting_for: "Bash：git push" });
    const rows = waitingList([task], [approval], recordWaitingOpened({}, approval));
    expect(rows.map((row) => [row.agent.name, row.seen])).toEqual([["a", true]]);
    expect(waitingPresentation(rows[0].agent).status).toBe("needs_approval");
    // Approved: it leaves; a later approval is unseen.
    const opened = recordWaitingOpened({}, approval);
    expect(waitingList([task], [{ ...approval, status: "running", status_since: 2 }], opened)).toEqual([]);
    expect(waitingList([task], [{ ...approval, status_since: 3, waiting_for: "Bash：npm publish" }], opened)[0].seen).toBeUndefined();
  });

  it("ignores malformed stored preferences", () => {
    expect(loadWaitingSeen({ getItem: () => "{" })).toEqual({});
    expect(loadWaitingSeen({ getItem: () => JSON.stringify({ a: { session: 1, keys: [] }, b: { session: "s", keys: [2] } }) })).toEqual({});
  });
});

describe("waiting store openings", () => {
  it("dismisses only on explicit opening and shows fresh questions on the active panel", async () => {
    const store = await import("./store");
    const a = agent("a", { pending_questions: ["问题？"], pending_question_ids: ["call-a:0"] });
    const b = agent("b", { pending_questions: ["别的问题？"], pending_question_ids: ["call-b:0"] });
    const task: Task = { id: "t", project: "/w", name: "Task", auto_name: false, created_at: 1, agents: ["a", "b"] };
    store.initSeen({});
    store.initWaitingOpened({});
    // The switch off: a question that was opened stays, as a seen row.
    store.setHideRead(false);
    store.setTaskFile({ tasks: [task], current: "t" });
    store.setAgents([a, b]);
    store.setActiveAgent("a");
    store.setWindowFocused(true);
    store.setAgents([a, b]);
    expect(store.getWaitingList().map((row) => row.agent.name)).toEqual(["a", "b"]);
    let persisted = {};
    store.onWaitingOpenedChange((next) => { persisted = next; });
    store.dismissWaitingFor("missing");
    expect(store.getWaitingList()).toHaveLength(2);
    store.dismissWaitingFor("a");
    // Opened, not answered (#422): still listed, in its place.
    const rows = () => store.getWaitingList().map((row) => [row.agent.name, !!row.seen]);
    expect(rows()).toEqual([["a", true], ["b", false]]);
    store.setCurrent(null);
    store.setCurrent("t");
    store.setAgents([a, b]);
    expect(rows()).toEqual([["a", true], ["b", false]]);
    store.initWaitingOpened(loadWaitingSeen({ getItem: () => JSON.stringify(persisted) }));
    store.setAgents([a, b]);
    expect(rows()).toEqual([["a", true], ["b", false]]);
    store.setAgents([{ ...a, pending_question_ids: ["new-call:0"] }, b]);
    expect(store.getWaitingList().map((row) => row.agent.name)).toEqual(["a", "b"]);
  });
});


describe("previously opened states", () => {
  it("shows a new question without reviving a previously opened approval", () => {
    const approved = agent("a", { status: "needs_approval", waiting_for: "旧批准" });
    const seen = recordWaitingOpened({}, approved);
    const newQuestion = { ...approved, pending_questions: ["新问题？", "另一问？"], pending_question_ids: ["call-new:0", "call-new:1"] };
    const task: Task = { id: "t", project: "/w", name: "Task", auto_name: false, created_at: 1, agents: ["a", "b"] };
    const otherApproval = agent("b", { status: "needs_approval", status_since: 20 });
    const rows = waitingList([task], [newQuestion, otherApproval], seen);
    expect(rows.map((row) => row.agent.name)).toEqual(["b", "a"]);
    expect(rows[1].agent.status).toBe("needs_approval");
    expect(waitingPresentation(rows[1].agent)).toEqual({ status: "asked", text: "新问题？\n另一问？" });
    const partial = { ...newQuestion, pending_questions: ["另一问？"], pending_question_ids: ["call-new:1"] };
    const opened = recordWaitingOpened(seen, newQuestion);
    // All of it opened and the approval still unanswered (#422): one seen row, in the approvals group.
    const seenRows = (list: ReturnType<typeof waitingList>) => list.map((row) => [row.agent.name, row.seen, waitingGroup(row.agent)]);
    expect(seenRows(waitingList([task], [partial], opened))).toEqual([["a", true, "needs_approval"]]);
    expect(seenRows(waitingList([task], [{ ...partial, pending_questions: [], pending_question_ids: [] }], opened))).toEqual([["a", true, "needs_approval"]]);
    expect(waitingList([task], [{ ...partial, status: "running", pending_questions: [], pending_question_ids: [] }], opened)).toEqual([]);
  });

  it("keeps only identities present at the latest explicit opening", () => {
    let seen = {};
    for (let status_since = 1; status_since <= 100; status_since++) {
      const current = agent("a", { status: "needs_reply", status_since, last_message: "完成" });
      seen = recordWaitingOpened(seen, current);
    }
    expect(Object.values(seen)[0]).toMatchObject({ keys: [expect.any(String)] });
    const before = agent("a", { pending_questions: ["第一问", "第二问"], pending_question_ids: ["q:0", "q:1"] });
    const opened = recordWaitingOpened({}, before);
    const partial = { ...before, pending_questions: ["第二问"], pending_question_ids: ["q:1"] };
    const refreshed = recordWaitingOpened(opened, partial);
    expect(refreshed.a.keys).toEqual(["read:question:q:1"]);
    expect(unseenWaitingAgent(partial, refreshed)).toBeNull();
  });

  it("a row that shows a finished turn alone, as its questions were read, leaves these read; one that is not asked any more is forgotten", () => {
    const ask = { id: "K", question: "Merge?", options: [], at: 1 } as unknown as AgentView["ask"];
    const works = agent("a", { status: "running", ask, pending_questions: [], pending_question_ids: [] });
    const now = agent("a", { status: "needs_reply", wait_id: "f", wait_kind: "turn_done", last_message: "Done.", ask, pending_questions: ["Which branch?", "Which tag?"], pending_question_ids: ["q:0", "q:1"] });
    const read = recordWaitingOpened(recordWaitingOpened({}, works), { ...now, status: "running" });
    const row = unseenWaitingAgent(now, read)!;
    expect([row.pending_questions, row.ask]).toEqual([[], null]);
    const opened = recordWaitingOpened(read, row, false, now);
    expect(opened.a.keys.sort()).toEqual(["needs_reply:wait:f", "read:ask:K", "read:question:q:0", "read:question:q:1"]);
    expect(unseenWaitingAgent(now, opened)).toBeNull();
    const later = { ...now, pending_questions: ["Which tag?"], pending_question_ids: ["q:1"] };
    expect(recordWaitingOpened(read, unseenWaitingAgent(later, read)!, false, later).a.keys.sort()).toEqual(["needs_reply:wait:f", "read:ask:K", "read:question:q:1"]);
  });

  it("a conversation recorded as it was a while ago keeps the turn recorded since, if it still shows that one, in the same session", () => {
    const ask = { id: "K", question: "Merge?", options: [], at: 1 } as unknown as AgentView["ask"];
    const before = agent("a", { ask });
    const now = { ...before, status: "needs_reply" as const, wait_id: "f", wait_kind: "turn_done" as const };
    const seen = recordWaitingOpened({}, now, true);
    expect(recordWaitingOpened(seen, before, false, now).a.keys).toEqual(["read:ask:K", "needs_reply:wait:f"]);
    expect(recordWaitingOpened(seen, before, false, { ...now, wait_id: "g" }).a.keys).toEqual(["read:ask:K"]);
    expect(recordWaitingOpened(seen, { ...before, session_id: "s0" }, false, now).a).toEqual({ session: "s0", keys: ["read:ask:K"] });
  });
});

describe("with the conversations that were read hidden (Appearance)", () => {
  const rows = (a: AgentView, opened: WaitingSeen, hide = true) => waitingList([task], [a], opened, undefined, hide).map((row) => !!row.seen);
  const question = agent("a", { kind: "claude", status: "needs_reply", wait_id: "A", last_message: "OK?" });

  it("a question that was opened leaves, and the next one shows; without the switch it stays, as one that was only in front does", () => {
    const opened = recordWaitingOpened({}, question);
    expect([rows(question, {}), rows(question, opened), rows(question, opened, false)]).toEqual([[false], [], [true]]);
    expect(rows({ ...question, wait_id: "B" }, opened)).toEqual([false]);
    for (const wait_id of ["A", undefined]) expect(rows({ ...question, wait_id, mark: "parked" }, {})).toEqual([false]);
  });

  it.each([
    ["0.4.34 or before, which took being in front or behind a drawer for an opening", ["needs_reply:wait:A", "question:call-a:0"]],
    ["0.4.35, which took an opening nobody could see for one", ["needs_reply:wait:A", "asked:needs_reply:wait:A", "ask:ask-1", "asked:question:call-a:0"]],
  ])("no mark of %s, makes a question an opened one; a finished turn stays read", (_, keys) => {
    const old = loadWaitingSeen({ getItem: () => JSON.stringify({ a: { session: "s1", keys } }) });
    const done = { ...question, last_message: "Done." };
    const inTranscript: Partial<AgentView> = { kind: "codex", pending_questions: ["Which?"], pending_question_ids: ["call-a:0"] };
    // Every way a conversation asks: in its last line, with `shifu ask --you`, and from a Codex transcript, at work or not.
    const asking: AgentView[] = [question, { ...done, ask: { id: "ask-1", question: "Merge?", options: [] } },
      agent("a", { ...inTranscript, status: "running" }), { ...done, ...inTranscript }];
    for (const a of asking) expect([rows(a, old), rows(a, recordWaitingOpened(old, a))]).toEqual([[false], []]);
    expect(rows(done, old)).toEqual([]);
  });

  it("a `shifu ask --you` question that was opened and then taken back leaves its closing line opened too", () => {
    const opened = recordWaitingOpened({}, { ...question, ask: { id: "ask-1", question: "Merge?", options: [] } });
    expect([rows(question, opened), rows({ ...question, wait_id: "B" }, opened)]).toEqual([[], [false]]);
  });

  it("an approval stays, by the agent's own status, whatever its row shows", () => {
    const codex = (over: Partial<AgentView>) => agent("a", { pending_questions: ["Which?"], pending_question_ids: ["q-1"], ...over });
    const approval = { status: "needs_approval", wait_id: "A", waiting_for: "Bash：git push" } as const;
    // The question was read; the approval is opened before the transcript gives the question again.
    const read = recordWaitingOpened({}, codex({}));
    expect(rows(codex({}), read)).toEqual([]);
    const opened = recordWaitingOpened(read, codex({ ...approval, pending_questions: [], pending_question_ids: [] }));
    expect(rows(codex(approval), opened)).toEqual([false]);
    expect(rows(codex(approval), recordWaitingOpened(opened, codex(approval)))).toEqual([true]);
  });

  it("a `shifu ask --you` question goes by its own id: new on a wait that was opened before, and still read once put to sleep", () => {
    const asked: AgentView = { ...question, ask: { id: "ask-1", question: "Merge?", options: [] } };
    const before = recordWaitingOpened({}, question);
    const opened = recordWaitingOpened(before, asked);
    expect([rows(asked, before), rows(asked, opened)]).toEqual([[false], []]);
    const asleep: AgentView = { ...asked, status: "exited", exited: true, asleep: true, wait_id: undefined };
    expect([rows(asleep, before), rows(asleep, opened)]).toEqual([[false], []]);
    expect(rows({ ...asked, wait_id: undefined, mark: "parked" }, {})).toEqual([false]);
  });
});

describe("a `shifu ask --you` question that outlives its turn, and what a later turn ended with (#563)", () => {
  const ask = { id: "ask-1", question: "Merge?", options: [] };
  const over = (extra: Partial<AgentView>) => agent("a", { kind: "claude", ask, ...extra });
  /** What a turn closed with, as the hook records it. */
  const said = (text: string) => ({ last_message: text, waiting_for: text });
  /** The wait of a turn that ended, each later than the one before it in the alphabet. */
  const waits = (wait_id: string, extra: Partial<AgentView> = {}) =>
    over({ status: "needs_reply", status_since: wait_id.charCodeAt(0), wait_id, ...said("Done."), ...extra });
  const works = over({ status: "running", status_since: 2 });
  const approval = over({ status: "needs_approval", wait_id: "P", waiting_for: "Bash：git push" });
  /** The line of each row, and whether what it shows was read. */
  const shown = (list: ReturnType<typeof waitingList>) => list.map((row) => [waitingSummary(row.agent).line, !!row.seen]);
  const rows = (a: AgentView, opened: WaitingSeen, hide = false) => shown(waitingList([task], [a], opened, undefined, hide));

  it("read, it stays read while its conversation works; what a later turn ended with comes under it, not read, until that is opened", () => {
    const read = recordWaitingOpened({}, waits("A"));
    for (const a of [waits("A"), works]) expect([rows(a, read), rows(a, read, true)]).toEqual([[["Merge?", true]], []]);
    for (const hide of [false, true]) {
      expect(rows(waits("B"), read, hide)).toEqual([["Merge?\n做完了：Done.", false]]);
      expect(rows(waits("B", said("Shall I tag it too?")), read, hide)).toEqual([["Merge?\n待回复：Shall I tag it too?", false]]);
    }
    const both = recordWaitingOpened(read, waits("B"));
    expect([rows(waits("B"), both), rows(waits("B"), both, true)]).toEqual([[["Merge?", true]], []]);
    // Unread, the row is the question alone, whatever turns have ended.
    for (const a of [works, waits("A"), waits("B")]) expect(rows(a, {}, true)).toEqual([["Merge?", false]]);
  });

  it("the line of a later turn keeps its start, where its word is, and is there also without a closing line", () => {
    const read = recordWaitingOpened({}, waits("A"));
    const line = (extra: Partial<AgentView>) => (rows(waits("B", extra), read)[0][0] as string).split("\n")[1];
    const long = line({ last_message: null, waiting_for: `Built it. ${"x".repeat(200)}` });
    expect([long.startsWith("做完了：Built it. x"), long.endsWith("…"), [...long].length]).toEqual([true, true, 72]);
    // It ended without a word: the record still has the reply before it, which is not what this turn said.
    expect(line({ last_message: "Tests pass.", waiting_for: null })).toBe("做完了");
  });

  it("opened for an approval or a menu that covers it, it stays read or unread as it was", () => {
    const menu = over({ status: "needs_reply", wait_kind: "question_tool", wait_id: "M", waiting_for: "Which branch?" });
    const codex = over({ kind: "codex", status: "running", wait_kind: "question_tool", pending_questions: ["Which branch?"], pending_question_ids: ["q"] });
    for (const cover of [approval, menu, codex]) {
      const label = JSON.stringify(cover);
      expect(rows(cover, recordWaitingOpened({}, waits("A")))[0][0], label).not.toMatch(/Merge/);
      expect(rows(works, recordWaitingOpened({}, cover)), label).toEqual([["Merge?", false]]);
      const read = recordWaitingOpened(recordWaitingOpened({}, waits("A")), cover);
      expect([rows(works, read), rows(waits("B"), read)], label).toEqual([[["Merge?", true]], [["Merge?\n做完了：Done.", false]]]);
    }
    // The Codex question was read and is still open: a turn that ends since shows as itself, without the covered question.
    const ended = { ...codex, status: "needs_reply" as const, wait_kind: "turn_done" as const, wait_id: "B", last_message: "Done." };
    expect(rows(ended, recordWaitingOpened({}, codex))).toEqual([["Done.", false]]);
  });

  describe("in the window", () => {
    let store: typeof import("./store");
    beforeEach(async () => {
      vi.useFakeTimers();
      store = await import("./store");
      store.initSeen({});
      store.initWaitingOpened({});
      // The switch off: a question that was opened stays, as a seen row.
      store.setHideRead(false);
      store.setWindowFocused(true);
      store.setActiveAgent(null);
      store.setTaskFile({ current: "t", tasks: [task] });
    });
    afterEach(() => vi.useRealTimers());
    /** The conversation in front of the person, past the moment it takes to count. */
    const inFront = (a: AgentView) => {
      store.setAgents([a]);
      store.setActiveAgent("a");
      vi.advanceTimersByTime(5000);
      const list = shown(store.getWaitingList());
      store.setActiveAgent(null);
      return list;
    };

    it("a later turn that ended in front of the person is read, with no line of its own; the question is read or unread as it was", () => {
      expect(inFront(waits("A"))).toEqual([["Merge?", false]]);
      expect(inFront(waits("B"))).toEqual([["Merge?", false]]);
      store.dismissWaitingFor("a");
      expect(inFront(waits("C"))).toEqual([["Merge?", true]]);
      store.setAgents([waits("D")]);
      expect(shown(store.getWaitingList())).toEqual([["Merge?\n做完了：Done.", false]]);
      // One that ended on a question in its last line is read by opening it only, as on a conversation without a question.
      expect(inFront(waits("E", said("Tag it?")))).toEqual([["Merge?\n待回复：Tag it?", false]]);
    });

    it("put off with Not now, the whole question is back at its time: unread, and with no line under it", () => {
      const until = Date.now() / 1000 + 3600;
      store.setAgents([waits("A")]);
      store.dismissWaitingFor("a");
      store.setAgents([waits("B")]);
      expect(shown(store.getWaitingList())).toEqual([["Merge?\n做完了：Done.", false]]);
      store.setAgents([waits("B", { snoozed_until: until })]);
      expect(store.getWaitingList()).toEqual([]);
      vi.advanceTimersByTime(3601_000);
      expect(shown(store.getWaitingList())).toEqual([["Merge?", false]]);
    });
  });
});

describe("seen rows stay until answered (#422)", () => {
  const rows = (list: ReturnType<typeof waitingList>) => list.map((row) => [row.agent.name, !!row.seen]);

  it("does not take a question that was only in front for seen, leaves it in its place, and keeps groups in order", () => {
    const task: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a", "b", "c", "d"] };
    const inFront = agent("a", { kind: "claude", status: "needs_reply", mark: "parked", last_message: "Merge it now?", status_since: 1 });
    const askedLater = agent("b", { kind: "claude", status: "needs_reply", mark: "new", last_message: "Which branch?", status_since: 5 });
    const approval = agent("c", { status: "needs_approval", waiting_for: "Bash：git push", status_since: 9 });
    const done = agent("d", { kind: "claude", status: "needs_reply", mark: "new", last_message: "Done.", status_since: 2 });
    const all = [inFront, askedLater, approval, done];
    expect(rows(waitingList([task], all))).toEqual([["c", false], ["a", false], ["b", false], ["d", false]]);
    // A finished reply that was in front is no longer waiting at all (as before).
    expect(rows(waitingList([task], [{ ...done, mark: "parked" }]))).toEqual([]);
  });

  it("⌘J goes to the next row after the one in front, unseen first, wrapping; nowhere when nothing waits", () => {
    const task: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a", "b", "c"] };
    const a = agent("a", { status: "needs_approval", status_since: 1 });
    const b = agent("b", { status: "needs_approval", status_since: 2 });
    const c = agent("c", { kind: "claude", status: "needs_reply", mark: "new", last_message: "OK?", status_since: 3 });
    const next = (opened: WaitingSeen, current: string | null) =>
      nextWaiting(waitingList([task], [a, b, c], opened), current)?.agent.name ?? null;
    expect(next({}, null)).toBe("a");
    expect(next({}, "a")).toBe("b");
    expect(next({}, "c")).toBe("a");
    // `a` opened keeps its place; from it the next row is `b`, and from `c` it wraps to `b`, not `a`.
    const openedA = recordWaitingOpened({}, a);
    expect(waitingList([task], [a, b, c], openedA).map((w) => w.agent.name)).toEqual(["a", "b", "c"]);
    expect(next(openedA, "a")).toBe("b");
    expect(next(openedA, "c")).toBe("b");
    // From an unseen row the next unseen one, skipping the seen row between them.
    const openedB = recordWaitingOpened({}, b);
    expect(waitingList([task], [a, b, c], openedB).map((w) => w.agent.name)).toEqual(["a", "b", "c"]);
    expect(next(openedB, "a")).toBe("c");
    // Everything opened: it steps through the seen rows in list order, wrapping.
    const openedAll = [a, b, c].reduce((seen, opened) => recordWaitingOpened(seen, opened), {} as WaitingSeen);
    expect(next(openedAll, "a")).toBe("b");
    expect(next(openedAll, "c")).toBe("a");
    expect(next(openedAll, "elsewhere")).toBe("a");
    expect(nextWaiting([], "a")).toBeNull();
  });

  it("the Dock badge counts exactly the rows of the list, seen ones included", async () => {
    const store = await import("./store");
    const task: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a", "b", "c"] };
    const approval = agent("a", { status: "needs_approval", waiting_for: "Bash：git push" });
    const question = agent("b", { kind: "claude", status: "needs_reply", mark: "new", last_message: "Ship it?" });
    const done = agent("c", { kind: "claude", status: "needs_reply", mark: "new", last_message: "Done." });
    let badge = -1;
    store.onAttentionChange((count) => { badge = count; });
    store.initSeen({});
    store.initWaitingOpened({});
    // The switch off: a question that was opened stays, as a seen row.
    store.setHideRead(false);
    store.setTaskFile({ tasks: [task], current: "t" });
    store.setAgents([]);
    expect(badge).toBe(0);
    store.setAgents([approval, question, done]);
    expect(badge).toBe(3);
    // Opening a finished reply takes it off the list and off the badge.
    store.dismissWaitingFor("c");
    expect(rows(store.getWaitingList())).toEqual([["a", false], ["b", false]]);
    expect(badge).toBe(2);
    // Opening an approval and a question keeps both, seen, on the list and on the badge.
    store.dismissWaitingFor("a");
    store.dismissWaitingFor("b");
    expect(rows(store.getWaitingList())).toEqual([["a", true], ["b", true]]);
    expect(badge).toBe(2);
    // Approved: gone from both.
    store.setAgents([{ ...approval, status: "running", status_since: 2 }, question, done]);
    expect(rows(store.getWaitingList())).toEqual([["b", true]]);
    expect(badge).toBe(1);
  });
});
