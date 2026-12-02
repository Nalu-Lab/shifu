import { describe, expect, it } from "vitest";
import { initialShownRoles, knownRoles, usedBefore } from "./roles";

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
