/** A few slow motes of light for the computer-use watch view (docs/design/computer-use.md: "enough to be fun to
 *  watch, not so many that they distract"): an acting orb gives off motes that drift up and fade, and Stop draws a
 *  short burst inward. At most `MAX_MOTES` at once, drawn on a canvas at the screen's pixel density; frames are asked
 *  for only while something moves, the canvas is shown and the window is visible, and never when the system asks for
 *  reduced motion. */

export const MAX_MOTES = 20;
/** An acting orb gives off one mote this often. */
export const EMIT_MS = 300;

export interface Mote {
  x: number;
  y: number;
  vx: number;
  vy: number;
  /** Seconds lived, and the seconds it lives. */
  age: number;
  life: number;
  size: number;
  /** Drifting up from the orb, or drawn in by Stop. */
  kind: "drift" | "burst";
  /** Sideways sway: a slow sine of this phase. */
  phase: number;
}

export type Rng = () => number;

/** One mote rising from (`x`, `y`), unless there are already `MAX_MOTES`. */
export function emitDrift(motes: Mote[], x: number, y: number, rng: Rng = Math.random): void {
  if (motes.length >= MAX_MOTES) return;
  const angle = -Math.PI / 2 + (rng() - 0.5) * 1.6;
  const speed = 5 + rng() * 7;
  motes.push({
    x: x + (rng() - 0.5) * 3, y: y + (rng() - 0.5) * 3,
    vx: Math.cos(angle) * speed, vy: Math.sin(angle) * speed,
    age: 0, life: 1.6 + rng() * 1.2, size: 0.6 + rng() * 0.8, kind: "drift", phase: rng() * Math.PI * 2,
  });
}

/** `count` motes on an ellipse around (`cx`, `cy`) that fall inward to its centre within their life. Older motes
 *  make room: the total stays at `MAX_MOTES` or under. */
export function emitBurst(motes: Mote[], cx: number, cy: number, rx: number, ry: number, count = 16, rng: Rng = Math.random): void {
  const n = Math.min(count, MAX_MOTES);
  motes.splice(0, Math.max(0, motes.length + n - MAX_MOTES));
  for (let i = 0; i < n; i++) {
    const angle = (i / n) * Math.PI * 2 + rng() * 0.4;
    const reach = 0.85 + rng() * 0.3;
    const x = cx + Math.cos(angle) * rx * reach;
    const y = cy + Math.sin(angle) * ry * reach;
    const life = 0.5 + rng() * 0.25;
    // Speeds that bring it to the centre at the end of its life, under the ease-in of `step`.
    motes.push({ x, y, vx: (cx - x) / life, vy: (cy - y) / life, age: 0, life, size: 1 + rng() * 1.1, kind: "burst", phase: 0 });
  }
}

/** Moves every mote on by `dt` seconds and drops the ones whose life is over. */
export function step(motes: Mote[], dt: number): void {
  for (const m of motes) {
    m.age += dt;
    if (m.kind === "drift") {
      m.x += (m.vx + Math.sin(m.phase + m.age * 2.2) * 3) * dt;
      m.y += m.vy * dt;
      m.vy *= 1 - 0.15 * dt;
    } else {
      // Slow at first, fast at the end: drawn in, not thrown.
      const t = Math.min(1, m.age / m.life);
      m.x += m.vx * dt * 2 * t;
      m.y += m.vy * dt * 2 * t;
    }
  }
  for (let i = motes.length - 1; i >= 0; i--) if (motes[i].age >= motes[i].life) motes.splice(i, 1);
}

/** How bright a mote is now (0..1): drift fades in and out, a burst fades as it lands. */
export function alphaOf(m: Mote): number {
  const t = Math.min(1, m.age / m.life);
  return m.kind === "drift" ? Math.sin(Math.PI * t) * 0.85 : 1 - t * t;
}

/** What the canvas needs from the page; a test passes its own. */
export interface MoteEnv {
  frame(f: (ms: number) => void): number;
  cancel(id: number): void;
  reducedMotion(): boolean;
  hidden(): boolean;
  dpr(): number;
  now(): number;
}

const pageEnv = (): MoteEnv => {
  const reduced = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : null;
  return {
    frame: (f) => requestAnimationFrame(f),
    cancel: (id) => cancelAnimationFrame(id),
    reducedMotion: () => reduced?.matches ?? false,
    hidden: () => document.hidden,
    dpr: () => window.devicePixelRatio || 1,
    now: () => performance.now(),
  };
};

