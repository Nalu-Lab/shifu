import { createDockview, themeDark } from "dockview";
import type {
  DockviewApi,
  AddPanelOptions,
  DockviewGroupPanel,
  IContentRenderer,
  IHeaderActionsRenderer,
  ITabRenderer,
  IWatermarkRenderer,
  Position,
} from "dockview";
import { AGENT_MIME, layoutLoad, layoutSave } from "./api";
import { AgentTab, FileTab } from "./tab";
import { getClis, onClisChange, splitAgents } from "./models";
import { missingLine } from "./newpopover";
import { setParts } from "./settext";
import { setupNotes } from "./setupcheck";
import { tr } from "./i18n";
import { markFor, vendorIcon } from "./vendoricons";
import { TerminalPanel, keepingKeyboard } from "./terminal";
import { FILE_PREFIX, FilePanel, isFilePanel, setFileOpener } from "./preview";
import { findAgent, getAgentOrder, getAgents, getCurrentId, getCurrentTask, getPendingCliTabs, getTasks, reportError, subscribe } from "./store";
import { isTeam, taskLead } from "./tasks";
import { agentLabel } from "./format";
import { showMenu } from "./menu";
import { type DockPort, TaskDock } from "./taskdock";

type Direction = "left" | "right" | "above" | "below" | "within";

/** Where a panel goes: into `group` as a tab (`within`), or split off one side of it. */
export interface Place {
  group?: DockviewGroupPanel;
  direction?: Direction;
  index?: number;
}

export interface WorkspaceHooks {
  /** The "+" in a group's tab bar: add an agent to the current task, opened in that group. */
  requestAddAgent(anchor: HTMLElement, group: DockviewGroupPanel): void;
  /** Split `group`: its front tab moves to the new side, or, when it is the only tab, a new agent opens there. */
  requestSplit(anchor: HTMLElement, group: DockviewGroupPanel, direction: "below" | "right"): void;
  /** The empty state's buttons. */
  addAgent(kind: string): void;
  requestNewTask(anchor: HTMLElement): void;
  /** 添加项目: the folder dialog, then a task there with the default agent. */
  addProject(): void;
  activeChanged(name: string | null): void;
  /** The user chose this conversation's tab themselves: a click on it, or Enter or Space with the keyboard on
   *  it. Never called for a tab that came to the front another way (a restored layout, a task switch, a launch, a
   *  neighbour closing). */
  tabChosen(name: string): void;
  /** They brought it in front another way: dropped it here from the sidebar, or reopened its tab. */
  wentOnTo(name: string): void;
  selectTask(id: string): Promise<void>;
  endAgent(name: string): void;
  /** A tab's "Make Lead" (#355). */
  makeLead(name: string): void;
  tabClosed(message: string): void;
}

interface ClosedPanel {
  taskId: string;
  groupId: string;
  index: number;
  options: Pick<AddPanelOptions, "id" | "component" | "tabComponent" | "title" | "params" | "renderer">;
  /** Closed together ("Only the lead", #364): one Undo reopens them all. */
  batch?: number;
}

/** How many closed tabs Undo can bring back. */
const HISTORY = 20;

/** A just-opened panel's agent may not be in the list yet; give the list this long to catch up. */
const GRACE_MS = 5000;

/** How to close a tab and leave the group in front as it is: when the tab shown in another split is closed, dockview
 *  otherwise makes that split the active one with the tab it shows next. `skipSetActiveGroup` is its own option, which
 *  its API takes but does not declare. */
const KEEP_FRONT: { removeEmptyGroup: boolean; skipSetActiveGroup: boolean } = { removeEmptyGroup: true, skipSetActiveGroup: true };

const POSITION_TO_DIRECTION: Record<Position, Direction> = {
  center: "within",
  left: "left",
  right: "right",
  top: "above",
  bottom: "below",
};
const DIRECTION_TO_POSITION: Record<Direction, Position> = {
  within: "center",
  left: "left",
  right: "right",
  above: "top",
  below: "bottom",
};

