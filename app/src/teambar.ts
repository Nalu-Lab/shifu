/** Glass walls (#364): over the conversation area, a bar with one chip per conversation of the task on screen that
 *  has no tab, the lead first. A conversation with a tab is switched to by its tab alone (#386): the bar does not
 *  list it a second time. A chip shows the conversation's state; hovering it, or focusing it with the keyboard, shows
 *  the last lines it printed, read-only, so a look at another conversation needs no tab of its own; hovering a tab
 *  behind does the same. "Only the lead" closes the task's other tabs; their conversations keep running, one click
 *  away in the bar. */
import { agentPeek } from "./api";
import { type AgentView, type ViewKey, agentLabel, displayKey, needsYou, statusLine, waitingFor } from "./format";
import { tr } from "./i18n";
import { setText } from "./settext";
import { type Task, isTeam, leadFirst, taskLead } from "./tasks";

export interface TeamChip {
  name: string;
  label: string;
  key: ViewKey;
  lead: boolean;
  needsYou: boolean;
  /** Its tab is the shown one of a group. */
  onScreen: boolean;
  /** It has an open tab, shown or behind: the tab is where it is switched to, so the bar shows no chip for it. */
  tab: boolean;
  /** Its state and for how long, as the sidebar's tooltip says it. */
  line: string;
  /** What it waits on the person for (the question, the command to approve), when it does. */
  waiting: string;
}

/** The task's conversations as the sidebar lists them, the lead first; the bar shows a chip for those without a
 *  `tab`. Null for a task of one conversation (it is its own door; there is nothing to see through). */
export function teamChips(task: Task, agents: readonly AgentView[], order: readonly string[] | undefined,
  onScreen: readonly string[], nowSecs: number, tabs: readonly string[] = []): TeamChip[] | null {
  const all = leadFirst(task, agents, order);
  // A Simple task has no team to show (`isTeam`).
  if (all.length < 2 || !isTeam(task)) return null;
  const lead = taskLead(task, agents, order);
  return all.map((agent) => ({
    name: agent.name,
    label: agentLabel(agent),
    key: displayKey(agent, nowSecs),
    lead: agent === lead,
    needsYou: needsYou(agent),
    onScreen: onScreen.includes(agent.name),
    tab: tabs.includes(agent.name),
    line: statusLine(agent, nowSecs),
    waiting: needsYou(agent) ? waitingFor(agent) : "",
  }));
}

/** How many lines a peek shows, and how often it reads them again while it is open and the window shown. */
export const PEEK_LINES = 24;
export const PEEK_REFRESH_MS = 1500;
/** A pointer resting this long on a chip opens its peek; leaving chip and peek for this long closes it. */
const HOVER_OPEN_MS = 350;
const HOVER_CLOSE_MS = 250;
/** About how tall a peek grows (its screen's 320px, its head and Open): it opens above its anchor when below has less
 *  room than this and above has more (a tab low in a split, #386). */
const PEEK_TALL_PX = 400;

