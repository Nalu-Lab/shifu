import { describe, expect, it, vi } from "vitest";
import type { AgentView, Mark, Status } from "./format";
import {
  bodyOf, currentlyNeeding, dailyNudger, localDay, NUDGE_HOUR, NUDGE_NOTICE, type Notice, nextNotices, nudgeNotice,
  nudgeTarget, oldWaits, staleNotices,
} from "./notify";
import { getSignoffRows, getWaitingList, setAgents, setAwaitingSignoffs, setTaskFile } from "./store";
import { type Task, waitingList } from "./tasks";

function agent(name: string, status: Status, since: number, extra: Partial<AgentView> = {}): AgentView {
  return { name, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title: null, status, status_since: since, last_message: null, exited: false, ...extra };
}
const withMark = (a: AgentView, mark: Mark): AgentView => ({ ...a, mark });

describe("nextNotices", () => {
  it("announces a change once; the same state in later lists, and in the start-up list, stays quiet", () => {
    const start = [agent("old", "needs_reply", 1, { mark: "new" })];
    let notified = currentlyNeeding(start);
    expect(nextNotices(notified, start, false).notices).toEqual([]);

    const later = [...start, agent("a", "needs_approval", 5, { title: "话题 A" })];
    const first = nextNotices(notified, later, false);
    expect(first.notices).toEqual([{ agent: "a", title: "话题 A", body: "等你批准" }]);
    notified = first.notified;
    expect(nextNotices(notified, later, false).notices).toEqual([]);

    // the same agent moving on to a new state is a new change
    const again = [...start, agent("a", "needs_reply", 9, { last_message: "好了", mark: "new" })];
    expect(nextNotices(notified, again, false).notices.map((n) => [n.title, n.body])).toEqual([["a", "好了"]]);
  });

  it("window in front: nothing is sent, and the change is not announced later either", () => {
    const list = [agent("a", "needs_approval", 5)];
    const shown = nextNotices(new Set(), list, true);
    expect(shown.notices).toEqual([]);
    expect(nextNotices(shown.notified, list, false).notices).toEqual([]);
  });

  it("only a new Claude reply with a known session asks Jev first", () => {
    const list = [
      agent("reply", "needs_reply", 7, { session_id: "s-reply", mark: "new" }),
      agent("approve", "needs_approval", 8, { session_id: "s-approve" }),
      agent("nosession", "needs_reply", 9, { mark: "new" }),
      agent("codex", "needs_reply", 10, { kind: "codex", session_id: "s-codex", mark: "new" }),
      agent("menu", "needs_reply", 11, { session_id: "s-menu", mark: "new", wait_kind: "question_tool" }),
    ];
    const jev = Object.fromEntries(nextNotices(new Set(), list, false).notices.map((n) => [n.agent, n.jev]));
    expect(jev).toEqual({ reply: { session: "s-reply", since: 7 }, approve: undefined, nosession: undefined, codex: undefined, menu: undefined });
  });

  it("announces a question that took the place of a finished reply, once", () => {
    const done = agent("a", "needs_reply", 3, { mark: "new", wait_id: "w-1", last_message: "Deployed." });
    const asked = { ...done, wait_id: "w-2", wait_kind: "question_tool" as const, waiting_for: "Which region?" };
    const first = nextNotices(currentlyNeeding([]), [done], false);
    const second = nextNotices(first.notified, [asked], false);
    expect([first, second, nextNotices(second.notified, [asked], false)].map((next) => next.notices.map((n) => n.body))).toEqual([["Deployed."], ["Which region?"], []]);
  });

  it("parked, running and exited agents are not announced", () => {
    const list = [withMark(agent("p", "needs_reply", 3), "parked"), agent("r", "running", 4), agent("x", "exited", 5)];
    expect(nextNotices(new Set(), list, false).notices).toEqual([]);
  });
});

describe("bodyOf", () => {
  it("shows the last reply cut to 80 characters, or 答完了 when there is none", () => {
    expect(bodyOf(agent("a", "needs_reply", 1, { last_message: "  第一行\n第二行  " }))).toBe("第一行 第二行");
    expect(bodyOf(agent("a", "needs_reply", 1, { last_message: "字".repeat(100) }))).toBe(`${"字".repeat(80)}…`);
    expect(bodyOf(agent("a", "needs_reply", 1, { last_message: "  " }))).toBe("答完了");
    expect(bodyOf(agent("a", "needs_reply", 1))).toBe("答完了");
    expect(bodyOf(agent("a", "needs_approval", 1))).toBe("等你批准");
    expect(bodyOf(agent("a", "needs_approval", 1, { waiting_for: "Bash：npm publish" }))).toBe("等你批准　Bash：npm publish");
  });
  it("says a question tool's question, and never the reply of the turn before", () => {
    const base = { status: "needs_reply" as const, last_message: "Deployed." };
    expect(bodyOf({ ...base, wait_kind: "question_tool", waiting_for: "Pick one:" })).toBe("Pick one:");
    // The tool did not say its question.
    for (const silent of [true, false]) expect(bodyOf({ ...base, wait_kind: "question_tool", waiting_for: null, silent })).toBe("有问题问你");
    expect(bodyOf({ ...base, waiting_for: null, silent: true })).toBe("答完了");
    // It ended on its question to the person, without another word.
    expect(bodyOf({ ...base, wait_kind: "turn_question", waiting_for: "Which color?", silent: true })).toBe("Which color?");
    expect(bodyOf({ ...base, waiting_for: "Deployed." })).toBe("Deployed.");
  });
});

