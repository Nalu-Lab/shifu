import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";
import { EVENING_HOUR, MORNING_HOUR, isSnoozed, snoozeChoices, snoozeIdentity } from "./snooze";
import { type AwaitingSignoff, type Task, signoffRows, signoffText, waitingList } from "./tasks";
import { attentionCount, getSignoffRows, getWaitingList, initSeen, initWaitingOpened, setActiveAgent, setAgents, setAwaitingSignoffs, setTaskFile, setWindowFocused } from "./store";
import { recordWaitingOpened } from "./waitingseen";

const agent = (name: string, overrides: Partial<AgentView> = {}): AgentView => ({
  name, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title: name, status: "needs_reply", status_since: 100,
  last_message: "Done.", waiting_for: "Done.", exited: false, session_id: `s-${name}`, wait_id: `w-${name}-1`,
  wait_kind: "turn_done", mark: "new", ...overrides,
});
const task: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a", "b", "c"] };
/** 2026-12-16 10:00 local time, in Unix seconds. */
const at = (hour: number, minute = 0, day = 16) => new Date(2026, 11, day, hour, minute).getTime() / 1000;

describe("the times Not now offers, in local time", () => {
  const offered = (now: Date) => snoozeChoices(now).map((c) => [c.key, new Date(c.until * 1000).toString()]);
  const local = (day: number, hour: number, minute = 0) => new Date(2026, 11, day, hour, minute).toString();

  it("in the morning: an hour, this evening at 18:00, tomorrow at 09:00", () => {
    expect([EVENING_HOUR, MORNING_HOUR]).toEqual([18, 9]);
    expect(offered(new Date(2026, 11, 16, 10, 0))).toEqual([["hour", local(16, 11)], ["evening", local(16, 18)], ["morning", local(17, 9)]]);
    expect(snoozeChoices(new Date(2026, 11, 16, 10, 0)).map((c) => c.label)).toEqual(["1 小时后", "今晚", "明早"]);
  });

  it("leaves out this evening once it is an hour away or less", () => {
    expect(offered(new Date(2026, 11, 16, 16, 59)).map(([key]) => key)).toEqual(["hour", "evening", "morning"]);
    expect(offered(new Date(2026, 11, 16, 17, 0)).map(([key]) => key)).toEqual(["hour", "morning"]);
    expect(offered(new Date(2026, 11, 16, 22, 30))).toEqual([["hour", local(16, 23, 30)], ["morning", local(17, 9)]]);
  });

  it("in the small hours, tomorrow morning is this coming morning", () => {
    expect(offered(new Date(2026, 11, 17, 2, 0))).toEqual([["hour", local(17, 3)], ["evening", local(17, 18)], ["morning", local(17, 9)]]);
    expect(offered(new Date(2026, 11, 17, 5, 0)).at(-1)).toEqual(["morning", local(18, 9)]);
    // The month turns over like any other day.
    expect(offered(new Date(2026, 11, 31, 20, 0)).at(-1)).toEqual(["morning", new Date(2027, 0, 1, 9).toString()]);
  });

  it("only a row with a recorded wait can be snoozed, bound to that wait", () => {
    expect(snoozeIdentity(agent("a"))).toBe(JSON.stringify(["a", "w-a-1"]));
    expect(snoozeIdentity(agent("a", { status: "needs_approval" }))).toBe(JSON.stringify(["a", "w-a-1"]));
    expect(snoozeIdentity(agent("a", { wait_id: undefined }))).toBeNull();
    expect(snoozeIdentity(agent("a", { status: "running" }))).toBeNull();
    expect(snoozeIdentity(agent("a", { exited: true }))).toBeNull();
    expect(isSnoozed(agent("a", { snoozed_until: 200 }), 199)).toBe(true);
    expect(isSnoozed(agent("a", { snoozed_until: 200 }), 200)).toBe(false);
    expect(isSnoozed(agent("a"), 0)).toBe(false);
  });
});