class GroupActions implements IHeaderActionsRenderer {
  readonly element = document.createElement("div");
  constructor(private readonly group: DockviewGroupPanel, private readonly hooks: WorkspaceHooks) {
    this.element.className = "group-actions";
    const add = document.createElement("button");
    add.className = "icon-btn";
    add.title = tr("在当前任务里加 agent", "Add an agent to this task");
    add.setAttribute("aria-label", add.title);
    add.innerHTML = plusIcon;
    add.addEventListener("click", () => this.hooks.requestAddAgent(add, this.group));
    const split = document.createElement("button");
    split.className = "icon-btn";
    split.title = tr("分屏", "Split");
    split.setAttribute("aria-label", split.title);
    split.innerHTML = splitIcon;
    split.addEventListener("click", () => {
      const r = split.getBoundingClientRect();
      showMenu(r.left, r.bottom + 4, [
        { label: tr("上下分屏", "Split Down"), hint: "⇧⌘D", run: () => this.hooks.requestSplit(split, this.group, "below") },
        { label: tr("左右分屏", "Split Right"), hint: "⌘D", run: () => this.hooks.requestSplit(split, this.group, "right") },
      ]);
    });
    this.element.append(split, add);
  }
  init(): void {}
  dispose(): void {}
}

const splitIcon =
  '<svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="2" y="2.5" width="10" height="9" rx="1.5"/><path d="M2 7h10"/></svg>';
const plusIcon =
  '<svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><path d="M7 2.5v9M2.5 7h9"/></svg>';

/** Nothing open: ask for a task if there is none, else for an agent in the current one. */
class EmptyState implements IWatermarkRenderer {
  readonly element = document.createElement("div");
  private readonly unsubscribe: () => void;
  private readonly unsubscribeClis: () => void;
  constructor(private readonly hooks: WorkspaceHooks) {
    this.element.className = "empty";
    this.unsubscribe = subscribe(() => this.paint());
    this.unsubscribeClis = onClisChange(() => this.paint());
    this.paint();
  }
  private paint(): void {
    if (!getCurrentTask()) {
      // No task: one line and 添加项目, which goes straight to the folder dialog (after 跳过 in the guide too).
      const none = getTasks().length === 0;
      const line = document.createElement("div");
      line.className = "empty-label";
      line.textContent = none ? tr("还没有项目", "No projects yet") : tr("选一个任务，或添加项目", "Pick a task, or add a project");
      const buttons = document.createElement("div");
      buttons.className = "empty-buttons";
      buttons.append(this.button(tr("添加项目", "Add Project"), () => this.hooks.addProject()));
      if (!none) {
        const more = this.button(tr("新建任务", "New Task"), (b) => this.hooks.requestNewTask(b));
        more.className = "btn";
        buttons.append(more);
      }
      setParts(this.element, [line, buttons, ...setupNotes(getClis())]);
      return;
    }
    const label = document.createElement("div");
    label.className = "empty-label";
    label.textContent = tr("在这个任务里打开", "Open in this task");
    const buttons = document.createElement("div");
    buttons.className = "empty-buttons";
    buttons.append(
      ...splitAgents(getClis()).installed.map((a) => {
        const b = this.button(a.name, () => this.hooks.addAgent(a.kind));
        b.prepend(vendorIcon(markFor(a.kind), "agent-mark"));
        // Two agents may share a name and a mark: `setParts` tells them apart by this.
        b.dataset.kind = a.kind;
        return b;
      }),
    );
    const line = missingLine(splitAgents(getClis()).missing);
    setParts(this.element, [label, buttons, ...(line ? [line] : [])]);
  }
  private button(text: string, onClick: (b: HTMLButtonElement) => void): HTMLButtonElement {
    const b = document.createElement("button");
    b.className = "btn primary";
    b.textContent = text;
    b.addEventListener("click", () => onClick(b));
    return b;
  }
  init(): void {}
  dispose(): void {
    this.unsubscribe();
    this.unsubscribeClis();
  }
}

