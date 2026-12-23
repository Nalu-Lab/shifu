import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";
import { addPickedFolder, dismissWaitingFor, dropPickedFolder, findAgent, getPickedFolders, getPinnedTasks, getWaitingList, initPinnedTasks, initSeen, initWaitingOpened, markUnread, receiveAgents, setActiveAgent, setAgents, setInView, setTaskFile, setTaskPinned, setWindowFocused, subscribe } from "./store";

const agent = (name: string): AgentView => ({
  name, kind: "codex", cwd: "/w", dir_name: "w", branch: null, title: name, status: "needs_reply",
  status_since: 100, last_message: "改好了。", waiting_for: null,
} as AgentView);

describe("which conversation counts as seen", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    initSeen({});
    initWaitingOpened({});
    setWindowFocused(true);
    setActiveAgent(null);
    setTaskFile({ current: null, tasks: [{ id: "career", project: "/w", name: "Career", auto_name: false, created_at: 1, agents: ["a", "b"] }] });
    setAgents([agent("a"), agent("b")]);
  });
  afterEach(() => {
    vi.useRealTimers();
    setInView(() => true);
  });

  it("records the exact wait read in place without reading its same-second replacement", () => {
    const turn = { ...agent("a"), wait_id: "A", wait_kind: "turn_question" as const, session_id: "s", last_message: "Which branch?" };
    setAgents([turn]);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList()).toEqual([]);
    setActiveAgent(null);
    setAgents([{ ...turn, wait_id: "B" }]);
    expect(getWaitingList()[0].seen).not.toBe(true);
  });

  const question = (wait_id?: string) => ({ ...agent("a"), wait_id, wait_kind: "turn_question", last_message: "Shall I?" }) as AgentView;
  const approval = (wait_id: string) => ({ ...agent("a"), status: "needs_approval", wait_id, wait_kind: "approval", waiting_for: "Bash：git push" }) as AgentView;
  /** The rows of the list: dimmed or not. */
  const dimmed = () => getWaitingList().map((w) => !!w.seen);

  it("a question opened under something stays, dimmed, until it was in view; asked only while there is that to record and the window is in front", () => {
    let visible = true;
    const inView = vi.fn(() => visible);
    setInView(inView);
    setAgents([{ ...question(), status: "running" }]);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(inView).not.toHaveBeenCalled();
    // Something comes over it, and then it asks.
    visible = false;
    setAgents([question("A")]);
    expect(dimmed()).toEqual([true]);
    vi.advanceTimersByTime(1499);
    expect(inView).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(3001);
    expect(inView).toHaveBeenCalledTimes(4);
    expect(dimmed()).toEqual([true]);
    // Another window in front: no more asking, and no timer left.
    setWindowFocused(false);
    visible = true;
    vi.advanceTimersByTime(5000);
    expect([dimmed(), vi.getTimerCount()]).toEqual([[true], 0]);
    setWindowFocused(true);
    vi.advanceTimersByTime(1499);
    expect(dimmed()).toEqual([true]);
    vi.advanceTimersByTime(1);
    expect(dimmed()).toEqual([]);
    // Nothing more to record, for it or for a finished reply, which goes once opened: neither a layout nor a timer.
    inView.mockClear();
    setAgents([question("A")]);
    setAgents([{ ...agent("a"), wait_id: "B", wait_kind: "turn_done" } as AgentView]);
    expect([dimmed(), inView.mock.calls.length, vi.getTimerCount()]).toEqual([[], 0, 0]);
  });

  it("what 0.4.34 marked as opened only dims a question, until it is in view", () => {
    initWaitingOpened({ a: { session: null, keys: ["needs_reply:wait:A"] } });
    setAgents([question("A")]);
    vi.advanceTimersByTime(5000);
    expect(dimmed()).toEqual([true]);
    setActiveAgent("a");
    vi.advanceTimersByTime(1500);
    expect(dimmed()).toEqual([]);
    // One with no wait id, known only as read in front, stays dimmed.
    setAgents([question()]);
    vi.advanceTimersByTime(5000);
    expect(dimmed()).toEqual([true]);
  });

  it("an opening counts for the wait that was opened, under something or behind another window, and dims it at once", () => {
    setInView(() => false);
    setAgents([approval("A")]);
    setActiveAgent("a");
    dismissWaitingFor("a");
    expect(dimmed()).toEqual([true]);
    setAgents([approval("B")]);
    setInView(() => true);
    vi.advanceTimersByTime(5000);
    expect(dimmed()).toEqual([false]);
    // An approval stays, opened and in view.
    dismissWaitingFor("a");
    vi.advanceTimersByTime(5000);
    expect(dimmed()).toEqual([true]);
    // A question opened from a notification leaves once the window has been in front for a moment.
    setWindowFocused(false);
    setAgents([question("C")]);
    dismissWaitingFor("a");
    vi.advanceTimersByTime(5000);
    expect(dimmed()).toEqual([true]);
    setWindowFocused(true);
    vi.advanceTimersByTime(1500);
    expect(dimmed()).toEqual([]);
    // Marked unread it is back, and stays until it is opened again, in front all the while.
    markUnread("a");
    vi.advanceTimersByTime(5000);
    expect(dimmed()).toEqual([false]);
    dismissWaitingFor("a");
    expect(dimmed()).toEqual([true]);
    vi.advanceTimersByTime(1500);
    expect(dimmed()).toEqual([]);
  });

  it("a background question of Codex in front stays until it is opened", () => {
    setAgents([{ ...agent("a"), status: "running", pending_questions: ["Which branch?"], pending_question_ids: ["q-1"] }]);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(dimmed()).toEqual([false]);
    dismissWaitingFor("a");
    vi.advanceTimersByTime(1500);
    expect(dimmed()).toEqual([]);
  });

  it("a panel passed through while another opens keeps its 在等你 row", () => {
    // Opening 'a' restores the task's layout, whose front panel was 'b', then brings 'a' forward (Eddie 11-22).
    setActiveAgent("b");
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList().map((w) => w.agent.name)).toEqual(["b"]);
  });

  it("a panel left in front is seen", () => {
    setActiveAgent("b");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList()).toEqual([]);
  });

  it("标为未读 brings a seen reply back, and it stays unread while it is still in front", () => {
    setActiveAgent("b");
    vi.advanceTimersByTime(5000);
    expect(findAgent("b")?.mark).toBe("parked");
    markUnread("b");
    vi.advanceTimersByTime(5000);
    expect(findAgent("b")?.mark).toBe("new");
    expect(getWaitingList().map((w) => w.agent.name)).toContain("b");
    // Looking at it again after switching away reads it as usual.
    setActiveAgent("a");
    setActiveAgent("b");
    vi.advanceTimersByTime(5000);
    expect(findAgent("b")?.mark).toBe("parked");
  });
});

