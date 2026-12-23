/** Where the Computer Use button sits (#406): in the window's top-right corner, on every screen of the task area.
 *
 *  It is one element that stays in the page. It hangs from a point that takes no room (`.watch-spot`, between the
 *  rows over the tabs and the tabs), and style.css lays it over whatever row is on top, by `data-place`:
 *  - `bar`: the team bar of a task with several conversations, left of the bar's own two buttons;
 *  - `strip`: without a bar, the tab strip of the group in the corner, left of its Split and +;
 *  - `corner`: no tab is open, or the drawer covers the strip while there is no bar: the corner itself;
 *  - `page`: the Progress page covers them all, so the corner over the page.
 *
 *  A row's own buttons never move when this one has something to say: it grows to the left, and the row keeps that much
 *  free (`--watch-width`). Its words give way before the row's tabs, except when they need the person. */
type Place = "bar" | "strip" | "corner" | "page";

/** The idle icon, and the orb without words (`tight`). */
const ICON = 24;
/** Any narrower, its words say nothing: it is only the orb then. */
const WORDS = 96;
/** What the words leave alone, in pixels: the tabs of the strip, two of them where there are more, and room for one
 *  at least; a look at the bar's chips, which scroll; on the page, its title. */
const TABS = { least: 140, most: 320 };
const BAR_CHIPS = 40;
const TITLE = 140;

/** Writes a style only when it is another one, so the page has nothing to work out again. */
function put(style: CSSStyleDeclaration, name: string, value: string): void {
  if (style.getPropertyValue(name) !== value) style.setProperty(name, value);
}

export class WatchSpot {
  readonly element = document.createElement("div");
  /** The tab strip of the group in the top-right corner, when there is one. */
  private strip: HTMLElement | null = null;
  /** The row that leaves the button room, when one does. */
  private row: HTMLElement | null = null;
  private pageOpen = false;
  private drawerOpen = false;
  /** How wide the button is with all its words, and how wide a press under way holds it. */
  private words = ICON;
  private held = 0;
  private readonly sizes = new ResizeObserver(() => this.fit());

  /** `dock` is the task area, `bar` its team bar and `barEnd` the bar's own buttons. */
  constructor(private readonly button: HTMLElement, private readonly dock: HTMLElement, private readonly bar: HTMLElement,
    private readonly barEnd: HTMLElement) {
    this.element.className = "watch-spot";
    this.element.append(button);
    // Pressed on words that turn back into the icon meanwhile, it stays as wide until the press is over: else the
    // release lands beside it, and the click is lost.
    button.addEventListener("pointerdown", () => {
      this.held = button.offsetWidth;
      button.style.minWidth = `${this.held}px`;
    });
    for (const over of ["pointerup", "pointercancel"]) {
      window.addEventListener(over, () => {
        if (this.held) window.setTimeout(() => { this.held = 0; button.style.minWidth = ""; this.said(); });
      }, true);
    }
    this.sizes.observe(dock);
    // Also tells when the bar comes and goes: its buttons have no size without it.
    this.sizes.observe(barEnd);
  }

  /** Finds the tab strip in the corner of `area` again; for every change of the tabs' layout. */
  mark(area: HTMLElement): void {
    const at = area.getBoundingClientRect();
    const strip = Array.from(area.querySelectorAll<HTMLElement>(".dv-groupview")).find((group) => {
      const box = group.getBoundingClientRect();
      return box.width > 0 && Math.abs(box.top - at.top) < 2 && Math.abs(box.right - at.right) < 2 && !group.closest(".dv-resize-container");
    })?.querySelector<HTMLElement>(".dv-tabs-and-actions-container") ?? null;
    if (strip !== this.strip) {
      this.strip?.classList.remove("watch-corner");
      if (this.strip) this.sizes.unobserve(this.strip);
      strip?.classList.add("watch-corner");
      if (strip) this.sizes.observe(strip);
      this.strip = strip;
    }
    this.fit();
  }

  /** What lies over the tabs now: the Progress page, a conversation's drawer. */
  cover(over: { page?: boolean; drawer?: boolean }): void {
    this.pageOpen = over.page ?? this.pageOpen;
    this.drawerOpen = over.drawer ?? this.drawerOpen;
    this.fit();
  }

  /** It says something else. How wide that is gets measured here, once, so a drag of the window's edge has nothing to
   *  measure. */
  said(): void {
    this.button.classList.remove("tight");
    put(this.button.style, "max-width", "");
    this.words = Math.ceil(this.button.getBoundingClientRect().width);
    this.fit();
  }

  /** Puts the button in the row on top, as wide as that row allows, and has the row leave it that much. Runs on every
   *  step of a drag of the window's edge: it reads first and then writes only what changed. */
  private fit(): void {
    const strip = this.strip?.isConnected && !this.drawerOpen ? this.strip : null;
    const place: Place = this.pageOpen ? "page" : !this.bar.hidden ? "bar" : strip ? "strip" : "corner";
    const state = this.button.dataset.state;
    // Which row leaves it room, what that row's own buttons take at the end, and what is left for the words, gaps
    // taken off.
    let row: HTMLElement | null = null;
    let end = 0;
    let room = this.dock.clientWidth - TITLE - 16;
    if (place === "bar") {
      row = this.bar;
      end = this.barEnd.offsetWidth;
      room = this.dock.clientWidth - end - BAR_CHIPS - 32;
    } else if (place === "strip" && strip) {
      row = strip;
      end = strip.querySelector<HTMLElement>(".group-actions")?.offsetWidth ?? 0;
      // A request stands still until it is seen, and a Stop that failed has to be pressed again: said before a second
      // tab's name.
      const most = state === "asking" || state === "failed" ? TABS.least : TABS.most;
      const tabs = strip.querySelector(".dv-tabs-container")?.scrollWidth ?? 0;
      room = strip.clientWidth - end - Math.min(Math.max(tabs, TABS.least), most);
    } else if (place === "corner" && this.drawerOpen) {
      row = this.dock.querySelector(".agent-drawer-head");
    }
    const tight = state !== "idle" && room < WORDS;
    const small = tight || state === "idle";
    const width = Math.max(this.held, small ? ICON : Math.min(this.words, room));

    if (this.element.dataset.place !== place) this.element.dataset.place = place;
    put(this.element.style, "--row-end", `${end}px`);
    if (this.button.classList.contains("tight") !== tight) this.button.classList.toggle("tight", tight);
    put(this.button.style, "max-width", small || this.words <= room ? "" : `${room}px`);
    if (row !== this.row) this.row?.style.removeProperty("--watch-width");
    this.row = row;
    if (row) put(row.style, "--watch-width", `${width}px`);
  }
}