describe("a snoozed wait leaves Waiting for you and the badge until its time", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(at(10) * 1000);
    initSeen({});
    initWaitingOpened({});
    setWindowFocused(true);
    setActiveAgent(null);
    setTaskFile({ current: null, tasks: [task] });
    setAwaitingSignoffs([]);
  });
  afterEach(() => vi.useRealTimers());

  it("the list leaves out a snoozed row until the clock passes its time", () => {
    const agents = [agent("a", { snoozed_until: at(11) }), agent("b", { status_since: 200 })];
    expect(waitingList([task], agents, {}, at(10)).map((w) => w.agent.name)).toEqual(["b"]);
    expect(waitingList([task], agents, {}, at(10, 59)).map((w) => w.agent.name)).toEqual(["b"]);
    expect(waitingList([task], agents, {}, at(11)).map((w) => w.agent.name)).toEqual(["a", "b"]);
  });

  it("the Dock badge and ⌘J's list count it again once the clock passes, even before the backend drops the snooze", () => {
    const snoozed = [agent("a", { snoozed_until: at(11) }), agent("b", { status_since: 200 })];
    setAgents(snoozed);
    expect(getWaitingList().map((w) => w.agent.name)).toEqual(["b"]);
    expect(attentionCount()).toBe(1);
    vi.setSystemTime(at(11) * 1000);
    // The next list from the backend, which has not read the clock yet and still carries the time.
    setAgents(snoozed);
    expect(getWaitingList().map((w) => w.agent.name)).toEqual(["a", "b"]);
    expect(attentionCount()).toBe(2);
  });

  it("comes back unseen: an opened mark from before the snooze is forgotten, and looking at it meanwhile does not count", () => {
    const finished = agent("a");
    // Opened before it was snoozed: a finished turn that was opened leaves the list.
    initWaitingOpened(recordWaitingOpened({}, finished));
    setAgents([finished]);
    expect(getWaitingList()).toEqual([]);
    // Snoozed (from here, the CLI or the phone): the mark is forgotten.
    setAgents([{ ...finished, snoozed_until: at(12) }]);
    // In front while snoozed: not marked opened.
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList()).toEqual([]);
    setActiveAgent(null);
    vi.setSystemTime(at(12) * 1000);
    setAgents([finished]);
    expect(getWaitingList().map((w) => [w.agent.name, !!w.seen])).toEqual([["a", false]]);
  });

  it("comes back at its time by itself: the backend's list does not change then, and it keeps its time", () => {
    const snoozed = [agent("a", { snoozed_until: at(11) }), agent("b", { status_since: 200 })];
    setAgents(snoozed);
    expect(attentionCount()).toBe(1);
    vi.advanceTimersByTime(3600 * 1000 + 100);
    expect(getWaitingList().map((w) => w.agent.name)).toEqual(["a", "b"]);
    expect(attentionCount()).toBe(2);
  });

  it("left in front through its time, it shows that it is back before it counts as seen", () => {
    setAgents([agent("a", { snoozed_until: at(11) })]);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList()).toEqual([]);
    vi.advanceTimersByTime(3600 * 1000 - 5000 + 100);
    expect(getWaitingList().map((w) => [w.agent.name, !!w.seen])).toEqual([["a", false]]);
  });

  it("puts aside only the snoozed wait: Codex questions read from the transcript are still listed, as questions", () => {
    const codex = agent("c", { kind: "codex", status: "needs_approval", wait_kind: "approval", waiting_for: "Bash：git push",
      snoozed_until: at(11), pending_questions: ["Which branch?"], pending_question_ids: ["q-1"] });
    const rows = waitingList([task], [codex], {}, at(10));
    expect(rows.map((w) => [w.agent.name, w.agent.waiting_state_seen, w.agent.pending_questions])).toEqual([["c", true, ["Which branch?"]]]);
    expect(snoozeIdentity(rows[0].agent)).toBeNull();
    // With no question, the snoozed approval is not listed.
    expect(waitingList([task], [{ ...codex, pending_questions: [], pending_question_ids: [] }], {}, at(10))).toEqual([]);
  });

  it("a new wait on the same conversation is listed at once, whatever the old wait's snooze said", () => {
    // The backend matches a snooze to its wait id; a new wait arrives without `snoozed_until`.
    setAgents([agent("a", { snoozed_until: at(18) })]);
    expect(getWaitingList()).toEqual([]);
    setAgents([agent("a", { wait_id: "w-a-2", status_since: 300 })]);
    expect(getWaitingList().map((w) => w.agent.wait_id)).toEqual(["w-a-2"]);
  });
});

describe("tasks awaiting the master's sign-off", () => {
  const signed = (task_id: string, at: number, by = "claude-a"): AwaitingSignoff => ({ task_id, task: task_id, at, by, checked: "Ran the suite" });
  const tasks: Task[] = [task, { ...task, id: "u", name: "U", agents: [] }];

  it("are listed oldest first, only for tasks the window has, with where to sign and no way to sign here", () => {
    const rows = signoffRows(tasks, [signed("u", 50), signed("gone", 10), signed("t", 20)]);
    expect(rows.map((r) => r.task.id)).toEqual(["t", "u"]);
    expect(signoffText(rows[0])).toEqual({
      line: "claude-a 已签：Ran the suite",
      how: "在你自己的终端里签字：shifu sign --master --task t 你检查了什么",
    });
  });

  it("tell a conversation's request for changes from its approval", () => {
    const [row] = signoffRows(tasks, [{ ...signed("t", 20), approved: false }]);
    expect(signoffText(row).line).toBe("claude-a 签了需要修改：Ran the suite");
  });

  it("are not counted in the Dock badge or the waits ⌘J steps through", () => {
    vi.useFakeTimers();
    vi.setSystemTime(at(10) * 1000);
    try {
      setTaskFile({ current: null, tasks });
      setAgents([agent("a", { status_since: 200 })]);
      setAwaitingSignoffs([signed("t", 20), signed("u", 30)]);
      expect(getSignoffRows().map((r) => r.task.id)).toEqual(["t", "u"]);
      expect(getWaitingList().map((w) => w.agent.name)).toEqual(["a"]);
      expect(attentionCount()).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });
});