/** A conversation beside a preview keeps at least this many pixels across (about 50 columns), or this many down. */
const MIN_BESIDE_WIDTH = 420;
const MIN_BESIDE_HEIGHT = 240;

/** A group `openFile` makes beside a conversation for previews has an id that says so. Dockview saves group ids
 *  with the layout and gives them back when a task is switched to or the app starts, so the layout itself tells
 *  which groups are preview groups, and a preview opened after a switch or a restart still joins one (#488). */
const PREVIEW_GROUP = "preview-";
const isPreviewGroup = (group: { id: string }) => group.id.startsWith(PREVIEW_GROUP);

/** Where a preview opened from the conversation in `group` goes: right while both halves stay wide enough, else
 *  below while both stay tall enough, else nowhere (a tab in its group). */
function splitFor(group: { width: number; height: number }): "right" | "below" | null {
  if (group.width / 2 >= MIN_BESIDE_WIDTH) return "right";
  if (group.height / 2 >= MIN_BESIDE_HEIGHT) return "below";
  return null;
}

export class Workspace {
  readonly api: DockviewApi;
  /** Panels opened moments ago whose agent the list may not contain yet. */
  private readonly pending = new Map<string, number>();
  private readonly taskDock: TaskDock;
  private closed: ClosedPanel[] = [];
  private batches = 0;

  constructor(root: HTMLElement, private readonly hooks: WorkspaceHooks) {
    this.api = createDockview(root, {
      theme: themeDark,
      disableFloatingGroups: true,
      defaultTabComponent: "file",
      dropOverlayModel: ({ location }) => location === "content"
        ? { activationSize: { value: 33, type: "percentage" } }
        : undefined,
      createComponent: (o): IContentRenderer => (o.name === "file" ? new FilePanel() : TerminalPanel.create(o.id)),
      createTabComponent: (o): ITabRenderer => o.name === "agent"
        ? new AgentTab((id) => this.closeTab(id), hooks.endAgent, hooks.makeLead)
        : new FileTab((id) => this.closeTab(id)),
      createRightHeaderActionComponent: (group) => new GroupActions(group, hooks),
      createWatermarkComponent: () => new EmptyState(hooks),
    });
    this.api.onUnhandledDragOver((e) => {
      const ev = e.nativeEvent;
      if (ev instanceof DragEvent && ev.dataTransfer?.types.includes(AGENT_MIME)) e.accept();
    });
    this.api.onDidDrop((e) => {
      const ev = e.nativeEvent;
      const name = ev instanceof DragEvent ? ev.dataTransfer?.getData(AGENT_MIME) : "";
      if (!name) return;
      this.open(name, { group: e.group, direction: POSITION_TO_DIRECTION[e.position], index: e.index });
      hooks.wentOnTo(name);
    });
    this.api.onDidActivePanelChange((e) => hooks.activeChanged(e.panel && !isFilePanel(e.panel.id) ? e.panel.id : null));
    // The sizes before a change, for a preview group's room to go back where it came from (`openFile`).
    this.api.onDidLayoutChange(() => {
      this.sizes = new Map(this.api.groups.map((g) => [g.id, { width: g.width, height: g.height }]));
    });
    this.api.onDidRemoveGroup((group) => this.previewGroupGone(group));
    // Told from the user's own click or key, not from the panel becoming active: that also happens when a layout
    // is restored, a task is switched to, a launch places its tab or the tab in front is closed (#348).
    root.addEventListener("click", (e) => {
      // Its close button (which opens a menu) handles its own click, as dockview's own listener sees too. Only a
      // plain primary click chooses: dockview brings a tab forward on the primary button alone, and a Control-click
      // is the Mac's right click (WebKit may still deliver either as a click).
      if (!e.defaultPrevented && e.button === 0 && !e.ctrlKey) this.chosenTab(e.target, false);
    });
    root.addEventListener("keydown", (e) => {
      if ((e.key === "Enter" || e.key === " ") && !e.isComposing) this.chosenTab(e.target, true);
    });
    setFileOpener((path, line, fromGroup) => this.openFile(path, line, fromGroup as DockviewGroupPanel | undefined));

    const port: DockPort = {
      toJSON: () => JSON.stringify(this.api.toJSON()),
      clear: () => this.api.clear(),
      fromJSON: (json) => this.api.fromJSON(JSON.parse(json)),
      openAgents: (names, behind) => names.filter((n) => findAgent(n)).forEach((n) => this.open(n, undefined, behind)),
      closeAgents: (names, quiet) => {
        if (quiet) keepingKeyboard(() => this.closeKeepingFront(names));
        else names.forEach((n) => this.closePanel(n));
      },
      // dockview delivers layout-change events in a microtask; one macrotask later they are all in.
      settled: () => new Promise((resolve) => setTimeout(resolve, 0)),
    };
    this.taskDock = new TaskDock(
      port,
      { load: layoutLoad, save: layoutSave },
      reportError,
      (name) => getTasks().find((task) => task.agents.includes(name))?.id,
    );
    // The only listener there will ever be: switching tasks does not add one.
    this.api.onDidLayoutChange(() => this.taskDock.changed());
  }

