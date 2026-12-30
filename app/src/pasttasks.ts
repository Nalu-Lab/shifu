import { tr } from "./i18n";
import { findLinks } from "./links";
import type { AgentView } from "./format";
import type { Draft } from "./store";
import type { Task } from "./tasks";

export const PAST_TASKS_KEY = "shifu.past-tasks.v1";
/** Local per-kind opt-in until each native environment has Stage 2A acceptance evidence. */
export const ORIGINAL_RESUME_KINDS_KEY = "shifu.original-resume.opt-in-kinds.v1";
export function originalResumeOffered(kind: string, storage: Pick<globalThis.Storage, "getItem">): boolean {
  try {
    const allowed: unknown = JSON.parse(storage.getItem(ORIGINAL_RESUME_KINDS_KEY) ?? "[]");
    return Array.isArray(allowed) && allowed.every(item => typeof item === "string") && allowed.includes(kind);
  } catch { return false; }
}
/** A native look at a task (`app_session::past`): its mark now, what in it needs the person, and what could not be told
 *  this time. */
export interface PastCheck { fingerprint: string; reasons: string[]; unclear: string[] }
/** The task and the mark it was moved with. While its mark is that one, nothing has come to it since. */
interface Entry { id: string; fingerprint: string }
interface Preference { version: 1; entries: Entry[] }
type Storage = Pick<globalThis.Storage, "getItem" | "setItem">;

/** What the page knows of a task's members. Another view asks for one native look at that task, which alone says whether
 * it goes back to the list. Read marks and task selection are not in it: moving a current task must not move its focus. */
export function taskView(task: Task, agents: readonly AgentView[]): string {
  return JSON.stringify([[task.id, task.project, task.created_at, task.agents], task.agents.map(name => {
    const agent = agents.find(agent => agent.name === name);
    if (!agent) return null;
    return [agent.name, agent.kind, agent.cwd, agent.session_id, agent.rev, agent.status, agent.status_since,
      agent.wait_id, agent.wait_kind, agent.pending_question_ids, agent.pending_questions?.length ?? 0,
      agent.ask?.id, agent.held ? [agent.held.count, agent.held.since] : null, agent.pending_work,
      agent.snoozed_until, agent.progress?.run_id, agent.progress?.phase, agent.progress_error ? true : false];
  })]);
}

export function taskDrafts(task: Task, drafts: readonly Draft[]): Draft[] {
  return drafts.filter(draft => draft.text.trim() && (draft.of === task.id || task.agents.includes(draft.of)));
}

/** Local display preference only. No task, layout, unread mark or session is written here.
 *
 *  A task that was moved stays until something in that task needs the person or changes who is in it. The native check
 *  tells which it is, for the one task an event names; no event of another task asks for one. */
