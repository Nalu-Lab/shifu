import { beforeEach, describe, expect, it } from "vitest";
import type { AgentView } from "./format";
import { unreadItem } from "./marks";
import { type Resources, toSleep } from "./memory";
import { canRest } from "./notnow";
import { currentlyNeeding, oldWaits, staleNotices } from "./notify";
import type { Task } from "./tasks";
import { waitingList } from "./tasks";
import { recordWaitingOpened } from "./waitingseen";
import { addDraftSource, attentionCount, drafts, findAgent, getAgents, getWaitingList, initSeen, initWaitingOpened, setActiveAgent, setAgents, setTaskFile } from "./store";

const agent = (name: string, overrides: Partial<AgentView> = {}): AgentView => ({
  name, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title: name, status: "needs_reply", status_since: 100,
  last_message: "Done.", waiting_for: "Done.", exited: false, session_id: `s-${name}`, wait_id: `w-${name}-1`,
  wait_kind: "turn_done", turn_done: true, rev: 1, mark: "new", ...overrides,
});
const task: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a", "b", "c"] };

describe("Done, let it rest", () => {
  beforeEach(() => {
    initSeen({});
    initWaitingOpened({});
    setActiveAgent(null);
    setTaskFile({ current: null, tasks: [task] });
  });

  it("is offered on a finished turn that asks nothing, and on nothing else", () => {
    expect(canRest(agent("a"))).toBe(true);
    expect(canRest(agent("a", { mark: "parked" }))).toBe(true);
    for (const other of [
      { wait_kind: "approval", status: "needs_approval" }, { wait_kind: "question_tool" }, { wait_kind: "turn_question" },
      { wait_kind: "none" }, { wait_kind: undefined }, { wait_id: undefined }, { exited: true }, { status: "running" },
      { ask: { id: "ask-you-1", question: "Merge it", options: [] } },
      { pending_questions: ["Which branch?"], pending_question_ids: ["q-1"] },
      // Listed as a question by the row's own reading of its last line, whatever kind was recorded.
      { waiting_for: "Merge it?", last_message: "Merge it?" },
    ] as Partial<AgentView>[]) expect(canRest(agent("a", other)), JSON.stringify(other)).toBe(false);
  });

  it("a rested wait leaves the list, the badge, the nudge and the notifications; its next wait shows", () => {
    setAgents([agent("a", { rested: true }), agent("b", { status_since: 200 })]);
    expect(getWaitingList().map((w) => w.agent.name)).toEqual(["b"]);
    expect(attentionCount()).toBe(1);
    expect(oldWaits(getWaitingList(), 10 * 86400).map((w) => w.agent.name)).toEqual(["b"]);
    expect([...currentlyNeeding(getAgents())]).toEqual(["b|w-b-1"]);
    expect(staleNotices(new Set(["a", "b"]), getAgents(), null, false)).toEqual(["a"]);
    // Read, and not to be marked unread: there is no wait to bring back.
    expect(findAgent("a")?.mark).toBe("parked");
    expect(unreadItem(findAgent("a"))).toEqual([]);
    setAgents([agent("a", { wait_id: "w-a-2", status_since: 300 }), agent("b", { status_since: 200 })]);
    expect(getWaitingList().map((w) => w.agent.name)).toEqual(["b", "a"]);
    expect(attentionCount()).toBe(2);
  });

  it("hides only that wait: a question Codex asks meanwhile is listed", () => {
    const codex = agent("c", { kind: "codex", rested: true, pending_questions: ["Which branch?"], pending_question_ids: ["q-1"] });
    expect(waitingList([task], [codex]).map((w) => [w.agent.name, w.agent.pending_questions])).toEqual([["c", ["Which branch?"]]]);
  });

  it("a Codex question opened before the later turn was let rest is listed by the rule for seen questions", () => {
    const question = { kind: "codex", pending_questions: ["Which branch?"], pending_question_ids: ["q-1"] };
    const working = agent("c", { ...question, status: "running", wait_id: undefined, wait_kind: "question_tool" });
    const opened = recordWaitingOpened({}, working);
    const rows = (over: Partial<AgentView>) => waitingList([task], [agent("c", { ...question, ...over })], opened, 1000)
      .map((w) => [w.agent.name, w.agent.pending_questions, w.seen]);
    // The same as while it worked, before the turn that was let rest or snoozed.
    const seen = waitingList([task], [working], opened, 1000).map((w) => [w.agent.name, w.agent.pending_questions, w.seen]);
    expect(rows({ rested: true })).toEqual(seen);
    expect(rows({ snoozed_until: 2000 })).toEqual(seen);
  });

  it("tells every unsent draft, from every place one is typed; a draft lists no wait", () => {
    const draft = (field: string, of: string) => ({ field, of, label: of, text: "later" });
    const typed = [draft("reply", "a")];
    addDraftSource(() => typed);
    addDraftSource(() => [draft("drawer", "a"), draft("drawer", "c")]);
    const held = () => drafts().map((d) => `${d.field} ${d.of}`);
    expect(held()).toEqual(["reply a", "drawer a", "drawer c"]);
    typed.push(draft("reply", "b"));
    expect(held()).toEqual(["reply a", "reply b", "drawer a", "drawer c"]);
    // Kept in the sidebar for its text alone, it is not waiting: the badge, ⌘J and the nudge read this list.
    setAgents([agent("a", { rested: true })]);
    expect(getWaitingList()).toEqual([]);
    expect(attentionCount()).toBe(0);
  });

  it("sleeps as any finished conversation does, with the same exceptions", () => {
    const r = { agents: [{ name: "a", bytes: 1, processes: 1, cpu: 0, resumable: true }] } as unknown as Resources;
    const asleep = (over: Partial<AgentView>, now = 100 + 5 * 3600) => toSleep(r, () => agent("a", { rested: true, ...over }), new Set(), now, 4).length;
    expect(asleep({})).toBe(1);
    expect(asleep({}, 100 + 3 * 3600)).toBe(0);
    expect(asleep({ pending_work: true })).toBe(0);
    expect(asleep({ turn_done: false })).toBe(0);
  });
});
