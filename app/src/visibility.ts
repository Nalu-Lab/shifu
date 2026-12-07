/** Shifu's own periodic work while its window cannot be seen (#361): a refresh nobody can read waits until the
 *  window is shown again, and runs then at once. Hidden means minimized, on another Space, covered or the app
 *  hidden: WebKit reports it as `document.hidden`. */

/** The document whose visibility is followed; a test passes its own. */
export interface Visible {
  readonly hidden: boolean;
  addEventListener(type: "visibilitychange", listener: () => void): void;
}

/** Runs `work` every `ms` while the window is shown. While it is hidden, every `hiddenMs` instead, or not at all
 *  when that is left out; and once as soon as the window is shown again, unless it ran within the last `ms`. */
export function whileShown(work: () => void, ms: number, hiddenMs?: number, doc: Visible = document,
  now: () => number = Date.now, every: (f: () => void, ms: number) => unknown = (f, t) => window.setInterval(f, t)): void {
  let last = now();
  const run = () => {
    last = now();
    work();
  };
  every(() => {
    if (!doc.hidden) return run();
    if (hiddenMs !== undefined && now() - last >= hiddenMs) run();
  }, ms);
  doc.addEventListener("visibilitychange", () => {
    if (!doc.hidden && now() - last >= ms) run();
  });
}

/** Marks the page while the window is hidden, so endless animations (the running spinners, the cat) stop there. */
export function pauseAnimationsWhileHidden(doc: Document = document): void {
  const mark = () => doc.documentElement.classList.toggle("window-hidden", doc.hidden);
  doc.addEventListener("visibilitychange", mark);
  mark();
}
