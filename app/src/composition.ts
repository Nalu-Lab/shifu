import type { Terminal } from "@xterm/xterm";

/** The fewest cells a line of the view gets: near the right edge it starts further left than the cursor. */
const LEAST_CELLS = 8;

/**
 * Text that dictation or an input method is still composing wraps inside the terminal (#374).
 *
 * xterm.js 6 shows it in its own `.composition-view`: on one line (`white-space: nowrap`), as wide as the text, its
 * height forced to one cell on every update. Long dictation ran past the terminal's right edge and only wrapped once
 * it was committed. style.css lets the view wrap; this gives it the room from the cursor's column to the right edge
 * (at least what the text needs, up to `LEAST_CELLS`: it starts left of a cursor close to the edge), keeps it inside
 * the terminal's height (moved up from the bottom row, and showing its last lines when it is taller than the
 * terminal), and puts xterm.js's textarea on the view's last line, where the system draws its candidate window or
 * dictation mark.
 *
 * xterm.js writes the view's position and the textarea's on each composition update, on render, and a tick later;
 * an observer on both corrects them after each write, before the page is painted. A composition on one line
 * that fits at the cursor (most input-method text) is left where xterm.js put it, and so is the textarea; when the
 * view moves left, the textarea moves with it.
 */
export function wrapComposition(term: Terminal): void {
  const screen = term.element?.querySelector<HTMLElement>(".xterm-screen");
  const view = term.element?.querySelector<HTMLElement>(".composition-view");
  const textarea = term.textarea;
  if (!screen || !view || !textarea) return;
  // Where xterm.js put the view (at the cursor), and where it was last moved to here.
  let cursorLeft = 0;
  let cursorTop = 0;
  let placedLeft = NaN;
  let placedTop = NaN;
  // The textarea was moved here, off the cursor.
  let moved = false;
  const fit = () => {
    const cell = parseFloat(view.style.lineHeight);
    if (!cell) return;
    if (!view.classList.contains("active")) {
      // Ended (committed or cancelled): the textarea goes back to the cursor, for the next composition to start at.
      if (!moved) return;
      moved = false;
      setPx(textarea.style, "left", cursorLeft);
      setPx(textarea.style, "top", cursorTop);
      setPx(textarea.style, "height", cell);
      setPx(textarea.style, "lineHeight", cell);
      watch.takeRecords();
      return;
    }
    const at = parseFloat(view.style.left) || 0;
    if (!(Math.abs(at - placedLeft) <= 0.5)) cursorLeft = at;
    const atTop = parseFloat(view.style.top) || 0;
    if (!(Math.abs(atTop - placedTop) <= 0.5)) cursorTop = atTop;
    const room = screen.getBoundingClientRect();
    // At the cursor if the text fits there; near the right edge it starts further left, as far as the text needs,
    // up to `LEAST_CELLS` (a wide character is two cells, and the view cannot break one).
    view.style.maxWidth = "none";
    const natural = view.getBoundingClientRect().width;
    const least = Math.min(room.width, (room.width / Math.max(term.cols, 1)) * LEAST_CELLS);
    const left = Math.max(Math.min(cursorLeft, room.width - Math.min(natural, least)), 0);
    placedLeft = left;
    view.style.left = `${left}px`;
    view.style.maxWidth = `${Math.max(room.width - left, 1)}px`;
    view.style.maxHeight = `${room.height}px`;
    const height = view.getBoundingClientRect().height;
    const top = cursorTop + height > room.height + 0.5 ? Math.max(room.height - height, 0) : cursorTop;
    placedTop = top;
    view.style.top = `${top}px`;
    // Taller than the terminal: the end, where the text is being added, stays in sight.
    view.scrollTop = view.scrollHeight;
    const lines = height >= cell * 1.5;
    if (lines || Math.abs(left - cursorLeft) > 0.5) {
      moved = true;
      setPx(textarea.style, "left", left);
      setPx(textarea.style, "width", Math.max(view.getBoundingClientRect().width, 1));
    }
    if (lines) {
      const bottom = top + height;
      setPx(textarea.style, "top", bottom - cell);
      setPx(textarea.style, "height", cell);
      setPx(textarea.style, "lineHeight", cell);
    }
    // What was written here is not a new placement by xterm.js.
    watch.takeRecords();
  };
  const watch = new MutationObserver(fit);
  watch.observe(view, { attributes: true, attributeFilter: ["style", "class"], childList: true, characterData: true, subtree: true });
  // xterm.js writes the textarea's place again even when the view's is unchanged.
  watch.observe(textarea, { attributes: true, attributeFilter: ["style"] });
}

/** Writes only a change. */
function setPx(style: CSSStyleDeclaration, prop: "left" | "top" | "height" | "lineHeight" | "width", px: number): void {
  const now = parseFloat(style[prop]);
  if (Number.isNaN(now) || Math.abs(now - px) > 0.5) style[prop] = `${px}px`;
}