describe("staleNotices", () => {
  const waiting = [agent("a", "needs_approval", 5), agent("b", "needs_reply", 6, { mark: "new" })];

  it("opening one waiting session takes out only its own notification", () => {
    expect(staleNotices(new Set(["a", "b"]), waiting, "a", true)).toEqual(["a"]);
  });

  it("window in the back: the session in front keeps its notification", () => {
    expect(staleNotices(new Set(["a", "b"]), waiting, "a", false)).toEqual([]);
  });

  it("an agent that no longer needs the user, or is gone, loses its notification", () => {
    const later = [agent("a", "running", 9)];
    expect(staleNotices(new Set(["a", "b"]), later, null, false)).toEqual(["a", "b"]);
  });
});

// Decision queue step 6 (Eddie, 2026-12-16): one daily summary at 09:00 of the waits over a day old, a click to the
// oldest. The first notice per wait above is left as it was.
describe("the daily nudge", () => {
  /** 2026-12-<day> <hour>:<minute> local time. */
  const local = (day: number, hour: number, minute = 0) => new Date(2026, 11, day, hour, minute);
  const secs = (d: Date) => Math.floor(d.getTime() / 1000);
  const HOUR = 3600;
  /** A finished turn that began `ageHours` before 2026-12-16 09:00. */
  const waitAged = (name: string, ageHours: number, extra: Partial<AgentView> = {}) =>
    agent(name, "needs_reply", secs(local(16, 9)) - ageHours * HOUR, { mark: "new", wait_id: `w-${name}`, session_id: `s-${name}`, ...extra });
  const tasks: Task[] = [
    { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["old", "older", "young", "snoozed", "answered"] },
    { id: "u", project: "/w", name: "U", auto_name: false, created_at: 2, agents: [] },
  ];

  /** The home's `nudge-day` (nudge.rs `claim`): shared by every window and run that uses it. */
  function home() {
    let last: string | null = null;
    return { claim: async (day: string) => (last !== null && last >= day ? false : ((last = day), true)) };
  }
  /** One window: a fake clock the test moves, the list it would show at that time, and what it sent. */
  function aWindow(shared: ReturnType<typeof home>, agents: () => AgentView[]) {
    const clock = { now: local(16, 8) };
    const sent: Notice[] = [];
    const check = dailyNudger({
      now: () => clock.now,
      waits: () => waitingList(tasks, agents(), {}, secs(clock.now)),
      claim: shared.claim,
      send: async (n) => { sent.push(n); },
    });
    return { clock, sent, check };
  }
  const someWaits = () => [waitAged("old", 30), waitAged("older", 50), waitAged("young", 2)];

  it("sends one summary a day, from 09:00, counting only the waits over a day old", async () => {
    expect(NUDGE_HOUR).toBe(9);
    const w = aWindow(home(), someWaits);
    await w.check();
    w.clock.now = local(16, 8, 59);
    await w.check();
    expect(w.sent).toEqual([]);
    w.clock.now = local(16, 9);
    await w.check();
    expect(w.sent).toEqual([{ agent: NUDGE_NOTICE, title: "等你的事 · 12月16日", body: "2 件等了超过一天" }]);
    // Checked every minute for the rest of the day: nothing more.
    for (const [h, m] of [[9, 1], [12, 0], [23, 59]]) { w.clock.now = local(16, h, m); await w.check(); }
    expect(w.sent).toHaveLength(1);
    // The next morning: one again, and the young wait is now over a day old as well.
    w.clock.now = local(17, 8);
    await w.check();
    expect(w.sent).toHaveLength(1);
    w.clock.now = local(17, 9, 1);
    await w.check();
    expect(w.sent.map((n) => [n.title, n.body])).toEqual([["等你的事 · 12月16日", "2 件等了超过一天"], ["等你的事 · 12月17日", "3 件等了超过一天"]]);
  });

  it("an app started after 09:00 sends the day's summary at once, and a restart or a second window does not repeat it", async () => {
    const shared = home();
    const first = aWindow(shared, someWaits);
    first.clock.now = local(16, 14, 30);
    await first.check();
    expect(first.sent).toHaveLength(1);
    // Restarted, and a second window running too: both read the same home.
    const again = aWindow(shared, someWaits);
    const other = aWindow(shared, someWaits);
    again.clock.now = other.clock.now = local(16, 15);
    await Promise.all([again.check(), other.check()]);
    expect([...again.sent, ...other.sent]).toEqual([]);
    // Two windows that start together the next day: one summary between them.
    again.clock.now = other.clock.now = local(17, 10);
    await Promise.all([again.check(), other.check()]);
    expect(again.sent.length + other.sent.length).toBe(1);
  });

  it("leaves out snoozed, answered and young waits, and sends nothing when none is left", async () => {
    const agents = () => [
      waitAged("young", 23),
      waitAged("snoozed", 40, { snoozed_until: secs(local(16, 18)) }),
      // Answered: the conversation went back to work long ago, and stays at it.
      agent("answered", "running", secs(local(16, 9)) - 40 * HOUR),
    ];
    const shared = home();
    const w = aWindow(shared, agents);
    w.clock.now = local(16, 9);
    await w.check();
    expect(w.sent).toEqual([]);
    expect(nudgeNotice(waitingList(tasks, agents(), {}, secs(local(16, 9))), secs(local(16, 9)))).toBe(null);
    // The day was taken all the same: a wait that turns a day old at 10:00 waits for tomorrow's summary.
    const later = aWindow(shared, () => [waitAged("young", 25)]);
    later.clock.now = local(16, 10);
    await later.check();
    expect(later.sent).toEqual([]);
  });

  it("counts the list as it is once the day is taken: a wait answered or snoozed meanwhile is left out", async () => {
    let agents = someWaits();
    let release: (yes: boolean) => void = () => {};
    const sent: Notice[] = [];
    const check = dailyNudger({
      now: () => local(16, 9),
      waits: () => waitingList(tasks, agents, {}, secs(local(16, 9))),
      claim: () => new Promise((resolve) => { release = resolve; }),
      send: async (n) => { sent.push(n); },
    });
    const pending = check();
    agents = [waitAged("old", 30, { snoozed_until: secs(local(16, 18)) }), waitAged("older", 50), waitAged("young", 2)];
    release(true);
    await pending;
    expect(sent.map((n) => n.body)).toEqual(["1 件等了超过一天"]);
  });

  it("a claim answered after midnight sends nothing: that day is over", async () => {
    let now = local(16, 23, 59);
    let release: (yes: boolean) => void = () => {};
    const sent: Notice[] = [];
    const check = dailyNudger({
      now: () => now,
      waits: () => waitingList(tasks, someWaits(), {}, secs(now)),
      claim: () => new Promise((resolve) => { release = resolve; }),
      send: async (n) => { sent.push(n); },
    });
    const pending = check();
    now = local(17, 0, 1);
    release(true);
    await pending;
    expect(sent).toEqual([]);
  });

  it("does not count the tasks awaiting the master's sign-off", () => {
    vi.useFakeTimers();
    vi.setSystemTime(local(16, 9));
    try {
      setTaskFile({ current: null, tasks });
      setAgents([waitAged("old", 30)]);
      const longAgo = secs(local(16, 9)) - 72 * HOUR;
      setAwaitingSignoffs([{ task_id: "u", task: "U", at: longAgo, by: "old", checked: "Ran it" }]);
      expect(getSignoffRows()).toHaveLength(1);
      expect(nudgeNotice(getWaitingList(), secs(local(16, 9)))?.body).toBe("1 件等了超过一天");
    } finally {
      vi.useRealTimers();
      setAwaitingSignoffs([]);
      setAgents([]);
    }
  });

  it("a click opens the oldest wait listed at the click, as ⌘J opens a row", () => {
    const now = secs(local(16, 9));
    const list = waitingList(tasks, someWaits(), {}, now);
    expect(nudgeTarget(list)).toMatchObject({ agent: { name: "older" }, task: { id: "t" } });
    // Answered since the summary went out: the next oldest.
    expect(nudgeTarget(waitingList(tasks, [waitAged("old", 30), waitAged("young", 2)], {}, now))?.agent.name).toBe("old");
    expect(nudgeTarget([])).toBe(null);
  });

  it("a question to the person counts from when it was asked, not from the turn that ended since (#563)", () => {
    const now = secs(local(16, 9));
    const asked = waitAged("young", 2, { ask: { id: "ask-1", question: "Merge?", options: [], at: now - 60 * HOUR } });
    const list = waitingList(tasks, [waitAged("old", 30), waitAged("older", 50), asked], {}, now);
    expect(oldWaits(list, now).map((w) => w.agent.name)).toEqual(["young", "older", "old"]);
    expect(nudgeTarget(list)?.agent.name).toBe("young");
  });

  it("names the local day, padded", () => {
    expect(localDay(new Date(2027, 0, 5, 9))).toBe("2027-01-05");
    expect(localDay(local(16, 23, 59))).toBe("2026-12-16");
  });
});