  /** Reports the conversation whose tab a click or key landed on (tab.ts names it on the tab). A key counts on the
   *  tab itself, where dockview takes Enter and Space as choosing it; a click anywhere on the tab but in a field
   *  (its name being edited). */
  private chosenTab(target: EventTarget | null, onTabItself: boolean): void {
    if (!(target instanceof Element)) return;
    const tab = target.closest(".dv-tab");
    if (!tab || (onTabItself ? tab !== target : target.closest("input"))) return;
    const name = tab.querySelector<HTMLElement>(".agent-tab")?.dataset.agent;
    if (name) this.hooks.tabChosen(name);
  }

  /** Show the task's saved layout, minus agents moved out of it and plus agents moved into it since. */
  async show(task: { id: string; agents: readonly string[] }): Promise<void> {
    const present = task.agents.filter((n) => findAgent(n));
    // One window per task (#369): with no saved layout, a task of several opens on its lead alone; the others open
    // in the drawer when the person asks for them.
    const full = getTasks().find((t) => t.id === task.id);
    // A Simple task opens all its conversations as tabs, as before (`isTeam`).
    const lead = full && isTeam(full) ? taskLead(full, getAgents(), getAgentOrder()[task.id]) : undefined;
    // A conversation an agent placed here (`shifu move`, `shifu new --task`) before this task had a saved layout opens
    // as a tab too: the placement asked for one, and it is acknowledged only once this layout is saved.
    const placed = present.filter((n) => getPendingCliTabs()[n] === task.id && n !== lead?.name);
    await this.taskDock.show(task.id, lead && present.length > 1 ? [lead.name, ...placed] : present);
    this.reconcile(true);
    // The task now on screen may already have its lead in front, so no layout event says it changed.
    this.screenChanged?.();
  }

  /** Save the move in affected layouts too, so restarting cannot bring an old copy back. */
  moved(name: string, toId: string, taskIds: readonly string[], behind = false): Promise<boolean> {
    this.closed = this.closed.filter((tab) => tab.options.id !== name);
    return this.taskDock.moveAgent(name, toId, taskIds, behind);
  }

  /** The task whose layout is on screen; null while switching and when none is. */
  get shown(): string | null {
    return this.taskDock.shown;
  }

