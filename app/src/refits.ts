// When a terminal takes a new size. Each size it is told goes to its tmux client and on to the agent, which writes its
// conversation again. An edge being dragged changes the size at every step, for every open terminal, those behind
// another tab included: 120 steps of the window's edge with eight conversations sent 880 sizes, and the page could not
// keep up with the redraws (#569). So while an edge moves the terminals keep their size, and take the new one once,
// when it rests.
let holds = 0;
const waiting = new Set<() => void>();

/** Runs `refit` now, or, while an edge is being dragged, once when that ends. */
export function refitAfterDrag(refit: () => void): void {
  if (holds > 0) waiting.add(refit);
  else refit();
}

/** Holds refits until the returned function is called (once; later calls do nothing). */
export function holdRefits(): () => void {
  holds += 1;
  let released = false;
  return () => {
    if (released) return;
    released = true;
    holds -= 1;
    if (holds > 0) return;
    const due = [...waiting];
    waiting.clear();
    due.forEach((refit) => refit());
  };
}

/** How long the window keeps one size before the terminals take it. */
export const WINDOW_REST_MS = 150;

/** Holds refits while the window changes size. The page is told the sizes of a drag on the window's edge, but neither
 *  its start nor its end: it is over once they stop, with the mouse released or held still. */
export function holdRefitsWhileWindowResizes(): void {
  const size = () => `${window.innerWidth}x${window.innerHeight}`;
  let last = size();
  let release: (() => void) | null = null;
  let rest: ReturnType<typeof setTimeout> | undefined;
  window.addEventListener("resize", () => {
    // Also sent for a new sidebar width (sidebarresize.ts), with the window as it was.
    if (size() === last) return;
    last = size();
    release ??= holdRefits();
    clearTimeout(rest);
    rest = setTimeout(() => {
      const done = release;
      release = null;
      done?.();
    }, WINDOW_REST_MS);
  });
}
