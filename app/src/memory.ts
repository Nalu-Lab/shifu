import { agentCloseIdle, resourcesGet, resourcesHost } from "./api";
import { tr } from "./i18n";
import { type AgentView, agentLabel } from "./format";
import { findAgent, getTasks, reportError } from "./store";
import { whileShown } from "./visibility";
import { isSnoozed } from "./snooze";

/** One live conversation's process tree (the agent plus what it started). */
export interface AgentMem {
  name: string;
  bytes: number;
  processes: number;
  cpu: number;
  /** Can be closed now and resumed into the same conversation later (`app_session::resumable_later`). */
  resumable: boolean;
}

/** Mirrors `Resources` in app/src-tauri/src/resources.rs. */
export interface Resources {
  agents: AgentMem[];
  shifu: { app: number; web: number; tmux: number; cpu: number };
  /** Terminals in Shifu's tmux that no agent owns. */
  strays: { session: string; bytes: number; cpu: number }[];
  host_total: number;
  host_used_percent: number;
  /** 1 normal, 2 warning, 4 critical: the kernel's own judgement. */
  pressure: number;
  swap_used: number;
  swap_total: number;
  /** Pressure just reached warning: send the one notification (`WarnGate` in src/memory.rs). */
  warn: boolean;
}

/** Mirrors `HostNow` in app/src-tauri/src/resources.rs: the Mac's figures and the warning, read without starting a
 *  process. */
export type HostFigures = Pick<Resources, "host_total" | "host_used_percent" | "pressure" | "swap_used" | "swap_total" | "warn">;

const hostOf = (r: Resources): HostFigures => ({
  host_total: r.host_total, host_used_percent: r.host_used_percent, pressure: r.pressure, swap_used: r.swap_used,
  swap_total: r.swap_total, warn: r.warn,
});

const REFRESH_MS = 5000;
/** While the window is hidden: still often enough for the low-memory warning and for sleep. */
const HIDDEN_REFRESH_MS = 60_000;
/** How often Shifu looks for conversations to put to sleep. */
const SLEEP_EVERY_MS = 60_000;
/** While the list is folded, the full scan (a `ps`, a `pgrep` and three `tmux` each time) runs only as often as sleep
 *  looks: what is then shown of it is the line's count and total, and the sidebar's hover. The ticks in between read
 *  the Mac's figures alone, with no process started, so its share, the colour and the low-memory warning keep the
 *  REFRESH_MS pace (#524). */
const FOLDED_SCAN_MS = SLEEP_EVERY_MS;

/** The low-memory notification's key in the notification path; no conversation can have this name, so a click on
 *  it opens this list instead of a conversation. */
export const MEMORY_NOTICE = "@memory";

/** Binary units, as Activity Monitor counts them: 1.5 GB, 480 MB; four-digit MB read as GB. */
export function formatBytes(bytes: number): string {
  const mb = bytes / 1024 ** 2;
  return mb >= 1000 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`;
}

/** `ps` %CPU, where 100 is one core busy; idle shows nothing so the busy ones stand out. */
export function formatCpu(cpu: number): string {
  return cpu < 1 ? "" : `${Math.round(cpu)}%`;
}

export function summary(r: Resources): string {
  const total = r.agents.reduce((s, a) => s + a.bytes, 0);
  const n = r.agents.length;
  return tr(`${n} 个对话 · ${formatBytes(total)}`, `${n} conversation${n === 1 ? "" : "s"} · ${formatBytes(total)}`);
}

/** The latest figures, for the sidebar's hover text. */
let latest: Resources | null = null;

/** "512 MB" for a live conversation, `null` when it is not measured (exited, or before the first refresh). */
export function agentMemory(name: string): string | null {
  const a = latest?.agents.find((x) => x.name === name);
  return a ? formatBytes(a.bytes) : null;
}

/** Shown next to the Mac's share at warning and critical; nothing while memory is normal. */
export function pressureWord(pressure: number): string {
  if (pressure >= 4) return tr("内存告急", "Memory critical");
  if (pressure >= 2) return tr("内存紧张", "Memory tight");
  return "";
}

export function hostHint(r: Resources): string {
  const base = tr(`本机 ${formatBytes(r.host_total)} 内存用了 ${r.host_used_percent}%`, `${r.host_used_percent}% of this Mac's ${formatBytes(r.host_total)} memory in use`);
  const swap = r.swap_total > 0 ? tr(`，交换 ${formatBytes(r.swap_used)} / ${formatBytes(r.swap_total)}`, `, swap ${formatBytes(r.swap_used)} of ${formatBytes(r.swap_total)}`) : "";
  const word = pressureWord(r.pressure);
  return word ? `${word}${tr("：", ": ")}${base}${swap}` : `${base}${swap}`;
}

