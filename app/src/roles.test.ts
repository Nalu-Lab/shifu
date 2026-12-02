import { describe, expect, it } from "vitest";
import { initialShownRoles, knownRoles, RoleSaves, usedBefore } from "./roles";

const ROLES = ["pm", "daily"] as const;
const fresh = { tasks: 0, guideDone: false, present: [], hiddenRaw: null };

describe("pinned roles in My Bots (#313)", () => {
  it("start empty for a new user", () => {
    expect(usedBefore(fresh)).toBe(false);
    expect(initialShownRoles(ROLES, fresh)).toEqual([]);
  });

  it("stay as they were for anyone who used an earlier version", () => {
    for (const use of [
      { ...fresh, tasks: 1 },
      { ...fresh, guideDone: true },
      { ...fresh, present: ["pm"] },
      { ...fresh, hiddenRaw: "[]" },
    ]) expect(initialShownRoles(ROLES, use)).toEqual(["pm", "daily"]);
  });

  it("keep a role the user removed earlier off the list", () => {
    expect(initialShownRoles(ROLES, { ...fresh, present: ["pm", "daily"], hiddenRaw: '["daily"]' })).toEqual(["pm"]);
    expect(initialShownRoles(ROLES, { ...fresh, tasks: 2, hiddenRaw: '["pm","daily"]' })).toEqual([]);
    // A corrupt list hides nothing, as before.
    expect(initialShownRoles(ROLES, { ...fresh, tasks: 2, hiddenRaw: "{" })).toEqual(["pm", "daily"]);
  });

  it("read a saved choice's known roles only", () => {
    expect(knownRoles(["daily", "x", "pm"], ROLES)).toEqual(["pm", "daily"]);
    expect(knownRoles([], ROLES)).toEqual([]);
  });
});

describe("saving My Bots' roles (#313)", () => {
  /** A write that finishes when the test says so. */
  function controlled() {
    const calls: { roles: string[]; finish: (ok: boolean) => void }[] = [];
    const write = (roles: string[]) => new Promise<void>((resolve, reject) => calls.push({ roles, finish: (ok) => (ok ? resolve() : reject(new Error("disk full"))) }));
    return { calls, write };
  }
  const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

  it("writes one at a time in the order chosen, even when the first would finish last", async () => {
    const { calls, write } = controlled();
    const settled: string[][] = [];
    const saves = new RoleSaves<string>([], write, (s) => settled.push(s), () => {});
    void saves.save(["pm"]);
    void saves.save(["pm", "daily"]);
    await flush();
    expect(calls.map((c) => c.roles)).toEqual([["pm"]]);
    calls[0].finish(true);
    await flush();
    expect(calls.map((c) => c.roles)).toEqual([["pm"], ["pm", "daily"]]);
    calls[1].finish(true);
    await flush();
    expect(settled).toEqual([["pm", "daily"]]);
  });

  it("shows what was saved last when a write fails", async () => {
    const { calls, write } = controlled();
    const settled: string[][] = [];
    const errors: unknown[] = [];
    const saves = new RoleSaves<string>(["pm"], write, (s) => settled.push(s), (e) => errors.push(e));
    const done = saves.save(["pm", "daily"]);
    await flush();
    calls[0].finish(false);
    await done;
    expect(errors).toHaveLength(1);
    expect(settled).toEqual([["pm"]]);
    // A later write that works is what shows.
    void saves.save([]);
    await flush();
    calls[1].finish(true);
    await flush();
    expect(settled).toEqual([["pm"], []]);
  });
});
