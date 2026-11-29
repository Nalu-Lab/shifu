import { tr } from "./i18n";

export interface RemoteAgent {
  name: string;
  title: string;
  kind: string;
  task: string | null;
  task_id?: string | null;
  task_title?: string | null;
  status: string;
  cwd: string;
}

/** The status word for a remote conversation, read at render time so it follows the system language. */
export function remoteStatus(status: string): string | undefined {
  const words: Record<string, string> = {
    starting: tr("启动中", "Starting"), idle: tr("空闲", "Idle"), running: tr("运行中", "Running"),
    needs_approval: tr("待批准", "Needs approval"), needs_reply: tr("等待输入", "Waiting for input"), exited: tr("已退出", "Exited"),
  };
  return Object.hasOwn(words, status) ? words[status] : undefined;
}

export function remoteAgents(value: unknown): RemoteAgent[] {
  if (!Array.isArray(value) || value.some(v => !v
    || ["name", "title", "kind", "status", "cwd"].some(k => typeof v[k] !== "string")
    || ["task", "task_id", "task_title"].some(k => !(v[k] == null || typeof v[k] === "string")))) {
    throw new Error(tr("远端返回了无效的会话列表", "The remote returned an invalid conversation list"));
  }
  return value;
}

export interface RemoteTask {
  id: string;
  title: string;
  agents: RemoteAgent[];
}

export function remoteTaskGroups(agents: readonly RemoteAgent[], query: string): {tasks: RemoteTask[]; ungrouped: RemoteAgent[]} {
  const tasks = new Map<string, RemoteTask>();
  const ungrouped: RemoteAgent[] = [];
  const search = query.trim().toLocaleLowerCase();
  const matches = (...values: string[]) => values.some(value => value.toLocaleLowerCase().includes(search));
  for (const agent of agents) {
    if (!matches(agent.title, agent.kind, agent.name, agent.task || "", agent.task_title || "")) continue;
    if (!agent.task_id || !agent.task_title) { ungrouped.push(agent); continue; }
    let task = tasks.get(agent.task_id);
    if (!task) { task = {id: agent.task_id, title: agent.task_title, agents: []}; tasks.set(task.id, task); }
    task.agents.push(agent);
  }
  return {tasks: [...tasks.values()], ungrouped};
}
