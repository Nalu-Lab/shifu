import { describe, expect, it, vi } from "vitest";
import { deliverableLinks, PastTasks, PAST_TASKS_KEY, taskView } from "./pasttasks";
import type { AgentView } from "./format";
import type { Task } from "./tasks";
import type { Draft } from "./store";

const member = (name: string): AgentView => ({ name, kind: "codex", cwd: "/fixture/project", dir_name: "project", branch: null, title: name,
  status: "needs_reply", status_since: 1, last_message: "Finished", exited: false, session_id: `session-${name}`, rev: 1, turn_done: true });
const task = (id = "t-1"): Task => ({ id, project: "/fixture/project", name: "Same task", auto_name: false, created_at: 1, agents: ["manager", "librarian", "mentor", "business", "data"], mode: "team" });
function storage() {
  const data = new Map<string, string>();
  return { data, getItem: (key: string) => data.get(key) ?? null, setItem: (key: string, value: string) => { data.set(key, value); } };
}
function scene() {
  const disk = storage();
  let tasks = [task(), task("t-2")];
  let agents = tasks[0].agents.map(member);
  let drafts: Draft[] = [];
  let fingerprint = "local-mac-original";
  let reasons: string[] = [];
  const check = vi.fn(async () => ({ fingerprint, reasons }));
  const changed = vi.fn();
  const past = new PastTasks(disk, check, changed);
  return { disk, past, check, changed, current: () => ({ tasks, agents, drafts }),
    setTasks: (value: Task[]) => { tasks = value; }, setAgents: (value: AgentView[]) => { agents = value; },
    setDrafts: (value: Draft[]) => { drafts = value; }, setFingerprint: (value: string) => { fingerprint = value; }, setReasons: (value: string[]) => { reasons = value; },
    move: () => past.move(tasks[0], agents, drafts, () => ({ tasks, agents, drafts })), reconcile: () => past.reconcile(tasks, agents, drafts) };
}