export class PastTasks {
  private entries = new Map<string, Entry>();
  /** The entries whose last look found nothing against them: only these are hidden. */
  private validated = new Set<string>();
  /** Each entry's view when a look at it was last asked for. */
  private seen = new Map<string, string>();
  /** The entries waiting for a look, each once however many events named it. */
  private waiting = new Set<string>();
  private looking: Promise<void> | null = null;
  private moves = new Set<{ id: string; overtaken: boolean }>();
  /** One native check at a time. */
  private checkTail: Promise<unknown> = Promise.resolve();
  private checked(id: string, kept: string | null): Promise<PastCheck> {
    const read = this.checkTail.then(() => this.check(id, kept));
    this.checkTail = read.catch(() => {});
    return read;
  }
  private enabled = true;
  constructor(private readonly storage: Storage, private readonly check: (id: string, kept: string | null) => Promise<PastCheck>, private readonly changed: () => void) {
    try {
      const saved: unknown = JSON.parse(storage.getItem(PAST_TASKS_KEY) ?? "null");
      if (!saved || typeof saved !== "object") return;
      const pref = saved as Preference;
      if (pref.version !== 1 || !Array.isArray(pref.entries) || pref.entries.length > 10000) return;
      const seen = new Set<string>();
      for (const entry of pref.entries) {
        if (!entry || typeof entry.id !== "string" || typeof entry.fingerprint !== "string" || seen.has(entry.id)) return;
        seen.add(entry.id);
      }
      this.entries = new Map(pref.entries.map(({ id, fingerprint }) => [id, { id, fingerprint }]));
    } catch { /* A lost or damaged preference shows every original task. */ }
  }
  has(id: string): boolean { return this.enabled && this.validated.has(id); }
  get showing(): boolean { return this.enabled; }
  setEnabled(enabled: boolean): void {
    this.enabled = enabled;
    this.changed();
  }
  private save(entries: Map<string, Entry>): void {
    this.storage.setItem(PAST_TASKS_KEY, JSON.stringify({ version: 1, entries: [...entries.values()] }));
    this.entries = entries;
  }
  returnToList(id: string): void {
    const next = new Map(this.entries);
    next.delete(id);
    // A write failure still restores visibility for this window and is reported to the caller.
    this.validated.delete(id);
    this.seen.delete(id);
    this.waiting.delete(id);
    try { this.save(next); } finally { this.entries = next; this.changed(); }
  }
  /** Something in the task needs the person: its choice goes, also when the preference cannot be written now. */
  private bringBack(id: string): void {
    try { this.returnToList(id); } catch { /* It shows in this window all the same. */ }
  }
  /** The person typed in a conversation of this task: it is theirs again, whether it was hidden just now or not. */
  typed(id: string): void {
    this.overtake(id);
    if (this.entries.has(id)) this.returnToList(id);
  }
  /** Moves of this task still being checked were checked too early. */
  private overtake(id: string): void {
    for (const move of this.moves) if (move.id === id) move.overtaken = true;
  }
  async move(task: Task, agents: readonly AgentView[], drafts: readonly Draft[], current: () => { tasks: readonly Task[]; agents: readonly AgentView[]; drafts: readonly Draft[] }): Promise<void> {
    const view = taskView(task, agents);
    const typed = taskDrafts(task, drafts);
    if (typed.length) throw new Error(typed.map(draft => `${draft.label}: unsent draft`).join("\n"));
    const move = { id: task.id, overtaken: false };
    this.moves.add(move);
    try {
      const checked = await this.checked(task.id, null);
      const against = [...checked.reasons, ...checked.unclear];
      if (against.length) throw new Error(against.join("\n"));
      const now = current();
      const latest = now.tasks.find(item => item.id === task.id);
      if (move.overtaken || !latest || taskView(latest, now.agents) !== view || taskDrafts(latest, now.drafts).length) throw new Error("Task changed during the check");
      const next = new Map(this.entries);
      next.set(task.id, { id: task.id, fingerprint: checked.fingerprint });
      this.save(next);
      this.enabled = true;
      this.validated.add(task.id);
      this.seen.set(task.id, view);
      this.changed();
    } finally { this.moves.delete(move); }
  }
  /** A draft in Shifu's own fields brings its task back at once; nothing native is asked. */
  drafted(tasks: readonly Task[], drafts: readonly Draft[]): void {
    if (!this.entries.size || !drafts.length) return;
    for (const task of tasks) if (this.entries.has(task.id) && taskDrafts(task, drafts).length) this.bringBack(task.id);
  }
  /** Driven by the page's task and agent lists and by input; never a resident scanner. Each entry is looked at once
   *  when the window opens, and after that only when its own members changed. */
  reconcile(tasks: readonly Task[], agents: readonly AgentView[], drafts: readonly Draft[]): Promise<void> {
    if (!this.entries.size) return this.looking ?? Promise.resolve();
    this.drafted(tasks, drafts);
    const listed = new Map(tasks.map(task => [task.id, task]));
    const changed: string[] = [];
    for (const id of [...this.entries.keys()]) {
      const task = listed.get(id);
      if (!task) {
        // A deleted task has no choice to keep; an empty list may be one that could not be read.
        if (tasks.length) this.bringBack(id);
        continue;
      }
      const view = taskView(task, agents);
      if (this.seen.get(id) === view) continue;
      this.seen.set(id, view);
      changed.push(id);
    }
    return this.recheck(changed);
  }
  /** Something these tasks' own records hold may have changed (a message, a sign-off, an approval, a member): one look
   *  at each that is in Past Tasks. Settles when no look is left to take. */
  recheck(ids: readonly string[]): Promise<void> {
    for (const id of ids) {
      this.overtake(id);
      if (this.entries.has(id)) this.waiting.add(id);
    }
    // What comes after the last look ended and before `looking` is cleared found it still set: that is looked at here, and
    // whoever waits for `looking` waits for that too.
    if (this.waiting.size && !this.looking) this.looking = this.look().finally(() => { this.looking = null; return this.recheck([]); });
    return this.looking ?? Promise.resolve();
  }
  private async look(): Promise<void> {
    for (let [id] = this.waiting; id !== undefined; [id] = this.waiting) {
      this.waiting.delete(id);
      const entry = this.entries.get(id);
      if (!entry) continue;
      // What cannot be told shows the task and keeps its choice for the next look.
      const found = await this.checked(id, entry.fingerprint).catch(() => null);
      if (this.entries.get(id) !== entry) continue;
      if (found && (found.reasons.length || found.fingerprint !== entry.fingerprint)) this.bringBack(id);
      else if (!found || found.unclear.length) { if (this.validated.delete(id)) this.changed(); }
      // Something came to it during this look: the next one says whether it stays.
      else if (!this.waiting.has(id) && !this.validated.has(id)) { this.validated.add(id); this.changed(); }
    }
  }
}

