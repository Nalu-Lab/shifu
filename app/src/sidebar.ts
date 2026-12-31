import { PastTaskView } from "./pasttasksview";
import { botPortraits, residentPortrait } from "./botportraits";
import { tr } from "./i18n";
import { AskReply } from "./askreply";
import { WaitReply } from "./waitreply";
import { NotNow } from "./notnow";
import { botNameError, type PickerRole, showBotPicker } from "./botpicker";
import { progressSummary } from "./supervision";
import { getPanelData } from "dockview";
import { AGENT_MIME, agentsList, appName, dismissQuestion, searchConversations, type BotId, type BotProfile, type ResidentBot } from "./api";
import { findAgents, type Found, highlight, type Hit, transcriptSearch } from "./search";
import { type AgentView, agentLabel, ageText, askedEarlier, heldSummary, heldText, menuUp, rowSubline, shownAsk, statusHint, statusLabel, waitSince } from "./format";
import { type Mark, vendorIcon } from "./vendoricons";
import { type MenuItem, showMenu } from "./menu";
import { editInPlace } from "./inlineedit";
import { type Notice, withNotice } from "./attacherror";
import { getAgentOrder, getAgents, getCurrentId, getPickedFolders, getPinnedTasks, getProjectOrder, getTaskOrder, getTasks, getSignoffRows, getWaitingList, addDraftSource, type Draft, findAgent, isWindowFocused, markRead, onError, receiveAgents, reportError, reportNotice, subscribe } from "./store";
import { agentMenuItems, readFolderItems, renameAgent, restartItem } from "./tab";
import { pinItem, unreadItem } from "./marks";
import { bindSidebarReorder } from "./sidebarreorder";
import { agentMemory } from "./memory";
import { RoleSaves } from "./roles";
import { teamDailyOffered } from "./teamdaily";
import { showRecord } from "./record";
import { CurrentRowReveal } from "./sidebarreveal";
import { MOVED, bindPress, lookIn, noteMoved, takePress, watchRows } from "./onetap";
import { waitingKeys } from "./waitingseen";
import { setText } from "./settext";
import { isSnoozed } from "./snooze";
import { whileShown } from "./visibility";
import {
  isOwnedDir,
  type OwnedDirs,
  ownTasks,
  type Project,
  projectsOf,
  projectName,
  withPickedFolders,
  type Task,
  taskAgents,
  taskLabel,
  taskStatus,
  folded,
  inDraggedOrder,
  isTeam,
  leadFirst,
  rowKey,
  rowSaid,
  type Waiting,
  type SignoffRow,
  signoffHint,
  signoffText,
  SIGNOFFS_SHOWN,
  inWaitingOrder,
  taskOfAgent,
  waitingGroup,
  waitingSummary,
} from "./tasks";

export interface SidebarActions {
  selectTask(id: string): void;
  isPastTask?(id: string): boolean;
  movePastTask?(id: string): void;
  returnPastTask?(id: string): void;
  resumePastMember?(task: Task, agent: AgentView): Promise<void>;
  showAllTasks?(): void;
  /** A "在等你" row: show its task and focus the agent. */
  focusAgent(taskId: string, name: string): void;
  /** Put the agent's open panel away, as its tab's 收起 does; undefined when it has no panel open. */
  putAway(name: string): (() => void) | undefined;
  killAgent(name: string): void;
  /** An agent's tab or row was dropped on another task: it now belongs there. */
  moveAgent(name: string, taskId: string): void;
  /** An agent was dropped on a folder with no task yet: a new task there, named after the folder, takes it. */
  moveAgentToFolder(name: string, project: string): void;
  /** Take a picked folder with no task off the sidebar. Nothing on disk changes. */
  removeEmptyFolder(project: string): void;
  /** A project folder was dropped on another: this is the whole new sidebar order, by path. */
  reorderProject(paths: string[]): void;
  reorderTask(project: string, ids: string[]): void;
  reorderAgents(task: string, names: string[]): void;
  /** "Make Lead" on a conversation's row (#355); the tab offers the same. */
  makeLead(name: string): void;
  /** "Choose Lead…" on the menu of a Team task of several conversations: a picker of its conversations (teamintro.ts). */
  chooseLead?(task: string): void;
  /** The task menu's Team mode switch (`isTeam`). */
  setTeam?(task: string, team: boolean): void;
  renameTask(id: string, name: string): void;
  revealPath(path: string): void;
  deleteTask(id: string, expected: readonly string[]): void;
  /** Computer use (computerwatch.ts): the panel, for the whole Mac. Neither switches task nor wakes a conversation. */
  openComputer?(): void;
  /** What the task menu's Computer item says beside its name ("Stopped"), or null. */
  computerBadge?(): string | null;
  /** `project` preselects a folder (the "+" on a project row). */
  requestNewTask(anchor: HTMLElement, project?: string): void;
  /** The 进度 button: every project's GOALS.md checklist in the main area. */
  showProgress(): void;
  /** A pinned role's button (项目经理, 每日分析): its task; started (after asking which agent, the first time) when it has none. */
  openRole(role: Role, anchor: HTMLElement): void;
  /** Forget the role's agent and model; the next start asks again. */
  repickRole(role: Role): void;
  /** Saves the pinned roles now in 我的 Bot for the next start (`RoleSaves` runs one at a time). */
  saveRoles(roles: Role[]): Promise<void>;
  /** Reads the saved roles again (`save`: decided now, still to be written); null while they cannot be read. */
  loadRoles(): Promise<{ roles: Role[]; save: boolean } | null>;
  listBots(): Promise<readonly ResidentBot[]>;
  joinBot(id: BotId): Promise<readonly ResidentBot[]>;
  /** Off 我的 Bot; its folder and conversation stay for when it is added back. */
  leaveBot(id: BotId): Promise<readonly ResidentBot[]>;
  saveBot(id: BotId, profile: BotProfile): Promise<readonly ResidentBot[]>;
  /** A new name alone, from the bot's menu; its role and look stay as saved. */
  renameBot(id: BotId, name: string): Promise<readonly ResidentBot[]>;
  openBot(bot: ResidentBot, anchor: HTMLElement): void;
}

export type Role = "pm" | "daily";

const HEADER_CAT_KEY = "shifu.headerCat";
/** Roles the user took off 我的 Bot, as earlier versions saved them; read once to decide `shown_roles` (roles.ts). */
export const HIDDEN_ROLES_KEY = "shifu.hiddenRoles";
export const ROLES: readonly Role[] = ["pm", "daily"];

const ROLE_ICONS: Record<Role, string> = {
  pm: '<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="5.5" width="13" height="10" rx="2"/><path d="M6.5 5.5v-2h5v2M2.5 9.5a16 16 0 0 0 13 0M9 9v3"/></svg>',
  daily: '<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="3.5" width="13" height="12" rx="2"/><path d="M2.5 7.5h13M6 2v3M12 2v3M6 12.5l2 1.5 4-3.5"/></svg>',
};

const SIDEBAR_ICON = '<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true"><rect x="2" y="3" width="14" height="12" rx="2"/><path d="M7 3v12"/></svg>';
const BELL_ICON = '<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 12.8c1-1 1.4-2.3 1.4-4.9a4.1 4.1 0 0 1 8.2 0c0 2.6.4 3.9 1.4 4.9zM7.6 15.4h2.8"/></svg>';
const PROGRESS_ICON = '<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><path d="M2.5 15.5h13M5 12.5v-3M9 12.5v-9M13 12.5v-6"/></svg>';

/** What a button of the icon strip says: its name first, on hover with whatever `more` there is, and to a screen
 *  reader with its `state`. */
function describe(button: HTMLElement, name: string, state: string, ...more: string[]): void {
  button.title = [name, ...more].filter(Boolean).join("\n");
  button.setAttribute("aria-label", [name, state].filter(Boolean).join(tr("，", ", ")));
}

const removeItem = (run: () => void): MenuItem => ({ label: tr("从我的 Bot 移除", "Remove from My Bots"),
  hint: tr("对话保留，可点侧栏顶上的猫加回", "The conversation is kept; add it back from the cat at the top"), run });

/** A resident role's button in the icon strip. Its task (the one whose project is the role's own folder) opens here
 *  instead of being listed under a project. */
class PinnedRow {
  readonly element = el("button", "icon-btn pm-row");
  private readonly dot = el("span", "dot");
  private readonly held = new HeldMark();
  dir: string | null = null;

  constructor(actions: SidebarActions, readonly role: Role, readonly name: string, readonly description: string,
    remove: () => void) {
    const icon = el("span", "pm-icon");
    icon.innerHTML = ROLE_ICONS[role];
    icon.append(this.dot);
    this.element.append(icon, this.held.element);
    this.element.addEventListener("click", () => actions.openRole(role, this.element));
    this.element.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      showMenu(e.clientX, e.clientY, [
        { label: tr("换 agent 或模型", "Change Agent or Model"), hint: tr(`下次开${name}时重新选`, `Pick again next time you open ${name}`), run: () => actions.repickRole(role) },
        removeItem(remove),
      ]);
    });
  }

  update(currentId: string | null): void {
    const task = this.dir === null ? undefined : getTasks().find((t) => t.project === this.dir);
    const status = task ? taskStatus(task, getAgents()) : null;
    const hint = status === "unready" || status === "asked" ? `${statusLabel(status)}${tr("：", ": ")}${statusHint(status)}` : "";
    const held = heldIn(this.dir, nowSecs());
    this.held.set(held.count, held.text);
    describe(this.element, this.name, hint, hint || this.description, held.text);
    this.dot.className = `dot ${status ? `s-${status}` : "pm-idle"}`;
    this.element.classList.toggle("active", !!task && task.id === currentId);
  }
}

const ERROR_SHOW_MS = 8000;

const waitingText = (n: number): string => tr(`${n} 件事等你`, `${n} waiting for you`);
const REFRESH_AGE_MS = 15000;
const KIND_NAMES: Record<string, string> = { claude: "Claude", codex: "Codex", codebuddy: "CodeBuddy", kimi: "Kimi", antigravity: "Antigravity", stepfun: "StepFun", qwen: "Qwen Code", opencode: "opencode", pi: "Pi", "minimax-code": "MiniMax Code" };

const MARKED = new Set(["claude", "codex", "codebuddy", "kimi", "antigravity", "stepfun", "opencode", "pi", "minimax-code"]);

/** The agent's own mark (Claude, Codex, CodeBuddy, Kimi), named on hover; empty for other programs. Redrawn only
 *  when the kind changes, so a refresh does not rebuild the SVG. */
function paintMark(box: HTMLElement, agent: AgentView): void {
  const kind = agent.icon_kind ?? agent.kind;
  if (box.dataset.kind === kind) return;
  box.dataset.kind = kind;
  box.title = KIND_NAMES[kind] ?? kind;
  box.replaceChildren(...(MARKED.has(kind) ? [vendorIcon(kind as Mark, "row-mark")] : []));
}

const nowSecs = () => Math.floor(Date.now() / 1000);

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = className;
  if (text) e.textContent = text;
  return e;
}

/** Make `parent`'s children exactly `wanted`, in order, moving only what is out of place so a drag in progress
 *  is not cancelled by a refresh. */
function syncChildren(parent: HTMLElement, wanted: readonly HTMLElement[]): void {
  const keep = new Set<Element>(wanted);
  for (const child of Array.from(parent.children)) if (!keep.has(child)) child.remove();
  wanted.forEach((e, i) => {
    if (parent.children[i] !== e) parent.insertBefore(e, parent.children[i] ?? null);
  });
}

