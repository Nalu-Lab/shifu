/** One-tap answers (#450's Yes and Continue, #453's option buttons) act at once, so a press must only ever answer the
 *  conversation and the wait that were under the pointer when it began (#457). Each press is bound at pointerdown
 *  (and at the Space or Enter keydown on a focused button) to the button it began on and the wait its owner showed.
 *  A pointer's click sends nothing when:
 *  - the press began somewhere else (on a row that has left the list since, or anything else), and the click reached
 *    this button anyway;
 *  - the rows moved after the press began (a row came, went, was reordered or changed height, or the list scrolled;
 *    the one exception: a scroll that left Not now under the pointer, still for the same wait, does not count for Not
 *    now and its times, see `scrolled`);
 *  - the press began within `SETTLE_MS` of such a move, or of something going that lay over this button (`watchOver`):
 *    the person aimed at what was there a moment before;
 *  - it is the second click of a double click whose first went down on something else (`strayClick`): on the row's words,
 *    say, where this button has come out since. That one is not even told.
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
/** What the last click, or the first of a double click, went down on; null when the window has been behind another since. */
let first: Element | null = null;
/** Each watched list (see `watchRows`) and when its rows last moved. */
const lists = new Map<Element, number>();
/** When what lay over the rows of each watched list last went and showed them: a menu closing (`noteMovedAround`)
 *  or leaving the list, open, with its row (`overRows`). */
const uncovered = new Map<Element, number>();
/** When what lay over a one-tap button last went, and a look at each row where something lies now, to find out (`watchOver`). */
const bared = new WeakMap<Element, number>();
const looks = new Set<() => void>();
/** What lies open over the rows now, held by a row of the list (`overRows`). */
const over = new Set<Element>();
const owners = new WeakMap<Element, () => string | null>();
/** The buttons that may spare a scroll, and the control each one spares it for (`bindPress`'s `spares`): Not now,
 *  for itself and its times. Answer buttons have none. */
const groups = new WeakMap<Element, Element>();
/** Scrolls of each watched list spared for a control, when, and for which wait: each counts as the rows moving for
 *  every button outside `except`, and for one inside it that shows another wait by then (`movedFor`). Kept a minute,
 *  longer than any press is held. */
const spared = new Map<Element, { at: number; except: Element; wait: string | null | undefined }[]>();
const SPARED_KEEP_MS = 60_000;
let listening = false;
/** Where the pointer was last seen, and the one-tap target (`targetAt`) it was over then in each watched list:
 *  a scroll that leaves the same one-tap button under it does not count as the rows moving (`scrolled`). */
let aim: { x: number; y: number } | null = null;
const aimed = new Map<Element, Element | null>();
/** The wait the aimed button's owner showed then: a row's buttons are kept when its wait is replaced. */
const aimedWait = new Map<Element, string | null | undefined>();
/** Notes what the pointer is over in `list` now. */
function aimIn(list: Element, target: Element | null): void {
  aimed.set(list, target);
  aimedWait.set(list, target ? owners.get(target)?.() : undefined);
}
/** Each watched list's boxes that scroll (`around` in `watchRows`), and their scroll offsets when a scroll of them was
 *  last judged: a scroll is judged once, at its event or at the next pointer event, whichever comes first. */
const scrollers = new Map<Element, { boxes: readonly HTMLElement[]; seen: string }>();
const offsets = (boxes: readonly HTMLElement[]) => boxes.map((b) => `${b.scrollLeft},${b.scrollTop}`).join(" ");

const now = () => (typeof performance !== "undefined" ? performance.now() : Date.now());

/** Every pointer press anywhere is recorded, so a click that reaches a one-tap button from a press that began
 *  elsewhere is known for one. */
