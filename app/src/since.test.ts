import { describe, expect, it } from "vitest";
import type { RecordEvent } from "./api";
import { loadSeen, prune, saveSeen, sinceLooked } from "./since";

const ev = (at: number, kind: RecordEvent["kind"], text = kind): RecordEvent =>
  ({ at, kind, from: "codex-a", to: "claude-b", text } as RecordEvent);

describe("since you looked", () => {
  it("keeps only what came after the last look, the ends of work first and newest first within a kind", () => {
    const events = [ev(10, "told", "old"), ev(20, "told", "a"), ev(30, "reported"), ev(25, "asked"), ev(40, "told", "b"),
      ev(35, "signed"), ev(22, "sent_back"), ev(21, "answered")];
    expect(sinceLooked(events, 20).map((e) => e.text)).toEqual(["sent_back", "reported", "signed", "answered", "asked", "b"]);
    expect(sinceLooked(events, 40)).toEqual([]);
  });

  it("reads marks back and ignores what is not a mark", () => {
    const store = new Map<string, string>();
    const storage = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) };
    expect(loadSeen(storage)).toEqual({});
    saveSeen({ "t-1": 5, "t-2": 9 }, storage);
    expect(loadSeen(storage)).toEqual({ "t-1": 5, "t-2": 9 });
    store.set("shifu.seenTasks", JSON.stringify({ "t-1": 5, bad: "x", worse: null }));
    expect(loadSeen(storage)).toEqual({ "t-1": 5 });
    store.set("shifu.seenTasks", "not json");
    expect(loadSeen(storage)).toEqual({});
    store.set("shifu.seenTasks", "[1,2]");
    expect(loadSeen(storage)).toEqual({});
  });

  it("drops the marks of tasks no longer listed", () => {
    expect(prune({ "t-1": 1, gone: 2 }, ["t-1", "t-3"])).toEqual({ "t-1": 1 });
  });
});
