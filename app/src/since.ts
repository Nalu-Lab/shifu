/** Since you looked (#373): what a task's record got while the person was away. The window remembers when each task
 *  was last on screen; a task row shows how many record events came after that, and opening the task (or coming back
 *  to the window) shows the newest few in a line under the team bar. */
import type { RecordEvent, Unread } from "./api";
import { tr } from "./i18n";
import { recordHead } from "./record";

/** Each task's last look, in Unix seconds. */
export type Seen = Record<string, number>;

const KEY = "shifu.seenTasks";
/** How many events the line names; the rest are a count and the Record button. */
export const SHOWN = 3;

export function loadSeen(storage: Pick<Storage, "getItem"> = localStorage): Seen {
  try {
    const parsed: unknown = JSON.parse(storage.getItem(KEY) ?? "{}");
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    return Object.fromEntries(Object.entries(parsed).filter(([, at]) => typeof at === "number" && Number.isFinite(at)));
  } catch {
    return {};
  }
}

export function saveSeen(seen: Seen, storage: Pick<Storage, "setItem"> = localStorage): void {
  try {
    storage.setItem(KEY, JSON.stringify(seen));
  } catch {
    // Full or refused storage: the marks last until the window closes.
  }
}

/** Marks to keep: the tasks still listed. Anything else (a deleted task) is dropped. */
export function prune(seen: Seen, ids: readonly string[]): Seen {
  const keep = new Set(ids);
  return Object.fromEntries(Object.entries(seen).filter(([id]) => keep.has(id)));
}

export interface SinceHooks {
  /** The task on screen, when there is one. */
  current(): { id: string; title: string } | null;
  /** Every task's id, in no particular order. */
  tasks(): string[];
  /** Whether the person can see the window: shown and in front. */
  looking(): boolean;
  /** What came into task `id`'s record after `after`: how many, and the first `shown` in the line's order. */
  unread(id: string, after: number, shown: number): Promise<Unread>;
  counts(since: Seen): Promise<Record<string, number>>;
  /** What is new in each task that is not being looked at. */
  setCounts(counts: Map<string, number>): void;
  showRecord(anchor: HTMLElement, id: string, title: string): void;
  report(error: unknown): void;
  now?(): number;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

export class SinceLooked {
  readonly element = el("div", "since-looked");
  private readonly title = el("span", "since-looked-title");
  private readonly list = el("ul", "since-looked-list");
  private readonly recordButton = el("button", "since-looked-record", tr("记录", "Record"));
  private readonly closeButton = el("button", "since-looked-close", "×");
  private readonly storage: Storage;
  private seen: Seen;
  /** What is new in each task, from the last count. */
  private latest = new Map<string, number>();
  /** The task the line is for, and the mark it was counted from. */
  private strip: { id: string; since: number } | null = null;
  /** The task on screen while the window is looked at. Its mark moves only once what came since it was read
   *  (`confirmed`): a look whose read is still under way, or failed, leaves the task's news where it was. */
  private watched: { id: string; confirmed: boolean } | null = null;
  /** A read for the watched task is under way. */
  private pending = false;
  /** Tells a read's answer from a later one's. */
  private asking = 0;
  /** A count is under way: the timer's next one waits for it, so counts never pile up behind a slow inbox (#425). */
  private counting = false;

  constructor(private readonly hooks: SinceHooks, storage?: Storage) {
    this.storage = storage ?? localStorage;
    this.seen = loadSeen(this.storage);
    this.element.hidden = true;
    this.element.setAttribute("role", "status");
    this.recordButton.type = "button";
    this.closeButton.type = "button";
    this.closeButton.title = tr("知道了", "Got it");
    this.closeButton.setAttribute("aria-label", tr("关掉「你不在时」", "Close what changed while you were away"));
    const actions = el("span", "since-looked-actions");
    actions.append(this.recordButton, this.closeButton);
    this.element.append(this.title, this.list, actions);
    this.recordButton.addEventListener("click", () => {
      const current = this.hooks.current();
      if (current && this.strip?.id === current.id) this.hooks.showRecord(this.recordButton, current.id, current.title);
    });
    this.closeButton.addEventListener("click", () => this.dismiss());
  }

  private now(): number {
    return Math.floor(this.hooks.now?.() ?? Date.now() / 1000);
  }

  /** Task `id` is seen up to `at` (now by default); its count goes. */
  private mark(id: string, at = this.now()): void {
    this.seen[id] = Math.max(this.seen[id] ?? 0, at);
    saveSeen(this.seen, this.storage);
    this.latest.delete(id);
    this.hooks.setCounts(this.others());
  }

  /** The watched task is no longer looked at: seen up to now if what came for it was read. */
  private leave(): void {
    const left = this.watched;
    this.watched = null;
    this.pending = false;
    this.asking++;
    if (left?.confirmed) this.mark(left.id);
  }