type Named = (name: string) =>
  | Pick<AgentView, "name" | "label" | "title" | "status" | "status_since" | "exited" | "rev" | "session_id" | "turn_done" | "pending_questions" | "snoozed_until">
  | undefined;

const nameOf = (find: Named, name: string): string => {
  const agent = find(name);
  return agent ? agentLabel(agent) : name;
};

/** The one notification when memory gets tight: the three biggest conversations, and where to look further (a click
 *  opens the process monitor). It promises nothing about closing: not every conversation reopens as it was. */
export function warningNotice(r: Pick<Resources, "agents" | "pressure">, find: Named): { title: string; body: string } {
  const top = r.agents.slice(0, 3).map((a) => `${nameOf(find, a.name)} ${formatBytes(a.bytes)}`).join(tr("、", ", "));
  const title = r.pressure >= 4 ? tr("Mac 内存告急", "Mac memory is critical") : tr("Mac 内存紧张", "Mac memory is getting tight");
  const body = top
    ? tr(`最占内存：${top}。点这条通知打开进程监控，看每个对话占多少。`, `Biggest: ${top}. Click to open Process Monitor and see what each conversation uses.`)
    : tr("点这条通知打开进程监控，看每个对话占多少。", "Click to open Process Monitor and see what each conversation uses.");
  return { title, body };
}

/** Whether `agent` waits on a reply to a turn the new hook saw finish (`turn_done`; a record from before it, or one
 *  with a question tool open, has none) and no Codex question tool of its is open. */
const finished = (agent: ReturnType<Named>): boolean =>
  !!agent && !agent.exited && agent.status === "needs_reply" && agent.turn_done === true && !agent.pending_questions?.length;

/** Conversations that may be closed to free memory: finished (see above), resumable by their saved session id so
 *  reopening picks up exactly that conversation, and not on screen in any pane. Biggest first. */
export function idleToClose(r: Resources, find: Named, visible: ReadonlySet<string>, nowSecs = Date.now() / 1000): AgentMem[] {
  // A snoozed wait ("Not now") is neither offered nor put to sleep: asleep it would show no wait, and the snooze could
  // never bring it back. Once its time has come, it is like the others.
  return r.agents.filter((a) => {
    const agent = find(a.name);
    return a.resumable && !visible.has(a.name) && finished(agent) && !(agent && isSnoozed(agent, nowSecs));
  });
}

/** How long a finished conversation waits before Shifu puts it to sleep (#361), in hours; 0 is never. */
export const SLEEP_CHOICES = [0, 1, 4, 24] as const;
export const SLEEP_DEFAULT = 4;
const SLEEP_KEY = "shifu.sleepAfterHours";

export function loadSleepAfter(store: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): number {
  let text: string | null = null;
  try { text = store?.getItem(SLEEP_KEY) ?? null; } catch { /* storage unavailable: the default */ }
  const saved = Number(text);
  return text !== null && (SLEEP_CHOICES as readonly number[]).includes(saved) ? saved : SLEEP_DEFAULT;
}

