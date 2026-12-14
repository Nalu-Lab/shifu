import type { Terminal } from "@xterm/xterm";

/** The fewest cells a line of the view gets: near the right edge it starts further left than the cursor. */
const LEAST_CELLS = 8;

/**
 * Text that dictation or an input method is still composing wraps inside the terminal (#374).
 *
 * xterm.js 6 shows it in its own `.composition-view`: on one line (`white-space: nowrap`), as wide as the text, its
 * height forced to one cell on every update. Long dictation ran past the terminal's right edge and only wrapped once
 * it was committed. style.css lets the view wrap; this gives it the room from the cursor's column to the right edge
 * (at least `LEAST_CELLS`: it starts left of a cursor close to the edge), keeps it inside the terminal's height
 * (moved up from the bottom row, and showing its last lines when it is taller than the terminal), and puts xterm.js's textarea on the view's last line, where the system draws its candidate
 * window or dictation mark.
 *
 * xterm.js writes the view's position and the textarea's on each composition update, on render, and a tick later;
 * an observer on both corrects them after each write, before the page is painted. A composition on one line
 * (most input-method text) away from the right edge is left where xterm.js put it, and so is the textarea.
 */
export function wrapComposition(term: Terminal): void {
  const screen = term.element?.querySelector<HTMLElement>(".xterm-screen");
  const view = term.element?.querySelector<HTMLElement>(".composition-view");
  const textarea = term.textarea;
  if (!screen || !view || !textarea) return;
  const fit = () => {
    if (!view.classList.contains("active")) return;
    const cell = parseFloat(view.style.lineHeight);
    if (!cell) return;
    const room = screen.getBoundingClientRect();
    // Near the right edge it moves left, to leave room for at least a few wide (two-cell) characters a line.
    const least = Math.min(room.width, (room.width / Math.max(term.cols, 1)) * LEAST_CELLS);
    if ((parseFloat(view.style.left) || 0) > room.width - least) setPx(view.style, "left", room.width - least);
    const left = parseFloat(view.style.left) || 0;
    setPx(view.style, "maxWidth", Math.max(room.width - left, 1));
    setPx(view.style, "maxHeight", room.height);
    const height = view.getBoundingClientRect().height;
    const top = parseFloat(view.style.top) || 0;
    if (top + height > room.height + 0.5) setPx(view.style, "top", Math.max(room.height - height, 0));
    // Taller than the terminal: the end, where the text is being added, stays in sight.
    view.scrollTop = view.scrollHeight;
    if (height < cell * 1.5) return;
    const bottom = (parseFloat(view.style.top) || 0) + height;
    setPx(textarea.style, "left", left);
    setPx(textarea.style, "top", bottom - cell);
    setPx(textarea.style, "height", cell);
    setPx(textarea.style, "lineHeight", cell);
    setPx(textarea.style, "width", Math.max(view.getBoundingClientRect().width, 1));
  };
  const watch = new MutationObserver(fit);
  watch.observe(view, { attributes: true, attributeFilter: ["style", "class"], childList: true, characterData: true, subtree: true });
  // xterm.js writes the textarea's place again even when the view's is unchanged.
  watch.observe(textarea, { attributes: true, attributeFilter: ["style"] });
}

/** Writes only a real change, so the observer's own writes do not set it off again and again. */
function setPx(style: CSSStyleDeclaration, prop: "maxWidth" | "maxHeight" | "left" | "top" | "height" | "lineHeight" | "width", px: number): void {
  const now = parseFloat(style[prop]);
  if (Number.isNaN(now) || Math.abs(now - px) > 0.5) style[prop] = `${px}px`;
}
