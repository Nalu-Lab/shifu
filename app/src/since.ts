/** Since you looked (#373): what a task's record got while the person was away. The window remembers when each task
 *  was last on screen; a task row shows how many record events came after that, and opening the task (or coming back
 *  to the window) shows the newest few in a line under the team bar. */
import type { RecordEvent } from "./api";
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

/** Where a piece of work ended comes first: sent back, reported, signed, answered; then questions and the rest. */
const WEIGHT: Record<RecordEvent["kind"], number> = { sent_back: 0, reported: 1, signed: 2, answered: 3, asked: 4, told: 5 };

/** The events after `since`, the ones that close a piece of work first, newest first within each kind. */
export function sinceLooked(events: readonly RecordEvent[], since: number): RecordEvent[] {
  return events.filter((e) => e.at > since).sort((a, b) => WEIGHT[a.kind] - WEIGHT[b.kind] || b.at - a.at);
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
  record(id: string): Promise<RecordEvent[]>;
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
  /** The task last seen on screen while the window was looked at. */
  private watched: string | null = null;
  private asking = 0;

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

  private mark(id: string): void {
    this.seen[id] = Math.max(this.seen[id] ?? 0, this.now());
    saveSeen(this.seen, this.storage);
  }

  /** The task on screen while the window is looked at: shows what came since its last look, and counts as seen. Call
   *  it after a task switch and when the window comes back to the front. */
  look(): void {
    const current = this.hooks.current();
    if (this.strip && this.strip.id !== current?.id) this.hide();
    if (this.watched && this.watched !== current?.id) this.mark(this.watched);
    if (!current || !this.hooks.looking()) {
      this.watched = null;
      return;
    }
    this.watched = current.id;
    const since = this.strip?.id === current.id ? this.strip.since : this.seen[current.id];
    this.mark(current.id);
    this.hooks.setCounts(this.others());
    // Never looked at before: its history is not news.
    if (since === undefined) return;
    const asked = ++this.asking;
    this.hooks.record(current.id).then((events) => {
      if (asked !== this.asking || this.hooks.current()?.id !== current.id) return;
      const fresh = sinceLooked(events, since);
      if (fresh.length) this.show(current.id, since, fresh);
    }, this.hooks.report);
  }

  /** The window went to the back or was hidden: what is on screen counts as seen up to now. */
  away(): void {
    if (this.watched) this.mark(this.watched);
    this.watched = null;
  }

  /** The person closed the line: the task is seen. */
  dismiss(): void {
    const id = this.strip?.id;
    this.hide();
    if (id) this.mark(id);
  }

  /** Counts for the tasks not on screen. Tasks never looked at start now, so old history is not flagged. Call it on
   *  a timer while the window is shown. */
  async refresh(): Promise<void> {
    const ids = this.hooks.tasks();
    if (!ids.length) return;
    const now = this.now();
    let changed = false;
    for (const id of ids) {
      if (this.seen[id] === undefined) {
        this.seen[id] = now;
        changed = true;
      }
    }
    if (this.watched && this.hooks.looking() && this.hooks.current()?.id === this.watched) {
      this.seen[this.watched] = now;
      changed = true;
    }
    const kept = prune(this.seen, ids);
    if (Object.keys(kept).length !== Object.keys(this.seen).length) {
      this.seen = kept;
      changed = true;
    }
    if (changed) saveSeen(this.seen, this.storage);
    const asked = { ...this.seen };
    if (this.watched) delete asked[this.watched];
    try {
      const counts = await this.hooks.counts(asked);
      this.latest = new Map(Object.entries(counts).filter(([, n]) => n > 0));
      this.hooks.setCounts(this.others());
    } catch (error) {
      this.hooks.report(error);
    }
  }

  /** The counts without the task being looked at. */
  private others(): Map<string, number> {
    const out = new Map(this.latest);
    if (this.watched) out.delete(this.watched);
    return out;
  }

  /** The task the line shows, if any. */
  get showing(): string | null {
    return this.strip?.id ?? null;
  }

  private show(id: string, since: number, events: RecordEvent[]): void {
    this.strip = { id, since };
    this.title.textContent = tr(`你不在时 · ${events.length} 条新的`, `Since you looked · ${events.length} new`);
    this.list.replaceChildren(...events.slice(0, SHOWN).map((e) => {
      const item = el("li", `since-looked-item k-${e.kind}`);
      const text = e.commit ? `${e.text} @${e.commit}` : e.text;
      item.append(el("span", "since-looked-who", recordHead(e)), el("span", "since-looked-text", text));
      item.title = `${recordHead(e)}: ${text}`;
      return item;
    }));
    const more = events.length - SHOWN;
    this.recordButton.textContent = more > 0 ? tr(`记录（还有 ${more} 条）`, `Record (${more} more)`) : tr("记录", "Record");
    this.element.hidden = false;
  }

  private hide(): void {
    this.strip = null;
    this.asking++;
    this.element.hidden = true;
    this.list.replaceChildren();
  }
}
