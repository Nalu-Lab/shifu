import { describe, expect, it } from "vitest";
import { coalescingSync } from "./nav";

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
