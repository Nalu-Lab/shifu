import { describe, expect, it } from "vitest";
import { MAX_MOTES, type Mote, MoteCanvas, type MoteEnv, alphaOf, emitBurst, emitDrift, step } from "./motes";

const fixed = () => 0.5;

describe("motes", () => {
  it("never holds more than MAX_MOTES", () => {
    const motes: Mote[] = [];
    for (let i = 0; i < 100; i++) emitDrift(motes, 10, 10, fixed);
    expect(motes).toHaveLength(MAX_MOTES);
    emitBurst(motes, 0, 0, 50, 20, 16, fixed);
    expect(motes).toHaveLength(MAX_MOTES);
    expect(motes.filter((m) => m.kind === "burst")).toHaveLength(16);
  });

  it("drift upward and fade out, then go", () => {
    const motes: Mote[] = [];
    emitDrift(motes, 20, 30, fixed);
    const y0 = motes[0].y;
    expect(alphaOf(motes[0])).toBe(0);
    step(motes, 0.5);
    expect(motes[0].y).toBeLessThan(y0);
    expect(alphaOf(motes[0])).toBeGreaterThan(0);
    for (let i = 0; i < 100; i++) step(motes, 0.05);
    expect(motes).toHaveLength(0);
  });

  it("burst motes land at the centre as their life ends", () => {
    const motes: Mote[] = [];
    emitBurst(motes, 100, 40, 80, 30, 8, Math.random);
    const all = [...motes];
    const ends = new Map<Mote, { x: number; y: number }>();
    for (let t = 0; t < 1; t += 0.002) {
      for (const m of motes) ends.set(m, { x: m.x, y: m.y });
      step(motes, 0.002);
    }
    expect(all.every((m) => m.life <= 0.75)).toBe(true);
    expect(ends.size).toBe(8);
    for (const end of ends.values()) {
      expect(Math.abs(end.x - 100)).toBeLessThan(1.5);
      expect(Math.abs(end.y - 40)).toBeLessThan(1.5);
    }
  });
});

/** A canvas and page that a test drives frame by frame. */
function scene(opts: { reduced?: boolean; hidden?: boolean; dpr?: number } = {}) {
  const frames: ((ms: number) => void)[] = [];
  let t = 0;
  const env: MoteEnv = {
    frame: (f) => frames.push(f),
    cancel: () => {},
    reducedMotion: () => opts.reduced ?? false,
    hidden: () => opts.hidden ?? false,
    dpr: () => opts.dpr ?? 2,
    now: () => t,
  };
  const drawn: number[] = [];
  const ctx = { setTransform: () => {}, clearRect: () => {}, beginPath: () => {}, arc: () => {}, fill: () => drawn.push(1), globalAlpha: 1, globalCompositeOperation: "", fillStyle: "" };
  const canvas = { width: 0, height: 0, clientWidth: 44, clientHeight: 40, isConnected: true, getClientRects: () => [1], getContext: () => ctx } as unknown as HTMLCanvasElement;
  (globalThis as Record<string, unknown>).getComputedStyle = () => ({ color: "rgb(91, 156, 245)" });
  (globalThis as Record<string, unknown>).document = { documentElement: { dataset: {} }, addEventListener: () => {} };
  const motes = new MoteCanvas(canvas, () => ({ x: 22, y: 25 }), env);
  const run = (n: number) => {
    for (let i = 0; i < n && frames.length; i++) {
      t += 16;
      frames.shift()!(t);
    }
  };
  return { motes, frames, run, canvas, drawn };
}

describe("the mote canvas", () => {
  it("asks for frames only while there is something to draw", () => {
    const s = scene();
    s.motes.wake();
    expect(s.frames).toHaveLength(0);
    s.motes.setEmitting(true);
    expect(s.frames).toHaveLength(1);
    s.run(120);
    expect(s.motes.motes.length).toBeGreaterThan(0);
    expect(s.motes.motes.length).toBeLessThanOrEqual(MAX_MOTES);
    s.motes.setEmitting(false);
    s.run(400);
    // The last motes faded and nothing asks for another frame.
    expect(s.motes.motes).toHaveLength(0);
    expect(s.frames).toHaveLength(0);
  });

  it("draws at the screen's pixel density", () => {
    const s = scene({ dpr: 2 });
    s.motes.setEmitting(true);
    s.run(30);
    expect([s.canvas.width, s.canvas.height]).toEqual([88, 80]);
    expect(s.drawn.length).toBeGreaterThan(0);
  });

  it("does nothing under reduced motion: no frames, no burst", () => {
    const s = scene({ reduced: true });
    s.motes.setEmitting(true);
    s.motes.burst(20, 20, 40, 20);
    expect(s.frames).toHaveLength(0);
    expect(s.motes.motes).toHaveLength(0);
  });

  it("stays still while the window is hidden", () => {
    const s = scene({ hidden: true });
    s.motes.setEmitting(true);
    expect(s.frames).toHaveLength(0);
  });

  it("plays a burst once, then stops", () => {
    const s = scene();
    s.motes.burst(60, 30, 60, 30);
    expect(s.motes.motes.length).toBeGreaterThan(0);
    s.run(200);
    expect(s.motes.motes).toHaveLength(0);
    expect(s.frames).toHaveLength(0);
    expect(s.motes.frames).toBeGreaterThan(20);
  });
});