/** Rows built once per key and reused; keys that are no longer wanted are dropped. */
function cached<V>(cache: Map<string, V>, keys: readonly string[], make: (key: string) => V): V[] {
  for (const key of [...cache.keys()]) if (!keys.includes(key)) cache.delete(key);
  return keys.map((key) => {
    let v = cache.get(key);
    if (!v) {
      v = make(key);
      cache.set(key, v);
    }
    return v;
  });
}

const chevron =
  '<svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3 2l3 3-3 3"/></svg>';
const cross =
  '<svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><path d="M3 3l6 6M9 3l-6 6"/></svg>';
const envelope =
  '<svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.5" y="2.5" width="9" height="7" rx="1"/><path d="M1.8 3.2L6 6.5l4.2-3.3"/></svg>';
const plus =
  '<svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><path d="M7 2.5v9M2.5 7h9"/></svg>';

/** The envelope on a row whose conversation has messages from other conversations still queued; hidden when none
 *  are held. The count shows from two on; `text` is its tooltip and what a screen reader says. */
class HeldMark {
  readonly element = el("span", "row-held");
  private readonly count = el("span", "row-held-count");

  constructor() {
    this.element.innerHTML = envelope;
    this.element.append(this.count);
    this.element.setAttribute("role", "img");
    this.element.hidden = true;
  }

  set(count: number, text: string): void {
    this.element.hidden = !text;
    this.element.title = text;
    this.element.setAttribute("aria-label", text);
    setText(this.count, count > 1 ? String(count) : "");
  }
}

/** How many record events a task got since it was last looked at (#373); hidden at none. */
class NewMark {
  readonly element = el("span", "task-new");

  constructor() {
    this.element.hidden = true;
  }

  set(count: number): void {
    const text = count ? tr(`你不在时有 ${count} 条新记录`, `${count} new in the record since you looked`) : "";
    this.element.hidden = !count;
    setText(this.element, count ? String(count) : "");
    this.element.title = text;
    this.element.setAttribute("aria-label", text);
  }
}

/** How many conversations wait, on the bell and on a folded project: amber with an approval among them, also when its row
 *  shows a question asked since; not for one that was put off. */
function paintCount(badge: HTMLElement, waits: readonly Waiting[]): void {
  const count = waits.length;
  setText(badge, count ? String(count) : "");
  badge.hidden = count === 0;
  badge.classList.toggle("approval", waits.some(({ agent }) => agent.status === "needs_approval" && !isSnoozed(agent, nowSecs())));
}

/** The messages held for the conversations of the task in `project` (a role's or a bot's own folder). */
function heldIn(project: string | null, now: number): { count: number; text: string } {
  const task = project === null ? undefined : getTasks().find((t) => t.project === project);
  return heldSummary(task ? taskAgents(task, getAgents()) : [], now);
}

/** When a row stands for a whole task (a task with one agent), the task's actions replace the agent's. */
interface TaskHooks {
  menu(): MenuItem[];
  /** Rename in place; `name` is the element showing the name. */
  edit(name: HTMLElement): void;
  /** What is new in the task's record (#373), shown on the row that stands for the task. */
  fresh?: NewMark;
}

/** The conversation row being dragged; a drag's data cannot be read until the drop. */
let draggingRow: { task: string; agent: string } | null = null;

/** A row has its second line while its conversation changed within this long. */
const TWO_LINES_SECS = 12 * 3600;

/** How a conversation row under the projects looks: it is bold while its conversation is in Waiting for you (`waits`),
 *  and has two lines while that changed lately (`since`) or it says a question asked earlier (`asked`). So no press moves
 *  another row. */
function shape(row: HTMLElement, second: HTMLElement, waits: boolean, asked: boolean, since: number, now: number): void {
  const two = asked || now - since < TWO_LINES_SECS;
  row.classList.toggle("needs-you", waits);
  row.classList.toggle("two-line", two);
  second.hidden = !two;
}

/** What a row has no room for, on hover and to a screen reader. */
function tell(row: HTMLElement, ...lines: string[]): void {
  const said = lines.filter(Boolean);
  row.title = said.join("\n");
  row.setAttribute("role", "group");
  row.setAttribute("aria-label", said.join(tr("，", ", ")));
}

/** One conversation's row: its name and age, and on a second line what it waits on or said last, or a question it asked
 *  earlier. Built once and updated in place so a drag in progress is not cancelled by a refresh. With `taskHooks` it stands
 *  for a task, under the task's name. */
class Row {
  readonly element = el("div", "row");
  readonly name = el("span", "row-name");
  private readonly dot = el("span", "dot");
  private readonly mark = el("span", "row-mark-box");
  private readonly held = new HeldMark();
  /** "Lead" on the first conversation of a task of several (#355). */
  private readonly leadTag = el("span", "row-lead", tr("组长", "Lead"));
  private readonly age = el("span", "row-age");
  private readonly words = el("div", "row-words");
  /** Takes the question asked earlier off the row. */
  private readonly dismiss = el("button", "row-dismiss");
  /** The id of that question; null when the row says none. */
  private question: string | null = null;
  /** When the person last dismissed one (Unix seconds): the row keeps its second line as after any change, so that the press
   *  moves no other row. */
  private dismissedAt = 0;

  constructor(
    readonly agentName: string,
    private readonly actions: SidebarActions,
    private readonly taskId: string,
    private readonly taskHooks?: TaskHooks,
  ) {
    this.element.draggable = !taskHooks;
    this.element.dataset.agent = agentName;
    const head = el("div", "row-head"), who = el("span", "row-who");
    who.append(this.name, this.leadTag);
    this.leadTag.hidden = true;
    this.leadTag.title = tr("其他对话向它汇报；打开任务时先到它。右键别的对话可「设为组长」。",
      "The others report to it, and opening the task lands here. Right-click another conversation to make it the lead.");
    head.append(this.dot, this.mark, who, this.held.element, ...(taskHooks?.fresh ? [taskHooks.fresh.element] : []), this.age);
    this.dismiss.type = "button";
    this.dismiss.innerHTML = cross;
    this.dismiss.title = tr("不再提示这个问题", "Dismiss this question");
    // A press takes off the question that was there when it began.
    bindPress(this.dismiss, () => this.question);
    this.dismiss.addEventListener("click", (e) => {
      e.stopPropagation();
      const pressed = takePress(this.dismiss, e);
      if (pressed !== MOVED) void this.dismissEarlier(pressed ?? this.question);
    });
    // On a task's row a double click renames the task.
    this.dismiss.addEventListener("dblclick", (e) => e.stopPropagation());
    const foot = el("div", "row-foot");
    foot.append(this.words, this.dismiss);
    this.element.append(head, foot);
    this.element.classList.toggle("row-task", !!taskHooks);

    // Once for a double click: its first click may have been on a folded task, whose rows come up under the pointer.
    this.element.addEventListener("click", (e) => { if (e.detail < 2) this.open(); });
    if (taskHooks) this.element.addEventListener("dblclick", () => taskHooks.edit(this.name));
    this.element.addEventListener("dragstart", (e) => {
      // A single agent may stand in for a task heading. Dragging that heading sorts the task.
      if (taskHooks) {
        e.preventDefault();
        return;
      }
      draggingRow = { task: taskId, agent: agentName };
      e.dataTransfer?.setData(AGENT_MIME, agentName);
      // Without a text type some WebKit versions refuse to start the drag.
      e.dataTransfer?.setData("text/plain", agentName);
      if (e.dataTransfer) e.dataTransfer.effectAllowed = "copyMove";
    });
    this.element.addEventListener("dragend", () => { draggingRow = null; });
    this.element.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      showMenu(e.clientX, e.clientY, taskHooks ? taskHooks.menu() : this.menuItems());
    });
  }

  private open(): void {
    if (this.taskHooks) this.actions.selectTask(this.taskId);
    else this.actions.focusAgent(this.taskId, this.agentName);
  }

  /** The backend takes question `id` off only while it is the one the record says; the list is read again at once. */
  private async dismissEarlier(id: string | null): Promise<void> {
    if (!id || id !== this.question) return;
    this.dismissedAt = nowSecs();
    try {
      await dismissQuestion(this.agentName, id);
      receiveAgents(await agentsList());
    } catch (e) {
      reportError(e);
    }
  }

  /** The same menu as the agent's tab. */
  private menuItems(): MenuItem[] {
    const name = this.agentName;
    return agentMenuItems(name, {
      rename: () => this.startEdit(),
      putAway: this.actions.putAway(name),
      end: () => this.actions.killAgent(name),
      makeLead: () => this.actions.makeLead(name),
    });
  }

  /** Rename in place, as on the tab. Enter confirms, Esc cancels; the form lets WebKit tell a Pinyin pick from Enter. */
  private startEdit(): void {
    if (!this.name.isConnected) return;
    const wasDraggable = this.element.draggable;
    this.element.draggable = false;
    editInPlace(this.name, this.name.textContent ?? "", (label) => {
      this.element.draggable = wasDraggable;
      if (label === null) return;
      this.name.textContent = label;
      void renameAgent(this.agentName, label);
    }, ["click", "dblclick", "contextmenu"]);
  }

  /** `highlight`: the active panel (agent row) or the current task (task line). `label`: the name to show.
   *  `wait`: its row in Waiting for you, if it has one. `lead`: it leads a task of several conversations. */
  update(agent: AgentView, highlight: boolean, now: number, label: string, wait: Waiting | undefined, lead = false): void {
    this.leadTag.hidden = !lead;
    const status = rowKey(agent, now);
    this.dot.className = `dot s-${status}`;
    paintMark(this.mark, agent);
    this.element.classList.toggle("active", highlight);
    setText(this.name, label);
    setText(this.age, ageText(now - agent.status_since));
    const said = rowSaid(agent, wait, now);
    // What it waits on now comes first: an approval, a menu of its own, an open `shifu ask --you`. Until that is over the
    // question asked earlier is on hover only, and the row is what it would be without one.
    const asked = menuUp(agent) || shownAsk(agent) ? "" : askedEarlier(agent);
    this.question = asked ? agent.asked_earlier!.id : null;
    setText(this.words, asked || said || rowSubline(agent, now, label) || statusLabel(status));
    this.dismiss.hidden = !asked;
    this.dismiss.setAttribute("aria-label", asked ? tr(`不再提示：${asked}`, `Dismiss: ${asked}`) : "");
    shape(this.element, this.words, !!wait, !!asked, Math.max(agent.status_since, this.dismissedAt), now);
    const held = heldText(agent, now);
    this.held.set(agent.held?.count ?? 0, held);
    const title = agentLabel(agent);
    const memory = agentMemory(agent.name);
    tell(this.element, label, wait ? tr("在等你", "Waiting for you") : "", said, askedEarlier(agent, now), [statusLabel(status), statusHint(status)].filter(Boolean).join(tr("：", ": ")),
      title === label ? "" : title, [agent.cwd, agent.branch].filter(Boolean).join("  "),
      memory ? `${agent.name}  ${tr(`内存 ${memory}`, `Memory ${memory}`)}` : agent.name, held);
  }
}

/** The least height for a row as high as it is now. The hair more keeps it from being rounded down: onetap.ts would take that
 *  for rows that moved, and refuse a press. */
const heldHeight = (row: HTMLElement): string => `${parseFloat(getComputedStyle(row).height) + 0.004}px`;