export function sleepChoiceLabel(hours: number): string {
  if (hours === 0) return tr("从不", "Never");
  return tr(`${hours} 小时`, `${hours} hour${hours === 1 ? "" : "s"}`);
}

/** The conversations to put to sleep now: those `idleToClose` offers whose finished turn is at least `afterHours`
 *  old, leaving out each one already refused at its present revision (`refused`), and each whose wait is snoozed
 *  ("Not now"): asleep, it would show no wait, and the snooze would never bring it back. Once its time has come, it
 *  sleeps by the same rule as the others. */
export function toSleep(r: Resources, find: Named, visible: ReadonlySet<string>, nowSecs: number, afterHours: number,
  refused: ReadonlyMap<string, number> = new Map()): AgentMem[] {
  if (afterHours <= 0) return [];
  return idleToClose(r, find, visible, nowSecs).filter((a) => {
    const agent = find(a.name);
    // A wait that came back from "Not now" has been waiting since it came back.
    if (!agent) return false;
    // A record with no time of its own (NaN here) is never taken, as before.
    const since = Math.max(agent.status_since, agent.snoozed_until ?? -Infinity);
    return nowSecs - since >= afterHours * 3600 && refused.get(a.name) !== (agent.rev ?? 0);
  });
}

/** A conversation as the user saw it when asked to confirm; mirrors `app_session::Seen` plus what is shown. */
export interface Frozen {
  name: string;
  session_id: string;
  rev: number;
  label: string;
  bytes: number;
}

/** What the backend is told: close this conversation only while its record is still this revision. */
export interface SeenAgent {
  name: string;
  session_id: string;
  rev: number;
  /** Shifu's own sleep, not the person's click: the backend also keeps one whose programs serve on a port. */
  sleep?: boolean;
}

/** The offer as it stands at the first click: from then on the confirmation shows and closes only these. */
export function freeze(candidates: readonly AgentMem[], find: Named): Frozen[] {
  return candidates.flatMap((a) => {
    const agent = find(a.name);
    if (!agent?.session_id) return [];
    return [{ name: a.name, session_id: agent.session_id, rev: agent.rev ?? 0, label: agentLabel(agent), bytes: a.bytes }];
  });
}

/** The frozen conversations still exactly as seen (same conversation and revision, still finished, not on screen)
 *  are kept; the others are skipped and named. */
export function recheck(frozen: readonly Frozen[], find: Named, visible: ReadonlySet<string>): { keep: SeenAgent[]; skipped: string[] } {
  const keep: SeenAgent[] = [];
  const skipped: string[] = [];
  for (const f of frozen) {
    const agent = find(f.name);
    // Snoozing does not change the record's revision: a wait snoozed since it was offered is left open too.
    const same = !!agent && agent.session_id === f.session_id && agent.rev === f.rev && finished(agent) && !visible.has(f.name)
      && !isSnoozed(agent, Date.now() / 1000);
    if (same) keep.push({ name: f.name, session_id: f.session_id, rev: f.rev });
    else skipped.push(f.name);
  }
  return { keep, skipped };
}

/** Closes the frozen conversations one after another. Each is checked right before its turn against what is on
 *  screen then and its latest record, and the backend checks it again at every step; what was left open is named
 *  with why ("changed", or the backend's reason). */
export async function closeEach(
  frozen: readonly Frozen[],
  find: Named,
  visible: () => ReadonlySet<string>,
  close: (seen: SeenAgent) => Promise<void>,
): Promise<{ closed: string[]; left: { name: string; why: string }[] }> {
  const closed: string[] = [];
  const left: { name: string; why: string }[] = [];
  for (const f of frozen) {
    const { keep } = recheck([f], find, visible());
    if (keep.length === 0) {
      left.push({ name: f.name, why: "changed" });
      continue;
    }
    try {
      await close(keep[0]);
      closed.push(f.name);
    } catch (e) {
      left.push({ name: f.name, why: String(e) });
    }
  }
  return { closed, left };
}