/** Only existing absolute local Markdown links; no filesystem search or generated substitute. */
export function deliverableLinks(text: string): { label: string; path: string }[] {
  const found = new Map<string, { label: string; path: string }>();
  for (const link of findLinks(text, false)) {
    if (link.kind !== "path" || !link.target.startsWith("/") || link.target.startsWith("//") || /[\x00-\x1f]/.test(link.target)) continue;
    const before = text.slice(0, link.start);
    const label = before.match(/\[([^\]\n]+)\]\(<?$/)?.[1];
    if (!label) continue;
    found.set(link.target, { label, path: link.target });
  }
  return [...found.values()];
}

/** The only opening path from Past Tasks: restore visibility, verify exact resume, then focus that member. */
export async function resumeOriginal(task: Task, agent: AgentView, hooks: {
  returnToList(id: string): void;
  resume(taskId: string, name: string, sessionId: string, cwd: string, kind: string): Promise<void>;
  refresh(): Promise<void>;
  current(): { tasks: readonly Task[]; agents: readonly AgentView[] };
  open(taskId: string, name: string): Promise<void>;
}): Promise<void> {
  hooks.returnToList(task.id);
  if (!task.agents.includes(agent.name) || !agent.session_id) throw new Error("Original session identity is unavailable");
  await hooks.resume(task.id, agent.name, agent.session_id, agent.cwd, agent.kind);
  await hooks.refresh();
  const now = hooks.current();
  const member = now.agents.find(member => member.name === agent.name);
  if (!now.tasks.some(current => current.id === task.id && current.agents.includes(agent.name)) ||
    !member || member.session_id !== agent.session_id || member.cwd !== agent.cwd || member.kind !== agent.kind) {
    throw new Error("Conversation identity changed after resume");
  }
  await hooks.open(task.id, agent.name);
}

/** Reorder visible rows without removing the saved slots of historical tasks. */
export function pastTaskOrder(full: readonly string[], visible: readonly string[]): string[] {
  const moved = new Set(visible);
  let index = 0;
  return full.map(id => moved.has(id) ? visible[index++] : id);
}

/** Preserve native evidence while wording the reasons of the native check (`past.rs`) in the selected UI language: each has
 *  its text here (pasttasks.test.ts checks). */
