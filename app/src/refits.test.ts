import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { holdRefits, holdRefitsWhileWindowResizes, refitAfterDrag, WINDOW_REST_MS } from "./refits";

describe("refits while an edge is dragged", () => {
  it("run at once when nothing is dragged", () => {
    const refit = vi.fn();
    refitAfterDrag(refit);
    expect(refit).toHaveBeenCalledTimes(1);
  });

  it("wait for the drag to end and then run once per terminal", () => {
    const a = vi.fn();
    const b = vi.fn();
    const release = holdRefits();
    for (let pixel = 0; pixel < 50; pixel++) {
      refitAfterDrag(a);
      refitAfterDrag(b);
    }
    expect(a).not.toHaveBeenCalled();
    release();
    expect(a).toHaveBeenCalledTimes(1);
    expect(b).toHaveBeenCalledTimes(1);
    // Released twice (pointerup, then lost capture) runs nothing again, and later refits are not held.
    release();
    refitAfterDrag(a);
    expect(a).toHaveBeenCalledTimes(2);
  });

  it("wait for the last of two holds", () => {
    const refit = vi.fn();
    const first = holdRefits();
    const second = holdRefits();
    refitAfterDrag(refit);
    first();
    expect(refit).not.toHaveBeenCalled();
    second();
    expect(refit).toHaveBeenCalledTimes(1);
  });
});

describe("refits while the window changes size", () => {
  let page: EventTarget & { innerWidth: number; innerHeight: number };
  /** One step of a drag on the window's edge: the page is told, and every terminal's host has a new size. */
  const step = (width: number, height: number, ...refits: (() => void)[]) => {
    Object.assign(page, { innerWidth: width, innerHeight: height });
    page.dispatchEvent(new Event("resize"));
    refits.forEach(refitAfterDrag);
  };

  beforeEach(() => {
    vi.useFakeTimers();
    page = Object.assign(new EventTarget(), { innerWidth: 1200, innerHeight: 800 });
    vi.stubGlobal("window", page);
    holdRefitsWhileWindowResizes();
  });
  afterEach(() => {
    vi.runAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("wait until it keeps one size, then run once per terminal", () => {
    const shown = vi.fn();
    const behindATab = vi.fn();
    for (let i = 1; i <= 120; i++) {
      step(1200 + i * 8, 800 + i, shown, behindATab);
      vi.advanceTimersByTime(WINDOW_REST_MS - 1);
    }
    expect([shown.mock.calls.length, behindATab.mock.calls.length]).toEqual([0, 0]);
    vi.advanceTimersByTime(1);
    expect([shown.mock.calls.length, behindATab.mock.calls.length]).toEqual([1, 1]);
    // At rest nothing is held any more.
    refitAfterDrag(shown);
    expect(shown).toHaveBeenCalledTimes(2);
  });

  it("run in a pause of the drag, and wait again when it goes on", () => {
    const refit = vi.fn();
    step(1300, 800, refit);
    vi.advanceTimersByTime(WINDOW_REST_MS);
    expect(refit).toHaveBeenCalledTimes(1);
    step(1400, 800, refit);
    expect(refit).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(WINDOW_REST_MS);
    expect(refit).toHaveBeenCalledTimes(2);
  });

  it("do not wait for a resize event that leaves the window as it was (a new sidebar width sends one)", () => {
    const refit = vi.fn();
    step(1200, 800, refit);
    expect(refit).toHaveBeenCalledTimes(1);
  });

  it("wait for the sidebar's edge as well when both move", () => {
    const refit = vi.fn();
    const sidebar = holdRefits();
    step(1300, 800, refit);
    vi.advanceTimersByTime(WINDOW_REST_MS);
    expect(refit).not.toHaveBeenCalled();
    sidebar();
    expect(refit).toHaveBeenCalledTimes(1);
  });

  it("are not held for good by one that fails", () => {
    const refit = vi.fn();
    step(1300, 800, () => { throw new Error("no such terminal"); });
    expect(() => vi.advanceTimersByTime(WINDOW_REST_MS)).toThrow("no such terminal");
    step(1400, 800, refit);
    expect(refit).not.toHaveBeenCalled();
    vi.advanceTimersByTime(WINDOW_REST_MS);
    expect(refit).toHaveBeenCalledTimes(1);
  });
});