export interface TeamHooks {
  /** The task on screen, with what the bar needs of it; null while none is (switching, or 进度 covers it). */
  current(): { task: Task; agents: readonly AgentView[]; order?: readonly string[] } | null;
  /** Conversations whose tab is the shown one of a group. */
  onScreen(): string[];
  /** Conversations with an open tab, shown or behind. */
  openTabs(): string[];
  /** Bring this conversation's tab to the front, opening it if needed. */
  open(name: string): void;
  /** Close the tabs of `others`, and bring `lead`'s to the front. */
  onlyLead(lead: string, others: string[]): void;
  /** The conversation's latest record, for a peek with no pane to read. */
  find(name: string): AgentView | undefined;
  /** The "Reports back" switch (#366): `quiet` stops the task's conversations reporting back by themselves. */
  setQuietReports(taskId: string, quiet: boolean): void;
  /** Open this conversation to answer what it waits for (#369: the drawer, which closes once it is answered). */
  answer(name: string): void;
  /** The conversation in the drawer, if any: what it waits for is in front of the person already. */
  drawerShowing(): string | null;
  /** Conversations in Waiting for you, in its order: the Answer line starts with the one the task's row names. */
  waiting(): string[];
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

interface ChipView {
  button: HTMLButtonElement;
  dot: HTMLSpanElement;
  label: HTMLSpanElement;
  lead: HTMLSpanElement;
}

export class TeamBar {
  readonly element = el("div", "team-bar");
  private readonly list = el("div", "team-chips");
  /** The bar's own two buttons, at its right end; the Computer Use button sits left of them (watchspot.ts). */
  readonly end = el("div", "team-end");
  private readonly onlyLeadButton = el("button", "team-only-lead", tr("只留组长", "Only the lead"));
  private readonly reportsButton = el("button", "team-reports");
  /** One window per task (#369): what another conversation waits on the person for, in the lead's window. */
  readonly asks = el("div", "team-asks");
  private readonly askText = el("span", "team-ask-text");
  private readonly askButton = el("button", "team-ask-answer", tr("去回答", "Answer"));
  private asking: string | null = null;
  private taskId: string | null = null;
  private readonly chips = new Map<string, ChipView>();
  /** The task's conversations, with a tab or not; a chip shows for those without. */
  private shown: TeamChip[] = [];
  /** The open peek; `reading` while a read of it is under way (one at a time, so a slow one is never overtaken). */
  private peek: { name: string; anchor: HTMLElement; box: HTMLElement; screen: HTMLPreElement; head: HTMLElement; timer: number; reading: boolean } | null = null;
  private openTimer: number | undefined;
  private closeTimer: number | undefined;

