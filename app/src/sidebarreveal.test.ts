import { describe, expect, it } from "vitest";
import { revealDelta } from "./sidebarreveal";

describe("revealDelta", () => {
  const view = { top: 100, bottom: 600 };

  it("leaves a row that is already in view where it is", () => {
    expect(revealDelta(view, { top: 100, bottom: 140 })).toBe(0);
    expect(revealDelta(view, { top: 560, bottom: 600 })).toBe(0);
  });

  it("moves the least that shows the row: up to its top, down to its bottom", () => {
    expect(revealDelta(view, { top: 40, bottom: 80 })).toBe(-60);
    expect(revealDelta(view, { top: 90, bottom: 130 })).toBe(-10);
    expect(revealDelta(view, { top: 900, bottom: 940 })).toBe(340);
    expect(revealDelta(view, { top: 580, bottom: 620 })).toBe(20);
  });

  it("shows the top of a row taller than the view", () => {
    expect(revealDelta(view, { top: 700, bottom: 1400 })).toBe(600);
  });
});