/** "在等你": one agent that needs the user, in whatever task it is: its name and age, up to two lines of its words, and
 *  what can be pressed there. style.css says where each part lies. */
class WaitingRow {
  readonly element = el("div", "wait-row");
  private readonly dot = el("span", "dot");
  private readonly task = el("span", "wait-task");
  private readonly age = el("span", "wait-age");
  private readonly what = el("div", "wait-what");
  /** What its conversation says itself, below a question and its buttons, which do not answer it, and which stay where
   *  they are when it comes. */
  private readonly turn = el("div", "wait-turn");
  /** The question it asked earlier: last, away from what the buttons answer. */
  private readonly earlier = el("div", "wait-earlier");
  /** The question to the person that the row showed last: its lines, and its whole text. */
  private asked: { lines: string[]; full: string } = { lines: [], full: "" };
  /** The wait it showed last, and the waits its buttons answered. */
  private shown: (string | null)[] = [];

  private readonly reply: WaitReply;
  /** A `shifu ask --you` question's buttons (decision queue step 4); the row's line already says the question. */
  private readonly ask: AskReply;
  /** "Not now" (decision queue step 5). */
  readonly notNow = new NotNow(() => this.hasDraft || this.sending, () => this.ask.draftHidden && !this.reply.hasDraft);

  /** `onDraft`: text typed in it was sent or cancelled, or is a draft again. */
  constructor(actions: SidebarActions, private waiting: Waiting, onDraft: () => void) {
    this.reply = new WaitReply(onDraft);
    this.ask = new AskReply(() => actions.focusAgent(this.waiting.task.id, this.waiting.agent.name), false, () => {
      // The lines go by what the panel still shows of a question that has left.
      this.update(this.waiting, nowSecs());
      onDraft();
    });
    const [head, words, buttons, said] = ["head", "words", "actions", "said"].map((part) => el("div", `wait-${part}`));
    head.append(this.dot, this.task, this.age);
    // In reading and Tab order: the answers, then Not now, then what a press said.
    buttons.append(this.ask.element, this.reply.element, this.notNow.element);
    words.append(this.what, buttons);
    said.append(this.ask.feedback, this.reply.below, this.notNow.status);
    // The reply field's clicks and keys are its own.
    for (const kind of ["click", "keydown"]) said.addEventListener(kind, (e) => e.stopPropagation());
    this.element.append(head, words, said, this.turn, this.earlier);
    if (typeof ResizeObserver !== "undefined") {
      const sizes = new ResizeObserver(() => {
        // What a press opened or said goes again: a row that is held (`render`) stays as high as it was with it.
        if (this.element.style.minHeight) this.element.style.minHeight = heldHeight(this.element);
        lookIn(this.element);
      });
      for (const part of [head, words, said, this.turn, this.earlier]) sizes.observe(part);
    }
    this.element.addEventListener("click", () => actions.focusAgent(this.waiting.task.id, this.waiting.agent.name));
  }

  /** It holds a reply or an answer typed and not sent. */
  get hasDraft(): boolean {
    return this.reply.hasDraft || this.ask.draftOf !== null;
  }

  get drafts(): Draft[] {
    const { agent } = this.waiting;
    return [["reply", this.reply.draftText], ["answer", this.ask.draftText]]
      .flatMap(([field, text]) => text ? [{ field, of: agent.name, label: agentLabel(agent), text }] : []);
  }

  /** Text typed in it is on its way: no draft, but one again if its call fails. */
  get sending(): boolean {
    return this.reply.isSending || this.ask.isSending;
  }

  /** The row kept for its text once its conversation left the list: as the conversation is now, or as last seen, and
   *  not to be reached, when it is in no list at all. */
  kept(): Waiting {
    const { agent, task } = this.waiting;
    return { agent: findAgent(agent.name) ?? { ...agent, exited: true }, task: taskOfAgent(getTasks(), agent.name) ?? task, kept: true };
  }

  /** Already kept for its text, and the keyboard is still in it: emptied, to be typed in again. */
  get retyping(): boolean {
    const field = document.activeElement;
    return !!this.waiting.kept && field instanceof HTMLInputElement && !field.disabled && this.element.contains(field);
  }

  /** Only its place is left. Back in it, it counts as come (`update`). */
  leave(): void {
    this.notNow.close();
    this.shown = [];
  }

  update(waiting: Waiting, now: number): void {
    this.waiting = waiting;
    const { agent } = waiting;
    this.ask.update(agent);
    this.reply.update(agent);
    this.notNow.update(agent);
    const leftover = this.ask.leftover;
    // A question asked with options is answered by its own buttons, not by a plain reply that would not answer it: of that
    // only one typed before stays.
    const options = this.ask.answering || leftover !== null, covered = options && !this.reply.hasDraft && !this.reply.isSending;
    this.reply.element.classList.toggle("covered", options);
    this.reply.below.hidden = covered;
    // Its conversation can wait for something else in the same place: that counts as the rows moving, for a press that was
    // on its way to what was here.
    const shown = [waitingKeys(agent).state, this.ask.identity, covered ? null : this.reply.identity];
    const list = this.element.parentElement;
    if (list && shown.some((wait) => wait && !this.shown.includes(wait))) noteMoved(list);
    this.shown = shown;
    const { status, line, full } = waitingSummary(agent, now);
    // Bold while it waits, as its conversation's row under the projects.
    this.element.classList.toggle("needs-you", !waiting.kept);
    this.dot.className = `dot s-${status}`;
    setText(this.task, agentLabel(agent));
    // A background question can arrive long after the agent entered its current state.
    this.age.hidden = status === "asked" && !!agent.pending_questions?.length;
    setText(this.age, ageText(now - waitSince(agent)));
    // As long as anything of a question stands here, its buttons, the answer just given or text typed for it, that
    // question is above it, and what the conversation says itself is below: above, it would look like what they are for.
    // On the wait an answer went to nothing changes; text can stay long after, beside whatever the conversation says.
    const lines = agent.ask_seen ? line.split("\n") : [line];
    if (shownAsk(agent)) this.asked = { lines, full: full.split("\n")[0] };
    const [what = "", turn = ""] = leftover === "answer" ? this.asked.lines : leftover === "draft" ? [this.asked.lines[0], line] : lines;
    // Never without a line: a finished row's buttons lie over its end.
    setText(this.what, what || statusLabel(status));
    setText(this.turn, turn);
    this.turn.hidden = !turn;
    setText(this.earlier, askedEarlier(agent));
    this.earlier.hidden = !agent.asked_earlier;
    // A question can wait while its conversation works.
    const works = agent.status === "running" && status !== "running" ? statusLabel("running") : "";
    tell(this.element, agentLabel(agent), [statusLabel(status), works].filter(Boolean).join(tr("，", ", ")), leftover ? this.asked.full : "", full, askedEarlier(agent, now), agent.name);
  }
}

/** A task awaiting the master's sign-off (decision queue step 5): read-only, one line: the task, who signed and what
 *  they checked (cut short; whole in the tooltip, with this task's own sign command), the age and "Open", which shows
 *  the task. Where the master signs, in a terminal of their own as src/sign.rs requires, is said once over the rows.
 *  There is no sign button. */
class SignoffRowView {
  readonly element = el("div", "wait-row signoff-row");
  private readonly task = el("span", "wait-task");
  private readonly what = el("span", "signoff-what");
  private readonly age = el("span", "wait-age");
  private readonly open = el("button", "signoff-open", tr("打开", "Open"));

  constructor(actions: SidebarActions, private row: SignoffRow) {
    const head = el("div", "wait-head");
    head.append(el("span", "dot s-signoff"), this.task, this.what, this.age, this.open);
    this.open.type = "button";
    this.element.append(head);
    const show = () => actions.selectTask(this.row.task.id);
    this.open.addEventListener("click", (e) => { e.stopPropagation(); show(); });
    this.element.addEventListener("click", show);
  }

  update(row: SignoffRow, now: number): void {
    this.row = row;
    const { line, how } = signoffText(row);
    setText(this.task, taskLabel(row.task, getAgents()));
    setText(this.age, ageText(now - row.signoff.at));
    setText(this.what, line);
    this.element.title = [this.task.textContent, line, how].join("\n");
    this.open.setAttribute("aria-label", tr(`打开任务 ${this.task.textContent}`, `Open task ${this.task.textContent}`));
  }
}

/** "Sign in your own terminal: shifu sign --master …", once over the sign-off rows. The command wraps between its
 *  words, never inside an option such as --master (copied, it is the command as typed); a placeholder too long for
 *  a narrow sidebar may break. */
function signoffHowLine(): HTMLElement {
  const { where, command } = signoffHint();
  const line = el("div", "signoff-how", where);
  const code = el("code", "signoff-command");
  command.split(" ").forEach((word, i) => code.append(...(i ? [" "] : []), el("span", word.startsWith("-") ? "signoff-flag" : "", word)));
  line.append(code);
  return line;
}

interface Ctx {
  now: number;
  currentId: string | null;
  activeAgent: string | null;
  /** What is new in each task's record since it was last looked at (#373). */
  fresh: ReadonlyMap<string, number>;
  /** Waiting for you, in its order, by conversation. */
  waits: ReadonlyMap<string, Waiting>;
}

/** The agent being dragged: a dock tab's name; "" for a sidebar row (its name can only be read on drop); null when
 *  what is dragged is not an agent (a file tab, text, a file from Finder). */
function draggedAgent(e: DragEvent): string | null {
  const panel = getPanelData()?.panelId;
  if (panel) return getAgents().some((a) => a.name === panel) ? panel : null;
  return e.dataTransfer?.types.includes(AGENT_MIME) ? "" : null;
}

/** A task with one agent uses its agent's row. A task with several agents can disclose them underneath. */
const GRIP_ICON = '<svg width="10" height="14" viewBox="0 0 10 14" fill="currentColor" aria-hidden="true"><circle cx="3" cy="3" r="1"/><circle cx="7" cy="3" r="1"/><circle cx="3" cy="7" r="1"/><circle cx="7" cy="7" r="1"/><circle cx="3" cy="11" r="1"/><circle cx="7" cy="11" r="1"/></svg>';
const RECORD_ICON = '<svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" aria-hidden="true"><path d="M2 3h8M2 6h8M2 9h5"/></svg>';
const PIN_ICON = '<svg width="10" height="14" viewBox="0 0 10 14" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 1.5h4M3.5 1.5v4L2 8h6L6.5 5.5v-4M5 8v4.5"/></svg>';

class TaskView {
  readonly element = el("div", "task");
  private readonly head = el("div", "task-row");
  private readonly dot = el("span", "dot");
  private readonly nameBox = el("span", "task-name");
  private readonly soloBox = el("div", "task-solo");
  private readonly agentBox = el("div", "task-agents");
  private readonly progressBox = el("details", "task-progress");
  private readonly progressLabel = el("summary", "task-progress-label");
  private readonly progressDetail = el("div", "task-progress-detail");
  private readonly receiptActions = el("div", "task-receipts");
  private readonly receiptButtons = new Map<string, HTMLButtonElement>();
  private readonly grip = el("button", "task-reorder-handle");
  private readonly disclosure = el("button", "task-disclosure");
  /** Opens the task's record (#359); shown while the row is hovered or focused. */
  private readonly recordButton = el("button", "task-record-button");
  private readonly rows = new Map<string, Row>();
  private readonly solo = new Map<string, Row>();
  /** What its conversations have held, while they are folded away; unfolded, each row carries its own. */
  private readonly held = new HeldMark();
  /** What is new in the record, on the task's line, and on its one conversation's row when that stands for it. */
  private readonly fresh = new NewMark();
  private readonly soloFresh = new NewMark();
  private task: Task;
  private editing = false;
  /** As the person folded it; undefined until they do. */
  private expanded: boolean | undefined;
  private current = false;
  /** It has been the open task. */
  private opened = false;
  /** Its conversations as its rows list them, and the states that order was worked out from. */
  placed: string[] = [];
  private placedFor = "";
  /** A folded Simple task opens the conversation named in its hint. Team tasks open on the lead. */
  private openAgent: string | undefined;