describe("pinned tasks", () => {
  it("pin and unpin a task, telling whoever saves them", () => {
    const saved: string[][] = [];
    initPinnedTasks(["old"], (ids) => saved.push(ids));
    setTaskPinned("career", true);
    expect([...getPinnedTasks()].sort()).toEqual(["career", "old"]);
    setTaskPinned("old", false);
    expect([...getPinnedTasks()]).toEqual(["career"]);
    expect(saved).toEqual([["old", "career"], ["career"]]);
  });
});

describe("folders picked for a new task", () => {
  it("are kept newest first until a task is made in them, and each change redraws", () => {
    const redraw = vi.fn();
    const stop = subscribe(redraw);
    addPickedFolder("/w/one");
    addPickedFolder("/w/two");
    addPickedFolder("/w/one");
    expect(getPickedFolders()).toEqual(["/w/one", "/w/two"]);
    dropPickedFolder("/w/one");
    dropPickedFolder("/w/never-picked");
    expect(getPickedFolders()).toEqual(["/w/two"]);
    expect(redraw).toHaveBeenCalledTimes(4);
    stop();
    dropPickedFolder("/w/two");
  });
});

describe("agent lists arriving out of order (#317)", () => {
  it("drops a list read before the one already shown, whichever way each came", () => {
    // Module state: this suite's numbers start above anything applied before.
    expect(receiveAgents({ seq: 1001, agents: [agent("a")] })).toBe(true);
    // A watcher event with the conversation that just started...
    expect(receiveAgents({ seq: 1003, agents: [agent("a"), agent("new")] })).toBe(true);
    // ...then the reply of a list command that was read before it.
    expect(receiveAgents({ seq: 1002, agents: [agent("a")] })).toBe(false);
    expect(findAgent("new")).toBeDefined();
    expect(receiveAgents({ seq: 1003, agents: [agent("a")] })).toBe(false);
    expect(receiveAgents({ seq: 1004, agents: [agent("a")] })).toBe(true);
    expect(findAgent("new")).toBeUndefined();
  });

  it("takes lists without a number in the order they arrive", () => {
    expect(receiveAgents({ seq: null, agents: [agent("x")] })).toBe(true);
    expect(findAgent("x")).toBeDefined();
    expect(receiveAgents({ seq: null, agents: [] })).toBe(true);
    expect(findAgent("x")).toBeUndefined();
  });
});
