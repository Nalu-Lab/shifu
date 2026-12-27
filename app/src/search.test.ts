import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";
import { findAgents, type Hit, transcriptSearch } from "./search";
import type { Task } from "./tasks";

function agent(name: string, since: number, title: string | null, last: string | null = null): AgentView {
  return { name, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title, status: "idle", status_since: since, last_message: last, exited: false };
}
const task = (id: string, name: string, agents: string[]): Task => ({ id, project: "/u/Workspace", name, auto_name: false, created_at: 1, agents });

describe("transcript search while an earlier read is pending", () => {
  afterEach(() => { vi.useRealTimers(); });

  function setup() {
    vi.useFakeTimers();
    let finish!: (hits: Hit[]) => void;
    let reject!: (e: unknown) => void;
    const load = vi.fn((_query: string) => new Promise<Hit[]>((yes, no) => { finish = yes; reject = no; }));
    const apply = vi.fn();
    const failed = vi.fn();
    const search = transcriptSearch(load, apply, failed);
    return { search, load, apply, failed, finish: (hits: Hit[] = []) => finish(hits), reject: () => reject(new Error("failed")) };
  }

  it("runs only the first and the newest settled query", async () => {
    const t = setup();
    for (let i = 0; i < 50; i++) {
      t.search(String(i));
      await vi.advanceTimersByTimeAsync(200);
    }
    expect(t.load.mock.calls).toEqual([["0"]]);
    t.finish([{ agent: "old", count: 1, snippet: "0", user: true }]);
    await vi.advanceTimersByTimeAsync(0);
    expect(t.load.mock.calls).toEqual([["0"], ["49"]]);
    expect(t.apply).not.toHaveBeenCalled();
    const newest = [{ agent: "new", count: 9, snippet: "第49次", user: false }];
    t.finish(newest);
    await vi.advanceTimersByTimeAsync(0);
    expect(t.apply.mock.calls).toEqual([[newest]]);
  });

  it("clearing discards the result, queued read and any late error", async () => {
    for (const fail of [false, true]) {
      const t = setup();
      t.search("first");
      await vi.advanceTimersByTimeAsync(200);
      t.search("second");
      await vi.advanceTimersByTimeAsync(200);
      t.search("  ");
      if (fail) t.reject(); else t.finish();
      await vi.advanceTimersByTimeAsync(500);
      expect(t.apply).not.toHaveBeenCalled();
      expect(t.failed).not.toHaveBeenCalled();
      expect(t.load).toHaveBeenCalledTimes(1);
    }
  });

  it("keeps the debounce and recovers after a failed read", async () => {
    const t = setup();
    t.search("report");
    await vi.advanceTimersByTimeAsync(199);
    expect(t.load).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    t.reject();
    await vi.advanceTimersByTimeAsync(0);
    expect(t.failed).toHaveBeenCalledTimes(1);
    t.search("next");
    await vi.advanceTimersByTimeAsync(200);
    expect(t.load).toHaveBeenLastCalledWith("next");
  });

  it("only delivers the latest input through a walk of edits, clears, delays and replies", async () => {
    const t = setup();
    let seed = 614;
    let current = "", running = "", waiting = false, age = 0;
    let started = 0, applied = 0, errors = 0;
    const states = new Set<string>();
    for (let i = 0; i < 600; i++) {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      const action = seed >>> 29;
      let elapsed = 0;
      if (action < 3) {
        current = action ? "query" + i : "";
        t.search(current);
        waiting = !!current;
        age = 0;
      } else if (action < 6) {
        elapsed = [1, 199, 240][action - 3];
        age += elapsed;
      } else if (running) {
        if (action === 6) t.finish(); else t.reject();
        if (running === current) {
          if (action === 6) applied++; else errors++;
        }
        running = "";
      }
      await vi.advanceTimersByTimeAsync(elapsed);
      if (!running && waiting && age >= 200) {
        started++;
        running = current;
        waiting = false;
        expect(t.load).toHaveBeenLastCalledWith(current);
      }
      expect([t.load.mock.calls.length, t.apply.mock.calls.length, t.failed.mock.calls.length], "step " + i)
        .toEqual([started, applied, errors]);
      const read = !running ? "idle" : running === current ? "current" : "stale";
      const input = !current ? "clear" : !waiting ? "sent" : age >= 200 ? "queued" : "typing";
      states.add(read + "/" + input);
    }
    expect([...states].sort()).toEqual(["current/sent", "idle/clear", "idle/sent", "idle/typing", "stale/clear", "stale/queued", "stale/typing"]);
  });
});

describe("findAgents", () => {
  const agents = [agent("a", 10, "相册云端同步"), agent("b", 30, "股市", "分屏已经做好"), agent("c", 20, "Kimi 接入"), agent("orphan", 99, "分屏")];
  const tasks = [task("t1", "游戏", ["a"]), task("t2", "Shifu 分屏", ["b", "c"])];

  it("puts name matches first, then conversation matches, newest first within each", () => {
    const got = findAgents("分屏", tasks, agents, [{ agent: "a", count: 3, snippet: "…讲到分屏…", user: true }]);
    // b and c match through their task's name; a only through what was said; orphan has no task.
    expect(got.map((f) => [f.agent.name, f.byName, f.snippet, f.count])).toEqual([
      ["b", true, "分屏已经做好", 1],
      ["c", true, null, 0],
      ["a", false, "…讲到分屏…", 3],
    ]);
  });

  it("ignores case and surrounding spaces, and finds nothing for an empty query", () => {
    expect(findAgents("  kimi ", tasks, agents, []).map((f) => f.agent.name)).toEqual(["c"]);
    expect(findAgents("workspace", tasks, agents, []).length).toBe(3);
    expect(findAgents("   ", tasks, agents, [])).toEqual([]);
  });
});
