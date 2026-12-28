import { pastTasksOpenDeliverable, taskRecord } from "./api";
import { agentLabel, type AgentView } from "./format";
import { tr } from "./i18n";
import { deliverableLinks, originalResumeOffered } from "./pasttasks";
import { reportError } from "./store";
import { taskLabel, type Task } from "./tasks";

export interface PastActions {
  returnPastTask(id: string): void;
  resumePastMember(task: Task, agent: AgentView): Promise<void>;
  revealPath(path: string): void;
}
function el<K extends keyof HTMLElementTagNameMap>(tag: K, text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.textContent = text;
  return node;
}

/** Expanding a Past Task reads existing task records only. It never selects the task or marks it read. */
export class PastTaskView {
  readonly element = el("details");
  private readonly summary = el("summary");
  private readonly body = el("div");
  private task: Task;
  private agents: readonly AgentView[] = [];
  private loaded = false;
  constructor(task: Task, private readonly actions: PastActions) {
    this.task = task;
    this.element.className = "past-task";
    this.element.dataset.pastTaskId = task.id;
    this.body.className = "past-task-detail";
    this.element.append(this.summary, this.body);
    this.element.addEventListener("toggle", () => {
      if (!this.element.open || this.loaded) return;
      this.loaded = true;
      void this.load();
    });
  }
  update(task: Task, agents: readonly AgentView[]): void {
    this.task = task;
    this.agents = agents;
    this.summary.textContent = taskLabel(task, agents);
    this.summary.title = `${task.project}\n${task.id}`;
  }
  private button(text: string, run: () => void): HTMLButtonElement {
    const button = el("button", text);
    button.type = "button";
    button.addEventListener("click", run);
    return button;
  }
  private async load(): Promise<void> {
    const task = this.task;
    const note = el("p", tr("读取中…", "Loading…"));
    const back = this.button(tr("移回任务列表", "Return to Task List"), () => this.actions.returnPastTask(task.id));
    const locate = this.button(tr("在 Finder 中显示", "Show in Finder"), () => this.actions.revealPath(task.project));
    const members = el("div");
    members.className = "past-task-members";
    for (const name of task.agents) {
      const agent = this.agents.find(agent => agent.name === name);
      const row = el("div");
      row.append(el("span", agent ? agentLabel(agent) : name));
      if (agent && originalResumeOffered(agent.kind, localStorage)) {
        const resume = this.button(tr("接回原对话", "Resume Original Conversation"), () => {
          resume.disabled = true;
          void this.actions.resumePastMember(task, agent).catch(error => {
            note.hidden = false;
            note.textContent = tr("尚未确认接回。原任务已回到任务列表。", "Resume is unconfirmed. The original task is back in the Task List.");
            reportError(error);
          }).finally(() => { resume.disabled = false; });
        });
        resume.disabled = !agent.session_id;
        row.append(resume);
      }
      members.append(row);
    }
    const record = el("div");
    const links = el("div");
    this.body.replaceChildren(back, locate, note, record, links, members);
    try {
      const events = await taskRecord(task.id);
      note.textContent = events.length ? "" : tr("没有已有交接记录。", "No existing handoff record.");
      note.hidden = events.length > 0;
      for (const event of events.filter(event => event.kind === "reported" || event.kind === "told" || event.kind === "signed").slice(-8).reverse()) {
        const item = el("p", event.text);
        item.className = "past-task-record";
        record.append(item);
      }
      const files = deliverableLinks(events.map(event => event.text).join("\n"));
      if (!files.length) links.append(el("p", tr("没有已有成果链接。可定位项目文件。", "No existing deliverable link. You can locate the project files.")));
      for (const file of files) {
        const open = this.button(tr("打开成果文件", "Open Deliverable"), () => {
          open.disabled = true;
          void pastTasksOpenDeliverable(file.path).catch(error => {
            note.hidden = false;
            note.textContent = tr(`无法打开已有文件：${file.path}`, `Could not open the existing file: ${file.path}`);
            reportError(error);
          }).finally(() => { open.disabled = false; });
        });
        open.title = file.path;
        const row = el("div");
        row.append(el("span", file.label), open);
        links.append(row);
      }
    } catch (error) {
      note.hidden = false;
      note.textContent = tr("已有交接记录无法读取。可定位项目文件。", "The existing handoff record cannot be read. You can locate the project files.");
      reportError(error);
    }
  }
}