  constructor(private readonly actions: SidebarActions, task: Task, render: () => void) {
    this.task = task;
    this.element.dataset.taskId = task.id;
    this.grip.type = "button";
    this.grip.title = tr("拖动调整任务顺序", "Drag to reorder tasks");
    this.agentBox.id = `task-agents-${task.id}`;
    this.disclosure.type = "button";
    this.disclosure.innerHTML = chevron;
    this.disclosure.setAttribute("aria-controls", this.agentBox.id);
    this.disclosure.addEventListener("click", (e) => {
      e.stopPropagation();
      this.expanded = this.disclosure.getAttribute("aria-expanded") !== "true";
      render();
    });
    this.disclosure.addEventListener("dblclick", (e) => e.stopPropagation());
    this.recordButton.type = "button";
    this.recordButton.innerHTML = RECORD_ICON;
    this.recordButton.addEventListener("click", (e) => {
      e.stopPropagation();
      showRecord(this.recordButton, this.task.id, taskLabel(this.task, getAgents()));
    });
    this.recordButton.addEventListener("dblclick", (e) => e.stopPropagation());
    const line = el("div", "row-head");
    line.append(this.dot, this.nameBox, this.held.element, this.fresh.element, this.recordButton, this.disclosure);
    this.progressBox.append(this.progressLabel, this.progressDetail, this.receiptActions);
    this.head.append(line);
    this.element.append(this.head, this.soloBox, this.grip, this.progressBox, this.agentBox);
    // Pressing the current task folds or unfolds it. Pressing another opens it.
    this.head.addEventListener("click", () => {
      if (this.current) {
        this.expanded = this.disclosure.getAttribute("aria-expanded") !== "true";
        render();
        return;
      }
      if (this.openAgent) this.actions.focusAgent(this.task.id, this.openAgent);
      else this.actions.selectTask(this.task.id);
    });
    this.head.addEventListener("dblclick", () => this.startEdit(this.nameBox));
    this.head.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      showMenu(e.clientX, e.clientY, this.menuItems());
    });
    // Drag a conversation up or down within its own task to set their order.
    this.agentBox.addEventListener("dragover", (e) => {
      if (draggingRow?.task !== this.task.id) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
      this.showAgentDrop(this.agentDropIndex(e.clientY));
    });
    this.agentBox.addEventListener("dragleave", (e) => {
      if (!this.agentBox.contains(e.relatedTarget as Node | null)) this.showAgentDrop(null);
    });
    this.agentBox.addEventListener("drop", (e) => {
      const dragged = draggingRow;
      this.showAgentDrop(null);
      if (dragged?.task !== this.task.id) return;
      e.preventDefault();
      e.stopPropagation();
      const names = this.agentRows().map((row) => row.dataset.agent!);
      const from = names.indexOf(dragged.agent);
      const boundary = this.agentDropIndex(e.clientY);
      const to = boundary > from ? boundary - 1 : boundary;
      if (from < 0 || from === to) return;
      names.splice(to, 0, names.splice(from, 1)[0]);
      actions.reorderAgents(this.task.id, names);
    });
    // Drop an agent's tab, or its row, on a task to move it into that task (用户 11-09: for one opened in the
    // wrong task). The whole task, its agent lines included, is the target.
    this.element.addEventListener("dragover", (e) => {
      const name = draggedAgent(e);
      if (name === null || this.task.agents.includes(name)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
      this.element.classList.add("drop-target");
    });
    this.element.addEventListener("dragleave", (e) => {
      if (!this.element.contains(e.relatedTarget as Node | null)) this.element.classList.remove("drop-target");
    });
    this.element.addEventListener("drop", (e) => {
      this.element.classList.remove("drop-target");
      const name = e.dataTransfer?.getData(AGENT_MIME) || getPanelData()?.panelId;
      if (!name || this.task.agents.includes(name) || !getAgents().some((a) => a.name === name)) return;
      e.preventDefault();
      e.stopPropagation();
      actions.moveAgent(name, this.task.id);
    });
  }

  private agentRows(): HTMLElement[] {
    return Array.from(this.agentBox.children) as HTMLElement[];
  }

  /** Where a drop at this height lands, as an index between rows. */
  private agentDropIndex(y: number): number {
    const rows = this.agentRows();
    const before = rows.findIndex((row) => { const r = row.getBoundingClientRect(); return y < r.top + r.height / 2; });
    return before < 0 ? rows.length : before;
  }

  private showAgentDrop(index: number | null): void {
    const rows = this.agentRows();
    rows.forEach((row) => row.removeAttribute("data-sidebar-insert"));
    if (index === null || !rows.length) return;
    const row = rows[Math.min(index, rows.length - 1)];
    row.dataset.sidebarInsert = index >= rows.length ? "after" : "before";
  }

  private menuItems(): MenuItem[] {
    const mine = taskAgents(this.task, getAgents());
    const count = mine.length;
    const id = this.task.id;
    return [
      { label: tr("重命名", "Rename"), run: () => this.startEdit(this.currentNameElement()) },
      ...(mine.length === 1 ? unreadItem(mine[0]) : []),
      // The row stands for its one conversation, so its Restart is here too, as on the conversation's tab.
      ...(mine.length === 1 ? restartItem(mine[0]) : []),
      ...(mine.length === 1 ? readFolderItems(mine[0]) : []),
      ...pinItem(id),
      ...(this.actions.movePastTask ? [{ label: tr("移入历史任务", "Move to Past Tasks"), run: () => this.actions.movePastTask?.(id) }] : []),
      ...(this.actions.setTeam && teamDailyOffered(isTeam(this.task)) ? [isTeam(this.task) ? {
        label: tr("关闭团队模式", "Turn Off Team Mode"),
        hint: tr("回到简单模式：没有组长、团队栏和自动汇报；组长顺序留着", "Back to Simple: no lead, team bar or automatic reports; the lead is kept for later"),
        run: () => this.actions.setTeam?.(id, false),
      } : {
        label: tr("打开团队模式", "Turn On Team Mode"),
        hint: tr("一个组长，其他对话向它汇报；团队栏，可在那里打开自动汇报", "A lead the others report to, and a team bar where reports back can be turned on"),
        run: () => this.actions.setTeam?.(id, true),
      }] : []),
      ...(count > 1 && isTeam(this.task) && this.actions.chooseLead ? [{
        label: tr("选组长…", "Choose Lead…"),
        hint: tr("其他对话向它汇报，打开任务时先到它", "The others report to it, and the task opens on it"),
        run: () => this.actions.chooseLead?.(id),
      }] : []),
      {
        label: tr("查看记录", "Show Record"),
        hint: tr("各对话互相交代、提问、回答和签字的记录", "What its conversations told, asked, answered and signed"),
        // Anchored to the task's own line, so a click on one of its conversations still closes it.
        run: () => showRecord(this.head.hidden ? this.soloBox : this.head, id, taskLabel(this.task, getAgents())),
      },
      ...(this.actions.openComputer ? [{
        label: tr("电脑操作…", "Computer Use…"),
        hint: tr("agent 在这台 Mac 上做了什么，以及停止", "What agents did on this Mac, and Stop"),
        badge: this.actions.computerBadge?.() ?? undefined,
        run: () => this.actions.openComputer?.(),
      }] : []),
      { label: tr("在 Finder 中显示", "Show in Finder"), run: () => this.actions.revealPath(this.task.project) },
      {
        label: tr("删除任务", "Delete Task"),
        confirmLabel: count > 0
          ? tr(`结束这个任务的 ${count} 个 agent 并删掉任务`, `End ${count} agent${count === 1 ? "" : "s"} and Delete Task`)
          : tr("删掉任务", "Delete Task"),
        danger: true,
        run: () => this.actions.deleteTask(id, mine.map((a) => a.name)),
      },
    ];
  }

  /** The element that shows the name now: the task line, or the agent line standing in for it. */
  private currentNameElement(): HTMLElement {
    return this.head.hidden ? ([...this.solo.values()][0]?.name ?? this.nameBox) : this.nameBox;
  }

  /** Rename in place (`editInPlace`). */
  private startEdit(target: HTMLElement): void {
    if (this.editing) return;
    this.editing = true;
    editInPlace(target, taskLabel(this.task, getAgents()), (name) => {
      this.editing = false;
      if (name !== null) this.actions.renameTask(this.task.id, name);
    });
  }

  update(task: Task, ctx: Ctx): void {
    this.task = task;
    const agents = getAgents();
    const current = task.id === ctx.currentId;
    this.current = current;
    this.opened ||= current;
    const mine = taskAgents(task, agents);
    const label = taskLabel(task, agents);
    const progress = progressSummary(mine);
    this.progressBox.hidden = progress === null;
    const text = progress?.text ?? "";
    const detail = progress?.detail ?? "";
    setText(this.progressLabel, text);
    if (this.progressDetail.textContent !== detail) {
      this.progressLabel.title = detail;
      setText(this.progressDetail, detail);
    }
    const receipts = progress?.receipts ?? [];
    if (receipts.length || this.receiptButtons.size) {
      const buttons = cached(this.receiptButtons, receipts.map(r => r.agent), () => {
        const button = el("button", "task-receipt");
        button.type = "button";
        button.addEventListener("click", () => this.actions.revealPath(button.value));
        return button;
      });
      receipts.forEach((receipt, i) => {
        const button = buttons[i];
        const label = receipts.length === 1 ? tr("在 Finder 中显示回执", "Show Receipt in Finder") : tr(`显示 ${receipt.agent} 的回执`, `Show ${receipt.agent}'s Receipt`);
        setText(button, label);
        button.value = receipt.path;
        button.title = receipt.path;
        button.setAttribute("aria-label", `${label}${tr("，", ", ")}${receipt.id}`);
      });
      syncChildren(this.receiptActions, buttons);
    }
    if (!progress) this.progressBox.open = false;
    this.progressBox.classList.toggle("attention", progress?.attention === true);
    this.grip.setAttribute("aria-label", tr(`调整「${label}」的顺序，使用上下方向键`, `Reorder "${label}" with the arrow keys`));
    // A pinned task shows a pin where the drag handle sits: it stays first however the rest is dragged.
    const pinned = getPinnedTasks().has(task.id);
    if (this.grip.dataset.pinned !== String(pinned)) {
      this.grip.dataset.pinned = String(pinned);
      this.grip.innerHTML = pinned ? PIN_ICON : GRIP_ICON;
      this.grip.title = pinned ? tr("已置顶，右键可取消", "Pinned; right-click to unpin") : tr("拖动调整任务顺序", "Drag to reorder tasks");
    }

    // One agent: the task line is the agent's line.
    const single = mine.length === 1;
    this.head.hidden = single;
    const hooks: TaskHooks = {
      menu: () => this.menuItems(),
      edit: (name) => this.startEdit(name),
      fresh: this.soloFresh,
    };
    const fresh = ctx.fresh.get(task.id) ?? 0;
    this.fresh.set(fresh);
    this.soloFresh.set(fresh);
    const soloRows = cached(this.solo, single ? [mine[0].name] : [], (name) => new Row(name, this.actions, task.id, hooks));
    if (single) soloRows[0].update(mine[0], current, ctx.now, label, ctx.waits.get(mine[0].name));
    syncChildren(this.soloBox, soloRows.map((r) => r.element));

    const status = taskStatus(task, agents, ctx.now);
    this.dot.className = `dot s-${status ?? "none"}`;
    this.head.classList.toggle("current", current);
    setText(this.nameBox, label);
    const hint = status === "unready" || status === "asked" ? `${statusLabel(status)}${tr("：", ": ")}${statusHint(status)}` : "";
    const expandable = mine.length > 1;
    // Team (#355): folded until unfolded, the open task too: its tabs are on screen, and the sidebar stays one line
    // per task. Simple: opening it unfolds it, and it stays so when another opens: that press moves none of its rows.
    const team = isTeam(task);
    const expanded = expandable && (this.expanded ?? (!team && this.opened));
    const order = getAgentOrder()[task.id];
    const first = [...ctx.waits.values()].find((w) => w.task.id === task.id);
    this.head.classList.toggle("needs-you", !!first);
    // Task headings stay one line. Keep the detail on hover and in the accessible name.
    const collapsed = expandable && !expanded;
    const summary = collapsed && !first ? folded(task, agents, order, ctx.now) : null;
    const target = first?.agent ?? (summary?.opens ? summary.lead : undefined);
    this.openAgent = collapsed && !team ? target?.name : undefined;
    let said = "";
    if (collapsed && first) {
      said = `${agentLabel(first.agent)}${tr("：", ": ")}${rowSaid(first.agent, first, ctx.now) || statusLabel(rowKey(first.agent, ctx.now))}`;
    } else if (summary) {
      said = summary.opens ? `${agentLabel(summary.lead)}${tr("：", ": ")}${summary.text}` : summary.text;
    }
    const opensLead = collapsed && team && !current ? tr("点开到组长", "Click to open the lead") : "";
    const held = heldSummary(expanded ? [] : mine, ctx.now);
    this.held.set(held.count, held.text);
    tell(this.head, label, first ? tr("在等你", "Waiting for you") : "", said, opensLead, task.project, hint, held.text);
    this.disclosure.hidden = !expandable;
    this.disclosure.setAttribute("aria-expanded", String(expanded));
    const disclosureLabel = expanded
      ? tr(`收起「${label}」的会话`, `Collapse "${label}" conversations`)
      : tr(`展开「${label}」的会话`, `Expand "${label}" conversations`);
    this.disclosure.title = disclosureLabel;
    const recordLabel = tr(`「${label}」的记录`, `Record of "${label}"`);
    if (this.recordButton.title !== recordLabel) {
      this.recordButton.title = recordLabel;
      this.recordButton.setAttribute("aria-label", recordLabel);
    }
    this.disclosure.setAttribute("aria-label", disclosureLabel);
    this.agentBox.hidden = !expanded;
    // Worked out anew when a conversation changes, not when its reply is read: opening one moves no other row.
    const states = JSON.stringify([team, order, task.agents, mine.map((a) => [a.name, a.status, a.status_since].join()).sort()]);
    if (states !== this.placedFor) {
      this.placedFor = states;
      this.placed = (team ? leadFirst(task, agents, order) : inDraggedOrder(mine, order)).map((a) => a.name);
    }
    const open = expanded ? inDraggedOrder(mine, this.placed) : [];
    const rows = cached(this.rows, open.map((a) => a.name), (name) => new Row(name, this.actions, task.id));
    open.forEach((agent, i) => rows[i].update(agent, agent.name === ctx.activeAgent, ctx.now, agentLabel(agent), ctx.waits.get(agent.name), team && i === 0));
    syncChildren(this.agentBox, rows.map((r) => r.element));
  }
}

