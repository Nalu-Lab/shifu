/** Where the Computer Use button sits (#406): in the window's top-right corner, on every screen of the task area.
 *
 *  It is one element that stays in the page. It hangs from a point that takes no room (`.watch-spot`, between the
 *  rows over the tabs and the tabs), and style.css lays it over whatever row is on top, by `data-place`:
 *  - `bar`: the team bar of a task with several conversations, left of the bar's own two buttons;
 *  - `strip`: without a bar, the tab strip of the group in the corner, left of its Split and +;
 *  - `empty`: no tab is open, so the corner itself;
 *  - `page`: the Progress page covers them all, so the corner over the page.
 *
 *  A row's own buttons keep the right end, so they never move when this one has something to say: it grows to the
 *  left, and the row keeps that much free before them (`--watch-width`). Its words give way before the row's tabs. */
type Place = "bar" | "strip" | "empty" | "page";

/** The button with all its words. */
const WIDEST = 300;
/** Any narrower, its words say nothing: it is only the orb then (`tight`), as wide as the idle icon. */
const WORDS = 96;
/** What the words leave alone, in pixels: the tabs of the strip, two of them where there are more, and room for one
 *  at least; a look at the bar's chips, which scroll; on the page, its title. */
const TABS = { least: 140, most: 320 };
const BAR_CHIPS = 40;
const TITLE = 140;

export class WatchSpot {
  readonly element = document.createElement("div");
  /** The tab group in the top-right corner, when there is one. */
  private corner: HTMLElement | null = null;
  private covered = false;
  private readonly sizes = new ResizeObserver(() => this.fit());

  /** `dock` is the task area, `bar` its team bar and `barEnd` the bar's own buttons. */
  constructor(private readonly button: HTMLElement, private readonly dock: HTMLElement, private readonly bar: HTMLElement,
    private readonly barEnd: HTMLElement) {
    this.element.className = "watch-spot";
    this.element.append(button);
    // Pressed on words that turn back into the icon meanwhile, it stays as wide until the press is over: else the
    // release lands beside it, and the click is lost.
    button.addEventListener("pointerdown", () => { button.style.minWidth = `${button.offsetWidth}px`; });
    for (const over of ["pointerup", "pointercancel"]) {
      window.addEventListener(over, () => {
        if (button.style.minWidth) window.setTimeout(() => { button.style.minWidth = ""; this.fit(); });
      }, true);
    }
    this.sizes.observe(dock);
    // Also tells when the bar comes and goes: its buttons have no size without it.
    this.sizes.observe(barEnd);
  }

  /** Finds the tab group in the corner of `area` again; for every change of the tabs' layout. */
  mark(area: HTMLElement): void {
    const at = area.getBoundingClientRect();
    const corner = Array.from(area.querySelectorAll<HTMLElement>(".dv-groupview")).find((group) => {
      const box = group.getBoundingClientRect();
      return box.width > 0 && Math.abs(box.top - at.top) < 2 && Math.abs(box.right - at.right) < 2 && !group.closest(".dv-resize-container");
    }) ?? null;
    if (corner !== this.corner) {
      this.corner?.classList.remove("watch-corner");
      if (this.corner) this.sizes.unobserve(this.corner);
      corner?.classList.add("watch-corner");
      if (corner) this.sizes.observe(corner);
      this.corner = corner;
    }
    this.fit();
  }

  /** The Progress page covers the task area, or no longer does. */
  cover(covered: boolean): void {
    this.covered = covered;
    this.fit();
  }

  /** Puts the button in the row on top, as wide as that row allows, and has the row leave it that much. To be called
   *  when it says something else; changes of size it sees itself. */
  fit(): void {
    const strip = this.corner?.isConnected ? this.corner : null;
    const place: Place = this.covered ? "page" : !this.bar.hidden ? "bar" : strip ? "strip" : "empty";
    // How wide the row is, what its own buttons take at the end, and what is left for the words, gaps taken off.
    let end = 0;
    let room = this.dock.clientWidth - TITLE - 16;
    if (place === "bar") {
      end = this.barEnd.offsetWidth;
      room = this.dock.clientWidth - end - BAR_CHIPS - 32;
    } else if (place === "strip" && strip) {
      end = strip.querySelector<HTMLElement>(".group-actions")?.offsetWidth ?? 0;
      const tabs = strip.querySelector(".dv-tabs-container")?.scrollWidth ?? 0;
      room = strip.clientWidth - end - Math.min(Math.max(tabs, TABS.least), TABS.most);
    }
    this.element.dataset.place = place;
    this.element.style.setProperty("--row-end", `${end}px`);
    this.button.classList.toggle("tight", room < WORDS);
    this.button.style.maxWidth = room < WORDS ? "" : `${Math.min(room, WIDEST)}px`;
    this.dock.style.setProperty("--watch-width", `${this.button.offsetWidth}px`);
  }
}