  constructor(private readonly hooks: TeamHooks, private readonly now = () => Math.floor(Date.now() / 1000)) {
    this.element.setAttribute("role", "toolbar");
    // The bar is the window's top edge now: its empty space moves the window, as the tab strip's did.
    this.element.dataset.tauriDragRegion = "";
    this.list.dataset.tauriDragRegion = "";
    this.end.dataset.tauriDragRegion = "";
    this.element.setAttribute("aria-label", tr("这个任务里的对话", "Conversations in this task"));
    this.element.hidden = true;
    this.onlyLeadButton.type = "button";
    this.onlyLeadButton.title = tr("收起这个任务里组长以外的标签页；那些对话照常运行，点上面的名字就能再打开",
      "Close this task's tabs other than the lead's; those conversations keep running, and their names here open them again");
    this.onlyLeadButton.addEventListener("click", () => {
      const lead = this.shown.find((chip) => chip.lead);
      if (!lead) return;
      const others = this.hooks.openTabs().filter((name) => name !== lead.name && this.shown.some((chip) => chip.name === name));
      this.closePeek();
      this.hooks.onlyLead(lead.name, others);
    });
    this.reportsButton.type = "button";
    this.reportsButton.addEventListener("click", () => {
      if (!this.taskId) return;
      const quiet = this.reportsButton.getAttribute("aria-pressed") === "true";
      this.hooks.setQuietReports(this.taskId, quiet);
    });
    this.end.append(this.reportsButton, this.onlyLeadButton);
    this.element.append(this.list, this.end);
    this.asks.hidden = true;
    this.asks.setAttribute("role", "status");
    this.askButton.type = "button";
    this.askButton.addEventListener("click", () => {
      if (this.asking) this.hooks.answer(this.asking);
    });
    this.asks.append(el("span", "dot s-needs_approval"), this.askText, this.askButton);
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && this.peek) this.closePeek();
    });
  }

  /** Brings the bar up to date with the task on screen; cheap enough to call on every change. */
  render(): void {
    const current = this.hooks.current();
    const chips = current
      ? teamChips(current.task, current.agents, current.order, this.hooks.onScreen(), this.now(), this.hooks.openTabs())
      : null;
    this.element.hidden = !chips;
    this.shown = chips ?? [];
    this.taskId = current?.task.id ?? null;
    // Off for a task made since #393 (stored `quiet_reports: true`) until the person turns it on here; on for an older
    // task, which stores no switch. When on, work handed over with shifu tell comes back by itself (#366).
    const reports = !current?.task.quiet_reports;
    setText(this.reportsButton, reports ? tr("自动汇报：开", "Reports back: on") : tr("自动汇报：关", "Reports back: off"));
    this.reportsButton.setAttribute("aria-pressed", String(reports));
    this.reportsButton.title = reports
      ? tr("一个对话做完别的对话用 shifu tell 交给它的事，会把最后一段话自动发回去。点一下关掉",
        "When a conversation finishes work another one handed it with shifu tell, its closing message goes back by itself. Click to turn off")
      : tr("对话做完交给它的事不会自动汇报，要它们自己用 shifu tell 说。点一下打开",
        "Conversations do not report back by themselves; they have to say so with shifu tell. Click to turn on");
    // One place per conversation (#386): one with a tab is switched to there, so only the others have a chip.
    const listed = this.shown.filter((chip) => !chip.tab);
    for (const [name, view] of this.chips) {
      if (!listed.some((chip) => chip.name === name)) {
        view.button.remove();
        this.chips.delete(name);
        if (this.peek?.anchor === view.button) this.closePeek();
      }
    }
    // Its conversation left the task, the tab it was peeked from came to the front, or what it hangs from is gone (a
    // tab closed from the keyboard).
    const peeked = this.shown.find((chip) => chip.name === this.peek?.name);
    if (this.peek && (!peeked || (peeked.tab && peeked.onScreen) || !this.peek.anchor.isConnected)) this.closePeek();
    listed.forEach((chip, index) => {
      const view = this.chips.get(chip.name) ?? this.makeChip(chip.name);
      // Moved only when out of place: moving the node under the pointer would end its hover.
      if (this.list.children[index] !== view.button) this.list.insertBefore(view.button, this.list.children[index] ?? null);
      view.dot.className = `dot s-${chip.key}`;
      setText(view.label, chip.label);
      view.lead.hidden = !chip.lead;
      view.button.classList.toggle("needs-you", chip.needsYou);
      view.button.classList.toggle("on-screen", chip.onScreen);
      view.button.setAttribute("aria-pressed", String(chip.onScreen));
      view.button.title = `${chip.label}${chip.lead ? tr("（组长）", " (lead)") : ""}\n${chip.line}`;
      view.button.setAttribute("aria-label", `${chip.label}${chip.lead ? tr("，组长", ", lead") : ""}, ${chip.line}`);
    });
    const lead = this.shown.find((chip) => chip.lead);
    const others = lead ? this.hooks.openTabs().filter((name) => name !== lead.name && this.shown.some((chip) => chip.name === name)) : [];
    this.onlyLeadButton.disabled = others.length === 0;
    // Another conversation waits on the person, and its screen is not in front of them: say so here.
    const drawer = this.hooks.drawerShowing();
    const order = this.hooks.waiting();
    const place = (chip: TeamChip) => (order.includes(chip.name) ? order.indexOf(chip.name) : order.length);
    const waiting = this.shown.filter((chip) => chip.needsYou && !chip.lead && !chip.onScreen && chip.name !== drawer).sort((a, b) => place(a) - place(b));
    const first = waiting[0];
    this.asks.hidden = !first;
    this.asking = first?.name ?? null;
    if (first) {
      (this.asks.firstChild as HTMLElement).className = `dot s-${first.key}`;
      const more = waiting.length > 1 ? tr(`（还有 ${waiting.length - 1} 个）`, ` (+${waiting.length - 1} more)`) : "";
      // What it waits for when that is known, else its state ("Needs your approval 3m").
      setText(this.askText, `${first.label}${tr("：", ": ")}${first.waiting || first.line}${more}`);
      this.askText.title = this.askText.textContent ?? "";
    }
    if (this.peek) this.paintHead(this.peek.name);
  }

  private makeChip(name: string): ChipView {
    const button = el("button", "team-chip");
    button.type = "button";
    button.dataset.agent = name;
    const view: ChipView = { button, dot: el("span", "dot"), label: el("span", "team-chip-name"), lead: el("span", "row-lead", tr("组长", "Lead")) };
    button.append(view.dot, view.label, view.lead);
    button.addEventListener("click", () => {
      this.closePeek();
      this.hooks.open(name);
    });
    button.addEventListener("mouseenter", () => {
      window.clearTimeout(this.closeTimer);
      window.clearTimeout(this.openTimer);
      if (this.peek?.name === name) return;
      this.openTimer = window.setTimeout(() => this.openPeek(name, button), this.peek ? 0 : HOVER_OPEN_MS);
    });
    button.addEventListener("mouseleave", () => {
      window.clearTimeout(this.openTimer);
      this.scheduleClose();
    });
    button.addEventListener("focus", () => {
      if (button.matches(":focus-visible")) this.openPeek(name, button);
    });
    button.addEventListener("blur", (e) => {
      if (!(e.relatedTarget instanceof Node && this.peek?.box.contains(e.relatedTarget))) this.scheduleClose();
    });
    this.chips.set(name, view);
    return view;
  }

  private scheduleClose(): void {
    window.clearTimeout(this.closeTimer);
    this.closeTimer = window.setTimeout(() => this.closePeek(), HOVER_CLOSE_MS);
  }

  /** A tab behind another in its group (#386): hovering it shows its conversation's last lines, as a chip does, since
   *  the bar no longer lists a conversation that has a tab. The tab in front shows its own screen, so it has none. */
  watchTabs(root: HTMLElement): void {
    const tabOf = (target: EventTarget | null) => (target instanceof Element ? target.closest<HTMLElement>(".dv-tab") : null);
    const nameOf = (tab: HTMLElement) => tab.querySelector<HTMLElement>(".agent-tab")?.dataset.agent ?? null;
    root.addEventListener("pointerover", (e) => {
      const tab = tabOf(e.target);
      // Moving within the tab it is already on.
      if (!tab || (e.relatedTarget instanceof Node && tab.contains(e.relatedTarget))) return;
      const name = nameOf(tab);
      if (!name || !this.behind(name)) return;
      window.clearTimeout(this.closeTimer);
      window.clearTimeout(this.openTimer);
      if (this.peek?.anchor === tab) return;
      // Asked again when the delay is up: a shortcut may have brought the tab forward meanwhile.
      this.openTimer = window.setTimeout(() => {
        if (this.behind(name)) this.openPeek(name, tab);
      }, this.peek ? 0 : HOVER_OPEN_MS);
    });
    root.addEventListener("pointerout", (e) => {
      const tab = tabOf(e.target);
      if (!tab || (e.relatedTarget instanceof Node && tab.contains(e.relatedTarget))) return;
      window.clearTimeout(this.openTimer);
      // Off its own tab, or off another one on the way to it (whose peek will not open now): the open one goes.
      if (this.peek) this.scheduleClose();
    });
    // The keyboard on a tab header behind does what the pointer resting on it does, as on a chip.
    root.addEventListener("focusin", (e) => {
      const tab = e.target instanceof HTMLElement && e.target.matches(".dv-tab") ? e.target : null;
      const name = tab && nameOf(tab);
      if (!tab || !name || !tab.matches(":focus-visible") || !this.behind(name)) return;
      // Back on the tab whose peek is open: it stays.
      window.clearTimeout(this.closeTimer);
      if (this.peek?.anchor !== tab) this.openPeek(name, tab);
    });
    root.addEventListener("focusout", (e) => {
      if (!this.peek || e.target !== this.peek.anchor) return;
      if (!(e.relatedTarget instanceof Node && this.peek.box.contains(e.relatedTarget))) this.scheduleClose();
    });
    // Choosing or dragging a tab: what it shows is about to be in front, or moved.
    root.addEventListener("pointerdown", () => this.closePeek(), true);
  }

  /** Whether `name` has a tab that is behind another, while the bar is up (no bar, no peeks from tabs either: hiding
   *  the bar hides all of it). */
  private behind(name: string): boolean {
    return !this.element.hidden && this.shown.some((chip) => chip.name === name && chip.tab && !chip.onScreen);
  }

  /** Shows the conversation's last lines under `anchor` (its chip, or its tab), read again every `PEEK_REFRESH_MS`
   *  while the window is shown. */
  private openPeek(name: string, anchor: HTMLElement): void {
    const chip = this.shown.find((c) => c.name === name);
    if (!chip || !anchor.isConnected) return;
    this.closePeek();
    const box = el("div", "popup team-peek");
    box.setAttribute("role", "dialog");
    const head = el("div", "team-peek-head");
    const screen = el("pre", "team-peek-screen", tr("读取中…", "Loading…"));
    const open = el("button", "team-peek-open", tr("打开", "Open"));
    open.type = "button";
    open.addEventListener("click", () => {
      this.closePeek();
      this.hooks.open(name);
    });
    box.append(head, screen, open);
    box.addEventListener("mouseenter", () => window.clearTimeout(this.closeTimer));
    box.addEventListener("mouseleave", () => this.scheduleClose());
    box.addEventListener("focusout", (e) => {
      if (!(e.relatedTarget instanceof Node && (box.contains(e.relatedTarget) || e.relatedTarget === anchor))) this.scheduleClose();
    });
    document.body.append(box);
    const at = anchor.getBoundingClientRect();
    const width = Math.min(560, window.innerWidth - 8);
    box.style.width = `${width}px`;
    box.style.left = `${Math.max(4, Math.min(at.left, window.innerWidth - width - 4))}px`;
    // Below its anchor, or above when that has more room and below too little; never taller than the room it has.
    const below = window.innerHeight - at.bottom - 8;
    const above = at.top - 8;
    const up = below < PEEK_TALL_PX && above > below;
    box.style.maxHeight = `${Math.max(120, up ? above : below)}px`;
    if (up) box.style.bottom = `${window.innerHeight - at.top + 4}px`;
    else box.style.top = `${at.bottom + 4}px`;
    const timer = window.setInterval(() => {
      if (!document.hidden) void this.read();
    }, PEEK_REFRESH_MS);
    this.peek = { name, anchor, box, screen, head, timer, reading: false };
    box.setAttribute("aria-label", tr(`「${chip.label}」最近的输出`, `What ${chip.label} showed lately`));
    this.paintHead(name);
    void this.read();
  }

  private paintHead(name: string): void {
    const peek = this.peek;
    const chip = this.shown.find((c) => c.name === name);
    if (!peek || !chip) return;
    peek.head.replaceChildren(el("span", `dot s-${chip.key}`), el("span", "team-peek-name", chip.label), el("span", "team-peek-state", chip.line));
  }

  private async read(): Promise<void> {
    const peek = this.peek;
    if (!peek || peek.reading) return;
    peek.reading = true;
    let text: string | null;
    try {
      text = await agentPeek(peek.name, PEEK_LINES);
    } catch (err) {
      text = null;
      console.warn("peek", err);
    } finally {
      peek.reading = false;
    }
    // Closed, or moved to another chip, meanwhile: a new peek is a new object.
    if (this.peek !== peek) return;
    const fallback = this.hooks.find(peek.name)?.last_message;
    peek.screen.textContent = text?.trim() ? text : fallback?.trim() ? fallback : tr("（还没有可看的输出）", "(nothing to show yet)");
    peek.screen.scrollTop = peek.screen.scrollHeight;
  }

  closePeek(): void {
    window.clearTimeout(this.closeTimer);
    window.clearTimeout(this.openTimer);
    if (!this.peek) return;
    window.clearInterval(this.peek.timer);
    this.peek.box.remove();
    this.peek = null;
  }

  /** The conversation whose peek is open, for tests and for closing it when its task leaves the screen. */
  get peeking(): string | null {
    return this.peek?.name ?? null;
  }
}