/** A folder with tasks, or one just picked that has none yet. Collapsing is kept only in memory. */
class ProjectView {
  readonly element = el("div", "project");
  private readonly head = el("div", "project-row");
  private readonly arrow = el("span", "project-arrow");
  private readonly name = el("span", "project-name");
  /** How many of its conversations wait, while it is folded; unfolded, their rows say so. */
  private readonly count = el("span", "wait-count");
  private readonly list = el("div", "project-tasks");
  private readonly emptyNote = el("div", "project-empty-note", tr("还没有任务，点 + 新建", "No tasks yet. Click + to create one"));
  private readonly tasks = new Map<string, TaskView>();
  private readonly past = el("details", "past-tasks");
  private readonly pastList = el("div", "past-tasks-list");
  private readonly pastViews = new Map<string, PastTaskView>();

  constructor(
    private readonly actions: SidebarActions,
    private readonly path: string,
    toggle: () => void,
    private readonly render: () => void,
  ) {
    this.element.dataset.projectPath = path;
    this.list.dataset.projectPath = path;
    this.arrow.innerHTML = chevron;
    const add = el("button", "icon-btn project-add");
    add.innerHTML = plus;
    add.title = tr("在这个项目里新建任务", "New task in this project");
    add.setAttribute("aria-label", add.title);
    add.addEventListener("click", (e) => {
      e.stopPropagation();
      actions.requestNewTask(add, path);
    });
    // Only a folder with no task yet can be removed; it was only picked, so there is nothing to lose.
    const remove = el("button", "icon-btn project-remove");
    remove.innerHTML = cross;
    remove.title = tr("从侧栏移除这个空文件夹", "Remove this empty folder from the sidebar");
    remove.setAttribute("aria-label", remove.title);
    remove.addEventListener("click", (e) => {
      e.stopPropagation();
      actions.removeEmptyFolder(path);
    });
    this.head.append(this.arrow, this.name, remove, add, this.count);
    this.head.addEventListener("click", toggle);
    const pastTitle = el("summary", "past-tasks-title", tr("历史任务", "Past Tasks"));
    const all = el("button", "past-show-all", tr("显示全部任务", "Show All Tasks"));
    all.type = "button";
    all.addEventListener("click", () => this.actions.showAllTasks?.());
    this.past.append(pastTitle, this.pastList, all);
    this.past.hidden = true;
    this.element.append(this.head, this.emptyNote, this.list, this.past);
    // A conversation dropped on a folder with no task yet starts that folder's first task (用户 11-23).
    this.element.addEventListener("dragover", (e) => {
      if (!this.element.classList.contains("no-tasks") || draggedAgent(e) === null) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
      this.element.classList.add("drop-target");
    });
    this.element.addEventListener("dragleave", (e) => {
      if (!this.element.contains(e.relatedTarget as Node | null)) this.element.classList.remove("drop-target");
    });
    this.element.addEventListener("drop", (e) => {
      this.element.classList.remove("drop-target");
      if (!this.element.classList.contains("no-tasks")) return;
      const name = e.dataTransfer?.getData(AGENT_MIME) || getPanelData()?.panelId;
      if (!name || !getAgents().some((a) => a.name === name)) return;
      e.preventDefault();
      e.stopPropagation();
      actions.moveAgentToFolder(name, path);
    });
  }

  /** `Sidebar.listed`. */
  listed(id: string): readonly string[] | undefined {
    return this.tasks.get(id)?.placed;
  }

  update(project: Project, collapsed: boolean, ctx: Ctx): void {
    setText(this.name, project.name);
    // A folder just picked for a new task, with no task in it yet (see `withPickedFolders`).
    const empty = project.tasks.length === 0;
    this.element.classList.toggle("no-tasks", empty);
    this.emptyNote.hidden = !empty;
    this.head.title = this.path;
    this.element.classList.toggle("collapsed", collapsed);
    const waits = collapsed ? [...ctx.waits.values()].filter((w) => w.task.project === this.path) : [];
    paintCount(this.count, waits);
    this.count.title = waitingText(waits.length);
    this.count.setAttribute("aria-label", this.count.title);
    const active = project.tasks.filter(task => !this.actions.isPastTask?.(task.id));
    const historical = project.tasks.filter(task => this.actions.isPastTask?.(task.id));
    const views = cached(this.tasks, active.map((t) => t.id), (id) =>
      new TaskView(this.actions, active.find((t) => t.id === id)!, this.render),
    );
    active.forEach((t, i) => views[i].update(t, ctx));
    const pastViews = cached(this.pastViews, historical.map(task => task.id), id => new PastTaskView(historical.find(task => task.id === id)!, {
      returnPastTask: id => this.actions.returnPastTask?.(id),
      resumePastMember: (task, agent) => this.actions.resumePastMember?.(task, agent) ?? Promise.reject(new Error("Resume Original Conversation is unavailable")),
      revealPath: path => this.actions.revealPath(path),
    }));
    historical.forEach((task, i) => pastViews[i].update(task, getAgents()));
    syncChildren(this.pastList, pastViews.map(view => view.element));
    this.past.hidden = historical.length === 0;
    const focused = this.list.querySelector<HTMLButtonElement>(".task-reorder-handle:focus");
    syncChildren(this.list, views.map((v) => v.element));
    if (focused?.isConnected && document.activeElement !== focused) focused.focus({ preventScroll: true });
  }
}

/** What the sidebar shows when nothing is searched for. */
export type SidebarView = "projects" | "waiting";