describe("local Past Tasks", () => {
  it("B1/B2 keeps one original task, order, pin/layout inputs, current task and all members through five cycles", async () => {
    const s = scene();
    const before = JSON.stringify(s.current());
    const startIds = s.current().tasks.map(task => task.id);
    for (let round = 0; round < 5; round++) {
      await s.move();
      expect(s.past.has("t-1")).toBe(true);
      expect(s.past.has("t-2")).toBe(false);
      expect(JSON.stringify(s.current())).toBe(before);
      expect(JSON.parse(s.disk.getItem(PAST_TASKS_KEY)!).entries).toHaveLength(1);
      s.past.returnToList("t-1");
      expect(s.past.has("t-1")).toBe(false);
      expect(JSON.parse(s.disk.getItem(PAST_TASKS_KEY)!).entries).toHaveLength(0);
    }
    expect(s.current().tasks.map(task => task.id)).toEqual(startIds);
    expect(s.disk.data.size).toBe(1);
  });
  it("B3 blocks drafts and reports the specific member before any backend check", async () => {
    const s = scene();
    s.setDrafts([{ of: "data", field: "reply", label: "Data Analyst", text: "do not lose this" }]);
    await expect(s.move()).rejects.toThrow("Data Analyst: unsent draft");
    expect(s.check).not.toHaveBeenCalled();
    expect(s.past.has("t-1")).toBe(false);
  });
  it.each(["working", "draft or input unknown", "question", "approval", "awaiting sign-off", "delivery unconfirmed", "background state unknown"])("B3 preserves a task blocked by %s", async reason => {
    const s = scene();
    s.setReasons([`data: ${reason}`]);
    await expect(s.move()).rejects.toThrow(`data: ${reason}`);
    expect(s.past.has("t-1")).toBe(false);
  });
  it("B6 lets a new event overtake an in-flight move", async () => {
    const s = scene();
    let finish!: (value: { fingerprint: string; reasons: string[] }) => void;
    s.check.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const moving = s.move();
    await Promise.resolve();
    s.setAgents(s.current().agents.map(agent => agent.name === "data" ? { ...agent, rev: 2, status: "needs_approval" } : agent));
    finish({ fingerprint: "old", reasons: [] });
    await expect(moving).rejects.toThrow("changed");
    expect(s.past.has("t-1")).toBe(false);
  });
  it.each(["message", "approval", "membership", "session", "draft"])("B6 restores immediately on %s and preserves the event", async kind => {
    const s = scene(); await s.move();
    if (kind === "membership") s.setTasks([{ ...s.current().tasks[0], agents: ["data"] }]);
    else if (kind === "draft") s.setDrafts([{ of: "data", field: "reply", label: "Data", text: "new draft" }]);
    else s.setAgents(s.current().agents.map(agent => agent.name === "data" ? { ...agent, rev: 2, ...(kind === "session" ? { session_id: "new-session" } : kind === "approval" ? { status: "needs_approval" as const } : {}) } : agent));
    const expected = JSON.stringify(s.current());
    await s.reconcile();
    expect(s.past.has("t-1")).toBe(false);
    expect(JSON.stringify(s.current())).toBe(expected);
  });
  it("B6 restores for inbox/sign-off changes without waking any member", async () => {
    const s = scene(); await s.move();
    s.setFingerprint("new-message-or-signoff"); await s.reconcile();
    expect(s.past.has("t-1")).toBe(false);
    expect(s.current().agents.every(agent => agent.rev === 1)).toBe(true);
  });
  it("B7 validates a restart against this Mac and never hides a same-name task by name", async () => {
    const s = scene(); await s.move();
    const restarted = new PastTasks(s.disk, s.check, () => {});
    expect(restarted.has("t-1")).toBe(false);
    await restarted.reconcile(...[s.current().tasks, s.current().agents, []] as const);
    expect(restarted.has("t-1")).toBe(true);
    expect(restarted.has("t-2")).toBe(false);
    s.setFingerprint("another-mac");
    await restarted.reconcile(s.current().tasks, s.current().agents, []);
    expect(restarted.has("t-1")).toBe(false);
  });
  it.each(["{", "null", '{"version":2,"entries":[]}', '{"version":1,"entries":[{},{}]}'])("B7 fails open on damaged preferences: %s", async saved => {
    const s = scene(); s.disk.setItem(PAST_TASKS_KEY, saved);
    const past = new PastTasks(s.disk, s.check, () => {});
    await past.reconcile(s.current().tasks, s.current().agents, []);
    expect(past.has("t-1")).toBe(false);
  });
  it("does not store task records, message bodies, questions, drafts or deliverable copies", async () => {
    const s = scene();
    s.setAgents(s.current().agents.map(agent => ({ ...agent, last_message: "PRIVATE MESSAGE BODY" })));
    await s.move();
    const saved = s.disk.getItem(PAST_TASKS_KEY)!;
    expect(saved).not.toContain("PRIVATE MESSAGE BODY");
    expect(saved.length).toBeLessThan(2000);
    s.past.setEnabled(false);
    expect(s.past.has("t-1")).toBe(false);
  });
  it("fails open on rejected checks and storage failures", async () => {
    const s = scene(); await s.move(); s.check.mockRejectedValueOnce(new Error("unreadable"));
    await s.reconcile(); expect(s.past.has("t-1")).toBe(false);
    const bad = new PastTasks({ getItem: () => null, setItem: () => { throw Error("quota"); } }, s.check, () => {});
    await expect(bad.move(s.current().tasks[0], s.current().agents, [], s.current)).rejects.toThrow("quota");
    expect(bad.has("t-1")).toBe(false);
  });
  it("read marks do not change the saved identity", () => {
    const s = scene(); const t = s.current().tasks[0];
    expect(taskView(t, s.current().agents)).toBe(taskView(t, s.current().agents.map(agent => ({ ...agent, mark: "parked" }))));
  });
  it("seeded random walk: display changes never mutate task identity, members or active work", async () => {
    const s = scene(); let seed = 0x2468ace; const reached = new Set<string>();
    let steps = 0;
    for (; steps < 1000; steps++) {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      const action = seed % 6;
      const before = JSON.stringify(s.current());
      if (action === 0) await s.move();
      if (action === 1) s.past.returnToList("t-1");
      if (action === 2) await s.reconcile();
      if (action === 3) s.past.setEnabled(false);
      if (action === 4) s.past.setEnabled(true);
      if (action === 5) { s.setFingerprint(`event-${steps}`); await s.reconcile(); }
      expect(JSON.stringify(s.current())).toBe(before);
      expect(s.current().tasks).toHaveLength(2);
      const saved = JSON.parse(s.disk.getItem(PAST_TASKS_KEY) ?? '{"entries":[]}');
      expect(saved.entries.length).toBeLessThanOrEqual(1);
      reached.add(`${action}:${s.past.has("t-1")}:${s.past.showing}`);
    }
    expect(steps).toBe(1000); expect(reached.size).toBeGreaterThanOrEqual(10);
    console.info(`Past Tasks random walk: ${steps} steps, ${reached.size} action/display states, seed 0x2468ace`);
  });
});

