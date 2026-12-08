import { createCloseButton, DefaultTab } from "dockview";
import { tr } from "./i18n";
import type { ITabRenderer, TabPartInitParameters } from "dockview";
import { agentRename, agentsList } from "./api";
import { type AgentView, agentLabel, displayKey, needsYou, STARTUP_CHECK_SECS, statusHint, statusLabel, statusLine } from "./format";
import { type MenuItem, showMenu } from "./menu";
import { specOf } from "./models";
import { pinItem, unreadItem } from "./marks";
import { findAgent, getAgentOrder, getAgents, getTasks, receiveAgents, reportError, subscribe } from "./store";
import { isTeam, taskAgents, taskLead, taskOfAgent } from "./tasks";

/** What ending does, said the same way here and in the sidebar. */
export const ENDS = (): string => tr("5 秒后结束并移除，期间可撤销", "Ends and removes it in 5s; you can undo until then");

/** 收起 is offered only where the agent has an open panel. */
export interface AgentMenuHooks {
  rename(): void;
  putAway?: () => void;
  end(): void;
  /** Make it its task's lead (#355). Offered only in a task of several conversations, to one that does not lead. */
  makeLead?: () => void;
}

/** The leads of the tasks of several conversations, worked out once per store state (the store replaces these
 *  lists rather than changing them): every open tab asks on every store change. */
let leads: { tasks: unknown; agents: unknown; orders: unknown; names: Set<string> } | null = null;

/** Whether `name` leads a Team task of several conversations: its tab says so (#386), as its sidebar row does. A
 *  Simple task has no lead (`isTeam`). */
export function leadsTeam(name: string): boolean {
  const tasks = getTasks();
  const agents = getAgents();
  const orders = getAgentOrder();
  if (leads?.tasks !== tasks || leads.agents !== agents || leads.orders !== orders) {
    const names = new Set<string>();
    for (const task of tasks) {
      if (!isTeam(task) || taskAgents(task, agents).length < 2) continue;
      const lead = taskLead(task, agents, orders[task.id]);
      if (lead) names.add(lead.name);
    }
    leads = { tasks, agents, orders, names };
  }
  return leads.names.has(name);
}

/** "Make Lead" when `name` shares its task and is not its lead. */
function leadItem(name: string, makeLead: (() => void) | undefined): MenuItem[] {
  const task = makeLead && taskOfAgent(getTasks(), name);
  // A Simple task has no lead (`isTeam`).
  if (task && !isTeam(task)) return [];
  if (!task || taskAgents(task, getAgents()).length < 2) return [];
  if (taskLead(task, getAgents(), getAgentOrder()[task.id])?.name === name) return [];
  return [{ label: tr("设为组长", "Make Lead"), hint: tr("其他对话向它汇报；能收消息的 Claude、Codex 对话会收到通知", "The others report to it; Claude and Codex conversations that can take a message are told"), run: makeLead! }];
}

/** A working agent takes two clicks to end; putting a panel away never ends it. */
function endItems(agent: AgentView, putAway: (() => void) | undefined, end: () => void): MenuItem[] {
  const who = specOf(agent.kind)?.name ?? tr("它", "it");
  const working = agent.status === "running" || agent.status === "needs_approval";
  const endIt: MenuItem = working
    ? { label: tr(`结束 ${who}`, `End ${who}`), hint: tr("它还在干活", "Still working"), confirmLabel: tr("确认结束", "Confirm End"), confirmHint: ENDS(), danger: true, run: end }
    : { label: tr(`结束 ${who}`, `End ${who}`), hint: ENDS(), danger: true, run: end };
  return putAway ? [putAwayItem(putAway), endIt] : [endIt];
}

function putAwayItem(run: () => void): MenuItem {
  return { label: tr("收起，继续运行", "Collapse, Keep Running"), hint: tr("会话留在原任务中，可以撤销收起", "The conversation stays in its task; you can undo"), run };
}

/** One right-click menu for an agent, the same on its tab and its sidebar row (Eddie 11-23).
 *  Splitting a tab off is done by dragging it (Eddie 11-22 dropped 移到下面/移到右边). */
export function agentMenuItems(name: string, hooks: AgentMenuHooks): MenuItem[] {
  const agent = findAgent(name);
  const items: MenuItem[] = [{ label: tr("重命名", "Rename"), run: hooks.rename }];
  items.push(...leadItem(name, hooks.makeLead), ...unreadItem(agent), ...pinItem(taskOfAgent(getTasks(), name)?.id));
  if (agent) items.push(...endItems(agent, hooks.putAway, hooks.end));
  else if (hooks.putAway) items.push(putAwayItem(hooks.putAway));
  return items;
}

/** Closing always offers to put the panel away or end its agent .
 *  Cmd+W only drops the panel.
 *  Right-click or double-click renames it; the name is kept on the agent, so the sidebar shows it too. */
export class AgentTab implements ITabRenderer {
  readonly element = document.createElement("div");
  private readonly dot = document.createElement("span");
  private readonly title = document.createElement("div");
  private unsubscribe: (() => void) | null = null;
  private startupTimer: number | undefined;
  private editing = false;

  constructor(
    private readonly closePanel: (id: string) => void,
    private readonly endAgent: (name: string) => void,
    private readonly makeLead: (name: string) => void,
  ) {
    // dv-default-tab brings dockview's own hover/active styling for the close button.
    this.element.className = "dv-default-tab agent-tab";
    this.dot.className = "dot";
    this.title.className = "dv-default-tab-content";
    const close = document.createElement("div");
    close.className = "dv-default-tab-action";
    close.setAttribute("role", "button");
    close.setAttribute("tabindex", "-1");
    close.setAttribute("aria-label", tr("收起或结束会话", "Collapse or end conversation"));
    close.setAttribute("title", tr("收起或结束会话", "Collapse or end conversation"));
    close.append(createCloseButton());
    this.element.append(this.dot, this.title, close);
  }