/** The sidebar, and the buttons of the icon strip beside it that are its own (main.ts places them there). */
export class Sidebar {
  readonly element = el("aside", "sidebar");
  /** The strip's first button stands for the projects, the bell for Waiting for you; main.ts says what a press does. */
  readonly projectsButton = el("button", "icon-btn side-toggle");
  readonly bell = el("button", "icon-btn waiting-bell");
  private readonly bellCount = el("span", "wait-count bell-count");
  /** As the person chose it: only `show` changes it, so no arriving question, answer, opened chat or changed task does. */
  private view: SidebarView = "projects";
  private readonly headerCat = el("button", "header-cat");
  private readonly catImage = el("img", "header-cat-portrait");
  /** The strip's Progress, pinned roles and bots: the part of it that scrolls. */
  readonly botSection = el("div", "resident-section");
  /** None until `setShownRoles`: a new user's 我的 Bot starts empty, so nothing shows before the choice is read. */
  private shownRoles = new Set<Role>();
  private roleSaves = this.newRoleSaves([]);
  /** False while the saved roles could not be read: nothing is written over them until a read succeeds. */
  private rolesKnown = true;
  /** The read that recovers them, shared by every change made while it runs. */
  private recovering: Promise<boolean> | null = null;
  /** Repaints the picker shown last with the roles as saved (`rolesSettled`). */
  private pickerFollow: ((roles: readonly PickerRole[]) => void) | null = null;
  /** `<home>/bots`: every resident bot's folder is in it (`setBotsRoot`). */
  private botsRoot: string | null = null;
  private readonly botRows = el("div", "resident-bots");
  /** Each bot button's held-messages mark and what it says, by the bot's folder. */
  private readonly botHeld = new Map<string, { mark: HeldMark; name: string; purpose: string }>();
  private bots: readonly ResidentBot[] = [];
  private readonly waitingNone = el("div", "search-empty", tr("没有事在等你", "Nothing is waiting for you"));
  // One of these three shows at a time. Each scrolls by itself, so it is found again where it was left.
  private readonly waitingBox = el("div", "side-scroll waiting");
  private readonly projectBox = el("div", "side-scroll projects");
  private readonly results = el("div", "side-scroll search-results");
  /** Errors, one notice each (see `withNotice`); the box itself has no frame. */
  private readonly errorBox = el("div", "sidebar-errors");
  private errors: Notice[] = [];
  private nextErrorId = 0;
  private readonly noticeBox = el("div", "sidebar-error");
  private readonly waitingRows = new Map<string, WaitingRow>();
  /** The two headings in 在等你, over approvals and questions, and over finished turns, each with its rows, and the sign-offs, as
   *  they were when the list was last free to move (`render`). A heading without rows is not there. */
  private readonly groups = [tr("需要你", "Needs you"), tr("做完了", "Finished")]
    .map((title) => ({ heading: el("div", "wait-group", title), rows: [] as WaitingRow[] }));
  private signoffs: readonly SignoffRow[] = [];
  /** The pointer is over Waiting for you. */
  private pointed = false;
  private readonly signoffViews = new Map<string, SignoffRowView>();
  private readonly signoffLabel = el("div", "wait-group", tr("等你签字", "Awaiting your sign-off"));
  /** Where and how the master signs, said once for all the sign-off rows. */
  private readonly signoffHow = signoffHowLine();
  /** "Show all N" / "Show fewer" under the sign-off rows, when there are more than `SIGNOFFS_SHOWN`. */
  private readonly signoffMore = el("button", "signoff-more");
  private signoffsAll = false;
  private readonly readAll = el("button", "wait-read-all", tr("全部标为已读", "Mark all read"));
  private readonly projectViews = new Map<string, ProjectView>();
  private readonly collapsed = new Set<string>();
  private activeName: string | null = null;
  /** What is new in each task's record since it was last looked at (#373). */
  private fresh: ReadonlyMap<string, number> = new Map();
  readonly newButton = el("button", "icon-btn new-task");
  private readonly progressButton = el("button", "icon-btn");
  private readonly pinned: Record<Role, PinnedRow>;
  private readonly searchInput = el("input", "side-search-input");
  private query = "";
  private hits: Hit[] = [];
  private readonly searchText = transcriptSearch(searchConversations, (hits) => {
    this.hits = hits;
    this.render();
  }, reportError);
  /** Brings the current task's row into view when the current task changes (#423), and its icon if it is a role's or a
   *  bot's. */
  private readonly reveal: CurrentRowReveal;
  private readonly iconReveal = new CurrentRowReveal(this.botSection, () => Array.from(this.botSection.querySelectorAll<HTMLElement>(".pm-row.active")));
  /** `actions` for the projects' rows: what a row opens is first told to `reveal` as the task it asked for, so a
   *  click there does not scroll the list (#491). The rows of Waiting for you and of a search keep `actions`: what they
   *  opened is brought into view when the projects are shown again. */
  private readonly listActions: SidebarActions;

  constructor(private readonly actions: SidebarActions) {
    this.listActions = {
      ...actions,
      selectTask: (id) => { this.reveal.picked(id); actions.selectTask(id); },
      focusAgent: (taskId, name) => { this.reveal.picked(taskId); actions.focusAgent(taskId, name); },
    };
    const header = el("div", "sidebar-head");
    // "deep": a press anywhere in the row moves the window, gaps between the buttons included; the buttons still
    // click, because Tauri's drag script never drags from a button.
    header.dataset.tauriDragRegion = "deep";
    const brand = el("span", "brand", "Shifu");
    // The acceptance copy calls itself "Shifu 测试", so it is never taken for the real one.
    appName().then((n) => (brand.textContent = n)).catch(reportError);
    this.catImage.alt = "";
    this.catImage.draggable = false;
    const savedCat = localStorage.getItem(HEADER_CAT_KEY);
    this.catImage.src = botPortraits[savedCat === "calico" || savedCat === "tuxedo" ? savedCat : "tabby"];
    this.headerCat.type = "button";
    this.headerCat.title = tr("我的 Bot", "My Bots");
    this.headerCat.setAttribute("aria-label", this.headerCat.title);
    this.headerCat.setAttribute("aria-haspopup", "dialog");
    this.headerCat.append(this.catImage);
    this.headerCat.addEventListener("click", () => void this.showBots().catch(reportError));
    header.append(this.headerCat, brand, this.newButton);
    this.newButton.title = tr("新建任务  ⌘N", "New Task  ⌘N");
    this.newButton.setAttribute("aria-label", tr("新建任务", "New Task"));
    this.newButton.innerHTML = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><path d="M8 3v10M3 8h10"/></svg>';
    this.newButton.addEventListener("click", () => actions.requestNewTask(this.newButton));
    this.projectsButton.innerHTML = SIDEBAR_ICON;
    this.projectsButton.setAttribute("aria-label", tr("项目", "Projects"));
    this.bell.innerHTML = BELL_ICON;
    this.bellCount.setAttribute("aria-hidden", "true");
    this.bell.append(this.bellCount);
    this.signoffMore.type = "button";
    this.signoffMore.addEventListener("click", () => {
      const held = document.activeElement === this.signoffMore;
      this.signoffsAll = !this.signoffsAll;
      this.render();
      // The rows it shows come before it: with the keyboard here, it goes to the first of them, so Tab does not skip
      // them. Folding takes rows from above it: it is brought back into view.
      const first = this.signoffsAll && held ? this.waitingBox.querySelectorAll<HTMLElement>(".signoff-open")[SIGNOFFS_SHOWN] : undefined;
      if (first) first.focus();
      else if (!this.signoffsAll) this.signoffMore.scrollIntoView?.({ block: "nearest" });
    });
    this.progressButton.innerHTML = PROGRESS_ICON;
    describe(this.progressButton, tr("进度", "Progress"), "");
    this.progressButton.addEventListener("click", () => actions.showProgress());
    this.pinned = {
      pm: new PinnedRow(actions, "pm", tr("项目经理", "Project Manager"), tr("常驻的助理：问它哪些在等你、某件事做到哪了，也能替你给某个对话传话", "Your resident assistant: ask what's waiting for you or how something is going; it can also pass a message to a conversation"),
        () => void this.setRoleShown("pm", false)),
      daily: new PinnedRow(actions, "daily", tr("每日分析", "Daily Analysis"), tr("汇总各项目推进与阻碍；安全、云机和用量报告需自行配置来源", "Sums up each project's progress and blockers; security, cloud machine and usage reports need their sources set up"),
        () => void this.setRoleShown("daily", false)),
    };
    // Hidden until its folder is known (an older backend without the role leaves it hidden).
    this.pinned.daily.element.hidden = true;
    this.botSection.append(this.progressButton, this.pinned.pm.element, this.pinned.daily.element, this.botRows);
    // Its rows answer in one tap: a press right after they moved under the pointer sends nothing (#457).
    watchRows(this.waitingBox, [this.waitingBox]);
    addDraftSource(() => [...this.waitingRows.values()].flatMap((row) => row.drafts));
    // A notice to keep quotes words that are nowhere else (attacherror.ts).
    addDraftSource(() => this.errors.filter((notice) => notice.keep).map(({ id, text }) =>
      ({ field: "notice", of: String(id), label: tr("侧栏通知里引用的回复", "the reply quoted in a sidebar notice"), text })));
    this.waitingBox.addEventListener("focusout", this.draftMoved);
    this.waitingBox.addEventListener("pointerenter", () => { this.pointed = true; this.render(); });
    this.waitingBox.addEventListener("pointerleave", () => { this.pointed = false; this.render(); });
    // The second click of a double click is for what the first went down on, a button or else a row: not for what lay under
    // that, or has come out over it since (style.css `.wait-actions`). A first click that only brought the window to the front
    // is not known here.
    const on = (e: Event) => (e.target as Element).closest("button, .wait-row");
    let first: Element | null | undefined;
    document.addEventListener("mousedown", (e) => { if (e.detail < 2) first = on(e); }, true);
    window.addEventListener("blur", () => { first = undefined; });
    this.waitingBox.addEventListener("click", (e) => {
      if (e.detail < 2 || first === undefined || first === on(e)) return;
      e.preventDefault();
      e.stopPropagation();
    }, true);
    // Bound, as a row's own press is (onetap.ts), to the finished turns that were on screen when it began: to their names
    // and waits, as a title can change under it.
    const finished = () => JSON.stringify(this.finishedTurns(), ["name", "kind", "session_id", "status", "status_since", "wait_id", "wait_kind", "turn_done", "waiting_for", "last_message"]);
    this.readAll.type = "button";
    this.groups[1].heading.append(this.readAll);
    bindPress(this.readAll, finished);
    this.readAll.addEventListener("click", (e) => {
      const keyboard = document.activeElement === this.readAll;
      const pressed = takePress(this.readAll, e);
      if (pressed === MOVED) return reportNotice(tr("列表刚刚变了，没有标记", "The list just changed. Nothing was marked read."));
      markRead(JSON.parse(pressed ?? finished()));
      // The button goes with the rows, which would leave the keyboard nowhere.
      if (keyboard && !this.finishedTurns().length) this.bell.focus();
    });
    this.reveal = new CurrentRowReveal(this.projectBox, (id) => {
      const task = this.projectBox.querySelector(`.task[data-task-id="${CSS.escape(id)}"]`);
      // A role's or a resident bot's task has no row here.
      if (!task) return [];
      const lines = Array.from(task.querySelectorAll<HTMLElement>(":scope > .task-row, :scope > .task-solo"));
      // In a folded project, its heading stands for the task.
      if (lines.some((line) => line.offsetHeight > 0)) return lines;
      const project = task.closest<HTMLElement>(".project")?.querySelector<HTMLElement>(":scope > .project-row");
      return project ? [project] : [];
    });
    this.errorBox.hidden = true;
    this.noticeBox.hidden = true;
    this.noticeBox.setAttribute("role", "alert");
    this.element.append(header, this.searchBar(), this.results, this.waitingBox, this.projectBox, this.noticeBox, this.errorBox);
    bindSidebarReorder(this.projectBox, this.projectBox, actions.reorderProject, actions.reorderTask);

    subscribe(() => this.render());
    this.render();
    onError((m, keep) => this.showError(m, keep));
    // Wait times tick up without any event from the backend.
    whileShown(() => this.render(), REFRESH_AGE_MS);
  }

