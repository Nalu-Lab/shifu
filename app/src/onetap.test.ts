import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MOVED, SETTLE_MS, bindPress, lookIn, noteMoved, resetPresses, takePress } from "./onetap";

/** A button with listeners, in a row of its own with parts of some height, in a list that knows what it contains. */
class FakeButton {
  readonly row = { children: [{ height: "17px" }, { height: "0px" }] };
  closest() { return this.row; }
  private readonly listeners = new Map<string, ((e: unknown) => void)[]>();
  addEventListener(type: string, fn: (e: unknown) => void): void { this.listeners.set(type, [...this.listeners.get(type) ?? [], fn]); }
  fire(type: string, event: Record<string, unknown> = {}): void { for (const fn of this.listeners.get(type) ?? []) fn(event); }
}
const list = (...buttons: FakeButton[]) => ({ contains: (b: unknown) => buttons.includes(b as FakeButton) }) as unknown as Element;
const asEl = (b: FakeButton) => b as unknown as HTMLElement;
/** A pointer's click has a click count; the keyboard's (and assistive technology's) has none. */
const tap = { detail: 1 }, keyed = { detail: 0 };

describe("a one-tap press is bound to the button and the wait it began on (#457)", () => {
  let clock = 0;
  beforeEach(() => {
    resetPresses();
    clock = 10_000;
    vi.spyOn(performance, "now").mockImplementation(() => clock);
    vi.stubGlobal("getComputedStyle", (part: unknown) => part);
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  function rows() {
    const upper = new FakeButton(), lower = new FakeButton();
    const shown = { upper: "wait-A" as string | null, lower: "wait-S" as string | null };
    bindPress(asEl(upper), () => shown.upper);
    bindPress(asEl(lower), () => shown.lower);
    const box = list(upper, lower);
    noteMoved(box, 0);
    return { upper, lower, shown, box };
  }

  it("a press and its click on the same button and wait give that wait", () => {
    const { upper } = rows();
    upper.fire("pointerdown");
    clock += 80;
    expect(takePress(asEl(upper), tap)).toBe("wait-A");
    // One press, one click: a second click has no press.
    expect(takePress(asEl(upper), tap)).toBeNull();
  });

  it("a click that reaches another button than the one pressed sends nothing", () => {
    const { upper, lower } = rows();
    upper.fire("pointerdown");
    expect(takePress(asEl(lower), tap)).toBe(MOVED);
    // The same from the keyboard.
    upper.fire("keydown", { key: " " });
    expect(takePress(asEl(lower), keyed)).toBe(MOVED);
  });

  it("rows that moved after the press began, or just before it, take nothing", () => {
    const { upper, box } = rows();
    upper.fire("pointerdown");
    clock += 50;
    noteMoved(box);
    expect(takePress(asEl(upper), tap)).toBe(MOVED);
    // A press within SETTLE_MS of the move is aimed at what was there before.
    clock += SETTLE_MS - 100;
    upper.fire("pointerdown");
    expect(takePress(asEl(upper), tap)).toBe(MOVED);
    clock += 200;
    upper.fire("pointerdown");
    expect(takePress(asEl(upper), tap)).toBe("wait-A");
  });

  it("what moves inside a row, up to the click itself, takes nothing from the buttons of the other rows", () => {
    const { upper, lower } = rows();
    const press = (button: FakeButton) => { button.fire("pointerdown"); return takePress(asEl(button), tap); };
    lookIn(upper.row as unknown as Element);
    lookIn(lower.row as unknown as Element);
    clock += SETTLE_MS;
    upper.row.children[1].height = "30px";
    expect([press(upper), press(lower)]).toEqual([MOVED, "wait-S"]);
    clock += SETTLE_MS - 1;
    expect(press(upper)).toBe(MOVED);
    clock += 1;
    expect(press(upper)).toBe("wait-A");
  });

  it("a wait that changed under the press is given back for its owner to refuse in its own words", () => {
    const { upper, shown } = rows();
    upper.fire("pointerdown");
    shown.upper = "wait-B";
    expect(takePress(asEl(upper), tap)).toBe("wait-A");
  });

  it("Space or Enter on a focused button binds the wait shown then; a held key repeating does not rebind", () => {
    const { upper, shown, box } = rows();
    upper.fire("keydown", { key: "Enter" });
    shown.upper = "wait-B";
    upper.fire("keydown", { key: "Enter", repeat: true });
    expect(takePress(asEl(upper), keyed)).toBe("wait-A");
    // The focused button stays itself however the rows move.
    noteMoved(box);
    upper.fire("keydown", { key: " " });
    upper.fire("keyup", { key: " " });
    expect(takePress(asEl(upper), keyed)).toBe("wait-B");
    upper.fire("keydown", { key: "a" });
    expect(takePress(asEl(upper), keyed)).toBeNull();
  });

  it("a keyboard click long after its key came up, or with a pointer press pending elsewhere, is no press's", () => {
    const { upper, lower } = rows();
    upper.fire("keydown", { key: " " });
    // A modifier let go while Space is held does not end the press.
    upper.fire("keyup", { key: "Shift" });
    clock += 500;
    expect(takePress(asEl(upper), keyed)).toBe("wait-A");
    upper.fire("keydown", { key: " " });
    upper.fire("keyup", { key: " " });
    clock += 500;
    expect(takePress(asEl(upper), keyed)).toBeNull();
    // Enter in a form right after a click somewhere: the pointer's press is not the keyboard's.
    lower.fire("pointerdown");
    expect(takePress(asEl(upper), keyed)).toBeNull();
    clock += 1000;
    expect(takePress(asEl(lower), tap)).toBe("wait-S");
  });

  it("a click with no press at all (assistive technology) is left to the owner's own wait check", () => {
    const { upper } = rows();
    expect(takePress(asEl(upper), keyed)).toBeNull();
    expect(takePress(asEl(upper), tap)).toBeNull();
  });
});
