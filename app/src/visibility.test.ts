import { describe, expect, it } from "vitest";
import { pauseAnimationsWhileAway, whileShown } from "./visibility";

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

/** A page whose window the test hides, shows, sends to the background and brings back. */
function page() {
  const listeners: Record<string, (() => void)[]> = {};
  const on = (type: string, f: () => void) => { (listeners[type] ??= []).push(f); };
  const doc = { hidden: false, focused: true, activeElement: { tagName: "BODY" }, hasFocus() { return this.focused; }, addEventListener: on };
  const win = { addEventListener: on };
  const classes = new Set<string>();
  const root = { classList: { toggle: (name: string, on: boolean) => { if (on) classes.add(name); else classes.delete(name); return on; } } };
  let later: { f: () => void; ms: number }[] = [];
  pauseAnimationsWhileAway(root, doc, win, (f, ms) => { later.push({ f, ms }); });
  const fire = (type: string) => listeners[type]?.forEach((f) => f());
  return {
    classes,
    /** `intoFrame`: the keyboard went into one of the page's frames, not to another app. */
    blur(intoFrame = false) { doc.focused = intoFrame; if (intoFrame) doc.activeElement = { tagName: "IFRAME" }; fire("blur"); },
    focus() { doc.focused = true; doc.activeElement = { tagName: "BODY" }; fire("focus"); },
    loseFocus() { doc.focused = false; },
    regainFocus() { doc.focused = true; },
    pending() { return later.length; },
    hide(hidden: boolean) { doc.hidden = hidden; fire("visibilitychange"); },
    /** Runs what is due, sooner timeouts first, as the browser would. */
    settle() { const run = later.sort((a, b) => a.ms - b.ms); later = []; run.forEach(({ f }) => f()); },
  };
}

describe("endless animations and the window (performance.md, row 3)", () => {
  it("hold still while the window is in the background and go on when it comes back", () => {
    const p = page();
    expect([...p.classes]).toEqual([]);
    p.blur();
    expect([...p.classes]).toEqual(["window-away"]);
    p.focus();
    expect([...p.classes]).toEqual([]);
  });

  it("hold still while it is hidden, where every other animation stops too", () => {
    const p = page();
    p.hide(true);
    expect([...p.classes].sort()).toEqual(["window-away", "window-hidden"]);
    p.hide(false);
    expect([...p.classes]).toEqual([]);
  });

  it("keep going while the keyboard is in one of the page's own frames (a preview)", () => {
    const p = page();
    p.blur(true);
    p.settle();
    expect([...p.classes]).toEqual([]);
  });

  it("follow the window while the keyboard is in a frame, which the page hears nothing about", () => {
    const p = page();
    p.blur(true);
    p.settle();
    expect([...p.classes]).toEqual([]);
    // Another app comes to the front from the preview: only the frame hears of it.
    p.loseFocus();
    p.settle();
    expect([...p.classes]).toEqual(["window-away"]);
    // Back into the preview by a click: again only the frame hears of it.
    p.regainFocus();
    p.settle();
    expect([...p.classes]).toEqual([]);
    // Back in the page itself: the looking stops.
    p.focus();
    p.settle();
    p.settle();
    expect(p.pending()).toBe(0);
  });

  it("look with one timer however often the keyboard goes in and out of a frame", () => {
    const p = page();
    p.blur(true);
    p.settle();
    // Out of the frame and back in within the second: the first run's look is still pending.
    for (let i = 0; i < 5; i++) {
      p.focus();
      p.blur(true);
      p.settle();
    }
    // Earlier runs end at their next look; one goes on.
    p.settle();
    p.settle();
    expect(p.pending()).toBe(1);
  });

  it("do not look for a frame when the keyboard came straight back to the page, or while the window is hidden", () => {
    const p = page();
    p.blur(false);
    p.focus();
    p.settle();
    expect(p.pending()).toBe(0);
    p.blur(true);
    p.settle();
    expect(p.pending()).toBe(1);
    p.hide(true);
    p.settle();
    expect(p.pending()).toBe(0);
    // Shown again with the keyboard still in the frame: looking goes on.
    p.hide(false);
    expect(p.pending()).toBe(1);
  });

  it("look again once focus has settled, in case the page still had it while the blur was handled", () => {
    const p = page();
    p.blur(true);
    expect([...p.classes]).toEqual([]);
    p.loseFocus();
    p.settle();
    expect([...p.classes]).toEqual(["window-away"]);
  });
});