  /** Name, task, folder and what was said in each open conversation. ⌘K comes here. */
  private searchBar(): HTMLElement {
    const bar = el("div", "side-search");
    bar.innerHTML =
      '<svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><circle cx="6" cy="6" r="4.2"/><path d="M9.2 9.2l3 3"/></svg>';
    const input = this.searchInput;
    input.type = "search";
    input.placeholder = tr("搜索对话  ⌘K", "Search conversations  ⌘K");
    input.spellcheck = false;
    input.setAttribute("aria-label", tr("搜索对话", "Search conversations"));
    input.addEventListener("input", () => this.setQuery(input.value));
    input.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      if (e.key === "Escape") this.clearSearch();
      else if (e.key === "Enter") {
        (this.results.querySelector(".search-row") as HTMLElement | null)?.click();
      }
    });
    bar.append(input);
    return bar;
  }

  focusSearch(): void {
    this.searchInput.focus();
    this.searchInput.select();
  }

  /** What is under the search field now. */
  get showing(): SidebarView | "results" {
    return this.query.trim() ? "results" : this.view;
  }

  /** The person asked for this view: it shows, in place of what a search found too. */
  show(view: SidebarView): void {
    this.view = view;
    this.clearSearch();
  }

  /** The view again, in place of what was found. */
  clearSearch(): void {
    this.searchInput.value = "";
    this.setQuery("");
    this.searchInput.blur();
  }

  private setQuery(query: string): void {
    this.query = query;
    this.hits = [];
    if (!query.trim()) this.results.replaceChildren();
    this.results.scrollTop = 0;
    this.render();
    this.searchText(query);
  }

  private pastSearch: { key: string; query: string; view: PastTaskView } | null = null;
  private renderResults(found: Found[]): void {
    if (this.pastSearch?.query !== this.query) this.pastSearch = null;
    const rows = found.map((f) => {
      const key = `${f.task.id}:${f.agent.name}`;
      if (this.actions.isPastTask?.(f.task.id) && this.pastSearch?.key === key) {
        this.pastSearch.view.update(f.task, getAgents());
        return this.pastSearch.view.element;
      }
      const row = el("div", "search-row");
      const head = el("div", "search-head");
      const name = el("span", "search-name");
      name.append(...highlight(agentLabel(f.agent), this.query));
      const mark = el("span", "row-mark-box");
      paintMark(mark, f.agent);
      head.append(mark, name);
      // A one-agent task is usually named after its agent; the same words twice say nothing.
      const taskName = taskLabel(f.task, getAgents());
      if (taskName !== agentLabel(f.agent)) {
        const task = el("span", "search-task");
        task.append(...highlight(taskName, this.query));
        head.append(task);
      }
      row.append(head);
      if (f.snippet) {
        const line = el("div", "search-snippet");
        line.append(...highlight(f.snippet, this.query));
        if (f.count > 1) line.append(el("span", "search-count", tr(` ${f.count} 处`, ` ${f.count} matches`)));
        row.append(line);
      }
      const past = !!this.actions.isPastTask?.(f.task.id);
      row.append(el("div", "search-task", `${projectName(f.task.project)}${past ? tr(" 历史任务", " Past Tasks") : ""}`));
      row.title = `${f.task.project}\n${f.agent.name}`;
      row.addEventListener("click", () => {
        if (past) {
          const detail = new PastTaskView(f.task, {
            returnPastTask: id => this.actions.returnPastTask?.(id),
            resumePastMember: (task, agent) => this.actions.resumePastMember?.(task, agent) ?? Promise.reject(new Error("Resume Original Conversation is unavailable")),
            revealPath: path => this.actions.revealPath(path),
          });
          detail.update(f.task, getAgents());
          this.pastSearch = { key, query: this.query, view: detail };
          detail.element.open = true;
          row.replaceWith(detail.element);
        } else this.actions.focusAgent(f.task.id, f.agent.name);
      });
      return row;
    });
    if (rows.length === 0) rows.push(el("div", "search-empty", tr("开着的对话里没找到", "No match in open conversations")));
    this.results.replaceChildren(...rows);
  }

  setBots(bots: readonly ResidentBot[]): void {
    const joined = bots.filter((bot) => bot.joined);
    this.bots = bots;
    const current = joined.find((bot) => bot.id === localStorage.getItem(HEADER_CAT_KEY));
    if (current) this.catImage.src = residentPortrait(current);
    this.botRows.replaceChildren();
    this.botHeld.clear();
    for (const bot of joined) {
      const row = el("button", "icon-btn pm-row resident-row");
      row.type = "button";
      row.dataset.project = bot.dir;
      const image = el("img", "resident-portrait");
      image.src = residentPortrait(bot);
      image.alt = "";
      image.draggable = false;
      const held = new HeldMark();
      this.botHeld.set(bot.dir, { mark: held, name: bot.name, purpose: bot.purpose });
      row.append(image, held.element);
      row.addEventListener("click", () => this.chatWithBot(bot, row));
      row.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        showMenu(e.clientX, e.clientY, [
          { label: tr("重命名", "Rename"), run: () => this.renameBot(bot, row) },
          removeItem(() => void this.actions.leaveBot(bot.id).then((bots) => this.setBots(bots)).catch(reportError)),
        ]);
      });
      this.botRows.append(row);
    }
    this.render();
  }

  /** Rename a bot as a conversation's row is renamed (`editInPlace`), in a field that floats beside its icon: the name
   *  alone is saved (its role and look stay as saved, `Bots::rename`), under the editor's name rule. The icon says the
   *  new name at once; a failed save puts the old one back and says why. */
  private renameBot(bot: ResidentBot, row: HTMLElement): void {
    if (!row.isConnected) return;
    const box = el("div", "popup bot-rename");
    const slot = el("span", "");
    box.append(slot);
    document.body.append(box);
    const called = (name: string) => {
      const said = this.botHeld.get(bot.dir);
      if (said) said.name = name;
      this.render();
    };
    editInPlace(slot, bot.name, (next) => {
      box.remove();
      if (next === null) return;
      const invalid = botNameError(next);
      if (invalid) return reportError(invalid);
      called(next);
      void this.saveBot(bot.id, () => this.actions.renameBot(bot.id, next))
        .catch((reason) => {
          called(bot.name);
          reportError(reason);
        });
    }, ["click", "dblclick", "contextmenu", "keydown", "keyup"]);
    const at = row.getBoundingClientRect();
    box.style.left = `${at.right + 4}px`;
    box.style.top = `${Math.min(at.top, window.innerHeight - box.offsetHeight - 4)}px`;
  }

  /** Saves a change to a bot (`write`) and shows what was saved. Its own task, while still named as the bot was,
   *  takes the new name too (where a task's name shows: search, Since you looked); a name the person gave the task
   *  stays. */
  private async saveBot(id: BotId, write: () => Promise<readonly ResidentBot[]>, saved?: () => void): Promise<readonly ResidentBot[]> {
    const before = this.bots.find((bot) => bot.id === id);
    const bots = await write();
    saved?.();
    this.setBots(bots);
    const after = bots.find((bot) => bot.id === id);
    const task = before && after && after.name !== before.name
      ? getTasks().find((t) => t.project === after.dir && !t.auto_name && t.name === before.name) : undefined;
    if (task && after) this.actions.renameTask(task.id, after.name);
    return bots;
  }

  /** Writes go one at a time; once none is left the rows show what was saved, so a failed write does not leave a
   *  role looking added (or removed). */
  private newRoleSaves(saved: readonly Role[]): RoleSaves<Role> {
    return new RoleSaves<Role>(saved, (roles) => this.actions.saveRoles(roles), (roles) => {
      this.shownRoles = new Set(roles);
      this.rolesSettled();
    }, reportError);
  }

  /** The rows changed to what is saved: the open picker (the one shown last) follows, whichever picker the change
   *  was made in. */
  private rolesSettled(): void {
    this.render();
    this.pickerFollow?.(this.pickerRoles());
  }

  /** The pinned roles in 我的 Bot: as saved, or as main.ts decided them the first time (`save`, then written). */
  setShownRoles(roles: readonly Role[], save = false): void {
    this.rolesKnown = true;
    this.shownRoles = new Set(roles);
    this.roleSaves = this.newRoleSaves(roles);
    if (save) void this.roleSaves.save(roles);
    this.rolesSettled();
  }

  /** The saved roles could not be read: none is shown, and a change waits for a successful read (`setRoleShown`), so
   *  a guess never replaces what is saved. */
  setRolesUnknown(): void {
    this.rolesKnown = false;
    this.shownRoles = new Set();
    this.rolesSettled();
  }

  /** Adds or removes a role; resolves once that is saved or has failed, the rows then showing what is saved. */
  private async setRoleShown(role: Role, shown: boolean): Promise<void> {
    if (!this.rolesKnown) {
      // One read for every change made meanwhile: each is applied after it, in the order made, to what it found.
      this.recovering ??= this.actions.loadRoles().then((read) => {
        this.recovering = null;
        if (read) this.setShownRoles(read.roles, read.save);
        else reportError(tr("读不到「我的 Bot」的设置，没有改动。", "Couldn't read your My Bots settings; nothing was changed."));
        return read !== null;
      });
      if (!(await this.recovering)) return;
    }
    const next = new Set(this.shownRoles);
    if (shown) next.add(role);
    else next.delete(role);
    this.shownRoles = next;
    this.render();
    await this.roleSaves.save(ROLES.filter((r) => next.has(r)));
  }

  /** The pinned role whose own folder `dir` is, if any. */
  roleOfDir(dir: string): Role | null {
    return ROLES.find((role) => this.pinned[role].dir === dir) ?? null;
  }

  setBotsRoot(dir: string): void {
    this.botsRoot = dir;
    this.render();
  }

  /** The folders that belong to a pinned role or a resident bot rather than to the user's own work: their tasks
   *  are not projects, New Task never offers them, and the first-run guide does not count them (#313). Removed
   *  bots and hidden roles still own their folders; a bot is told by its path even when its profile is unreadable. */
  ownedDirs(): OwnedDirs {
    return { roles: [this.pinned.pm.dir, this.pinned.daily.dir, ...this.bots.map((bot) => bot.dir)], botsRoot: this.botsRoot };
  }

  /** 项目经理 always; 每日分析 once its folder is known. */
  private pickerRoles(): PickerRole[] {
    // Not offered (teamdaily.ts), 每日分析 is listed only while it is in 我的 Bot, to take it off.
    return Object.values(this.pinned).filter((row) => row.role === "pm" || (row.dir !== null && teamDailyOffered(this.shownRoles.has(row.role)))).map((row) => ({
      id: row.role, name: row.name, purpose: row.description, icon: ROLE_ICONS[row.role], joined: this.shownRoles.has(row.role),
    }));
  }

  private async showBots(): Promise<void> {
    if (!this.bots.length) this.setBots(await this.actions.listBots());
    showBotPicker(this.headerCat, this.bots, this.pickerRoles(), {
      leave: async (id) => {
        const bots = await this.actions.leaveBot(id);
        this.setBots(bots);
        return bots;
      },
      // Resolves with the roles as saved, so the open picker shows a failed Add as not added, ready to try again.
      setRole: async (id, joined) => {
        await this.setRoleShown(id as Role, joined);
        return this.pickerRoles();
      },
      openRole: (id, opener) => this.actions.openRole(id as Role, opener),
      follow: (update) => (this.pickerFollow = update),
      join: async (id) => {
        const bots = await this.actions.joinBot(id);
        localStorage.setItem(HEADER_CAT_KEY, id);
        this.setBots(bots);
        return bots;
      },
      save: async (id, profile) => {
        return this.saveBot(id, () => this.actions.saveBot(id, profile), () => localStorage.setItem(HEADER_CAT_KEY, id));
      },
      chat: (id, anchor) => {
        const bot = this.bots.find((candidate) => candidate.id === id && candidate.joined);
        if (bot) this.chatWithBot(bot, anchor);
      },
    });
  }

  private chatWithBot(bot: ResidentBot, anchor: HTMLElement): void {
    this.catImage.src = residentPortrait(bot);
    localStorage.setItem(HEADER_CAT_KEY, bot.id);
    this.actions.openBot(bot, anchor);
  }

  setRoleDir(role: Role, dir: string): void {
    this.pinned[role].dir = dir;
    this.render();
  }

  setProgressActive(on: boolean): void {
    this.progressButton.classList.toggle("active", on);
  }

  /** What is new in each task's record since it was last looked at (#373). */
  setNewCounts(counts: ReadonlyMap<string, number>): void {
    const same = counts.size === this.fresh.size && [...counts].every(([id, n]) => this.fresh.get(id) === n);
    if (same) return;
    this.fresh = counts;
    this.render();
  }

  setActive(name: string | null): void {
    this.activeName = name;
    this.render();
  }

  /** A row that is only kept goes once nothing keeps it: its text was sent or cancelled, or left empty, or the pointer
   *  and the keyboard have left. */
  private readonly draftMoved = () => void setTimeout(() => this.render());

  /** The pointer is over Waiting for you, in the window in front. */
  private get pointing(): boolean {
    return this.pointed && isWindowFocused();
  }

  /** The rows of Waiting for you: `getWaitingList`, and any row that left it while it holds text not sent, whatever
   *  took it off. A question that is hidden as it was read keeps its row too, so that reading moves nothing under the
   *  person's hand: while the pointer is over them and the window is in front, or while the keyboard is in
   *  Waiting for you, on a button (not where a click left the focus) or in a text field. Such rows are not waiting, so
   *  the badge, ⌘J and the daily nudge, which read the list, leave them out. */
  private shownWaiting(): Waiting[] {
    const list = getWaitingList();
    const off = [...this.waitingRows].filter(([name]) => !list.some((w) => w.agent.name === name));
    if (!off.length) return list;
    const focused = document.activeElement;
    const held = this.pointing || (this.waitingBox.contains(focused) && focused!.matches("input, :focus-visible"));
    const read = held ? getWaitingList(false) : [];
    const kept = off.flatMap(([name, row]) => read.find((w) => w.agent.name === name)
      ?? (row.hasDraft || row.sending || row.retyping ? row.kept() : []));
    return kept.length ? inWaitingOrder([...list, ...kept]) : list;
  }

  /** The finished turns that have a row under "Finished", for Mark all read. */
  private finishedTurns(): AgentView[] {
    return getWaitingList().map((w) => w.agent).filter((agent) => waitingGroup(agent) === "new" && this.groups[1].rows.includes(this.waitingRows.get(agent.name)!));
  }

  /** Which view shows (none with the sidebar hidden or during a search), and how many conversations wait: the Dock
   *  badge's number, amber when one of them is stopped at an approval. */
  paintStrip(): void {
    const hidden = document.body.classList.contains("side-hidden");
    const { showing } = this;
    this.projectsButton.setAttribute("aria-pressed", String(!hidden && showing === "projects"));
    this.projectsButton.title = showing === "waiting" ? tr("项目", "Projects")
      : hidden ? tr("显示侧栏  ⌘B", "Show Sidebar  ⌘B") : tr("隐藏侧栏  ⌘B", "Hide Sidebar  ⌘B");
    this.bell.setAttribute("aria-pressed", String(!hidden && showing === "waiting"));
    const waits = getWaitingList();
    describe(this.bell, waits.length ? waitingText(waits.length) : tr("在等你", "Waiting for you"), "");
    paintCount(this.bellCount, waits);
  }

  /** The conversations of a task in the order its rows have on screen; undefined for a task without rows here. */
  listed(id: string): readonly string[] | undefined {
    for (const project of this.projectViews.values()) {
      const order = project.listed(id);
      if (order) return order;
    }
    return undefined;
  }

  refreshPastTasks(): void { this.render(); }

  private render(): void {
    const waiting = this.shownWaiting();
    const listed = getWaitingList();
    this.headerCat.dataset.state = listed.length ? "waiting"
      : getAgents().some((agent) => agent.status === "running") ? "working" : "idle";
    this.paintStrip();
    this.results.hidden = this.showing !== "results";
    this.waitingBox.hidden = this.showing !== "waiting";
    this.projectBox.hidden = this.showing !== "projects";
    this.pointed &&= !this.waitingBox.hidden;
    // Nothing in Waiting for you moves up while the pointer is over it: until it leaves, a row that goes leaves its place
    // empty, no other comes, and none gets smaller. One that now asks something longer grows, and one that opens a field or
    // says something, so that it never lies over the next: the rows below move down then, and take no press for a moment
    // (onetap.ts). Unless everything in it is gone, but for a row being pressed.
    const held = this.pointing && (this.signoffs.length > 0 || waiting.some((w) => this.waitingRows.has(w.agent.name)) || !!this.waitingBox.querySelector(".wait-row:active"));
    this.pinned.pm.element.hidden = !this.shownRoles.has("pm");
    this.pinned.daily.element.hidden = this.pinned.daily.dir === null || !this.shownRoles.has("daily");
    for (const role of ROLES) this.pinned[role].update(getCurrentId());
    const currentProject = getTasks().find((task) => task.id === getCurrentId())?.project;
    this.botSection.querySelectorAll<HTMLElement>(".resident-row").forEach((row) => {
      row.classList.toggle("active", row.dataset.project === currentProject);
      const shown = this.botHeld.get(row.dataset.project ?? "");
      if (!shown) return;
      const held = heldIn(row.dataset.project ?? null, nowSecs());
      shown.mark.set(held.count, held.text);
      describe(row, shown.name, held.text, shown.purpose, held.text);
    });
    this.iconReveal.rendered(getCurrentId());
    // Folded again once no more than SIGNOFFS_SHOWN are left (none while they are hidden in Appearance), also while a
    // search hides the list.
    if (!held) this.signoffs = getSignoffRows();
    if (this.signoffs.length <= SIGNOFFS_SHOWN) this.signoffsAll = false;
    if (this.showing === "results") {
      this.renderResults(findAgents(this.query, getTasks(), getAgents(), this.hits));
      return;
    }
    const ctx: Ctx = { now: nowSecs(), currentId: getCurrentId(), activeAgent: this.activeName, fresh: this.fresh,
      waits: new Map(listed.map((w) => [w.agent.name, w])) };
    if (!held) {
      const rows = cached(this.waitingRows, waiting.map((w) => w.agent.name), (name) => new WaitingRow(this.actions, waiting.find((w) => w.agent.name === name)!, this.draftMoved));
      this.groups.forEach((group, finished) => { group.rows = rows.filter((_, i) => (waitingGroup(waiting[i].agent) === "new") === !!finished); });
    }
    for (const [name, row] of this.waitingRows) {
      const shown = waiting.find((w) => w.agent.name === name);
      row.element.classList.toggle("gone", !shown);
      if (shown) row.update(shown, ctx.now);
      else row.leave();
    }
    for (const { heading, rows } of this.groups) heading.classList.toggle("gone", rows.every((row) => row.element.matches(".gone")));
    const signoffs = this.signoffsAll ? this.signoffs : this.signoffs.slice(0, SIGNOFFS_SHOWN);
    const signoffViews = cached(this.signoffViews, signoffs.map((s) => s.task.id), (id) => new SignoffRowView(this.actions, signoffs.find((s) => s.task.id === id)!));
    signoffs.forEach((s, i) => signoffViews[i].update(s, ctx.now));
    const children: HTMLElement[] = this.groups.flatMap(({ heading, rows }) => rows.length ? [heading, ...rows.map((row) => row.element)] : []);
    if (!children.length && !signoffs.length) children.push(this.waitingNone);
    // Read-only, after everything that can be answered here.
    if (signoffs.length) children.push(this.signoffLabel, this.signoffHow, ...signoffViews.map((v) => v.element));
    if (this.signoffs.length > SIGNOFFS_SHOWN) {
      const more = this.signoffsAll ? tr("收起", "Show fewer") : tr(`显示全部 ${this.signoffs.length} 个`, `Show all ${this.signoffs.length}`);
      setText(this.signoffMore, more);
      this.signoffMore.setAttribute("aria-expanded", String(this.signoffsAll));
      children.push(this.signoffMore);
    }
    // A row that moves up the list is put in again, which takes the keyboard from the text being typed in it.
    const typing = this.waitingBox.contains(document.activeElement) ? document.activeElement as HTMLElement : null;
    syncChildren(this.waitingBox, children);
    if (typing?.isConnected && document.activeElement !== typing) typing.focus({ preventScroll: true });
    // The least height a row has, the most it had so far, read from all before it is set on one.
    const rows = [...this.waitingRows.values()].map((row) => row.element);
    const heights = rows.map((row) => this.pointing ? heldHeight(row) : "");
    rows.forEach((row, i) => { row.style.minHeight = heights[i]; });

    const projects = this.shownProjects();
    const views = cached(this.projectViews, projects.map((p) => p.path), (path) =>
      new ProjectView(this.listActions, path, () => this.toggle(path), () => this.render()),
    );
    projects.forEach((p, i) => views[i].update(p, this.collapsed.has(p.path), ctx));
    syncChildren(this.projectBox, views.map((v) => v.element));
    // Told only while the projects show: a change made meanwhile is new to it when the person comes back to them.
    if (this.showing === "projects") this.reveal.rendered(ctx.currentId);
  }

  /** Project folders in sidebar order, excluding resident bot folders. */
  shownProjects(): Project[] {
    const owned = this.ownedDirs();
    const projects = projectsOf(ownTasks(getTasks(), owned), getProjectOrder(), getTaskOrder(), getPinnedTasks());
    return withPickedFolders(projects, getPickedFolders().filter((path) => !isOwnedDir(path, owned)));
  }

  private toggle(path: string): void {
    if (!this.collapsed.delete(path)) this.collapsed.add(path);
    this.render();
  }

  /** A problem that lasts until the user fixes it outside the app; unlike an error it does not fade. */
  /** `info`: a heads-up rather than a problem, shown in the ordinary text colour. */
  setNotice(message: string, actions: { label: string; run: () => Promise<void> }[] = [], info = false): void {
    this.noticeBox.classList.toggle("sidebar-notice", info);
    this.noticeBox.replaceChildren(message);
    const row = el("div", "notice-actions");
    for (const action of actions) {
      const button = el("button", "notice-action", action.label);
      button.addEventListener("click", () => {
        button.disabled = true;
        void action.run().then(() => (this.noticeBox.hidden = true), (error) => {
          button.disabled = false;
          this.showError(String(error));
        });
      });
      row.append(button);
    }
    if (actions.length) this.noticeBox.append(row);
    this.noticeBox.hidden = false;
  }

  /** Each error is its own notice, gone after `ERROR_SHOW_MS` or its ×, one to `keep` only with its ×; a later one no
   *  longer hides it. */
  private showError(message: string, keep?: boolean): void {
    const id = ++this.nextErrorId;
    this.errors = withNotice(this.errors, message, id, keep);
    // Not while the pointer is over Waiting for you: scrolled to its end, it would move into the room this one leaves.
    const drop = () => void (this.pointing ? window.setTimeout(drop, ERROR_SHOW_MS) : this.dropError(id));
    if (!keep) window.setTimeout(drop, ERROR_SHOW_MS);
    this.renderErrors();
    // Not below notices that stay until they are closed: it goes by itself, seen or not.
    if (!keep) this.errorBox.scrollTop = this.errorBox.scrollHeight;
  }

  private dropError(id: number): void {
    const left = this.errors.filter((n) => n.id !== id);
    if (left.length === this.errors.length) return;
    this.errors = left;
    this.renderErrors();
  }

  private renderErrors(): void {
    this.errorBox.replaceChildren(...this.errors.map((notice) => {
      const item = el("div", "sidebar-error");
      const close = el("button", "sidebar-error-close", "×");
      close.title = tr("关闭", "Close");
      close.setAttribute("aria-label", close.title);
      close.addEventListener("click", () => this.dropError(notice.id));
      item.append(el("span", "", notice.text), close);
      return item;
    }));
    this.errorBox.hidden = this.errors.length === 0;
  }
}
