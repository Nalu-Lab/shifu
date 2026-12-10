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

/** What `pauseAnimationsWhileAway` follows; a test passes its own. */
export interface Presence {
  readonly hidden: boolean;
  readonly activeElement: { readonly tagName: string } | null;
  hasFocus(): boolean;
  addEventListener(type: "visibilitychange", listener: () => void): void;
}

/** Marks the page so endless animations hold still while nobody is likely to watch them (docs/design/performance.md,
 *  row 3): `window-away` while the window is hidden or in the background (shown, but another window or app has the
 *  keyboard), which stills the decorative ones (the header cat, the running rings); `window-hidden` while it is
 *  hidden, which stops every animation, the approval pulse and the computer-use orb included. They go on as soon as
 *  the window comes back. Focus inside one of the page's own frames (a preview) still counts as having the keyboard. */
export function pauseAnimationsWhileAway(root: { classList: Pick<DOMTokenList, "toggle"> } = document.documentElement,
  doc: Presence = document, win: { addEventListener(type: "focus" | "blur", listener: () => void): void } = window,
  later: (f: () => void, ms: number) => void = (f, ms) => window.setTimeout(f, ms)): void {
  const mark = () => {
    root.classList.toggle("window-hidden", doc.hidden);
    root.classList.toggle("window-away", doc.hidden || !doc.hasFocus());
  };
  /** The keyboard is in one of the page's frames (a preview): leaving the app from there, or coming back into it,
   *  reaches only the frame, so the page looks once a second while the window is shown and a frame has its focus.
   *  Each event starts a new run; a run, or a blur's deferred look, left from before stops at its next turn. */
  let run = 0;
  const inFrame = () => !doc.hidden && doc.activeElement?.tagName === "IFRAME";
  const watch = (mine: number) => {
    if (mine !== run) return;
    mark();
    if (inFrame()) later(() => watch(mine), 1000);
  };
  const restart = () => {
    const mine = ++run;
    mark();
    if (inFrame()) later(() => watch(mine), 1000);
  };
  doc.addEventListener("visibilitychange", restart);
  win.addEventListener("focus", restart);
  win.addEventListener("blur", () => {
    mark();
    // Where the keyboard went (another app, or a frame of this page) may settle only after the event.
    const mine = ++run;
    later(() => { if (mine === run) restart(); }, 0);
  });
  mark();
}
