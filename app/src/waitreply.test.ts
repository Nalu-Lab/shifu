import { describe, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
import { invoke } from "@tauri-apps/api/core";
import { WaitReply, replyIdentity, validReply } from "./waitreply";
import type { AgentView } from "./format";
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
