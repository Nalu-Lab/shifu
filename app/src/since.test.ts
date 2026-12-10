import { describe, expect, it } from "vitest";
import { loadSeen, prune, saveSeen } from "./since";

describe("since you looked", () => {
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