  /** The tab of a conversation that just started in `taskId`, wherever the user is by now (#317): opened there
   *  while that task is on screen (in front only if `focus` says so when its turn comes), else noted in the task's
   *  saved layout so it is there when the user returns. Resolves true when it was opened now. */
  ensureAgentTab(taskId: string, name: string, options: { focus: () => boolean; place?: Place }): Promise<boolean> {
    return this.taskDock.placeAgent(taskId, name, () => {
      // The group it was asked from may have been closed while the conversation started.
      const group = options.place?.group;
      const place = group && this.api.getGroup(group.id) !== group ? undefined : options.place;
      this.open(name, place, !options.focus());
    });
  }

  /** Empty the dock for a task that is being deleted; its layout is not saved. With `only`: when that task is the
   *  one on screen (resolves true when the dock was emptied). */
  detach(only?: string): Promise<boolean> {
    return this.taskDock.detach(only);
  }

  /** While a task is being deleted nothing is saved for it (`dropLayout`); `keepLayout` when the delete failed. */
  dropLayout(taskId: string): void {
    this.taskDock.drop(taskId);
  }

  keepLayout(taskId: string): void {
    this.taskDock.keep(taskId);
  }

  /** Calls `report` with the conversations on screen after every tab, split, group or focus change. */
  /** Set by `watchOnScreen`: tells the watcher the screen may have changed. */
  private screenChanged: (() => void) | null = null;

  watchOnScreen(report: (names: string[]) => void): void {
    const now = () => report(this.visibleAgents());
    this.screenChanged = now;
    this.api.onDidLayoutChange(now);
    this.api.onDidActivePanelChange(now);
    this.api.onDidActiveGroupChange(now);
    now();
  }

  /** The conversations on screen: the shown tab of every group, so split panes count, not only the focused one. */
  visibleAgents(): string[] {
    return this.api.groups.flatMap((g) => {
      const id = g.activePanel?.id;
      return id && !isFilePanel(id) ? [id] : [];
    });
  }

  /** The open tabs of conversations, those behind another one too, with the panel their terminal is in. */
  panes(): { name: string; element: HTMLElement; shown: boolean }[] {
    return this.api.panels.flatMap((panel) => {
      const { content } = panel.view;
      return content instanceof TerminalPanel ? [{ name: panel.id, element: content.element, shown: panel.group.activePanel === panel }] : [];
    });
  }

  /** The keyboard to the terminal in front, unless a text field has it. */
  focusActive(): void {
    const field = document.activeElement;
    if (field instanceof HTMLInputElement || (field instanceof HTMLTextAreaElement && !field.closest(".term-panel"))) return;
    const content = this.api.activePanel?.view.content;
    if (content instanceof TerminalPanel) content.focus();
  }

  activeAgent(): string | null {
    const id = this.api.activePanel?.id ?? null;
    return id && !isFilePanel(id) ? id : null;
  }

  /** No `place`: focus the agent's panel, or open it in the active group. With `place`: open or move it there.
   *  `behind`: the tab opens without taking the front from the one the user is on, and never takes the keyboard, also
   *  when it is the only tab; one already open stays put. */
  open(name: string, place?: Place, behind = false): void {
    const existing = this.api.getPanel(name);
    const group = place?.group ?? this.api.activeGroup;
    const direction = place?.direction ?? "within";
    if (existing) {
      if (behind) return;
      if (place && group && !this.isOnlyPanelOf(existing.id, group, direction)) {
        existing.api.moveTo({ group, position: DIRECTION_TO_POSITION[direction], index: place.index });
      }
      existing.api.setActive();
      return;
    }
    const opened = Date.now();
    this.pending.set(name, opened);
    setTimeout(() => {
      // A reopen meanwhile has its own grace; leave its time alone.
      if (this.pending.get(name) === opened) this.pending.delete(name);
      this.reconcile();
    }, GRACE_MS);
    const add = () => this.api.addPanel({
      id: name,
      title: name,
      component: "terminal",
      tabComponent: "agent",
      params: { agent: name },
      renderer: "always",
      // An only tab has no other to stay behind.
      inactive: behind && this.api.panels.length > 0,
      ...(group ? { position: { referenceGroup: group, direction, index: place?.index } } : {}),
    });
    if (behind) keepingKeyboard(add);
    else add();
  }

