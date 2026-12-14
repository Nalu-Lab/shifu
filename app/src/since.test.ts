import { afterEach, describe, expect, it, vi } from "vitest";
import { loadSeen, prune, saveSeen, SinceLooked, type Seen } from "./since";

/** Just enough of an element for the line to be built; these tests are about the counts. */
class FakeElement {
  className = "";
  textContent = "";
  title = "";
  type = "";
  hidden = false;
  append(): void {}
  replaceChildren(): void {}
  setAttribute(): void {}
  addEventListener(): void {}
}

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

  describe("the timer's counts", () => {
    afterEach(() => vi.unstubAllGlobals());

    const made = (counts: (since: Seen) => Promise<Record<string, number>>, report = (e: unknown): void => { throw e; }) => {
      vi.stubGlobal("document", { createElement: () => new FakeElement() });
      const store = new Map<string, string>([["shifu.seenTasks", JSON.stringify({ "t-1": 5, "t-2": 5 })]]);
      const storage = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) } as unknown as Storage;
      const shown: Map<string, number>[] = [];
      const ids = ["t-1", "t-2"];
      const since = new SinceLooked({
        current: () => null,
        tasks: () => ids,
        looking: () => false,
        unread: () => Promise.reject(new Error("not asked")),
        counts,
        setCounts: (c) => shown.push(c),
        showRecord: () => {},
        report,
        now: () => 100,
      }, storage);
      return { since, shown, ids, store };
    };

    it("do not start while the last one is still under way, and its answer is still shown (#425)", async () => {
      const calls: { since: Seen; answer: (c: Record<string, number>) => void }[] = [];
      const { since, shown } = made((asked) => new Promise((answer) => calls.push({ since: asked, answer })));
      const first = since.refresh();
      // The timer fires twice more while the first count is still running: neither starts one of its own.
      void since.refresh();
      void since.refresh();
      await Promise.resolve();
      expect(calls).toHaveLength(1);
      expect(calls[0].since).toEqual({ "t-1": 5, "t-2": 5 });
      calls[0].answer({ "t-1": 2, "t-2": 0 });
      await first;
      expect(shown.at(-1)).toEqual(new Map([["t-1", 2]]));
      // Once it has answered, the next tick counts again.
      const second = since.refresh();
      expect(calls).toHaveLength(2);
      calls[1].answer({ "t-1": 3, "t-2": 1 });
      await second;
      expect(shown.at(-1)).toEqual(new Map([["t-1", 3], ["t-2", 1]]));
    });

    it("still give a new task its mark while one is under way, so what comes for it next is counted", async () => {
      const calls: { since: Seen; answer: (c: Record<string, number>) => void }[] = [];
      const { since, ids, store } = made((asked) => new Promise((answer) => calls.push({ since: asked, answer })));
      const first = since.refresh();
      ids.push("t-3");
      void since.refresh();
      expect(calls).toHaveLength(1);
      expect(JSON.parse(store.get("shifu.seenTasks")!)).toEqual({ "t-1": 5, "t-2": 5, "t-3": 100 });
      calls[0].answer({});
      await first;
      void since.refresh();
      expect(calls[1].since).toEqual({ "t-1": 5, "t-2": 5, "t-3": 100 });
    });

    it("start again after one that failed", async () => {
      let n = 0;
      const errors: unknown[] = [];
      const { since } = made(() => (++n === 1 ? Promise.reject(new Error("busy")) : Promise.resolve({})), (e) => void errors.push(e));
      await since.refresh();
      await since.refresh();
      expect(n).toBe(2);
      expect(errors).toHaveLength(1);
    });
  });
});
