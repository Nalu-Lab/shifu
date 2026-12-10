import { afterEach, describe, expect, it, vi } from "vitest";
import { draggedWidth, holdRefits, keyedWidth, refitAfterSidebarDrag } from "./sidebarresize";

describe("draggedWidth", () => {
  it("follows the pointer pixel by pixel", () => {
    expect(draggedWidth(248, 248, 249)).toBe(249);
    expect(draggedWidth(248, 248, 301)).toBe(301);
    expect(draggedWidth(300, 250, 200)).toBe(250);
  });

  it("stops at the ends of 外观…'s range and keeps whole pixels", () => {
    expect(draggedWidth(248, 248, 0)).toBe(180);
    expect(draggedWidth(248, 248, 5000)).toBe(520);
    expect(draggedWidth(248, 100.4, 150.9)).toBe(299);
  });
});

describe("keyedWidth", () => {
  it("moves one step of 外观…'s − / + with the arrows, from wherever a drag left it", () => {
    expect(keyedWidth(248, "ArrowRight")).toBe(268);
    expect(keyedWidth(301, "ArrowLeft")).toBe(281);
    expect(keyedWidth(510, "ArrowRight")).toBe(520);
    expect(keyedWidth(190, "ArrowLeft")).toBe(180);
  });

  it("goes to the ends with Home and End, and leaves other keys alone", () => {
    expect(keyedWidth(301, "Home")).toBe(180);
    expect(keyedWidth(301, "End")).toBe(520);
    expect(keyedWidth(301, "ArrowUp")).toBeNull();
    expect(keyedWidth(301, "a")).toBeNull();
  });
});

describe("refits while the edge is dragged", () => {
  it("run at once when nothing is dragged", () => {
    const refit = vi.fn();
    refitAfterSidebarDrag(refit);
    expect(refit).toHaveBeenCalledTimes(1);
  });

  it("wait for the drag to end and then run once per terminal", () => {
    const a = vi.fn();
    const b = vi.fn();
    const release = holdRefits();
    for (let pixel = 0; pixel < 50; pixel++) {
      refitAfterSidebarDrag(a);
      refitAfterSidebarDrag(b);
    }
    expect(a).not.toHaveBeenCalled();
    release();
    expect(a).toHaveBeenCalledTimes(1);
    expect(b).toHaveBeenCalledTimes(1);
    // Released twice (pointerup, then lost capture) runs nothing again, and later refits are not held.
    release();
    refitAfterSidebarDrag(a);
    expect(a).toHaveBeenCalledTimes(2);
  });

  it("wait for the last of two holds", () => {
    const refit = vi.fn();
    const first = holdRefits();
    const second = holdRefits();
    refitAfterSidebarDrag(refit);
    first();
    expect(refit).not.toHaveBeenCalled();
    second();
    expect(refit).toHaveBeenCalledTimes(1);
  });
});

describe("a dragged width is saved like 外观…'s", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  it("keeps the exact pixel across a restart", async () => {
    const saved = new Map<string, string>();
    const painted = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => saved.get(k) ?? null,
      setItem: (k: string, v: string) => void saved.set(k, v),
    });
    vi.stubGlobal("document", { documentElement: { style: { setProperty: (k: string, v: string) => void painted.set(k, v) } } });
    vi.resetModules();
    const first = await import("./fontsize");
    first.setFontSizes({ sidebarWidth: draggedWidth(248, 248, 301) });
    expect(JSON.parse(saved.get("shifu.fontSizes")!).sidebarWidth).toBe(301);
    expect(painted.get("--sidebar-width")).toBe("301px");

    vi.resetModules();
    const restarted = await import("./fontsize");
    expect(restarted.getFontSizes().sidebarWidth).toBe(301);
    restarted.applyStoredFontSizes();
    expect(painted.get("--sidebar-width")).toBe("301px");
  });
});
