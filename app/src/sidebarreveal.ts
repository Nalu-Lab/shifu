/** The current task's row comes into view when the current task changes (#423): a click in the sidebar, ⌘J, a
 *  notification, the `shifu` CLI, a conversation opened from search. Not on the refreshes in between, and not
 *  while the person is scrolling the sidebar themselves. */

/** How long after the person's own scrolling the sidebar is left where they put it. */
export const USER_SCROLL_QUIET_MS = 2000;
/** A smooth scroll of ours is over well within this; its scroll events are not the person's. */
const OWN_SCROLL_MS = 1000;
/** A task made current before its row is drawn (a new task, a list still loading) is looked for this long. */
const PENDING_MS = 3000;

interface Span { top: number; bottom: number }

/** How far to scroll `view` so `target` is inside it, moving as little as possible ("nearest"): 0 when it already
 *  is; a target taller than the view shows its top. */
export function revealDelta(view: Span, target: Span): number {
  if (target.top < view.top) return target.top - view.top;
  if (target.bottom > view.bottom) return Math.min(target.bottom - view.bottom, target.top - view.top);
  return 0;
}

export class CurrentRowReveal {
  private shown: string | null | undefined = undefined;
  private pending: { id: string; until: number } | null = null;
  private userScrolledAt = -Infinity;
  private ownScrollUntil = -Infinity;

  /** `find`: the visible lines that stand for a task, or none while it is not drawn. */
  constructor(private readonly scroller: HTMLElement, private readonly find: (id: string) => HTMLElement[]) {
    const mine = () => { this.userScrolledAt = performance.now(); };
    scroller.addEventListener("wheel", mine, { passive: true });
    scroller.addEventListener("touchmove", mine, { passive: true });
    // The scroll bar and the keyboard only show as scroll events; ours are told apart by time.
    scroller.addEventListener("scroll", () => { if (performance.now() > this.ownScrollUntil) mine(); }, { passive: true });
  }

  /** After each render: `id` is the current task as the sidebar shows it now. */
  rendered(id: string | null): void {
    const now = performance.now();
    if (id !== this.shown) {
      // The first current task, at startup, is put in view at once; later changes glide.
      const first = this.shown === undefined;
      this.shown = id;
      this.pending = id === null ? null : { id, until: now + PENDING_MS };
      if (first && this.pending) return void this.reveal(now, "auto");
    }
    this.reveal(now);
  }

  private reveal(now: number, behavior?: ScrollBehavior): void {
    const pending = this.pending;
    if (!pending) return;
    if (now > pending.until) return void (this.pending = null);
    const lines = this.find(pending.id).map((el) => el.getBoundingClientRect()).filter((r) => r.height > 0);
    if (!lines.length) return;
    this.pending = null;
    if (now - this.userScrolledAt < USER_SCROLL_QUIET_MS) return;
    const view = this.scroller.getBoundingClientRect();
    const delta = revealDelta(view, { top: Math.min(...lines.map((r) => r.top)), bottom: Math.max(...lines.map((r) => r.bottom)) });
    if (Math.abs(delta) < 1) return;
    const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
    this.ownScrollUntil = now + OWN_SCROLL_MS;
    this.scroller.scrollBy({ top: delta, behavior: behavior ?? (reduce ? "auto" : "smooth") });
  }
}
