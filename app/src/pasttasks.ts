import type { AgentView } from "./format";
import type { Draft } from "./store";
import type { Task } from "./tasks";

export const PAST_TASKS_KEY = "shifu.past-tasks.v1";
export interface PastCheck { fingerprint: string; reasons: string[] }
interface Entry { id: string; view: string; fingerprint: string }
interface Preference { version: 1; entries: Entry[] }
type Storage = Pick<globalThis.Storage, "getItem" | "setItem">;

/** Read-only changes that affect identity or outstanding work restore the original list row.
 * UI-only read marks and task selection do not: moving a current task must not move its focus. */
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

/** Local display preference only. No task, layout, unread mark or session is written here. */
export class PastTasks {
  private entries = new Map<string, Entry>();
  private validated = new Set<string>();
  private generation = 0;
  private enabled = true;
  constructor(private readonly storage: Storage, private readonly check: (id: string) => Promise<PastCheck>, private readonly changed: () => void) {
    try {
      const saved: unknown = JSON.parse(storage.getItem(PAST_TASKS_KEY) ?? "null");
      if (!saved || typeof saved !== "object") return;
      const pref = saved as Preference;
      if (pref.version !== 1 || !Array.isArray(pref.entries) || pref.entries.length > 10000) return;
      const seen = new Set<string>();
      for (const entry of pref.entries) {
        if (!entry || typeof entry.id !== "string" || typeof entry.view !== "string" || typeof entry.fingerprint !== "string" || seen.has(entry.id)) return;
        seen.add(entry.id);
      }
      this.entries = new Map(pref.entries.map(entry => [entry.id, entry]));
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
    try { this.save(next); } finally { this.changed(); }
  }
  async move(task: Task, agents: readonly AgentView[], drafts: readonly Draft[], current: () => { tasks: readonly Task[]; agents: readonly AgentView[]; drafts: readonly Draft[] }): Promise<void> {
    const view = taskView(task, agents);
    const typed = taskDrafts(task, drafts);
    if (typed.length) throw new Error(typed.map(draft => `${draft.label}: unsent draft`).join("\n"));
    const checked = await this.check(task.id);
    if (checked.reasons.length) throw new Error(checked.reasons.join("\n"));
    const now = current();
    const latest = now.tasks.find(item => item.id === task.id);
    if (!latest || taskView(latest, now.agents) !== view || taskDrafts(latest, now.drafts).length) throw new Error("Task changed during the check");
    const next = new Map(this.entries);
    next.set(task.id, { id: task.id, view, fingerprint: checked.fingerprint });
    this.save(next);
    this.enabled = true;
    this.validated.add(task.id);
    this.changed();
  }
  /** Driven by existing task/agent/sign-off events and input changes; never a resident scanner. */
  async reconcile(tasks: readonly Task[], agents: readonly AgentView[], drafts: readonly Draft[]): Promise<void> {
    const generation = ++this.generation;
    const candidates: Entry[] = [];
    let changed = false;
    const next = new Map(this.entries);
    for (const [id, entry] of this.entries) {
      const task = tasks.find(task => task.id === id);
      if (!task || taskView(task, agents) !== entry.view || taskDrafts(task, drafts).length) {
        next.delete(id);
        changed = this.validated.delete(id) || changed;
      } else candidates.push(entry);
    }
    if (next.size !== this.entries.size) {
      try { this.save(next); } catch { this.entries = next; }
    }
    if (changed) this.changed();
    await Promise.all(candidates.map(async entry => {
      let valid = false;
      try {
        const result = await this.check(entry.id);
        valid = !result.reasons.length && result.fingerprint === entry.fingerprint;
      } catch { /* Unknown state protects the task in the original list. */ }
      if (generation !== this.generation || this.entries.get(entry.id) !== entry) return;
      if (valid) {
        if (!this.validated.has(entry.id)) { this.validated.add(entry.id); this.changed(); }
      } else {
        const next = new Map(this.entries);
        next.delete(entry.id);
        this.validated.delete(entry.id);
        try { this.save(next); } catch { this.entries = next; }
        this.changed();
      }
    }));
  }
}

/** Only existing absolute local Markdown links; no filesystem search or generated substitute. */
export function deliverableLinks(text: string): { label: string; path: string }[] {
  const found = new Map<string, { label: string; path: string }>();
  for (const match of text.matchAll(/\[([^\]\n]+)\]\((?:<([^>\n]+)>|([^\s)]+))\)/g)) {
    let path = match[2] ?? match[3];
    if (!path.startsWith("/") || path.startsWith("//") || /[\x00-\x1f]/.test(path)) continue;
    path = path.replace(/:\d+(?::\d+)?$/, "");
    found.set(path, { label: match[1], path });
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
