import { describe, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const live = vi.hoisted(() => ({ agents: [] as import("./format").AgentView[] }));
vi.mock("./store", async (original) => ({ ...await original<typeof import("./store")>(), getAgents: () => live.agents }));
import { invoke } from "@tauri-apps/api/core";
import { QUICK, WaitReply, draftHeld, quickReplies, readyToSend, replyIdentity, validReply } from "./waitreply";
import type { AgentView } from "./format";
import { tr } from "./i18n";
import { recordWaitingOpened } from "./waitingseen";
import { waitingList, type Task } from "./tasks";
const agent: AgentView = { name: "a", kind: "codex", cwd: "/w", dir_name: "w", branch: null,
  title: null, status: "needs_reply", status_since: 1, last_message: "Which branch?", exited: false,
  session_id: "s", pane_id: "%1", wait_id: "A", wait_kind: "turn_question", mark: "parked" };

describe("guarded typed reply", () => {
  it("keeps a long known queue pending and stops after its terminal outcome", async () => {
    vi.useFakeTimers();
    try {
      const phases: string[] = [];
      const view = Object.create(WaitReply.prototype) as {
        showPhase(phase: string): void;
        poll(name: string, requestId: string, epoch: number, identity: string): Promise<void>;
      };
      view.showPhase = (phase) => { phases.push(phase); };
      let reads = 0;
      vi.mocked(invoke).mockImplementation(async () => (++reads <= 35 ? "queued" : "cancelled") as never);
      const finished = view.poll("a", "long-queue", 1, "original-wait");
      await vi.advanceTimersByTimeAsync(350000);
      await finished;
      expect(phases).toHaveLength(36);
      expect(phases.at(-1)).toBe("cancelled");
      expect(phases).not.toContain("unknown");
      await vi.advanceTimersByTimeAsync(60000);
      expect(reads).toBe(36);
    } finally {
      vi.useRealTimers();
      vi.mocked(invoke).mockReset();
    }
  });

  it("requires every exact destination and excludes native waits", () => {
    expect(replyIdentity(agent)).not.toBeNull();
    expect(replyIdentity({ ...agent, kind: "claude", wait_kind: "turn_done" })).not.toBeNull();
    for (const extra of [{ exited: true }, { asleep: true }, { status: "running" }, { kind: "kimi" },
      { session_id: "" }, { pane_id: " " }, { wait_id: "" }, { wait_kind: "approval" },
      { wait_kind: "question_tool" }, { wait_kind: undefined }, { pending_questions: ["Q"] }] as Partial<AgentView>[]) {
      expect(replyIdentity({ ...agent, ...extra })).toBeNull();
    }
    expect(replyIdentity({ ...agent, wait_id: "B" })).not.toBe(replyIdentity(agent));
  });
  it("a draft goes only to the wait it was typed for, and says why while it cannot", () => {
    const typedFor = replyIdentity(agent)!;
    const held = (over: Partial<AgentView>) => draftHeld("a", typedFor, [{ ...agent, ...over }]);
    expect(held({})).toBeNull();
    // Snoozed, come back, or read: the wait is still on.
    for (const over of [{ snoozed_until: 9e9 }, { snoozed_until: 1 }, { mark: "parked" }] as Partial<AgentView>[]) expect(held(over)).toBeNull();
    expect(held({ rested: true })).toMatch(/歇着|let rest/);
    expect(held({ pending_questions: ["Q"] })).toMatch(/先答那个|Answer that first/);
    expect(held({ ask: { id: "ask-you-1", question: "Q", options: [] } })).toMatch(/先答那个|Answer that first/);
    for (const over of [{ exited: true }, { asleep: true }]) expect(held(over)).toMatch(/联系不上|cannot be reached/);
    expect(draftHeld("a", typedFor, [])).toMatch(/联系不上|cannot be reached/);
    for (const over of [{ status: "running" }, { wait_id: "B" }, { session_id: "s2" }, { pane_id: "%2" },
      { wait_id: "B", pending_questions: ["Q"] }] as Partial<AgentView>[]) expect(held(over)).toMatch(/往下走|moved on/);
  });
  it("accepts only short single-line deliberate text, counting Unicode characters", () => {
    expect(validReply("  ")).toBe(false);
    expect(validReply("go\nnow")).toBe(false);
    for (const control of ["\t", "\x00", "\x1b", "\x7f", "\u0085"]) {
      expect(validReply(`go${control}now`)).toBe(false);
    }
    expect(validReply("go\u2028now")).toBe(false);
    expect(validReply("😀".repeat(200))).toBe(true);
    expect(validReply("😀".repeat(201))).toBe(false);
    expect(validReply("use the review branch")).toBe(true);
  });
  it("keeps replacement B unseen even with identical text and timestamp", () => {
    const task: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a"] };
    const opened = recordWaitingOpened({}, agent);
    expect(waitingList([task], [agent], opened)[0].seen).toBe(true);
    expect(waitingList([task], [{ ...agent, wait_id: "B" }], opened)[0].seen).not.toBe(true);
  });
});

describe("one-tap answers (decision queue step 2)", () => {
  const finished: AgentView = { ...agent, turn_done: true };

  it("go only on finished Claude and Codex turns that the typed Reply already accepts", () => {
    for (const kind of ["claude", "codex"]) {
      for (const wait_kind of ["turn_question", "turn_done"] as const) {
        expect(quickReplies({ ...finished, kind, wait_kind })).toBe(true);
        expect(quickReplies({ ...finished, kind, wait_kind, ask: null })).toBe(true);
      }
    }
    for (const extra of [
      { turn_done: false }, { turn_done: undefined }, // interrupted (Esc keeps the wait id), or a record from before
      { kind: "antigravity" }, { kind: "kimi" }, { kind: "opencode" },
      { status: "needs_approval", wait_kind: "approval" }, { wait_kind: "question_tool" },
      { pending_questions: ["Which one?"] }, { wait_id: undefined }, { wait_kind: undefined },
      { session_id: null }, { pane_id: undefined }, { exited: true }, { asleep: true },
      { ask: { id: "ask-1", question: "Merge it?", options: ["Yes", "No"] } }, // `shifu ask --you`: step 4's buttons
    ] as Partial<AgentView>[]) {
      expect(quickReplies({ ...finished, ...extra })).toBe(false);
    }
  });

  it("a question has Yes, sent at once, and No, which opens for a reason; any other turn has Continue, sent at once, and Reply, which opens empty", () => {
    const answers = (asked: boolean) => QUICK().filter((a) => a.asked === asked).map(({ label, send, prefill }) => [label, send ?? null, prefill ?? null]);
    expect(answers(true)).toEqual([[tr("好，就这么做", "Yes, go ahead"), tr("好，就这么做", "Yes, go ahead"), null], [tr("不…", "No…"), null, tr("不，", "No, ")]]);
    expect(answers(false)).toEqual([[tr("继续", "Continue"), tr("继续", "Continue"), null], [tr("回复…", "Reply…"), null, ""]]);
    expect([readyToSend("no", ""), readyToSend("  ", "")]).toEqual([true, false]);
    expect(readyToSend("No, ", "No, ")).toBe(false);
    expect(readyToSend("  No,  ", "No, ")).toBe(false);
    expect(readyToSend("No, the tests fail first", "No, ")).toBe(true);
    for (const [start, bare] of [["No, ", "No"], ["Stop, ", "Stop"], ["不，", "不"], ["停下，", "停下"]]) {
      expect(readyToSend(bare, start)).toBe(false); // the comma deleted is no reason
      expect(readyToSend(`${bare}!?`, start)).toBe(false);
      expect(readyToSend(`${start}x`, start)).toBe(true);
    }
    expect(readyToSend("不，测试先失败了", "不，")).toBe(true);
    expect(readyToSend("no", "No, ")).toBe(false);
    expect(readyToSend("STOP!", "Stop, ")).toBe(false);
    expect(readyToSend("no, wrong branch", "No, ")).toBe(true);
    // Any refusal word or quote in place of the start is still no reason.
    for (const bare of ["Stop", "«No»", "“No.”", "No, stop!", "nope", "Stop, no", "不要", "停下！", "『不』"]) {
      expect(readyToSend(bare, "No, ")).toBe(false);
      expect(readyToSend(bare, "Stop, ")).toBe(false);
    }
    expect(readyToSend("«No» the notes are wrong", "No, ")).toBe(true);
    expect(readyToSend("Stop: wait for CI", "No, ")).toBe(true);
    expect(readyToSend("Stop, \nnow", "Stop, ")).toBe(false);
  });

  type Tapper = { tap(text: string, pressed?: string | null): void; feedback: { textContent: string }; staleTap: boolean; identity: string | null; agent: AgentView };
  function row(shown: AgentView): Tapper {
    const view = Object.create(WaitReply.prototype) as Record<string, unknown>;
    Object.assign(view, { form: null, reserved: false, quickButtons: new Map(), identity: replyIdentity(shown),
      agent: shown, element: { isConnected: true, closest: () => null }, feedback: { textContent: "", replaceChildren(words: { textContent: string }) { this.textContent = words.textContent; } }, epoch: 1, staleTap: false, outstanding: new Set() });
    return view as unknown as Tapper;
  }

  it("sends nothing when only the wait id changed since the row was drawn, and the row says so", () => {
    vi.mocked(invoke).mockReset();
    // Same conversation, session, pane, timestamp and text: only the wait is another one.
    live.agents = [{ ...finished, wait_id: "B" }];
    const view = row(finished);
    view.tap("Continue");
    expect(invoke).not.toHaveBeenCalled();
    expect(view.feedback.textContent).toBe(tr("等待内容已变化，没有发送", "The wait changed. Nothing was sent."));
    expect(view.staleTap).toBe(true);
    // Interrupted after it was drawn: the same wait id, but the turn no longer finished.
    live.agents = [{ ...finished, turn_done: false }];
    row(finished).tap("Continue");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("sends nothing when the row moved to a new wait between the press and the click", () => {
    vi.mocked(invoke).mockReset();
    const next = { ...finished, wait_id: "B" };
    // Pressed on A; before the click the row was redrawn for B, which is live and could take an answer.
    live.agents = [next];
    const view = row(next);
    view.tap("Yes, go ahead", replyIdentity(finished));
    expect(invoke).not.toHaveBeenCalled();
    expect(view.feedback.textContent).toBe(tr("等待内容已变化，没有发送", "The wait changed. Nothing was sent."));
  });

  it("sends the tapped text to the exact wait the row shows", async () => {
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockResolvedValue("queued" as never);
    const kept = new Map<string, string>();
    vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => kept.set(k, v), removeItem: (k: string) => kept.delete(k) });
    vi.stubGlobal("document", { createElement: () => ({}) });
    try {
      live.agents = [finished];
      const view = row(finished);
      (view as unknown as { poll(): Promise<void> }).poll = async () => {};
      view.tap("Continue", replyIdentity(finished)); // pressed and clicked on the same wait
      expect(invoke).toHaveBeenCalledTimes(1);
      expect(vi.mocked(invoke).mock.calls[0]).toEqual(["reply_to_wait", expect.objectContaining({
        name: "a", sessionId: "s", paneId: "%1", waitId: "A", text: "Continue" })]);
      // A second tap on the same wait is refused by the reservation.
      view.tap("Continue");
      expect(invoke).toHaveBeenCalledTimes(1);
      await new Promise((resolve) => setTimeout(resolve));
      expect(view.feedback.textContent).toBe(tr("回复已排队", "Reply queued"));
    } finally {
      vi.unstubAllGlobals();
      vi.mocked(invoke).mockReset();
    }
  });
});