function listen(): void {
  if (listening || typeof document === "undefined") return;
  listening = true;
  document.addEventListener("pointerdown", (e) => {
    pointer = { target: e.target, at: now() };
    aimAt(e.clientX, e.clientY, e.target);
  }, true);
  document.addEventListener("mousedown", (e) => { if (e.detail < 2) first = e.target as Element; }, true);
  window.addEventListener("blur", () => { first = null; });
  document.addEventListener("click", (e) => {
    const button = (e.target as Element).closest?.("button");
    if (!button || !owners.has(button) || !strayClick(e, button)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
  }, true);
  // Only a pointer that really moved: the browser's own move after a scroll, at the same point, would otherwise
  // take the row the scroll brought under it for the one aimed at.
  document.addEventListener("pointermove", (e) => {
    if (!aim || aim.x !== e.clientX || aim.y !== e.clientY) aimAt(e.clientX, e.clientY, e.target);
  }, { capture: true, passive: true });
}

/** Whether `click`, on `on` (a button, or a row but for its buttons), is the second of a double click that began on something
 *  else, which its first click took away or this has come out over since. One whose first click only brought the window to the
 *  front is not: the page never saw that one. */
export const strayClick = (click: MouseEvent, on: Element): boolean =>
  click.detail > 1 && !!first && !(on.contains(first) && (first.closest("button") ?? on) === on);

function aimAt(x: number, y: number, hit: EventTarget | null): void {
  // The browser sends a scroll's event at its next frame, after the rows have moved: a press made in between, on the
  // row the scroll just brought under the pointer, must not be taken as aimed at that row. Such a scroll is judged
  // first, from where the pointer was before it.
  for (const list of scrollers.keys()) scrolled(list);
  aim = { x, y };
  for (const list of lists.keys()) aimIn(list, targetAt(list, hit));
}

/** What a press at `hit` would be aimed at in `list`: the one-tap button there, else the row, else nothing. */
function targetAt(list: Element, hit: EventTarget | null): Element | null {
  let node = hit instanceof Element ? hit : null;
  if (!node || !list.contains(node)) return null;
  for (; node && node !== list; node = node.parentElement) {
    if (owners.has(node)) return node;
    if (node.parentElement === list) return node;
  }
  return null;
}

/** A scroll of what the rows lie in counts as the rows moving, for an answer button always. The one exception is
 *  for Not now: opening its times can scroll the list a few pixels (the browser brings the focused button into
 *  view); when the pointer was on Not now and Not now, showing the same wait, is still under it, the scroll is
 *  spared for Not now and its times, so the next pick in them is not refused for it. It counts for every other
 *  button. Each scroll is judged once: at its event, or at a pointer event that comes before it (`aimAt`). */
function scrolled(list: Element): void {
  // What lies over the rows is looked at too (`watchOver`): a scroll moves it, and a tap can be over before the browser tells
  // of a new size, at its next frame.
  for (const look of looks) look();
  const watch = scrollers.get(list);
  if (watch) {
    const seen = offsets(watch.boxes);
    if (seen === watch.seen) return;
    watch.seen = seen;
  }
  if (!aim || typeof document.elementFromPoint !== "function") return noteMoved(list);
  const before = aimed.get(list);
  const after = targetAt(list, document.elementFromPoint(aim.x, aim.y));
  // The same control that may spare it, still showing the same wait.
  const group = before && before === after ? groups.get(before) : undefined;
  const wait = aimedWait.get(list);
  if (group && owners.get(before!)?.() === wait) {
    const at = now();
    const kept = (spared.get(list) ?? []).filter((s) => at - s.at < SPARED_KEEP_MS);
    kept.push({ at, except: group, wait });
    spared.set(list, kept);
  } else noteMoved(list);
}

/** The watched list `button` sits in, if any. */
function listOf(button: Element): Element | null {
  for (const list of lists.keys()) if (list.contains(button)) return list;
  return null;
}

/** Notes that the rows of `list` moved now. What is under the pointer is looked at again: a row that came, went or
 *  changed height may have put another one there, and a scroll after it is judged from that one. */
export function noteMoved(list: Element, at = now()): void {
  lists.set(list, at);
  if (aim && typeof document !== "undefined" && typeof document.elementFromPoint === "function") {
    aimIn(list, targetAt(list, document.elementFromPoint(aim.x, aim.y)));
  }
}

/** Notes that what lies over the rows of the watched list holding `inside` changed now (a menu opened over them or
 *  closed and showed what was under it): a press that began just before is not taken. */
export function noteMovedAround(inside: Element, at = now()): void {
  const list = listOf(inside);
  if (!list) return;
  noteMoved(list, at);
  uncovered.set(list, at);
}

/** Notes that `menu`, held by a row, lies open over the rows below it, or no longer does. If its row leaves the list
 *  while it is open, it goes without closing: that counts as it closing (`noteMovedAround`). */
export function overRows(menu: Element, open: boolean): void {
  if (open) over.add(menu);
  else over.delete(menu);
}

/** Watches `list`, whose children are rows with one-tap buttons: a row added, removed or reordered, or one that
 *  changes height (which moves the rows under it), counts as the rows moving. So does any of `around` changing size
 *  (what sits over the list, and the box it scrolls in, which shrinks when something over it grows), and a scroll of
 *  one of them that puts another row or button under the pointer (`scrolled`). */
export function watchRows(list: HTMLElement, around: readonly HTMLElement[] = []): void {
  listen();
  lists.set(list, now());
  if (typeof MutationObserver === "undefined" || typeof ResizeObserver === "undefined") return;
  const sizes = new ResizeObserver(() => noteMoved(list));
  scrollers.set(list, { boxes: around, seen: offsets(around) });
  for (const other of around) {
    sizes.observe(other);
    other.addEventListener("scroll", () => scrolled(list), { passive: true });
  }
  const watched = new Set<Element>();
  const look = () => {
    for (const row of watched) if (row.parentElement !== list) { sizes.unobserve(row); watched.delete(row); }
    for (const row of Array.from(list.children)) if (!watched.has(row)) { watched.add(row); sizes.observe(row); }
  };
  new MutationObserver((changes) => {
    noteMoved(list);
    // A row that left or moved with its menu open: what the menu covered is uncovered. A row reordered is taken out
    // and put back, so its menu is still followed while it stays in the list.
    for (const change of changes) for (const gone of Array.from(change.removedNodes)) {
      for (const menu of over) if (gone.contains(menu)) {
        uncovered.set(list, now());
        if (!list.contains(menu)) over.delete(menu);
      }
    }
    look();
  }).observe(list, { childList: true });
  look();
}

/** Watches `said`, the part of a row where what a press opened or said lies, also over the row's own buttons and over the
 *  rows below: where it no longer does, a press was aimed at it a moment ago, and the buttons it covered take none. The
 *  others do: what an answer's row said goes with that row while the person presses the next one. */
export function watchOver(said: HTMLElement): void {
  if (typeof ResizeObserver === "undefined") return;
  const row = said.parentElement!;
  // Where it lay when last looked at, from the top of the row: at the foot of the list that changes with a scroll.
  let from = 0, to = 0;
  const look = () => {
    const [{ top }, lies] = [row, said].map((e) => e.getBoundingClientRect());
    const [start, end] = [top + from, top + to];
    [from, to] = [lies.top - top, lies.bottom - top];
    if (lies.height) looks.add(look);
    else looks.delete(look);
    if (lies.height >= end - start) return;
    for (const button of Array.from(listOf(row)?.querySelectorAll("button") ?? [])) {
      const at = button.getBoundingClientRect();
      if (at.bottom > start && at.top < end && !said.contains(button)) bared.set(button, now());
    }
  };
  const sizes = new ResizeObserver(look);
  for (const part of Array.from(row.children)) sizes.observe(part);
}

/** When the rows of `list` last moved for a press on `button`: a scroll spared for its control, while it shows the
 *  same wait, does not count. */
function movedFor(list: Element, button: Element): number {
  let at = lists.get(list) ?? -Infinity;
  for (const s of spared.get(list) ?? []) {
    if (s.at > at && !(s.except.contains(button) && owners.get(button)?.() === s.wait)) at = s.at;
  }
  return at;
}

/** Binds each press of `button` to the wait `identity()` gives when it begins. `spares`: only for Not now, the
 *  control holding it and its times, for which a scroll that leaves it under the pointer does not count (`scrolled`). */
export function bindPress(button: HTMLElement, identity: () => string | null, spares?: Element): void {
  listen();
  owners.set(button, identity);
  if (spares) groups.set(button, spares);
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
 *  press began elsewhere or the rows moved under it. The owner compares the wait with the one it shows now.
 *  `uncoveredOnly`: of the rows' moves, only what lay over them going counts (`uncovered`), for a button whose own
 *  row changes height as one types in it and which the rows' moves did not guard before (a reply draft's Send and
 *  Cancel). */
export function takePress(button: HTMLElement, click: { detail?: number }, uncoveredOnly = false): Pressed {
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
  const moved = Math.max(bared.get(button) ?? -Infinity,
    !list ? -Infinity : uncoveredOnly ? uncovered.get(list) ?? -Infinity : movedFor(list, button));
  if (moved >= p.at || p.at - moved < SETTLE_MS) return MOVED;
  return identity;
}

/** For tests: forgets the presses and the lists. */
export function resetPresses(): void {
  pointer = null;
  key = null;
  first = null;
  aim = null;
  lists.clear();
  uncovered.clear();
  over.clear();
  aimed.clear();
  aimedWait.clear();
  scrollers.clear();
  spared.clear();
}
