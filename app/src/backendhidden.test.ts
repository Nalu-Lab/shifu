import { describe, expect, it } from "vitest";
import { reportHidden } from "./backendhidden";

function harness(hidden: boolean) {
  const doc = { hidden, listeners: [] as (() => void)[], addEventListener(_: "visibilitychange", f: () => void) { this.listeners.push(f); } };
  const sent: boolean[] = [];
  reportHidden((h) => sent.push(h), doc);
  return { sent, set(h: boolean) { doc.hidden = h; doc.listeners.forEach((f) => f()); } };
}

describe("the backend's hidden flag", () => {
  it("is sent at start and once per change, never repeated", () => {
    const h = harness(false);
    expect(h.sent).toEqual([false]);
    h.set(true);
    h.set(true);
    h.set(false);
    h.set(false);
    h.set(true);
    expect(h.sent).toEqual([false, true, false, true]);
  });

  it("tells a page that starts hidden at once", () => {
    expect(harness(true).sent).toEqual([true]);
  });
});