/** Passes the conversations on screen to `send` (the backend's set, `app_session::set_on_screen`) each time the
 *  set changes, sorted; a close in flight checks that set before every signal and stops for one on screen. */
export function onScreenReporter(send: (names: string[]) => void): (names: readonly string[]) => void {
  let last: string | null = null;
  return (names) => {
    const sorted = [...new Set(names)].sort();
    const key = JSON.stringify(sorted);
    if (key === last) return;
    last = key;
    send(sorted);
  };
}

/** Every fetch of the figures goes through here, the poll and the one after closing alike, so the one low-memory
 *  warning the backend hands out (`warn`) is always delivered. Fetches may overlap (a slow poll, then the refresh
 *  after a close, or a read of the Mac's figures alone): each part of an answer, the conversations and the Mac's
 *  figures, is shown only when no fetch started after it has shown that part already, so older figures never
 *  replace newer ones. */
export class ResourceFeed {
  latest: Resources | null = null;
  /** Fetches started so far; each takes the next number. */
  private started = 0;
  /** The number of the full fetch whose conversations are shown. */
  private shown = 0;
  /** The number of the fetch, full or not, whose Mac's figures are shown. */
  private hostShown = 0;

  constructor(
    private readonly fetch: () => Promise<Resources>,
    private readonly update: (r: Resources) => void,
    private readonly notify: (title: string, body: string) => void,
    private readonly find: Named,
    private readonly fetchHost: () => Promise<HostFigures>,
  ) {}

  /** The full figures: every conversation's processes, Shifu's own and the Mac's. */
  async refresh(): Promise<void> {
    const mine = ++this.started;
    const r = await this.fetch();
    this.warn(r);
    if (mine < this.shown) return;
    this.shown = mine;
    // A read of the Mac's figures alone that started later has shown newer ones: they stay.
    if (this.latest && mine < this.hostShown) this.latest = { ...r, ...hostOf(this.latest) };
    else {
      this.hostShown = mine;
      this.latest = r;
    }
    this.update(this.latest);
  }

  /** The Mac's figures alone, put over the latest full ones. Before the first full answer there is nothing to put
   *  them on; a warning is delivered all the same. */
  async refreshHost(): Promise<void> {
    const mine = ++this.started;
    const host = await this.fetchHost();
    // The biggest conversations as last measured.
    this.warn({ agents: this.latest?.agents ?? [], ...host });
    if (!this.latest || mine < this.hostShown) return;
    this.hostShown = mine;
    this.latest = { ...this.latest, ...host };
    this.update(this.latest);
  }

  /** The warning is handed out once, to whichever fetch asked: delivered even when the figures came too late. */
  private warn(r: Pick<Resources, "agents" | "pressure" | "warn">): void {
    if (!r.warn) return;
    const n = warningNotice(r, this.find);
    this.notify(n.title, n.body);
  }
}

export interface MemoryActions {
  focusAgent(taskId: string, name: string): void;
  openAgent(name: string): void;
  /** Sends the low-memory notification. */
  notify(title: string, body: string): void;
  /** Conversations on screen in any pane (split panes too), never offered for closing. */
  visibleAgents(): string[];
  /** The saved task is restored on screen; until then nothing is put to sleep (#361). Absent means ready. */
  ready?(): boolean;
}

/** At the window's lower right: how many agents are open and the memory they take; the machine's share on the right,
 *  amber or red when the kernel says memory is tight. A click lists each agent, biggest first, with its CPU; a
 *  click on an agent opens it. Shifu's own share is split like Orca's (app, page, tmux), and terminals no agent
 *  owns are listed in amber so their memory is not hidden . */