/** A canvas that draws motes in its CSS `color`. `emitting` makes it give off drift motes from `origin` (CSS pixels
 *  inside the canvas). It runs only while it has something to draw and may draw; `wake` after showing it again. */
export class MoteCanvas {
  readonly motes: Mote[] = [];
  private frameId: number | null = null;
  private last = 0;
  private sinceEmit = 0;
  private emitting = false;
  /** Frames drawn, for tests. */
  frames = 0;

  constructor(
    readonly canvas: HTMLCanvasElement,
    private origin: () => { x: number; y: number },
    private readonly env: MoteEnv = pageEnv(),
  ) {
    if (typeof document !== "undefined") document.addEventListener("visibilitychange", () => this.wake());
  }

  /** Whether motes may move at all: not under reduced motion, not while the window is hidden, not while the canvas is
   *  out of the page or not laid out. */
  private allowed(): boolean {
    return !this.env.reducedMotion() && !this.env.hidden() && this.canvas.isConnected && this.canvas.getClientRects().length > 0;
  }

  setEmitting(on: boolean): void {
    if (this.emitting === on) return;
    this.emitting = on;
    if (on) this.sinceEmit = EMIT_MS;
    this.wake();
  }

  /** The short inward burst of Stop, around (`cx`, `cy`) in CSS pixels. Nothing under reduced motion. */
  burst(cx: number, cy: number, rx: number, ry: number): void {
    if (this.env.reducedMotion()) return;
    emitBurst(this.motes, cx, cy, rx, ry);
    this.wake();
  }

  /** Starts the frames if there is something to draw and they may run; otherwise leaves them stopped. */
  wake(): void {
    if (this.frameId !== null) return;
    if (!this.allowed() || (!this.emitting && !this.motes.length)) {
      if (!this.allowed()) this.clear();
      return;
    }
    this.last = this.env.now();
    this.frameId = this.env.frame((ms) => this.tick(ms));
  }

  stop(): void {
    if (this.frameId !== null) this.env.cancel(this.frameId);
    this.frameId = null;
    this.motes.length = 0;
    this.clear();
  }

  private tick(ms: number): void {
    this.frameId = null;
    if (!this.allowed()) {
      this.motes.length = 0;
      this.clear();
      return;
    }
    // A long gap (the tab was in the background) is not played back at once.
    const dt = Math.min(0.05, Math.max(0, (ms - this.last) / 1000));
    this.last = ms;
    if (this.emitting) {
      this.sinceEmit += dt * 1000;
      if (this.sinceEmit >= EMIT_MS) {
        this.sinceEmit = 0;
        const o = this.origin();
        emitDrift(this.motes, o.x, o.y);
      }
    }
    step(this.motes, dt);
    this.draw();
    if (this.emitting || this.motes.length) this.frameId = this.env.frame((t) => this.tick(t));
  }

  /** Sizes the backing store to the canvas's CSS size at the screen's density; returns the CSS size. */
  private fit(): { w: number; h: number; dpr: number } {
    const dpr = this.env.dpr();
    const w = this.canvas.clientWidth;
    const h = this.canvas.clientHeight;
    const bw = Math.round(w * dpr);
    const bh = Math.round(h * dpr);
    if (this.canvas.width !== bw || this.canvas.height !== bh) {
      this.canvas.width = bw;
      this.canvas.height = bh;
    }
    return { w, h, dpr };
  }

  private clear(): void {
    const ctx = this.canvas.getContext("2d");
    ctx?.clearRect(0, 0, this.canvas.width, this.canvas.height);
  }

  private draw(): void {
    this.frames++;
    const ctx = this.canvas.getContext("2d");
    if (!ctx) return;
    const { w, h, dpr } = this.fit();
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    const color = getComputedStyle(this.canvas).color;
    const light = document.documentElement.dataset.themeTone === "light";
    // On a dark ground light adds up; on a light one it would vanish into white.
    ctx.globalCompositeOperation = light ? "source-over" : "lighter";
    ctx.fillStyle = color;
    for (const m of this.motes) {
      const a = alphaOf(m);
      ctx.globalAlpha = a * (light ? 0.22 : 0.18);
      ctx.beginPath();
      ctx.arc(m.x, m.y, m.size * 3, 0, Math.PI * 2);
      ctx.fill();
      ctx.globalAlpha = a;
      ctx.beginPath();
      ctx.arc(m.x, m.y, m.size, 0, Math.PI * 2);
      ctx.fill();
    }
    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = "source-over";
  }
}
