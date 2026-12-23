import { describe, expect, it } from "vitest";
import type { AgentView } from "./format";
import { nextWaiting, waitingGroup, waitingList, waitingPresentation, type Task } from "./tasks";
import { forgetWaitingOpened, loadWaitingSeen, recordWaitingOnScreen, recordWaitingOpened, saveWaitingSeen, unseenWaitingAgent, WAITING_SEEN_KEY, type WaitingSeen } from "./waitingseen";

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

  it("saves only what it changed, so a second copy of the app does not undo what the first did", () => {
    let stored = "{}";
    const storage = { getItem: () => stored, setItem: (_: string, value: string) => { stored = value; } };
    const [a, b] = ["a", "b"].map((name) => agent(name, { status: "needs_reply", last_message: "OK?" }));
    const first = recordWaitingOpened({}, a);
    saveWaitingSeen(storage, {}, first);
    const second = loadWaitingSeen(storage);
    // `a` is marked unread here, then the other copy, which has not heard, opens `b`.
    saveWaitingSeen(storage, first, {});
    saveWaitingSeen(storage, second, recordWaitingOpened(second, b));
    expect(Object.keys(loadWaitingSeen(storage))).toEqual(["b"]);
  });

  it("ignores malformed stored preferences", () => {
    expect(loadWaitingSeen({ getItem: () => "{" })).toEqual({});
    expect(loadWaitingSeen({ getItem: () => JSON.stringify({ a: { session: "s", keys: [], onScreen: [2] }, b: { session: "s", keys: [], onScreen: "b" } }) })).toEqual({});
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
    // Opened, not answered (#422): still listed, after the unseen one.
    const rows = () => store.getWaitingList().map((row) => [row.agent.name, !!row.seen]);
    expect(rows()).toEqual([["b", false], ["a", true]]);
    store.setCurrent(null);
    store.setCurrent("t");
    store.setAgents([a, b]);
    expect(rows()).toEqual([["b", false], ["a", true]]);
    store.initWaitingOpened(loadWaitingSeen({ getItem: () => JSON.stringify(persisted) }));
    store.setAgents([a, b]);
    expect(rows()).toEqual([["b", false], ["a", true]]);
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
    expect(refreshed.a.keys).toEqual(["question:q:1"]);
    expect(unseenWaitingAgent(partial, refreshed)).toBeNull();
  });
});

describe("a question leaves once it was opened and on screen", () => {
  const rows = (a: AgentView, seen: WaitingSeen, keepRead = false) => waitingList([task], [a], seen, undefined, keepRead).map((row) => !!row.seen);
  /** `a`, opened, is on screen. */
  const look = (a: AgentView, seen: WaitingSeen = {}) => recordWaitingOnScreen(recordWaitingOpened(seen, a), a);
  const question = agent("a", { kind: "claude", status: "needs_reply", wait_id: "A", last_message: "OK?" });

  it("neither one alone, and never an approval; kept, it stays dimmed; its next question is new", () => {
    expect(rows(question, recordWaitingOpened({}, question))).toEqual([true]);
    expect(rows(question, recordWaitingOnScreen({}, question))).toEqual([false]);
    expect(rows(question, look(question))).toEqual([]);
    expect(rows(question, look(question), true)).toEqual([true]);
    expect(rows({ ...question, wait_id: "B" }, look(question))).toEqual([false]);
    // Asked again in the same words, with no id, in a new session under the same name.
    const old = agent("a", { pending_questions: ["OK?"] });
    expect([rows(old, look(old)), rows({ ...old, session_id: "s2" }, look(old))]).toEqual([[], [false]]);
    // The prompt of a question tool is a question without its mark too.
    const tool: AgentView = { ...question, wait_kind: "question_tool", waiting_for: "Choose a target branch", last_message: null };
    expect([rows(tool, recordWaitingOpened({}, tool)), rows(tool, look(tool))]).toEqual([[true], []]);
  });

  it("is saved, by its own id for a `shifu ask --you` question: one asked on a wait that was on screen before is not gone, one put to sleep does not come back", () => {
    const ask = { id: "ask-1", question: "Merge?", options: [] };
    const before = look(question);
    const asked = { ...question, ask };
    expect(rows(asked, before)).toEqual([true]);
    const saved = JSON.stringify(look(asked, before));
    const loaded = loadWaitingSeen({ getItem: () => saved });
    expect(rows(asked, loaded)).toEqual([]);
    const asleep: AgentView = { ...asked, status: "exited", exited: true, asleep: true, wait_id: undefined };
    expect(rows(asleep, loaded)).toEqual([]);
    expect(rows(asleep, before)).toEqual([true]);
  });

  it("goes by each of Codex's questions, and stays gone when it is opened again", () => {
    const codex = (...ids: string[]) => agent("a", { pending_questions: ids.map(() => "Which?"), pending_question_ids: ids });
    const first = look(codex("q-1"));
    const both = codex("q-1", "q-2");
    // The new one is listed alone; opened under something, it stays, dimmed.
    expect(waitingList([task], [both], recordWaitingOnScreen(first, both))[0].agent.pending_question_ids).toEqual(["q-2"]);
    expect(rows(both, recordWaitingOpened(first, both))).toEqual([true]);
    const all = look(both, first);
    expect(rows(both, all)).toEqual([]);
    expect(rows(codex("q-2"), recordWaitingOpened(all, codex("q-2")))).toEqual([]);
  });

  it("is forgotten with the opening when the wait is snoozed", () => {
    const back = forgetWaitingOpened(look(question), question);
    expect(rows(question, back)).toEqual([false]);
    expect(rows(question, recordWaitingOpened(back, question))).toEqual([true]);
  });
});

describe("seen rows stay until answered (#422)", () => {
  const rows = (list: ReturnType<typeof waitingList>) => list.map((row) => [row.agent.name, !!row.seen]);

  it("dims a question read in place, lists unseen before seen within a group, and keeps groups in order", () => {
    const task: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a", "b", "c", "d"] };
    const readInPlace = agent("a", { kind: "claude", status: "needs_reply", mark: "parked", last_message: "Merge it now?", status_since: 1 });
    const askedLater = agent("b", { kind: "claude", status: "needs_reply", mark: "new", last_message: "Which branch?", status_since: 5 });
    const approval = agent("c", { status: "needs_approval", waiting_for: "Bash：git push", status_since: 9 });
    const done = agent("d", { kind: "claude", status: "needs_reply", mark: "new", last_message: "Done.", status_since: 2 });
    const all = [readInPlace, askedLater, approval, done];
    expect(rows(waitingList([task], all))).toEqual([["c", false], ["b", false], ["a", true], ["d", false]]);
    // A finished reply read in place is no longer waiting at all (as before).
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
    // `a` opened sorts after `b` in its group; from it the next row is `c`, and from `c` it wraps to `b`, not `a`.
    const openedA = recordWaitingOpened({}, a);
    expect(waitingList([task], [a, b, c], openedA).map((w) => w.agent.name)).toEqual(["b", "a", "c"]);
    expect(next(openedA, "a")).toBe("c");
    expect(next(openedA, "c")).toBe("b");
    // From an unseen row the next unseen one, skipping the seen row between them.
    const openedB = recordWaitingOpened({}, b);
    expect(waitingList([task], [a, b, c], openedB).map((w) => w.agent.name)).toEqual(["a", "b", "c"]);
    expect(next(openedB, "a")).toBe("c");
    // Everything opened: it steps through the seen rows in list order, wrapping.
    const openedAll = [a, b, c].reduce(recordWaitingOpened, {} as WaitingSeen);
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
