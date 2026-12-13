/** The current task's row comes into view when the current task changes (#423): a click in the sidebar, ⌘J, a
 *  notification, the `shifu` CLI, a conversation opened from search. Not on the refreshes in between, and not
 *  while the person is scrolling the sidebar themselves. */

/** How long after the person's own scrolling the sidebar is left where they put it. */
export const USER_SCROLL_QUIET_MS = 2000;
/** A smooth scroll of ours is over well within this; its scroll events are not the person's. */
const OWN_SCROLL_MS = 1000;
/** A task made current before its row is drawn (a new task, a list still loading) is looked for this long. */
const PENDING_MS = 3000;
/** How far a pressed pointer moves before it is a drag, as in sidebarreorder.ts. */
const DRAG_PX = 5;
const RELEASES = ["pointerup", "pointercancel", "blur"] as const;
const SCROLL_KEYS = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "]);

interface Span { top: number; bottom: number }

/** How far to scroll `view` so `target` is inside it, moving as little as possible ("nearest"): 0 when it already
 *  is; a target taller than the view shows its top. */
export function revealDelta(view: Span, target: Span): number {
  if (target.top < view.top) return target.top - view.top;
  if (target.bottom > view.bottom) return Math.min(target.bottom - view.bottom, target.top - view.top);
  return 0;
}

/** A text field or other editable element: keys typed there edit, they do not scroll. */
function editable(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && (target.isContentEditable || target.matches("input, textarea, select"));
}

export class CurrentRowReveal {
  private shown: string | null | undefined = undefined;
  /** A current task has been seen: the list has drawn one before (the very first comes once the task list loads). */
  private started = false;
  /** A change still to be shown. `behavior`: how, when it is not the usual (the first task at startup, at once). */
  private pending: { id: string; until: number; behavior?: ScrollBehavior } | null = null;
  private userScrolledAt = -Infinity;
  private ownScrollUntil = -Infinity;
  private settle: number | undefined;

  /** `find`: the visible lines that stand for a task, or none while it is not drawn. */
  constructor(private readonly scroller: HTMLElement, private readonly find: (id: string) => HTMLElement[]) {
    const mine = () => { this.userScrolledAt = performance.now(); };
    scroller.addEventListener("wheel", mine, { passive: true });
    scroller.addEventListener("touchmove", mine, { passive: true });
    /** The person holds the list (a drag): nothing moves it until a moment after the release. */
    let holding = false;
    const hold = () => {
      this.userScrolledAt = Infinity;
      if (holding) return;
      holding = true;
      // A glide of ours still running stops where it is, so the list does not move under the pointer.
      clearTimeout(this.settle);
      if (performance.now() < this.ownScrollUntil) {
        this.ownScrollUntil = -Infinity;
        scroller.scrollTo({ top: scroller.scrollTop, behavior: "auto" });
      }
      const release = () => {
        holding = false;
        mine();
        for (const type of RELEASES) window.removeEventListener(type, release);
      };
      // A window that loses focus mid-drag may never see the release.
      for (const type of RELEASES) window.addEventListener(type, release);
    };
    // A drag of the scroll bar itself, from the press.
    let pressed: { x: number; y: number } | null = null;
    scroller.addEventListener("pointerdown", (e) => {
      pressed = { x: e.clientX, y: e.clientY };
      if (e.target === scroller) hold();
    });
    // A drag in the list, once it moves as far as a reorder needs (a click that wobbles is a click): a task or folder
    // being reordered scrolls the list at its edges, even while the pointer is held still there.
    scroller.addEventListener("pointermove", (e) => {
      if (e.buttons && pressed && Math.hypot(e.clientX - pressed.x, e.clientY - pressed.y) >= DRAG_PX) hold();
    }, { passive: true });
    // A conversation dragged to a task (the browser's own drag, which ends in a drop or dragend).
    scroller.addEventListener("dragover", mine, { passive: true });
    // The scrolling keys, unless a control in the list took the key (the reorder handle's arrows) or they are typed
    // into a text field (a task name being edited).
    scroller.addEventListener("keydown", (e) => {
      if (SCROLL_KEYS.has(e.key) && !e.defaultPrevented && !editable(e.target)) mine();
    });
    // Shown again after ⌘B: a change made meanwhile comes into view now; the wait for its row starts now too.
    new ResizeObserver(() => {
      if (!scroller.clientHeight) return;
      const now = performance.now();
      if (this.pending) this.pending.until = Math.max(this.pending.until, now + PENDING_MS);
      this.reveal(now);
    }).observe(scroller);
    // Scroll events alone are not the person's: the browser also moves the list when rows above change height.
  }

  /** After each render: `id` is the current task as the sidebar shows it now. */
  rendered(id: string | null): void {
    const now = performance.now();
    if (id !== this.shown) {
      // The first current task, at startup, is put in view at once, also when its row is drawn only later (the
      // sidebar is not in the page yet at its first render); later changes glide.
      const first = !this.started && id !== null;
      if (first) this.started = true;
      this.shown = id;
      this.pending = id === null ? null : { id, until: now + PENDING_MS, ...(first ? { behavior: "auto" as const } : {}) };
    }
    this.reveal(now);
  }

  private reveal(now: number): void {
    const pending = this.pending;
    if (!pending) return;
    // While the sidebar is hidden the change waits for it to be shown again.
    if (!this.scroller.clientHeight) return void (pending.until = now + PENDING_MS);
    if (now > pending.until) return void (this.pending = null);
    if (!this.lines(pending.id)) return;
    this.pending = null;
    if (now - this.userScrolledAt < USER_SCROLL_QUIET_MS) return;
    // A glide of ours toward the task before is replaced even when this one is in view, so it cannot carry it out.
    this.place(pending.id, now, pending.behavior ?? (matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth"), now < this.ownScrollUntil);
  }

  /** The span of the task's drawn lines, or null while none is drawn. */
  private lines(id: string): { top: number; bottom: number } | null {
    const rects = this.find(id).map((el) => el.getBoundingClientRect()).filter((r) => r.height > 0);
    return rects.length ? { top: Math.min(...rects.map((r) => r.top)), bottom: Math.max(...rects.map((r) => r.bottom)) } : null;
  }

  /** Scrolls the task's lines into view. A glide that was cut short or replaced can stop a few pixels off its goal,
   *  so once it is over the row is checked again, once. */
  private place(id: string, now: number, behavior: ScrollBehavior, always: boolean): void {
    const lines = this.lines(id);
    if (!lines) return;
    const delta = revealDelta(this.scroller.getBoundingClientRect(), lines);
    if (Math.abs(delta) < 1 && !always) return;
    this.ownScrollUntil = now + OWN_SCROLL_MS;
    this.scroller.scrollTo({ top: this.scroller.scrollTop + delta, behavior });
    clearTimeout(this.settle);
    if (behavior !== "smooth") return;
    this.settle = window.setTimeout(() => {
      const later = performance.now();
      if (this.shown !== id || later - this.userScrolledAt < USER_SCROLL_QUIET_MS) return;
      this.place(id, later, "auto", false);
    }, OWN_SCROLL_MS);
  }
}