export function pastTaskError(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  const reasons = new Map([
    ["unsent draft", tr("有未发送的草稿", "unsent draft")],
    ["Task changed during the check", tr("检查期间任务发生了变化", "Task changed during the check")],
    ["Awaiting your sign-off", tr("等你签字", "Awaiting your sign-off")],
    ["Changes requested at sign-off", tr("签字时要求修改", "Changes requested at sign-off")],
    ["only Claude and Codex conversations can go to Past Tasks, so a task with this one in it cannot be moved", tr("只有 Claude 和 Codex 的对话能移入历史任务，有它在的任务移不了", "only Claude and Codex conversations can go to Past Tasks, so a task with this one in it cannot be moved")],
    ["original session identity is unavailable", tr("没有可核对的原会话身份", "original session identity is unavailable")],
    ["background work or a scheduled wakeup is pending", tr("仍有后台工作或计划唤醒", "background work or a scheduled wakeup is pending")],
    ["work or approval is pending", tr("仍在工作或等待审批", "work or approval is pending")],
    ["it ended without going to sleep: open it again and let it finish a turn first", tr("它没有休眠就结束了：先重新打开它，让它答完一轮", "it ended without going to sleep: open it again and let it finish a turn first")],
    ["it is still starting: try again in a moment", tr("它还在启动，过一会儿再试", "it is still starting: try again in a moment")],
    ["the last turn is not confirmed finished", tr("尚未确认上一轮回复结束", "the last turn is not confirmed finished")],
    ["an answer or approval is pending", tr("仍在等待回答或审批", "an answer or approval is pending")],
    ["an answer is pending", tr("仍在等待回答", "an answer is pending")],
    ["unanswered questions cannot be verified", tr("它的 Codex 记录找不到或读不了，不知道还有没有等你回答的提问：等记录读得到了，或者把它移出这个任务，才能移", "its Codex transcript is missing or cannot be read, so it may still ask you something: the task can be moved once it can be read, or without this conversation")],
    ["an active observation is pending", tr("仍在按目标观察进度", "an active observation is pending")],
    ["messages are pending", tr("仍有待送达消息", "messages are pending")],
    ["messages are pending or delivery is unconfirmed", tr("仍有待送达消息或送达未确认", "messages are pending or delivery is unconfirmed")],
    ["a later reminder is pending", tr("仍有稍后提醒", "a later reminder is pending")],
    ["a computer-use approval is pending", tr("仍在等待电脑操作审批", "a computer-use approval is pending")],
    ["a computer-use approval is still live", tr("仍持有有效的电脑操作授权", "a computer-use approval is still live")],
    ["the input box has a draft or cannot be read", tr("输入框有草稿或无法确认", "the input box has a draft or cannot be read")],
    ["background state is not confirmed", tr("后台状态无法确认", "background state is not confirmed")],
    ["background programs exist or cannot be ruled out", tr("仍有后台程序或无法排除", "background programs exist or cannot be ruled out")],
    ["a listening program exists or cannot be ruled out", tr("仍有监听端口的程序或无法排除", "a listening program exists or cannot be ruled out")],
    ["pane identity is unavailable", tr("找不到它的终端", "pane identity is unavailable")],
    ["pane ownership is not confirmed", tr("无法确认终端里运行的就是它", "pane ownership is not confirmed")],
    ["process identity is unavailable", tr("无法确认它的进程", "process identity is unavailable")],
    ["the conversation changed during the check", tr("检查期间对话有了新动静", "the conversation changed during the check")],
    ["conversation record is unavailable", tr("读不到对话的记录", "conversation record is unavailable")],
    ["Something came to this task since it was moved", tr("移入以后任务有了新动静", "Something came to this task since it was moved")],
    ["Task identity is invalid", tr("任务的编号不对", "Task identity is invalid")],
    ["Task list is unavailable", tr("读不到任务列表", "Task list is unavailable")],
    ["Task no longer exists", tr("任务已不在", "Task no longer exists")],
    ["Task membership conflicts with another task", tr("有成员同时在另一个任务里", "Task membership conflicts with another task")],
    ["Pending state cannot be verified", tr("无法确认是否还有待处理的事", "Pending state cannot be verified")],
    ["Message state cannot be verified", tr("无法确认消息的状态", "Message state cannot be verified")],
    ["Reminder state cannot be verified", tr("无法确认提醒的状态", "Reminder state cannot be verified")],
    ["Question state cannot be verified", tr("无法确认提问的状态", "Question state cannot be verified")],
  ]);
  return text.split("\n").map(line => {
    // A reason can hold a colon itself: only what is no reason as a whole begins with a member's name.
    const whole = reasons.get(line);
    if (whole) return whole;
    const split = line.indexOf(": ");
    const translated = split < 0 ? undefined : reasons.get(line.slice(split + 2));
    return translated ? `${line.slice(0, split + 2)}${translated}` : `${tr("本机状态无法确认", "Local state cannot be verified")}: ${line}`;
  }).join("\n");
}
