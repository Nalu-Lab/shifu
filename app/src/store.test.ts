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
    vi.unstubAllGlobals();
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
    expect(getWaitingList().map((w) => !!w.seen)).toEqual([false]);
  });

  it("reads nothing that is not in view, asks only with something to record, and again each settle time while the window is in front", () => {
    let visible = true;
    const inView = vi.fn((_: string) => visible);
    setInView(inView);
    const rows = () => getWaitingList().map((w) => !!w.seen);
    const question = { ...agent("a"), wait_id: "A", wait_kind: "turn_question", last_message: "Shall I?" } as AgentView;
    setAgents([{ ...question, status: "running", wait_id: undefined }]);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    inView.mockClear();
    // Something comes over it, and then it asks.
    visible = false;
    setAgents([question]);
    expect(inView).toHaveBeenCalledTimes(1);
    setAgents([{ ...question }]);
    vi.advanceTimersByTime(1499);
    expect(inView).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(3001);
    expect(inView).toHaveBeenCalledTimes(4);
    expect(rows()).toEqual([false]);
    // Another window in front: no more asking, and no timer left.
    setWindowFocused(false);
    vi.advanceTimersByTime(1500);
    expect(vi.getTimerCount()).toBe(0);
    setWindowFocused(true);
    visible = true;
    vi.advanceTimersByTime(1499);
    expect(rows()).toEqual([false]);
    vi.advanceTimersByTime(1);
    expect(rows()).toEqual([]);
    // Nothing new to record: neither a layout nor a timer.
    inView.mockClear();
    setAgents([{ ...question }]);
    expect(inView).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
    // A finished reply goes by the same rule.
    visible = false;
    setAgents([{ ...agent("a"), wait_id: "B", wait_kind: "turn_done", status_since: 200 } as AgentView]);
    vi.advanceTimersByTime(5000);
    expect([rows(), findAgent("a")?.mark]).toEqual([[false], "new"]);
    visible = true;
    vi.advanceTimersByTime(1500);
    expect([rows(), findAgent("a")?.mark]).toEqual([[], "parked"]);
  });

  it("what the person opens is read at once, in the next frame, or once it comes into view, whatever it waits on", () => {
    const frames: (() => void)[] = [];
    vi.stubGlobal("requestAnimationFrame", (run: () => void) => frames.push(run));
    let visible: string | null = null;
    setInView((name) => name === visible);
    const approval = (name: string, wait: string) => ({ ...agent(name), status: "needs_approval", wait_id: wait, wait_kind: "approval", waiting_for: "Bash：git push" }) as AgentView;
    const seen = () => getWaitingList().map((w) => !!w.seen);
    /** Opens `a`; `inNextFrame`: what is in view by then. */
    const open = (agents: AgentView[], inNextFrame: string | null) => {
      setAgents(agents);
      visible = null;
      dismissWaitingFor("a");
      visible = inNextFrame;
      frames.splice(0).forEach((run) => run());
    };
    setActiveAgent("a");
    open([approval("a", "A")], "a");
    expect(seen()).toEqual([true]);
    // Something lies over it: opened once nothing does. The next one, which only comes in front, is not.
    open([approval("a", "B")], null);
    vi.advanceTimersByTime(5000);
    expect(seen()).toEqual([false]);
    visible = "a";
    vi.advanceTimersByTime(1500);
    expect(seen()).toEqual([true]);
    setAgents([approval("a", "C")]);
    vi.advanceTimersByTime(5000);
    expect(seen()).toEqual([false]);
    // Opened while another one is in front, or left for another one before it was in view: neither is opened by that.
    const both = [approval("a", "D"), approval("b", "E")];
    setActiveAgent("b");
    open(both, "b");
    vi.advanceTimersByTime(5000);
    expect(seen()).toEqual([false, false]);
    setActiveAgent("a");
    open(both, null);
    setActiveAgent("b");
    visible = "b";
    vi.advanceTimersByTime(5000);
    expect(seen()).toEqual([false, false]);
  });

  it("marked unread in front, a question stays listed until it is opened anew", () => {
    const turn = { ...agent("a"), wait_id: "A", wait_kind: "turn_question", last_message: "Shall I?" } as AgentView;
    setAgents([turn]);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList()).toEqual([]);
    markUnread("a");
    setWindowFocused(false);
    setWindowFocused(true);
    setAgents([{ ...turn }]);
    vi.advanceTimersByTime(5000);
    expect(getWaitingList().map((w) => !!w.seen)).toEqual([false]);
    setActiveAgent(null);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList()).toEqual([]);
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