it("B4 finds only existing local file links, de-duplicates and strips source line labels", () => {
  expect(deliverableLinks("[Result](/fixture/report.csv) [Again](/fixture/report.csv) [Handoff](</fixture/HANDOFF.md:12>) [Unsafe](javascript:alert) [Web](https://example.com) [Relative](report.csv)"))
    .toEqual([{ label: "Again", path: "/fixture/report.csv" }, { label: "Handoff", path: "/fixture/HANDOFF.md" }]);
});

import { resumeOriginal } from "./pasttasks";
describe("B5 Resume Original Conversation", () => {
  function hooks() {
    const s = scene();
    const order: string[] = [];
    return { s, order, hooks: { returnToList: vi.fn((id: string) => { order.push(`return:${id}`); }),
      resume: vi.fn(async (...args: string[]) => { order.push(`resume:${args.join(":")}`); }),
      refresh: vi.fn(async () => { order.push("refresh"); }), current: s.current,
      open: vi.fn(async (task: string, name: string) => { order.push(`open:${task}:${name}`); }) } };
  }
  it("returns first, invokes one exact identity command, then opens only the requested member", async () => {
    const f = hooks();
    await resumeOriginal(f.s.current().tasks[0], f.s.current().agents[4], f.hooks);
    expect(f.hooks.resume).toHaveBeenCalledExactlyOnceWith("t-1", "data", "session-data", "/fixture/project", "codex");
    expect(f.hooks.open).toHaveBeenCalledExactlyOnceWith("t-1", "data");
    expect(f.order[0]).toBe("return:t-1"); expect(f.order.at(-1)).toBe("open:t-1:data");
    expect(f.s.current().agents.slice(0, 4).map(agent => agent.name)).toEqual(["manager", "librarian", "mentor", "business"]);
  });
  it("never opens or falls back to name-only launch when exact resume fails", async () => {
    const f = hooks(); f.hooks.resume.mockRejectedValueOnce(new Error("Original session not ready"));
    await expect(resumeOriginal(f.s.current().tasks[0], f.s.current().agents[4], f.hooks)).rejects.toThrow("not ready");
    expect(f.hooks.returnToList).toHaveBeenCalled(); expect(f.hooks.open).not.toHaveBeenCalled(); expect(f.hooks.refresh).not.toHaveBeenCalled();
  });
  it("does not open a changed member even after a successful command", async () => {
    const f = hooks();
    f.hooks.refresh.mockImplementationOnce(async () => { f.s.setAgents(f.s.current().agents.map(agent => ({ ...agent, session_id: "other" }))); });
    await expect(resumeOriginal(f.s.current().tasks[0], f.s.current().agents[4], f.hooks)).rejects.toThrow("identity changed");
    expect(f.hooks.open).not.toHaveBeenCalled();
  });
});

import { originalResumeOffered, ORIGINAL_RESUME_KINDS_KEY } from "./pasttasks";
it("keeps Resume Original Conversation off until that local kind is explicitly opted in", () => {
  const disk = storage();
  expect(originalResumeOffered("codex", disk)).toBe(false);
  disk.setItem(ORIGINAL_RESUME_KINDS_KEY, '["codex"]');
  expect(originalResumeOffered("codex", disk)).toBe(true);
  expect(originalResumeOffered("claude", disk)).toBe(false);
  disk.setItem(ORIGINAL_RESUME_KINDS_KEY, "{");
  expect(originalResumeOffered("codex", disk)).toBe(false);
});

import { pastTaskOrder } from "./pasttasks";
it("preserves historical order slots while active task rows are reordered", () => {
  expect(pastTaskOrder(["a", "past", "b", "c"], ["c", "a", "b"])).toEqual(["c", "past", "a", "b"]);
});
it("rejects an in-flight move overtaken by a pending-state reconciliation", async () => {
  const s = scene(); let finish!: (value: { fingerprint: string; reasons: string[] }) => void;
  s.check.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  const moving = s.move(); await Promise.resolve(); await s.reconcile(); finish({ fingerprint: "old", reasons: [] });
  await expect(moving).rejects.toThrow("changed"); expect(s.past.has("t-1")).toBe(false);
});
it("keeps a returned task visible in this window after preference writing fails", async () => {
  const s = scene(); await s.move();
  s.disk.setItem = () => { throw Error("quota"); };
  expect(() => s.past.returnToList("t-1")).toThrow("quota");
  await s.reconcile(); expect(s.past.has("t-1")).toBe(false);
});
it("uses the existing balanced file-link parser for parentheses and source anchors", () => {
  expect(deliverableLinks("[Result](/fixture/result(v2).csv#L12) [Handoff](</fixture/HANDOFF.md:12>)"))
    .toEqual([{ label: "Result", path: "/fixture/result(v2).csv" }, { label: "Handoff", path: "/fixture/HANDOFF.md" }]);
});