  /** Splitting a group's only panel against its own group would leave nothing to split from. */
  private isOnlyPanelOf(id: string, group: DockviewGroupPanel, direction: Direction): boolean {
    return direction !== "within" && group.panels.length === 1 && group.panels[0].id === id;
  }

  /** Move `group`'s front tab into a new group below or to the right. False when it has nothing to move
   *  (one tab or none): the caller opens a new agent there instead. */
  split(direction: "below" | "right", group: DockviewGroupPanel | undefined = this.api.activeGroup): boolean {
    const panel = group?.activePanel;
    if (!group || !panel || group.panels.length < 2) return false;
    panel.api.moveTo({ group, position: DIRECTION_TO_POSITION[direction] });
    panel.api.setActive();
    return true;
  }

  /** The group's "+" button, where a popover for it should hang. */
  addButtonOf(group: DockviewGroupPanel | undefined): HTMLElement | null {
    return group?.element.querySelector<HTMLElement>(".group-actions .icon-btn:last-child") ?? null;
  }

  closeActive(): void {
    const panel = this.api.activePanel;
    if (panel) this.closeTab(panel.id);
  }

  /** Conversations with an open tab in the task on screen, shown or behind. */
  openAgents(): string[] {
    return this.api.panels.map((panel) => panel.id).filter((id) => !isFilePanel(id));
  }

  /** "Only the lead" (#364): bring `lead`'s tab to the front and close `others`, each into the reopen history, with
   *  one note for all of them. */
  onlyLead(lead: string, others: readonly string[]): void {
    this.open(lead);
    const closed = others.filter((id) => id !== lead && this.closeTab(id, true));
    if (closed.length) {
      const batch = ++this.batches;
      this.closed.slice(-closed.length).forEach((tab) => { tab.batch = batch; });
      this.trimHistory();
      this.hooks.tabClosed(tr(`已收起 ${closed.length} 个对话，它们照常运行`, `Collapsed ${closed.length} conversation${closed.length === 1 ? "" : "s"}; they keep running`));
    }
  }

  /** Keeps the reopen history to the last `HISTORY` closes, dropping whole actions from the oldest end: a batch
   *  goes as one, and the newest action always stays, however many tabs it closed (#364). */
  private trimHistory(): void {
    while (this.closed.length > HISTORY) {
      const oldest = this.closed[0];
      const newest = this.closed[this.closed.length - 1];
      if (oldest.batch !== undefined && oldest.batch === newest.batch) return;
      const n = oldest.batch === undefined ? 1 : this.closed.findIndex((tab) => tab.batch !== oldest.batch);
      this.closed.splice(0, n === -1 ? this.closed.length : n);
    }
  }

  /** Only explicit panel closes enter history; task switches, moves and ending an agent do not. `quiet`: no note
   *  (the caller gives one for several). False when there was no such tab to close. */
  closeTab(id: string, quiet = false): boolean {
    const panel = this.api.getPanel(id);
    const taskId = this.taskDock.shown;
    if (!panel || !taskId) return false;
    const saved = panel.toJSON();
    const closed: ClosedPanel = {
      taskId,
      groupId: panel.group.id,
      index: panel.group.panels.indexOf(panel),
      options: {
        id,
        component: panel.api.component,
        tabComponent: saved.tabComponent,
        title: panel.title,
        params: { ...panel.params },
        renderer: saved.renderer,
      },
    };
    panel.api.close();
    this.closed.push(closed);
    if (!quiet) this.trimHistory();
    if (quiet) return true;
    const agent = findAgent(id);
    this.hooks.tabClosed(agent ? tr(`已收起 ${agentLabel(agent)}`, `Collapsed ${agentLabel(agent)}`) : tr(`已关闭 ${panel.title ?? id}`, `Closed ${panel.title ?? id}`));
    return true;
  }

