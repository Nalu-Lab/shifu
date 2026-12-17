/** One-tap answers (#450's Yes and Continue, #453's option buttons) act at once, so a press must only ever answer the
 *  conversation and the wait that were under the pointer when it began (#457). Each press is bound at pointerdown
 *  (and at the Space or Enter keydown on a focused button) to the button it began on and the wait its owner showed.
 *  A pointer's click sends nothing when:
 *  - the press began somewhere else (on a row that has left the list since, or anything else), and the click reached
 *    this button anyway;
 *  - the rows moved after the press began (a row came, went, was reordered or changed height);
 *  - the press began within `SETTLE_MS` of such a move: the person aimed at what was there a moment before.
 *  A click from the keyboard is bound to the focused button's own Space or Enter; a click with no press at all
 *  (assistive technology) is left to the owner's own check of its wait. */
import { tr } from "./i18n";

/** How long after rows moved a press on one of them is taken as aimed at what was there before. A person who sees the
 *  list change mid-click needs about a quarter of a second to stop; this leaves room for that, and is short enough
 *  that a press made after looking at the new row is not refused. */
export const SETTLE_MS = 600;

/** What a press gave the click: the wait shown when it began (null with no press), or `MOVED`. */
export const MOVED = Symbol("moved");
export type Pressed = string | null | typeof MOVED;

export const movedText = () => tr("列表刚刚变了，没有发送", "The list just changed. Nothing was sent.");

interface Press {
  /** What the pointer or the key went down on. */
  target: EventTarget | null;
  /** When it went down (`performance.now()`). */
  at: number;
  /** The wait the button's owner showed then; undefined when it began on no one-tap button. */
  identity?: string | null;
  /** The key of a key press, and when it came up: Space's click follows at once; a click long after is not this
   *  press's. */
  key?: string;
  up?: number;
}

/** How long after Space comes up its click may still arrive. The browser sends both for the same key, one after the
 *  other; a timer would not do, as a window in the background has its timers slowed down. */
const CLICK_AFTER_KEY_MS = 100;

/** The last pointer press anywhere, and the last Space or Enter on a one-tap button. */
let pointer: Press | null = null;
let key: Press | null = null;
/** Each watched list (see `watchRows`) and when its rows last moved. */
const lists = new Map<Element, number>();
const owners = new WeakMap<Element, () => string | null>();
let listening = false;

const now = () => (typeof performance !== "undefined" ? performance.now() : Date.now());

/** Every pointer press anywhere is recorded, so a click that reaches a one-tap button from a press that began
 *  elsewhere is known for one. */
function listen(): void {
  if (listening || typeof document === "undefined") return;
  listening = true;
  document.addEventListener("pointerdown", (e) => { pointer = { target: e.target, at: now() }; }, true);
}

/** The watched list `button` sits in, if any. */
function listOf(button: Element): Element | null {
  for (const list of lists.keys()) if (list.contains(button)) return list;
  return null;
}

/** Notes that the rows of `list` moved now. */
export function noteMoved(list: Element, at = now()): void {
  lists.set(list, at);
}

/** Notes that what lies over the rows of the watched list holding `inside` changed now (a menu opened over them or
 *  closed and showed what was under it): a press that began just before is not taken. */
export function noteMovedAround(inside: Element, at = now()): void {
  const list = listOf(inside);
  if (list) noteMoved(list, at);
}

/** Watches `list`, whose children are rows with one-tap buttons: a row added, removed or reordered, or one that
 *  changes height (which moves the rows under it), counts as the rows moving. So does any of `around` changing size
 *  or scrolling: what sits over the list, and the box it scrolls in (which shrinks when something over it grows). */
export function watchRows(list: HTMLElement, around: readonly HTMLElement[] = []): void {
  lists.set(list, now());
  if (typeof MutationObserver === "undefined" || typeof ResizeObserver === "undefined") return;
  const sizes = new ResizeObserver(() => noteMoved(list));
  for (const other of around) {
    sizes.observe(other);
    other.addEventListener("scroll", () => noteMoved(list), { passive: true });
  }
  const watched = new Set<Element>();
  const look = () => {
    for (const row of watched) if (row.parentElement !== list) { sizes.unobserve(row); watched.delete(row); }
    for (const row of Array.from(list.children)) if (!watched.has(row)) { watched.add(row); sizes.observe(row); }
  };
  new MutationObserver(() => { noteMoved(list); look(); }).observe(list, { childList: true });
  look();
}

/** Binds each press of `button` to the wait `identity()` gives when it begins. */
export function bindPress(button: HTMLElement, identity: () => string | null): void {
  listen();
  owners.set(button, identity);
  // The document's own listener saw this press first (capture); this one says it began on the button.
  button.addEventListener("pointerdown", () => { pointer = { target: button, at: now(), identity: identity() }; });
  // Space or Enter on a focused button counts too: released on a new question, it sends nothing.
  button.addEventListener("keydown", (e) => {
    if ((e.key === " " || e.key === "Enter") && !e.repeat) key = { target: button, at: now(), identity: identity(), key: e.key };
  });
  // Only that key coming up, not a modifier let go while it is held.
  button.addEventListener("keyup", (e) => { if (key?.target === button && key.key === e.key) key.up ??= now(); });
}

/** At `button`'s `click`: the wait the press showed when it began, null when there was no press, or `MOVED` when the
 *  press began elsewhere or the rows moved under it. The owner compares the wait with the one it shows now. */
export function takePress(button: HTMLElement, click: { detail?: number }): Pressed {
  // A click from the keyboard (Space or Enter on a focused button, Enter in a form) or from assistive technology
  // has no click count; a pointer's has.
  if (click.detail === 0) {
    const k = key;
    key = null;
    if (!k || (k.up !== undefined && now() - k.up > CLICK_AFTER_KEY_MS)) return null;
    // The focused button stays itself however the rows move.
    return k.target === button ? k.identity ?? null : MOVED;
  }
  const p = pointer;
  // One press, one click.
  pointer = null;
  if (!p) return null;
  if (p.target !== button || p.identity === undefined) return MOVED;
  const identity = p.identity;
  // A wait that changed under the press is the owner's to tell: it says so in its own words.
  if (identity !== (owners.get(button)?.() ?? null)) return identity;
  const list = listOf(button);
  const moved = list ? lists.get(list) ?? -Infinity : -Infinity;
  if (moved >= p.at || p.at - moved < SETTLE_MS) return MOVED;
  return identity;
}

/** For tests: forgets the presses and the lists. */
export function resetPresses(): void {
  pointer = null;
  key = null;
  lists.clear();
}
