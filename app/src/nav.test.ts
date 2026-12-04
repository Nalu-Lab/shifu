import { describe, expect, it } from "vitest";
import { beginNav, coalescingSync, isLatestNav, latestWriter } from "./nav";

const tick = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** A backend whose reads answer when the test says so, with what is stored at that moment. */
function slowReads() {
  const disk = { version: 1 };
  const pending: (() => void)[] = [];
  const applied: number[] = [];
  const load = () => new Promise<number>((resolve) => pending.push(() => resolve(disk.version)));
  return { disk, pending, applied, load };
}

describe("reading the task list again after every change (#317)", () => {
  it("never lets an earlier read replace a later one: reads go one at a time", async () => {
    const { disk, pending, applied, load } = slowReads();
    const sync = coalescingSync(load, (v) => applied.push(v), () => {});
    const first = sync();
    disk.version = 2; // a change written while the first read is on its way
    const second = sync();
    await tick();
    expect(pending).toHaveLength(1); // the second read has not started
    pending[0]();
    await first;
    await tick();
    expect(pending).toHaveLength(2);
    pending[1]();
    await second;
    expect(applied.at(-1)).toBe(2);
  });

  it("answers every caller that arrived during a read with one more read", async () => {
    const { disk, pending, applied, load } = slowReads();
    const sync = coalescingSync(load, (v) => applied.push(v), () => {});
    void sync();
    disk.version = 2;
    const a = sync();
    disk.version = 3;
    const b = sync();
    expect(b).toBe(a);
    pending[0]();
    await tick();
    pending[1]();
    await Promise.all([a, b]);
    expect(pending).toHaveLength(2);
    expect(applied.at(-1)).toBe(3);
  });

  it("a caller that continues right after a read still waits for the one already promised", async () => {
    const { pending, load } = slowReads();
    const sync = coalescingSync(load, () => {}, () => {});
    let again: Promise<void> | undefined;
    const first = sync().then(() => { again = sync(); });
    const waiting = sync();
    pending[0]();
    await first;
    expect(again).toBe(waiting);
    await tick();
    expect(pending).toHaveLength(2); // one read running, never two
    pending[1]();
    await waiting;
  });

  it("keeps going after a failed read", async () => {
    const errors: unknown[] = [];
    const applied: number[] = [];
    let n = 0;
    const sync = coalescingSync(() => (++n === 1 ? Promise.reject(new Error("io")) : Promise.resolve(n)), (v) => applied.push(v), (e) => errors.push(e));
    await sync();
    await sync();
    expect(errors).toHaveLength(1);
    expect(applied).toEqual([2]);
  });
});

describe("saving which task is current (#317)", () => {
  /** A store whose writes land when the test says so. */
  function slowStore() {
    const store = { value: "", writes: [] as string[] };
    const landing: (() => void)[] = [];
    const write = (value: string) => new Promise<void>((resolve) => {
      store.writes.push(value);
      landing.push(() => { store.value = value; resolve(); });
    });
    return { store, landing, write };
  }

  it("stores the last selection, however long the earlier saves take", async () => {
    const { store, landing, write } = slowStore();
    const persist = latestWriter(write, () => {});
    void persist("a");
    void persist("b");
    const done = persist("c");
    expect(store.writes).toEqual(["a"]); // one write at a time: they cannot cross
    landing[0]();
    await tick();
    expect(store.writes).toEqual(["a", "c"]); // "b" was replaced while it waited
    landing[1]();
    await done;
    expect(store.value).toBe("c");
  });

  it("writes the same selection again when asked: the backend may have changed it meanwhile", async () => {
    const { store, landing, write } = slowStore();
    const persist = latestWriter(write, () => {});
    const first = persist("a");
    landing[0]();
    await first;
    store.value = "made-by-a-launch";
    const again = persist("a");
    landing[1]();
    await again;
    expect(store.value).toBe("a");
  });

  it("reports a failed save and still makes the next one", async () => {
    const errors: unknown[] = [];
    const written: string[] = [];
    const persist = latestWriter(async (value: string) => {
      if (value === "gone") throw new Error("no task gone");
      written.push(value);
    }, (e) => errors.push(e));
    void persist("gone");
    await persist("b");
    expect(errors).toHaveLength(1);
    expect(written).toEqual(["b"]);
    await persist("c");
    expect(written).toEqual(["b", "c"]);
  });
});

describe("which request the window follows (#317)", () => {
  it("gives the last word to the latest request", () => {
    const first = beginNav();
    expect(isLatestNav(first)).toBe(true);
    const second = beginNav();
    expect(isLatestNav(first)).toBe(false);
    expect(isLatestNav(second)).toBe(true);
  });
});