  /** Restore one tab, or those closed together, without replacing any layout changes made after. */
  async reopenClosed(): Promise<void> {
    const first = await this.reopenOne();
    let last = first;
    while (first?.batch !== undefined && this.closed.at(-1)?.batch === first.batch) {
      const next = await this.reopenOne();
      if (!next) break;
      last = next;
    }
    if (last) this.hooks.wentOnTo(last.options.id);
  }

  /** Reopens the latest closed tab that can be, and says which; null when none could. */
  private async reopenOne(): Promise<ClosedPanel | null> {
    let tab: ClosedPanel | undefined;
    while ((tab = this.closed.pop())) {
      const taskId = tab.taskId;
      if (!getTasks().some((task) => task.id === taskId)) continue;
      const id = tab.options.id;
      if (!isFilePanel(id) && (!findAgent(id) || !getTasks().some((task) => task.agents.includes(id)))) continue;
      await this.hooks.selectTask(tab.taskId);
      // Its task is not the one on screen after all (another was picked meanwhile, or it was deleted): the tab is
      // not added to that other task, and stays ready to reopen (#317).
      if (getCurrentId() !== taskId || this.taskDock.shown !== taskId) {
        this.closed.push(tab);
        return null;
      }
      const existing = this.api.getPanel(id);
      if (existing) {
        existing.api.setActive();
        return tab;
      }
      const group = this.api.getGroup(tab.groupId) ?? this.api.activeGroup;
      this.api.addPanel({
        ...tab.options,
        ...(group ? { position: { referenceGroup: group.id, direction: "within", index: tab.index } } : {}),
      });
      return tab;
    }
    return null;
  }

  /** Conversations the person is ending in this window: the tab dockview shows next takes the front and the keyboard,
   *  as always. */
  readonly endingHere = new Set<string>();

  /** Close panels whose agent is gone from the list. When something else ended one (`shifu end`, #548), the tab in
   *  front and the keyboard stay where they are, whichever split its tab was in. If its tab was the one in front, the
   *  next is shown in its place without the keyboard, unless the person has just chosen this task (`chosen`). */
  reconcile(chosen = false): void {
    for (const { id } of this.api.panels) if (findAgent(id)) this.pending.delete(id);
    const gone = this.api.panels.map(({ id }) => id).filter((id) => !isFilePanel(id) && !findAgent(id) && !this.pending.has(id));
    if (gone.every((id) => this.endingHere.has(id))) gone.forEach((id) => this.closePanel(id));
    else if (chosen) this.closeKeepingFront(gone);
    else keepingKeyboard(() => this.closeKeepingFront(gone));
  }

  /** Close the tabs of these conversations and leave the group in front as it is. */
  private closeKeepingFront(names: readonly string[]): void {
    for (const name of names) {
      const panel = this.api.getPanel(name);
      if (panel) this.api.removePanel(panel, KEEP_FRONT);
    }
  }

  /** Keep the source conversation visible when there is room. Reuse only groups
   *  created for previews, leaving manually placed documents where they are. */
  openFile(path: string, line: number | undefined, fromGroup?: DockviewGroupPanel): void {
    const id = FILE_PREFIX + path;
    const existing = this.api.getPanel(id);
    const reuse = fromGroup ? this.previewGroup() : undefined;
    // Where it goes: an existing preview group, beside or below the conversation, or the conversation's group.
    const split = !reuse && fromGroup ? splitFor(fromGroup) : null;
    if (existing) {
      if (fromGroup && existing.group === fromGroup && fromGroup.panels.some((p) => !isFilePanel(p.id))) {
        if (reuse) existing.api.moveTo({ group: reuse, position: "center" });
        else if (split) this.besideKeepingSizes(fromGroup, split, (made) => existing.api.moveTo({ group: made, position: "center" }));
      }
      existing.api.setActive();
      existing.api.updateParameters({ path, line });
      return;
    }
    const add = (group: DockviewGroupPanel | undefined) => this.api.addPanel({
      id,
      title: path.split("/").pop() ?? path,
      component: "file",
      params: { path, line },
      ...(group ? { position: { referenceGroup: group, direction: "within" } } : {}),
    });
    if (split && fromGroup) this.besideKeepingSizes(fromGroup, split, add);
    else add(reuse ?? fromGroup ?? this.api.activeGroup);
  }

