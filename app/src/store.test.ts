import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";
import { addPickedFolder, dismissWaitingFor, dropPickedFolder, findAgent, getPickedFolders, getPinnedTasks, getWaitingList, initPinnedTasks, initSeen, initWaitingOpened, markUnread, onWaitingOpenedChange, receiveAgents, setActiveAgent, setAgents, setTaskFile, setTaskPinned, setWindowFocused, subscribe } from "./store";
import type { WaitingSeen } from "./waitingseen";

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
  afterEach(() => vi.useRealTimers());

  it("records a finished turn left in front as opened; a question there only once the person opens it, and not its same-second replacement", () => {
    let kept: WaitingSeen = {};
    onWaitingOpenedChange((next) => { kept = next; });
    const turn = { ...agent("a"), wait_id: "A", wait_kind: "turn_done" as const, session_id: "s" };
    setAgents([turn]);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    const finished = kept.a.keys;
    expect(finished).toHaveLength(1);
    const seen = () => getWaitingList().map((w) => !!w.seen);
    const question = { ...turn, wait_id: "B", wait_kind: "turn_question" as const, last_message: "Which branch?" };
    setAgents([question]);
    vi.advanceTimersByTime(5000);
    expect([kept.a.keys, seen()]).toEqual([finished, [false]]);
    dismissWaitingFor("a");
    expect(seen()).toEqual([true]);
    setAgents([{ ...question, wait_id: "C" }]);
    vi.advanceTimersByTime(5000);
    expect(seen()).toEqual([false]);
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
    // Opened again, in front all the while, it is read as usual: "Mark as Unread" is offered again (marks.ts).
    dismissWaitingFor("b");
    expect(findAgent("b")?.mark).toBe("parked");
    markUnread("b");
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