  init(params: TabPartInitParameters): void {
    const name: string = params.params?.agent ?? params.api.id;
    // Whose tab this is, for a click or key on it (workspace.ts `chosenTab`).
    this.element.dataset.agent = name;
    const close = this.element.querySelector(".dv-default-tab-action")!;
    close.addEventListener("pointerdown", (e) => e.preventDefault());
    const end = () => this.endAgent(name);
    const putAway = () => this.closePanel(name);
    close.addEventListener("click", (event) => {
      const e = event as MouseEvent;
      e.preventDefault();
      const agent = findAgent(name);
      if (!agent) return params.api.close();
      showMenu(e.clientX, e.clientY, endItems(agent, putAway, end));
    });
    this.element.addEventListener("dblclick", () => this.startEdit(name));
    this.element.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      showMenu(e.clientX, e.clientY, agentMenuItems(name, { rename: () => this.startEdit(name), putAway, end, makeLead: () => this.makeLead(name) }));
    });
    const paint = () => {
      window.clearTimeout(this.startupTimer);
      const agent = findAgent(name);
      const status = agent ? displayKey(agent) : "exited";
      this.dot.className = `dot s-${status}`;
      this.title.textContent = agent ? agentLabel(agent) : name;
      // The tab is the conversation's one place in the window (#386): who leads and who needs the person show here,
      // as they did on its chip. The mark is drawn from an attribute so the tab's text stays its name.
      const lead = !!agent && leadsTeam(name);
      this.element.classList.toggle("lead", lead);
      // In bold as the team bar's chip was: a Simple task has no team bar, and its tab is plain as before 0.4.17
      // (its dot still shows the state).
      const task = agent && taskOfAgent(getTasks(), name);
      const team = !!task && isTeam(task);
      this.element.classList.toggle("needs-you", team && needsYou(agent));
      if (lead) this.title.dataset.lead = tr("组长", "Lead");
      else delete this.title.dataset.lead;
      // The session name stays reachable for anyone who needs it (`shifu attach`, logs).
      const hint = statusHint(status);
      const who = lead ? `${name}${tr("（组长）", " (lead)")}` : name;
      // Its state and for how long, as its chip said it (#386); worked out again when the pointer comes onto it.
      const line = agent ? statusLine(agent, Math.floor(Date.now() / 1000)) : statusLabel(status);
      this.element.title = `${who}\n${line}${hint ? `${tr("：", ": ")}${hint}` : ""}`;
      // What a screen reader says on the focusable tab: its name, whether it leads, and its state, as the chip said.
      // dockview names it once from the panel title (the session name), which never changes after.
      this.element.closest(".dv-tab")?.setAttribute("aria-label",
        `${this.title.textContent}${lead ? tr("，组长", ", lead") : ""}${tr("，", ", ")}${statusLabel(status)}`);
      // The backend only emits when agents change; this deadline must also paint without a new callback.
      if (agent && status === "starting")
        this.startupTimer = window.setTimeout(paint, (agent.status_since + STARTUP_CHECK_SECS) * 1000 - Date.now());
    };
    this.unsubscribe = subscribe(paint);
    paint();
    this.element.addEventListener("pointerenter", paint);
    // Once dockview has put the tab in its header, so the header's name is set too.
    requestAnimationFrame(() => {
      if (this.unsubscribe) paint();
    });
  }

  /** Rename in place. Enter confirms, Esc cancels; the form lets WebKit tell a Pinyin pick from a plain Enter. */
  private startEdit(name: string): void {
    if (this.editing) return;
    this.editing = true;
    const shown = this.title.textContent ?? "";
    const form = document.createElement("form");
    form.className = "inline-form";
    const input = document.createElement("input");
    input.className = "task-edit";
    input.value = shown;
    form.append(input);
    // While typing, the tab must not be dragged or let dockview take the pointer (selecting text in the input).
    const dragHost = this.element.closest<HTMLElement>("[draggable]");
    const wasDraggable = dragHost?.draggable ?? false;
    if (dragHost) dragHost.draggable = false;
    for (const type of ["pointerdown", "mousedown", "dblclick", "contextmenu"])
      input.addEventListener(type, (e) => e.stopPropagation());
    this.title.replaceWith(form);
    input.focus();
    input.select();
    let done = false;
    const finish = (save: boolean) => {
      if (done) return;
      done = true;
      this.editing = false;
      if (dragHost) dragHost.draggable = wasDraggable;
      const label = input.value.trim();
      form.replaceWith(this.title);
      if (save && label && label !== shown) {
        this.title.textContent = label;
        void renameAgent(name, label);
      }
    };
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      finish(true);
    });
    input.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Escape" && !e.isComposing) finish(false);
    });
    input.addEventListener("blur", () => finish(true));
  }

  dispose(): void {
    this.unsubscribe?.();
    this.unsubscribe = null;
    window.clearTimeout(this.startupTimer);
  }
}

/** Keep Dockview's file tab, routing its close button through the same undo history. */
export class FileTab extends DefaultTab {
  constructor(private readonly closePanel: (id: string) => void) {
    super();
  }

  override init(params: TabPartInitParameters): void {
    super.init(params);
    this.element.querySelector(".dv-default-tab-action")!.addEventListener("click", (event) => {
      event.preventDefault();
      this.closePanel(params.api.id);
    }, true);
  }
}

/** Saves the name on the agent and reloads the list, so every place that shows the agent changes at once. */
export async function renameAgent(name: string, label: string): Promise<void> {
  try {
    await agentRename(name, label);
    receiveAgents(await agentsList());
  } catch (e) {
    reportError(e);
  }
}