export class MemoryBar {
  readonly element = document.createElement("div");
  private readonly line = document.createElement("button");
  private readonly list = document.createElement("div");
  private last: Resources | null = null;
  private unfolded = false;
  /** The offer as frozen at its first click, while the confirmation shows; null otherwise. */
  private confirming: Frozen[] | null = null;
  private closing = false;
  /** What the last close left open, and why. */
  private report = "";
  /** Hours a finished conversation waits before it sleeps (#361); 0 is never. */
  private sleepAfter = loadSleepAfter();
  private lastSleep = 0;
  /** Conversations a sleep was refused for, at the revision refused: tried again only once they change. */
  private readonly refused = new Map<string, number>();
  /** Put to sleep since the window opened, and the memory that freed. */
  private slept = { count: 0, bytes: 0 };
  private readonly feed: ResourceFeed;
  /** When the latest full scan was asked for. */
  private lastScan = 0;

  constructor(private readonly actions: MemoryActions) {
    this.element.className = "membar";
    this.line.className = "membar-line";
    this.list.className = "membar-list";
    this.list.id = "process-monitor";
    this.line.setAttribute("aria-controls", this.list.id);
    this.element.append(this.list, this.line);
    this.element.hidden = true;
    this.line.title = tr("每个对话占的内存（和活动监视器的「内存」一列同一个数），点一下看明细", "Memory per conversation (the same number as Activity Monitor's Memory column). Click for details");
    this.line.addEventListener("click", () => {
      this.unfolded = !this.unfolded;
      // The list names each conversation: measured afresh as it opens.
      if (this.unfolded) void this.scan();
      this.render();
    });
    window.addEventListener("pointerdown", (e) => {
      if (this.unfolded && !this.element.contains(e.target as Node)) {
        this.unfolded = false;
        this.render();
      }
    });
    window.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && this.unfolded) {
        this.unfolded = false;
        this.render();
        this.line.focus();
      }
    });
    this.feed = new ResourceFeed(resourcesGet, (r) => {
      this.last = r;
      latest = r;
      this.render(true);
      void this.sleepIdle(r);
    }, (title, body) => this.actions.notify(title, body), findAgent, resourcesHost);
    void this.scan();
    whileShown(() => this.tick(), REFRESH_MS, HIDDEN_REFRESH_MS);
  }

  /** The full figures, as the list shows them. One that fails is tried again at the next tick. */
  private scan(): Promise<void> {
    this.lastScan = Date.now();
    return this.feed.refresh().catch((e) => {
      this.lastScan = 0;
      reportError(e);
    });
  }

  /** Every REFRESH_MS while the window shows (HIDDEN_REFRESH_MS while it is hidden): the full scan while the list is
   *  unfolded, and while it is folded once every FOLDED_SCAN_MS, the Mac's figures alone in between. A tick comes a
   *  little early or late, so the scan is due at the tick nearest to FOLDED_SCAN_MS after the last one. */
  private tick(): void {
    if (this.unfolded || Date.now() - this.lastScan > FOLDED_SCAN_MS - REFRESH_MS / 2) void this.scan();
    else void this.feed.refreshHost().catch(reportError);
  }

  /** The saved task is on screen after startup: the first look for conversations to sleep runs now (#361). */
  restored(): void {
    if (this.last) void this.sleepIdle(this.last);
  }

  /** Opens the list, as a click on the low-memory notification does. */
  unfold(): void {
    if (!this.unfolded) void this.scan();
    this.unfolded = true;
    this.render();
  }

  private visible(): Set<string> {
    return new Set(this.actions.visibleAgents());
  }

  /** Puts finished conversations that have waited longer than the setting to sleep (#361), at most once a minute and
   *  never while the person is closing some by hand. Each goes through the same checks as a close the person
   *  confirms, plus the backend's look for programs serving on a port; one refused is not tried again until it
   *  changes. Opening it, or a message to it, brings it back. */
  private async sleepIdle(r: Resources): Promise<void> {
    const now = Date.now();
    if (this.closing || this.confirming || this.actions.ready?.() === false || now - this.lastSleep < SLEEP_EVERY_MS) return;
    this.lastSleep = now;
    const due = toSleep(r, findAgent, this.visible(), Math.floor(now / 1000), this.sleepAfter, this.refused);
    if (due.length === 0) return;
    const frozen = freeze(due, findAgent);
    this.closing = true;
    try {
      const { closed, left } = await closeEach(frozen, findAgent, () => this.visible(), (seen) => agentCloseIdle({ ...seen, sleep: true }));
      for (const name of closed) {
        this.slept.count += 1;
        this.slept.bytes += frozen.find((f) => f.name === name)?.bytes ?? 0;
      }
      for (const l of left) {
        const agent = findAgent(l.name);
        if (agent) this.refused.set(l.name, agent.rev ?? 0);
      }
    } catch (e) {
      reportError(e);
    } finally {
      this.closing = false;
      await this.scan();
    }
  }

  /** The sleep setting, and what it has freed since the window opened. */
  private sleepSetting(): HTMLElement {
    const box = document.createElement("label");
    box.className = "membar-sleep";
    const text = document.createElement("span");
    text.textContent = tr("等你回复的对话，闲置多久后睡着", "Sleep conversations waiting on you after");
    box.title = tr(
      "答完一轮、在等你回复、存下了会话编号、没开在屏幕上的对话，等到这个时间就会被关掉以省内存，显示「睡着」。点开它，或别的对话给它发消息，就会接回原来的对话。它启动的程序在监听端口（比如开发服务器）时不会睡。",
      "A conversation that finished a turn, waits on your reply, has a saved session id and is not on screen is closed after this long to save memory, and shows as Asleep. Opening it, or a message from another conversation, brings back the same conversation. One whose programs listen on a port (a dev server, say) stays awake.",
    );
    const select = document.createElement("select");
    select.className = "membar-sleep-after";
    for (const hours of SLEEP_CHOICES) {
      const option = document.createElement("option");
      option.value = String(hours);
      option.textContent = sleepChoiceLabel(hours);
      option.selected = hours === this.sleepAfter;
      select.append(option);
    }
    select.addEventListener("click", (e) => e.stopPropagation());
    select.addEventListener("change", () => {
      this.sleepAfter = Number(select.value);
      try { localStorage.setItem(SLEEP_KEY, select.value); } catch (error) { reportError(error); }
      this.lastSleep = 0;
      if (this.last) void this.sleepIdle(this.last);
    });
    box.append(text, select);
    if (this.slept.count) {
      const done = document.createElement("div");
      done.className = "membar-free-note";
      done.textContent = tr(`这次打开以来睡了 ${this.slept.count} 个，省了约 ${formatBytes(this.slept.bytes)}`, `${this.slept.count} put to sleep since Shifu opened, about ${formatBytes(this.slept.bytes)} freed`);
      const wrap = document.createElement("div");
      wrap.append(box, done);
      return wrap;
    }
    return box;
  }

  /** Closes the frozen conversations one at a time, each checked right before; says which were left open and why. */
  private async closeIdle(frozen: readonly Frozen[]): Promise<void> {
    const label = (name: string) => frozen.find((f) => f.name === name)?.label ?? name;
    this.closing = true;
    this.render();
    try {
      const { left } = await closeEach(frozen, findAgent, () => this.visible(), (seen) => agentCloseIdle(seen));
      const named = left.map((l) => (l.why === "changed" ? tr(`${label(l.name)}（刚有变化）`, `${label(l.name)} (changed meanwhile)`) : tr(`${label(l.name)}（${l.why}）`, `${label(l.name)} (${l.why})`)));
      this.report = named.length ? tr(`没有关：${named.join("、")}`, `Left open: ${named.join(", ")}`) : "";
    } catch (e) {
      reportError(e);
    } finally {
      this.closing = false;
      this.confirming = null;
      await this.scan();
      this.render();
    }
  }

  /** At the end of the list: close the idle conversations, after a second click that names them. The list is frozen
   *  at the first click, so the refresh every few seconds cannot change what the confirmation closes. */
  private offer(r: Resources): HTMLElement[] {
    const box = document.createElement("div");
    box.className = "membar-free";
    if (this.report) {
      const report = document.createElement("div");
      report.className = "membar-free-note";
      report.textContent = this.report;
      box.append(report);
    }
    const button = (text: string, cls: string, act: () => void) => {
      const b = document.createElement("button");
      b.className = cls;
      b.textContent = text;
      b.disabled = this.closing;
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        act();
      });
      return b;
    };
    const frozen = this.confirming;
    if (!frozen) {
      const idle = idleToClose(r, findAgent, this.visible());
      if (idle.length === 0) return this.report ? [box] : [];
      const n = idle.length;
      const total = formatBytes(idle.reduce((s, a) => s + a.bytes, 0));
      const b = button(tr(`关掉 ${n} 个在等回复的对话，约省 ${total}`, `Close ${n} conversation${n === 1 ? "" : "s"} waiting on a reply, about ${total}`), "membar-free-ask", () => {
        // What was offered may be gone by now (replied to, opened on screen): then there is nothing to confirm.
        const next = freeze(idleToClose(r, findAgent, this.visible()), findAgent);
        this.confirming = next.length ? next : null;
        this.report = "";
        this.render();
      });
      b.title = tr("只列出答完一轮在等你回复、并且存下了会话编号的对话：之后点开会按编号接回原来那一个", "Only conversations that finished a turn and wait on your reply, with a saved session id: opening one later reopens exactly that conversation by its id");
      box.append(b);
      return [box];
    }
    const names = document.createElement("div");
    names.className = "membar-free-names";
    names.textContent = frozen.map((f) => `${f.label} ${formatBytes(f.bytes)}`).join(tr("、", ", "));
    const note = document.createElement("div");
    note.className = "membar-free-note";
    note.textContent = tr("这些都存下了会话编号：点开会按编号接回原来那一个对话。Claude 和 Codex 的对话显示「睡着」，别的对话给它发消息也会叫醒它。", "Each has a saved session id: opening one reopens exactly that conversation by its id. Claude and Codex ones show as Asleep, and a message from another conversation wakes them too.");
    const actions = document.createElement("div");
    actions.className = "membar-free-actions";
    const n = frozen.length;
    actions.append(
      button(tr("取消", "Cancel"), "btn", () => {
        this.confirming = null;
        this.render();
      }),
      button(this.closing ? tr("正在关…", "Closing…") : tr(`关掉这 ${n} 个`, `Close ${n}`), "btn primary", () => void this.closeIdle(frozen)),
    );
    box.append(names, note, actions);
    return [box];
  }

  private open(name: string): void {
    this.unfolded = false;
    this.render();
    const task = getTasks().find((t) => t.agents.includes(name));
    if (task) this.actions.focusAgent(task.id, name);
    else this.actions.openAgent(name);
  }

  /** `background`: new figures from the feed, not something the person did. The line always shows them; the list
   *  is left as it is while a confirmation is open, so the buttons being read keep their place and focus. */
  private render(background = false): void {
    const r = this.last;
    if (!r) return;
    this.element.hidden = false;
    const host = document.createElement("span");
    host.className = `membar-host${r.pressure >= 4 ? " critical" : r.pressure >= 2 ? " tight" : ""}`;
    const word = pressureWord(r.pressure);
    host.textContent = word ? `${word} ${r.host_used_percent}%` : tr(`本机 ${r.host_used_percent}%`, `Mac ${r.host_used_percent}%`);
    host.title = hostHint(r);
    const text = document.createElement("span");
    text.className = "membar-text";
    text.textContent = summary(r);
    if (r.strays.length) {
      const stray = document.createElement("span");
      stray.className = "membar-stray-count";
      stray.textContent = tr(` · 无主 ${r.strays.length}`, ` · ${r.strays.length} orphaned`);
      text.append(stray);
    }
    const icon = document.createElement("span");
    icon.innerHTML = '<svg width="15" height="15" viewBox="0 0 15 15" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M1 8h3l2-5 3 9 2-4h3"/></svg>';
    this.line.replaceChildren(icon, text, host);
    this.line.setAttribute("aria-label", tr(`进程监控，${summary(r)}，本机内存 ${r.host_used_percent}%`, `Process Monitor, ${summary(r)}, Mac memory ${r.host_used_percent}%`));
    this.line.setAttribute("aria-expanded", String(this.unfolded));
    this.list.hidden = !this.unfolded;
    if (!this.unfolded) {
      if (!this.closing) this.confirming = null;
      return;
    }
    if (background && this.confirming) return;
    const row = (name: string, bytes: number, cpu: number, hint: string, cls = "") => {
      const e = document.createElement("div");
      e.className = `membar-row ${cls}`.trim();
      const n = document.createElement("span");
      n.className = "membar-name";
      n.textContent = name;
      const c = document.createElement("span");
      c.className = "membar-cpu";
      c.textContent = formatCpu(cpu);
      const b = document.createElement("span");
      b.className = "membar-bytes";
      b.textContent = formatBytes(bytes);
      e.append(n, c, b);
      e.title = hint;
      return e;
    };
    const head = row("", 0, 0, tr("CPU：100% 是一个核满负荷；内存：和活动监视器同一个数", "CPU: 100% is one core fully busy. Memory: the same number as Activity Monitor"), "membar-head");
    head.children[1].textContent = "CPU";
    head.children[2].textContent = tr("内存", "Memory");
    const agents = r.agents.map((a) => {
      const agent = findAgent(a.name);
      const e = row(agent ? agentLabel(agent) : a.name, a.bytes, a.cpu, tr(`${a.name}，${a.processes} 个进程（它自己和它开的工具、子进程）。点一下打开`, `${a.name}, ${a.processes} process${a.processes === 1 ? "" : "es"} (itself plus the tools and subprocesses it started). Click to open`), "membar-agent");
      e.addEventListener("click", () => this.open(a.name));
      e.tabIndex = 0;
      e.setAttribute("role", "button");
      e.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          this.open(a.name);
        }
      });
      return e;
    });
    const strays = r.strays.map((s) =>
      row(tr(`无主终端 ${s.session}`, `Orphaned terminal ${s.session}`), s.bytes, s.cpu, tr("Shifu 的 tmux 里有这个终端，但没有哪个对话认领它。确认没用的话可以在终端里关掉", "This terminal is in Shifu's tmux, but no conversation claims it. If it's unused, you can close it in a terminal"), "membar-stray"),
    );
    const s = r.shifu;
    const shifu = [
      row(tr("Shifu 自己", "Shifu itself"), s.app + s.web + s.tmux, s.cpu, tr("应用、它的网页进程和托管对话的 tmux 加起来", "The app, its web processes and the tmux that hosts conversations, combined")),
      row(tr("程序", "App"), s.app, 0, tr("Shifu 主进程", "Shifu main process"), "membar-sub"),
      row(tr("页面", "Pages"), s.web, 0, tr("WebKit 替 Shifu 跑页面、图形和网络的几个进程", "WebKit processes running Shifu's pages, graphics and networking"), "membar-sub"),
      row("tmux", s.tmux, 0, tr("托管所有对话终端的 tmux 服务", "The tmux server hosting all conversation terminals"), "membar-sub"),
    ];
    this.list.replaceChildren(head, ...agents, ...strays, ...shifu, ...this.offer(r), this.sleepSetting());
  }
}
