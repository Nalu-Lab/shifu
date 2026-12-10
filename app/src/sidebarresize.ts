import { DEFAULT_SIZES, SIDEBAR_WIDTH_RANGE, clampSidebarWidth, getFontSizes, previewSidebarWidth, setFontSizes } from "./fontsize";
import { tr } from "./i18n";

/** The width a drag that started at `startX` on a sidebar `startWidth` wide gives at `x`: whole pixels, in range. */
export const draggedWidth = (startWidth: number, startX: number, x: number): number =>
  clampSidebarWidth(startWidth + x - startX);

/** The width a key on the focused edge asks for: the arrows move one step of 外观…'s − / +, Home and End go to the
 *  ends; any other key, null. */
export function keyedWidth(width: number, key: string): number | null {
  switch (key) {
    case "ArrowLeft": return clampSidebarWidth(width - SIDEBAR_WIDTH_RANGE.step);
    case "ArrowRight": return clampSidebarWidth(width + SIDEBAR_WIDTH_RANGE.step);
    case "Home": return SIDEBAR_WIDTH_RANGE.min;
    case "End": return SIDEBAR_WIDTH_RANGE.max;
    default: return null;
  }
}

// While the edge is dragged the terminals keep their size: refitting at every pixel would resize each tmux client
// as often, and the agents would redraw all through the drag. Their refits wait here and run once when it ends.
let holds = 0;
const waiting = new Set<() => void>();

/** Runs `refit` now, or, while the sidebar's edge is being dragged, once when the drag ends. */
export function refitAfterSidebarDrag(refit: () => void): void {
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

/** Saves a new width the way 外观… does, then lets what is placed against the window's size follow. */
function saveWidth(width: number): void {
  setFontSizes({ sidebarWidth: width });
  window.dispatchEvent(new Event("resize"));
}

/**
 * A handle on the sidebar's right edge: drag it to make the sidebar wider or narrower (shown live, saved when the
 * drag ends, like 外观…'s width), double-click it for the default width. It takes the keyboard too: ← / → by one
 * step of 外观…'s − / +, Home and End for the narrowest and widest. Hidden with the sidebar (body.side-hidden).
 */
export function bindSidebarResize(sidebar: HTMLElement): void {
  const handle = document.createElement("div");
  handle.className = "sidebar-resizer";
  handle.tabIndex = 0;
  handle.setAttribute("role", "separator");
  handle.setAttribute("aria-orientation", "vertical");
  handle.setAttribute("aria-label", tr("侧栏宽度", "Sidebar width"));
  handle.setAttribute("aria-valuemin", String(SIDEBAR_WIDTH_RANGE.min));
  handle.setAttribute("aria-valuemax", String(SIDEBAR_WIDTH_RANGE.max));
  handle.title = tr("拖动调整侧栏宽度，双击恢复默认", "Drag to resize the sidebar; double-click for the default width");
  // The value is where the edge is: in a narrow window the dock caps the sidebar below the saved width (style.css),
  // and the window and the dock move the edge too. Not while hidden (no size).
  handle.setAttribute("aria-valuenow", String(getFontSizes().sidebarWidth));
  new ResizeObserver(() => {
    const shown = Math.round(sidebar.getBoundingClientRect().width);
    if (shown > 0) handle.setAttribute("aria-valuenow", String(shown));
  }).observe(sidebar);
  sidebar.append(handle);

  handle.addEventListener("pointerdown", (down) => {
    if (down.button !== 0 || !down.isPrimary) return;
    // No text selection, and no focus ring from a click (the keyboard brings its own focus).
    down.preventDefault();
    const startWidth = sidebar.getBoundingClientRect().width;
    let width = startWidth;
    // A click without a drag saves nothing: the shown width may be capped below the saved one (style.css).
    let dragged = false;
    handle.setPointerCapture(down.pointerId);
    document.body.classList.add("sidebar-resizing");
    const release = holdRefits();
    const move = (e: PointerEvent) => {
      if (e.pointerId !== down.pointerId || (e.clientX === down.clientX && !dragged)) return;
      dragged = true;
      width = previewSidebarWidth(draggedWidth(startWidth, down.clientX, e.clientX));
    };
    const end = (e: PointerEvent) => {
      if (e.pointerId !== down.pointerId) return;
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", end);
      handle.removeEventListener("pointercancel", end);
      handle.removeEventListener("lostpointercapture", end);
      if (handle.hasPointerCapture(down.pointerId)) handle.releasePointerCapture(down.pointerId);
      document.body.classList.remove("sidebar-resizing");
      try {
        if (dragged) saveWidth(width);
      } finally {
        // The last pixel's layout reaches the dock (its ResizeObserver) in the coming frame, and the terminals'
        // after it: refit in the frame after that, once, at the final size. A window that draws no frames (hidden)
        // still gets its refits, a little later; and a width that could not be saved never keeps them held.
        requestAnimationFrame(() => requestAnimationFrame(release));
        setTimeout(release, 500);
      }
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", end);
    handle.addEventListener("pointercancel", end);
    handle.addEventListener("lostpointercapture", end);
  });
  handle.addEventListener("dblclick", () => saveWidth(DEFAULT_SIZES.sidebarWidth));
  handle.addEventListener("keydown", (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
    // ← starts from the width on screen, as a drag does: in a narrow window the dock caps it below the saved one
    // (style.css), and the edge should move at once. → starts from the saved one, so it never narrows it.
    const saved = getFontSizes().sidebarWidth;
    const from = e.key === "ArrowLeft" ? Math.min(saved, Math.round(sidebar.getBoundingClientRect().width)) : saved;
    const width = keyedWidth(from, e.key);
    if (width === null) return;
    e.preventDefault();
    e.stopPropagation();
    if (width !== saved) saveWidth(width);
  });
}