  /** The task on screen while the window is looked at: shows what came since its last look, and counts as seen once
   *  that is read. Call it after a task switch and when the window comes back to the front. */
  look(): void {
    const current = this.hooks.current();
    const id = current?.id ?? null;
    if (this.strip && this.strip.id !== id) this.hide();
    if (this.watched && this.watched.id !== id) this.leave();
    if (!current || !this.hooks.looking()) {
      this.leave();
      return;
    }
    // A read for it is under way: it shows what came, from the same mark.
    if (this.watched?.id === current.id && this.pending) return;
    const since = this.strip?.id === current.id ? this.strip.since : this.seen[current.id];
    const watched = { id: current.id, confirmed: false };
    this.watched = watched;
    this.latest.delete(current.id);
    this.hooks.setCounts(this.others());
    // Never looked at before: its history is not news.
    if (since === undefined) {
      watched.confirmed = true;
      this.mark(current.id);
      return;
    }
    const at = this.now();
    const asked = ++this.asking;
    this.pending = true;
    this.hooks.unread(current.id, since, SHOWN).then((unread) => {
      if (asked !== this.asking) return;
      this.pending = false;
      watched.confirmed = true;
      this.mark(current.id, at);
      if (unread.total) this.show(current.id, since, unread);
    }, (error) => {
      // Not read: the task keeps its news, and the next look asks again.
      if (asked === this.asking) this.pending = false;
      this.hooks.report(error);
    });
  }

  /** The window went to the back or was hidden: what is on screen counts as seen up to now, if it was read. */
  away(): void {
    this.leave();
  }

  /** The person closed the line: the task is seen. */
  dismiss(): void {
    const id = this.strip?.id;
    this.hide();
    if (!id) return;
    // A read still under way would bring the line back.
    this.asking++;
    this.pending = false;
    if (this.watched?.id === id) this.watched.confirmed = true;
    this.mark(id);
  }

  /** Counts for the tasks not on screen. Tasks never looked at start now, so old history is not flagged. Call it on
   *  a timer while the window is shown. While the last count is still under way it only moves the marks: that
   *  count's answer is still taken (less any task whose mark moved meanwhile), and the timer's next call counts again. */
  async refresh(): Promise<void> {
    const ids = this.hooks.tasks();
    if (!ids.length) return;
    const now = this.now();
    let seen = prune(this.seen, ids);
    let changed = Object.keys(seen).length !== Object.keys(this.seen).length;
    for (const id of ids) {
      if (seen[id] === undefined) {
        seen = { ...seen, [id]: now };
        changed = true;
      }
    }
    const watched = this.watched;
    if (watched?.confirmed && this.hooks.looking() && this.hooks.current()?.id === watched.id) {
      seen = { ...seen, [watched.id]: Math.max(seen[watched.id] ?? 0, now) };
      changed = true;
    }
    this.seen = seen;
    if (changed) saveSeen(this.seen, this.storage);
    if (this.counting) return;
    const asked = { ...this.seen };
    if (watched) delete asked[watched.id];
    this.counting = true;
    try {
      const counts = await this.hooks.counts(asked);
      // A mark that moved meanwhile (the task was opened or closed) makes its count out of date.
      this.latest = new Map(Object.entries(counts).filter(([id, n]) => n > 0 && this.seen[id] === asked[id]));
      this.hooks.setCounts(this.others());
    } catch (error) {
      this.hooks.report(error);
    } finally {
      this.counting = false;
    }
  }

  /** The counts without the task being looked at. */
  private others(): Map<string, number> {
    const out = new Map(this.latest);
    if (this.watched) out.delete(this.watched.id);
    return out;
  }

  /** The task the line shows, if any. */
  get showing(): string | null {
    return this.strip?.id ?? null;
  }

  private show(id: string, since: number, unread: Unread): void {
    this.strip = { id, since };
    this.title.textContent = tr(`你不在时 · ${unread.total} 条新的`, `Since you looked · ${unread.total} new`);
    this.list.replaceChildren(...unread.events.map((e: RecordEvent) => {
      const item = el("li", `since-looked-item k-${e.kind}`);
      const text = e.commit ? `${e.text} @${e.commit}` : e.text;
      item.append(el("span", "since-looked-who", recordHead(e)), el("span", "since-looked-text", text));
      item.title = `${recordHead(e)}: ${text}`;
      return item;
    }));
    const more = unread.total - unread.events.length;
    this.recordButton.textContent = more > 0 ? tr(`记录（还有 ${more} 条）`, `Record (${more} more)`) : tr("记录", "Record");
    this.element.hidden = false;
  }

  private hide(): void {
    this.strip = null;
    this.element.hidden = true;
    this.list.replaceChildren();
  }
}