  /** Preview groups made by `openFile` since this dock was last cleared, and the conversation group each took its
   *  room from, for that room to go back when the preview group closes. */
  private readonly previewGroups = new Map<string, string>();
  /** Every group's size at the last layout change: what the groups had before one was removed. */
  private sizes = new Map<string, { width: number; height: number }>();

  /** A preview group that holds previews only (a conversation dragged into one makes it an ordinary group). Found
   *  by its id, so one a task switch or a restart brought back from the saved layout counts too (#488). */
  private previewGroup(): DockviewGroupPanel | undefined {
    return this.api.groups.find((g) => isPreviewGroup(g) && g.panels.length > 0 && g.panels.every((p) => isFilePanel(p.id)));
  }

  /** Makes a preview group beside `from` on side `split`, has `fill` put the preview in it, then gives every group
   *  but those two its old size back: dockview shares a row out evenly when a group joins it. */
  private besideKeepingSizes(from: DockviewGroupPanel, split: "right" | "below", fill: (made: DockviewGroupPanel) => void): void {
    const before = new Map(this.api.groups.map((g) => [g.id, { width: g.width, height: g.height }]));
    const own = before.get(from.id)!;
    // A new id: not one a group has now, nor one a closed tab would reopen into (`reopenOne`).
    let n = 1;
    while (this.api.getGroup(PREVIEW_GROUP + n) || this.closed.some((tab) => tab.groupId === PREVIEW_GROUP + n)) n++;
    const made = this.api.addGroup({ id: PREVIEW_GROUP + n, referenceGroup: from, direction: split });
    fill(made);
    this.previewGroups.set(made.id, from.id);
    const half = split === "right" ? { width: Math.floor(own.width / 2) } : { height: Math.floor(own.height / 2) };
    const want = new Map(before);
    want.set(from.id, split === "right" ? { ...own, width: own.width - half.width! } : { ...own, height: own.height - half.height! });
    want.set(made.id, { ...own, ...half });
    this.resizeTo(want);
  }

  /** Sets each group in `want` to its size there, twice over: setting one moves its neighbours. */
  private resizeTo(want: Map<string, { width: number; height: number }>): void {
    for (let pass = 0; pass < 2; pass++) {
      for (const [id, size] of want) {
        const group = this.api.getGroup(id);
        if (group && (group.width !== size.width || group.height !== size.height)) group.api.setSize(size);
      }
    }
  }

  /** A preview group made by `openFile` closed: its room goes back to the conversation it came from, and the other
   *  groups keep the sizes they had. */
  private previewGroupGone(group: DockviewGroupPanel): void {
    const from = this.previewGroups.get(group.id);
    if (from === undefined) return;
    this.previewGroups.delete(group.id);
    const gone = this.sizes.get(group.id);
    const own = this.sizes.get(from);
    if (!gone || !own || !this.api.getGroup(from)) return;
    const want = new Map([...this.sizes].filter(([id]) => id !== group.id && this.api.getGroup(id)));
    // Beside it (same height) it gets the width back; below it (same width), the height.
    want.set(from, gone.height === own.height ? { ...own, width: own.width + gone.width } : { ...own, height: own.height + gone.height });
    this.resizeTo(want);
  }

  /** Close the panel of an agent that was just ended. */
  closePanel(name: string): void {
    this.api.getPanel(name)?.api.close();
  }
}
