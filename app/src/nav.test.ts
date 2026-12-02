import { describe, expect, it } from "vitest";
import { beginNav, isLatestNav, serialSync } from "./nav";

describe("navigation intent (#313)", () => {
  it("lets only the latest request change the view", () => {
    const first = beginNav();
    expect(isLatestNav(first)).toBe(true);
    const second = beginNav();
    expect(isLatestNav(first)).toBe(false);
    expect(isLatestNav(second)).toBe(true);
    // Automatic selection takes no ticket, so the latest request keeps its say.
    expect(isLatestNav(second)).toBe(true);
  });

  it("reads and applies task lists one at a time, so a later read is never overwritten by an earlier one", async () => {
    const disk = { version: 1 };
    const applied: number[] = [];
    const reads: ((v: number) => void)[] = [];
    const sync = serialSync(() => new Promise<number>((resolve) => reads.push(() => resolve(disk.version))), (v) => applied.push(v), () => {});
    const a = sync();
    const b = sync();
    await Promise.resolve();
    expect(reads).toHaveLength(1); // the second read waits for the first to be applied
    disk.version = 2;
    reads[0](0);
    await a;
    disk.version = 3;
    await new Promise((r) => setTimeout(r, 0));
    reads[1](0);
    await b;
    expect(applied).toEqual([2, 3]);
  });

  it("keeps going after a failed read", async () => {
    const errors: unknown[] = [];
    const applied: number[] = [];
    let n = 0;
    const sync = serialSync(() => (++n === 1 ? Promise.reject(new Error("io")) : Promise.resolve(n)), (v) => applied.push(v), (e) => errors.push(e));
    await sync();
    await sync();
    expect(errors).toHaveLength(1);
    expect(applied).toEqual([2]);
  });
});
