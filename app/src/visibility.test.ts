import { describe, expect, it } from "vitest";
import { whileShown } from "./visibility";

/** A window whose visibility and clock the test moves by hand. */
function harness(hiddenMs?: number) {
  let clock = 0;
  const doc = { hidden: false, listeners: [] as (() => void)[], addEventListener(_: "visibilitychange", f: () => void) { this.listeners.push(f); } };
  let tick: () => void = () => {};
  let runs = 0;
  whileShown(() => runs++, 5000, hiddenMs, doc, () => clock, (f) => { tick = f; });
  return {
    get runs() { return runs; },
    advance(ms: number) { clock += ms; tick(); },
    show(hidden: boolean) { doc.hidden = hidden; doc.listeners.forEach((f) => f()); },
  };
}

describe("work while the window is hidden", () => {
  it("runs on every tick while shown, not while hidden, and once when shown again", () => {
    const h = harness();
    h.advance(5000);
    expect(h.runs).toBe(1);
    h.show(true);
    for (let i = 0; i < 10; i++) h.advance(5000);
    expect(h.runs).toBe(1);
    h.show(false);
    expect(h.runs).toBe(2);
    // Shown again right after a run: nothing extra.
    h.show(true);
    h.show(false);
    expect(h.runs).toBe(2);
  });

  it("keeps a slower pace while hidden when asked", () => {
    const h = harness(60_000);
    h.show(true);
    for (let i = 0; i < 24; i++) h.advance(5000);
    expect(h.runs).toBe(2);
  });
});
