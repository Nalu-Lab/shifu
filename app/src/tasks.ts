import { type WaitingSeen, type WaitingAgent, unseenWaitingAgent } from "./waitingseen";
import { isSnoozed } from "./snooze";
import { tr } from "./i18n";
import { type AgentView, approvalSummary, clip, cutInFront, displayKey, lastReply, needsYou, plainLine, shownAsk, sortAgents, statusLabel, waitSince, waitingFor, type ViewKey } from "./format";

/** Mirrors `Task` / `TaskFile` in app/src-tauri/src/tasks.rs. */
export interface Task {
  id: string;
  project: string;
  name: string;
  /** `name` was made by the app, so the first agent's topic is shown instead. A hand-made name sets this false. */
  auto_name: boolean;
  created_at: number;
  agents: string[];
  /** Its conversations do not report back by themselves when they finish work handed over with `shifu tell` (#366). */
  quiet_reports?: boolean;
  /** "team" turns on the team features (`isTeam`); absent, or anything else, is Simple. */
  mode?: string;
  /** Made by the setup checklist for an install or sign-in terminal (in the home folder), not by the user for
   *  their work (#313). Absent on every other task. */
  setup?: boolean;
}

export interface TaskFile {
  current: string | null;
  pending_cli_tabs?: Record<string, string>;
  tasks: Task[];
  /** The dragged order of project folders, by path. Absent in files written before dragging existed. */
  project_order?: string[];
  task_order?: Record<string, string[]>;
  /** The dragged order of each task's conversations, by task id. */
  agent_order?: Record<string, string[]>;
}

/** Reply of the commands that start an agent: the new state and the agent's name. */
export interface Changed {
  file: TaskFile;
  agent: string | null;
}

export interface Project {
  path: string;
  name: string;
  /** A folder's saved order, then newest first for any unranked tasks. */
  tasks: Task[];
}

export const projectName = (path: string): string => path.split("/").filter(Boolean).pop() ?? path;

const newestFirst = (a: Task, b: Task) => b.created_at - a.created_at || b.id.localeCompare(a.id);

/** A folder with tasks is a project. The dragged order comes first; folders it does not name follow newest-first,
 *  so a project created after the last drag still shows up rather than disappearing. */
export function projectsOf(
  tasks: readonly Task[],
  order: readonly string[] = [],
  taskOrder: Readonly<Record<string, readonly string[]>> = {},
  pinned: ReadonlySet<string> = new Set(),
): Project[] {
  const byPath = new Map<string, Task[]>();
  for (const t of tasks) byPath.set(t.project, [...(byPath.get(t.project) ?? []), t]);
  const rank = (path: string) => {
    const at = order.indexOf(path);
    return at < 0 ? order.length : at;
  };
  const projects = [...byPath]
    .map(([path, list]) => ({ path, name: projectName(path), tasks: [...list].sort(newestFirst) }))
    .sort((a, b) => rank(a.path) - rank(b.path) || newestFirst(a.tasks[0], b.tasks[0]));
  for (const project of projects) {
    const ids = taskOrder[project.path];
    if (!ids?.length) continue;
    const ranks = new Map(ids.map((id, index) => [id, index]));
    project.tasks.sort((a, b) => (ranks.get(a.id) ?? ids.length) - (ranks.get(b.id) ?? ids.length));
  }
  // 置顶 beats the dragged order; the sort is stable, so each side keeps its own order.
  for (const project of projects) project.tasks.sort((a, b) => Number(pinned.has(b.id)) - Number(pinned.has(a.id)));
  return projects;
}

/** Folders picked with 选择文件夹… that have no task yet, after the projects: they would not show up otherwise,
 *  since a project is a folder with tasks. `leaveOut` holds folders shown elsewhere (the pinned roles). */
export function withPickedFolders(projects: readonly Project[], picked: readonly string[], leaveOut: ReadonlySet<string | null> = new Set()): Project[] {
  const shown = new Set(projects.map((p) => p.path));
  const empty = picked
    .filter((path, i) => !shown.has(path) && !leaveOut.has(path) && picked.indexOf(path) === i)
    .map((path) => ({ path, name: projectName(path), tasks: [] }));
  return [...projects, ...empty];
}

/** Which folders are Shifu's own rather than the user's: the pinned roles' (`<home>/pm`, `<home>/daily`) and every
 *  resident bot's (`<home>/bots/<id>`). Told by path, so a bot whose profile cannot be read is still recognised
 *  (#313). `null` parts are not known (the lookup failed). */
export interface OwnedDirs {
  roles: readonly (string | null)[];
  botsRoot: string | null;
}

/** Whether `path` is one of Shifu's own folders (`owned`). */
export function isOwnedDir(path: string, owned: OwnedDirs): boolean {
  if (owned.roles.includes(path)) return true;
  const root = owned.botsRoot;
  return root !== null && path.startsWith(`${root}/`) && !path.slice(root.length + 1).replace(/\/$/, "").includes("/");
}

/** Whether every part of `owned` is known; while one is not, New Task asks for a folder (`newTaskPreselect`). */
export const ownershipKnown = (owned: OwnedDirs): boolean => owned.botsRoot !== null && !owned.roles.includes(null);

/** The tasks the user made for their own work: not the pinned roles' or resident bots' (their own folders, which
 *  hold those agents' instructions), and not the setup checklist's install terminals (`setup`). The first-run
 *  guide counts only these, and New Task starts only in their folders (#313). */
export const ownTasks = (tasks: readonly Task[], owned: OwnedDirs): Task[] =>
  tasks.filter((t) => !t.setup && !isOwnedDir(t.project, owned));

/** Folders whose only tasks are the setup checklist's: not offered from the recent list either (the install
 *  terminal records the home folder there). Once the user makes a task of their own there, or picks it, it is
 *  theirs like any other. */
export function setupOnlyDirs(tasks: readonly Task[], owned: OwnedDirs, picked: readonly string[] = []): Set<string> {
  const own = new Set([...ownTasks(tasks, owned).map((t) => t.project), ...picked]);
  return new Set(tasks.filter((t) => t.setup && !own.has(t.project)).map((t) => t.project));
}

/** The folders the new-task popover lists: the user's projects in sidebar order, then folders picked earlier with no
 *  task yet. A role's or bot's own folder is never offered: a task there would read that agent's instructions. */
export function newTaskFolders(tasks: readonly Task[], order: readonly string[], picked: readonly string[], owned: OwnedDirs): string[] {
  const own = picked.filter((path) => !isOwnedDir(path, owned));
  return withPickedFolders(projectsOf(ownTasks(tasks, owned), order), own).map((p) => p.path);
}

/** The folder New Task starts with: the current task's while it is the user's own, else the folder of the user's
 *  newest task, else none (the popover then asks for one). Opening the 项目经理 makes its task the current one, and
 *  its folder must not become the default for unrelated work, nor does the home folder an install terminal of the
 *  setup checklist was opened in (`setupOnlyDirs`). While which folders are Shifu's own is not known, none (#313). */
export function newTaskPreselect(current: string | undefined, tasks: readonly Task[], owned: OwnedDirs, picked: readonly string[] = []): string | undefined {
  if (!ownershipKnown(owned)) return undefined;
  if (current !== undefined && !isOwnedDir(current, owned) && !setupOnlyDirs(tasks, owned, picked).has(current)) return current;
  return [...ownTasks(tasks, owned)].sort(newestFirst)[0]?.project;
}

/** The new-task popover's folders once `dir` was picked: it goes first, and is the one selected. */
export function pickFolder(folders: readonly string[], dir: string): { folders: string[]; selected: string } {
  return { folders: [dir, ...folders.filter((f) => f !== dir)], selected: dir };
}

export const taskOfAgent = (tasks: readonly Task[], name: string): Task | undefined =>
  tasks.find((t) => t.agents.includes(name));

/** The task's agents that still exist, most urgent first. */
export function taskAgents(task: Task, agents: readonly AgentView[]): AgentView[] {
  return sortAgents(agents.filter((a) => task.agents.includes(a.name)));
}

/** Whether a task works as a team (Eddie, 2026-12-08: a lightweight mode as before, and a team mode). Team: a lead
 *  (tag, Make Lead, the task opens on it, its sidebar line folds), the team bar, the drawer for the others, reports
 *  back and the lead told at start. Simple, the default and what a task with no mode recorded is: Shifu as before
 *  0.4.17. The CLI and the backend ask the same question in `src/taskmode.rs`. */
export const isTeam = (task: Pick<Task, "mode">): boolean => task.mode === "team";

/** Opening a Simple task as before the lead (#355): keep the active conversation if it works, else the first one
 *  working in sidebar order. */
export function runningMember(task: Task, agents: readonly AgentView[], active: string | null, order?: readonly string[]): AgentView | undefined {
  const running = taskAgents(task, agents).filter((agent) => agent.status === "running");
  return running.find((agent) => agent.name === active) ?? inDraggedOrder(running, order)[0];
}

/** A dragged order wins; conversations it does not name yet follow in the status-first default. */
export function inDraggedOrder(agents: readonly AgentView[], order: readonly string[] | undefined): AgentView[] {
  if (!order?.length) return [...agents];
  const rank = (a: AgentView) => { const i = order.indexOf(a.name); return i < 0 ? order.length : i; };
  return agents.map((a, i) => ({ a, i })).sort((x, y) => rank(x.a) - rank(y.a) || x.i - y.i).map(({ a }) => a);
}

/** The task's lead: the first of its conversations in the task's own order (its dragged order, else the order they
 *  started in). One door per task (#355): a folded task opens on it, and the others report to it. Nothing marks it
 *  apart from being first, so moving a conversation to the top makes it the lead. `src/bridge.rs` `task_lead`
 *  follows the same rule for `shifu status`. */
export function taskLead(task: Task, agents: readonly AgentView[], order?: readonly string[]): AgentView | undefined {
  const mine = taskAgents(task, agents);
  for (const name of [...(order ?? []), ...task.agents]) {
    const found = mine.find((agent) => agent.name === name);
    if (found) return found;
  }
  return undefined;
}

/** The task's conversations as the sidebar lists them: the lead first, then the dragged order. */
export function leadFirst(task: Task, agents: readonly AgentView[], order?: readonly string[]): AgentView[] {
  const lead = taskLead(task, agents, order);
  const rest = inDraggedOrder(taskAgents(task, agents), order).filter((agent) => agent !== lead);
  return lead ? [lead, ...rest] : rest;
}

/** The order that makes `name` the lead: it first, the others as the sidebar lists them now. */
export function leadOrder(task: Task, agents: readonly AgentView[], order: readonly string[] | undefined, name: string): string[] {
  return [name, ...leadFirst(task, agents, order).map((agent) => agent.name).filter((other) => other !== name)];
}

/** Where opening a task lands: a conversation that needs the user (approval first), else the lead. */
export function taskDoor(task: Task, agents: readonly AgentView[], order?: readonly string[]): AgentView | undefined {
  return taskAgents(task, agents).find(needsYou) ?? taskLead(task, agents, order);
}

/** A folded task with several conversations, in one line (#355): one of them and its state, then how many of
 *  the others are in each state, most urgent first. `text` says it in words (the line's tooltip and what a screen
 *  reader reads), e.g. "Running  +3: 1 needs your approval, 2 done". Null for a task of one conversation. */
export interface Folded {
  /** Whom it speaks of, and a click on it opens: a Team task's lead; in a Simple one who asks the person something that
   *  they did not put aside, else who works. When nobody does, its first, and not `opens`: the task opens as it was left. */
  lead: AgentView;
  opens: boolean;
  leadKey: ViewKey;
  counts: [ViewKey, number][];
  text: string;
}

export function folded(task: Task, agents: readonly AgentView[], order: readonly string[] | undefined, nowSecs: number): Folded | null {
  const all = leadFirst(task, agents, order);
  const asks = (agent: AgentView) => !isSnoozed(agent, nowSecs) && (agent.status === "needs_approval" || rowKey(agent, nowSecs) === "asked");
  const door = isTeam(task) ? all[0] : all.find(asks) ?? all.find((agent) => agent.status === "running");
  const lead = door ?? all[0];
  const others = all.filter((agent) => agent !== lead);
  if (!others.length) return null;
  const byKey = new Map<ViewKey, number>();
  for (const agent of others) {
    const key = rowKey(agent, nowSecs);
    byKey.set(key, (byKey.get(key) ?? 0) + 1);
  }
  const counts = [...byKey].sort(([a], [b]) => FOLD_RANK.indexOf(a) - FOLD_RANK.indexOf(b));
  const leadKey = rowKey(lead, nowSecs);
  const parts = counts.map(([key, n]) => `${n} ${statusLabel(key).toLowerCase()}`);
  return { lead, opens: !!door, leadKey, counts, text: `${statusLabel(leadKey)}  +${others.length}${tr("：", ": ")}${parts.join(tr("，", ", "))}` };
}

/** Most urgent first in a folded line. */
const FOLD_RANK: ViewKey[] = ["needs_approval", "asked", "new", "unready", "running", "starting", "idle", "parked", "asleep", "exited"];

/** A task stays active while any member works; attention ordering belongs to the child rows. */
export function taskStatus(task: Task, agents: readonly AgentView[], nowSecs = Math.floor(Date.now() / 1000)): ViewKey | null {
  const mine = taskAgents(task, agents);
  if (mine.some((agent) => agent.status === "running")) return "running";
  const starting = mine.filter((agent) => agent.status === "starting");
  if (starting.length) return starting.some((agent) => displayKey(agent, nowSecs) === "starting") ? "starting" : "unready";
  if (mine.some((agent) => agent.status === "needs_approval")) return "needs_approval";
  // Reading a question does not answer it, even when a completion comes first in unread ordering.
  if (mine.some((agent) => rowKey(agent, nowSecs) === "asked")) return "asked";
  const first = mine[0];
  return first ? displayKey(first, nowSecs) : null;
}

/** The name to show for a task: one the user typed, else the topic of its first agent that has one, else `name`. */
export function taskLabel(task: Task, agents: readonly AgentView[]): string {
  if (!task.auto_name) return task.name;
  for (const name of task.agents) {
    const agent = agents.find((a) => a.name === name);
    const title = agent?.label || agent?.title;
    if (title) return title;
  }
  return task.name;
}

export interface Waiting {
  agent: WaitingAgent;
  task: Task;
  /** Opened by the person, but not answered yet (#422): an approval or a question stays listed, in its place, until its
   *  state changes; a question not with `hideRead` (`waitingList`). A finished reply leaves the list once opened. */
  seen?: boolean;
  /** Not waiting: the sidebar still shows the row for the text typed in it (sidebar.ts `shownWaiting`). */
  kept?: true;
}

/** The waiting area's state can ask for an answer while the conversation itself continues working. */
export function waitingPresentation(agent: WaitingAgent, nowSecs?: number): { status: ViewKey; text: string } {
  const questions = agent.kind === "codex" && !agent.exited && agent.status !== "exited" ? agent.pending_questions ?? [] : [];
  const approval = agent.status === "needs_approval" && !agent.waiting_state_seen;
  // An open `shifu ask --you` question (step 4) is the row, whatever its conversation does meanwhile: listed as a question
  // until it is answered, with itself as the line. Once it was read, a turn that ended since has a line under it, with
  // its own closing line only: after a turn without a word `last_message` is still the reply before it.
  const ask = shownAsk(agent);
  if (ask) {
    const lines = [ask.question];
    if (agent.ask_seen) lines.push([statusLabel(displayKey(agent, nowSecs)), agent.waiting_for].filter(Boolean).join(tr("：", ": ")));
    return { status: "asked", text: lines.map((line) => line.replace(/\s+/g, " ").trim()).join("\n") };
  }
  const status = questions.length > 0 && !approval ? "asked" : displayKey(agent, nowSecs);
  const what = waitingFor(agent);
  const text = questions.length > 0
    ? [...(approval && what ? [what] : []), ...questions].join("\n")
    : what;
  return { status, text };
}

/** The state a conversation's own row shows: `displayKey`, or that it asks the user something, also while it works or
 *  sleeps: hidden from Waiting for you once read, its question is found again there. */
export const rowKey = (agent: AgentView, nowSecs?: number): ViewKey =>
  waitingPresentation(agent, nowSecs).status === "asked" ? "asked" : displayKey(agent, nowSecs);

/** How urgent a waiting row is, most urgent first: blocked on an approval, asking the user something, finished
 *  with a result to look at. `label` is the quiet heading the sidebar shows over each group. */
export const WAITING_GROUPS = [
  { key: "needs_approval", get label() { return statusLabel("needs_approval"); } },
  { key: "asked", get label() { return statusLabel("asked"); } },
  { key: "new", get label() { return statusLabel("new"); } },
] as const;
export type WaitingGroup = (typeof WAITING_GROUPS)[number]["key"];

/** A row's group. Approvals are told apart by the hooks (PermissionRequest); a question is an explicit question
 *  tool or a turn that ended on a question mark (`displayKey`), the rest of the finished turns are results. */
export function waitingGroup(agent: WaitingAgent): WaitingGroup {
  const status = waitingPresentation(agent).status;
  return status === "needs_approval" ? "needs_approval" : status === "asked" ? "asked" : "new";
}

/** Characters in a row's one line; the whole text is in its tooltip. */
const SUMMARY_CHARS = 72;

/** What a waiting row says under its name, from the record the hooks wrote (`waiting_for`, the same field
 *  `shifu status` prints as 在等): the approval in words ("要运行：git push"), the question asked, or the closing
 *  line of the reply. `line` is clipped to one short line per item; `full` is for the tooltip. Never fetched. */
export function waitingSummary(agent: WaitingAgent, nowSecs?: number): { status: ViewKey; line: string; full: string } {
  const { status, text } = waitingPresentation(agent, nowSecs);
  const approval = agent.status === "needs_approval" && !agent.waiting_state_seen;
  let items = text ? text.split("\n") : [];
  if (approval) items = items.length ? [approvalSummary(items[0]), ...items.slice(1)] : [tr("要你批准一个操作", "Needs your approval for an action")];
  // An older record or a long reply leaves no closing line; its saved start still says what happened.
  if (!items.length && lastReply(agent).trim()) items = [lastReply(agent)];
  // What asks keeps its end, and so does a line whose beginning is not there. An approval's command, and the line under a
  // question, which starts with the word for the turn it is about, keep their beginning.
  const ends = (item: string) => status === "asked" || approval || cutInFront(agent, item) || /[?？]/.test([...item].slice(-SUMMARY_CHARS).join(""));
  const line = items.map((item, i) => clip(item, SUMMARY_CHARS, (approval && i === 0) || (agent.ask_seen && i === 1) || !ends(item) ? "start" : "end")).join("\n");
  return { status, line, full: items.join("\n") };
}

/** What a conversation said last, for its row under the projects: the first line, whole, of what it waits for (`wait`, its
 *  row in Waiting for you), else of the reply its turn ended with. Empty when neither is so: `last_message` is then an
 *  earlier turn's. */
export function rowSaid(agent: AgentView, wait: Waiting | undefined, nowSecs?: number): string {
  const text = wait ? waitingSummary(wait.agent, nowSecs).full
    : agent.status !== "needs_reply" ? ""
    // A question that is read and still open. Its turn may have had no other words (#459).
    : shownAsk(agent) || agent.pending_questions?.length ? waitingPresentation(agent, nowSecs).text
    : agent.wait_kind === "question_tool" ? agent.waiting_for
    : lastReply(agent).split("\n").map(plainLine).join("\n");
  const said = text?.split("\n").find((line) => line.trim())?.trim() ?? "";
  return cutInFront(agent, said) ? `…${said}` : said;
}

/** "在等你": approvals first, then questions, then finished replies; in each, the longest wait first. The order depends
 *  only on each record (state, `waitSince`, name), so rows do not jump about between polls or as one is opened. An
 *  approval or a question that the person opened while it waited (`opened`) stays as a seen row until it is answered;
 *  one that was only in front of them (`mark` "parked") is not a seen row. With `hideRead` (the switch in Appearance) an
 *  opened question leaves; an approval, which its agent is blocked on, stays all the same.
 *  A finished reply that asks nothing leaves once opened, or in front. A wait put aside with "Not now" is left out until
 *  its time (`nowSecs`; snooze.ts), and one let rest ("Done, let it rest") for good. The Dock badge counts this list
 *  (store.ts); a row the sidebar only keeps in place (sidebar.ts `shownWaiting`) is not on it. */
export function waitingList(tasks: readonly Task[], agents: readonly AgentView[], opened: WaitingSeen = {},
  nowSecs = Date.now() / 1000, hideRead = false): Waiting[] {
  const out: Waiting[] = [];
  for (const agent of agents) {
    const task = taskOfAgent(tasks, agent.name);
    if (!task || (!needsYou(agent) && waitingPresentation(agent).status !== "asked")) continue;
    const unseen = unseenWaitingAgent(agent, opened);
    if (isSnoozed(agent, nowSecs) || agent.rested) {
      // Only the wait snoozed or let rest is left out: Codex questions read from the transcript, which have ids of their own,
      // are still listed, as questions.
      if (agent.kind !== "codex" || agent.exited || !agent.pending_questions?.length) continue;
      // With no new question among them, those opened before are listed as any seen question is.
      const fresh = unseen?.pending_questions?.length ? unseen : null;
      const only: WaitingAgent = { ...(fresh ?? agent), waiting_state_seen: true };
      out.push(fresh ? { agent: only, task } : { agent: only, task, seen: true });
      continue;
    }
    const unanswered = waitingGroup(agent) !== "new";
    if (!unseen) {
      if (unanswered) out.push({ agent, task, seen: true });
    } else out.push({ agent: unseen, task });
  }
  return inWaitingOrder(hideRead ? out.filter((w) => !w.seen || w.agent.status === "needs_approval") : out);
}

/** Sorts the rows of `waitingList` in place, in its order. */
export function inWaitingOrder(rows: Waiting[]): Waiting[] {
  const rank = (w: Waiting) => WAITING_GROUPS.findIndex((g) => g.key === waitingGroup(w.agent));
  return rows.sort(
    (a, b) => rank(a) - rank(b) || waitSince(a.agent) - waitSince(b.agent) || a.agent.name.localeCompare(b.agent.name),
  );
}

/** Where ⌘J goes from `current` (#422): the next listed row after it, wrapping, taking unseen rows before seen
 *  ones; null when nothing is listed. With nothing unseen left it steps through the seen rows in list order. */
export function nextWaiting(list: readonly Waiting[], current: string | null): Waiting | null {
  const at = list.findIndex((w) => w.agent.name === current);
  const others = list.filter((w) => w.agent.name !== current);
  const pool = others.some((w) => !w.seen) ? others.filter((w) => !w.seen) : list;
  if (!pool.length) return null;
  if (at < 0) return pool[0];
  return pool.find((w) => list.indexOf(w) > at) ?? pool[0];
}

/** A task awaiting the master's sign-off (`AwaitingSignoff` in src/sign.rs), as `signoffs_awaiting` gives it. */
export interface AwaitingSignoff {
  task_id: string;
  task: string;
  /** When the conversation signed (Unix seconds). */
  at: number;
  /** The conversation that signed. */
  by: string;
  checked: string;
  /** False when the conversation signed with `--changes`. Absent from an older backend. */
  approved?: boolean;
  commit?: string;
}

/** One read-only row of Waiting for you (decision queue step 5, Eddie 2026-12-16): a task whose conversation signed
 *  and that awaits the master's own sign-off. It has no sign button: a master sign-off is `shifu sign --master`, typed
 *  by the person in a terminal of their own, and refused from any Shifu pane (src/sign.rs). */
export interface SignoffRow {
  signoff: AwaitingSignoff;
  task: Task;
}

/** The sign-off rows, newest first, for the tasks in the list (a task the window does not have is left out). They come
 *  after the waits of conversations and are not counted in the Dock badge or taken by ⌘J: nothing in Shifu answers
 *  them. Only the newest `SIGNOFFS_SHOWN` are listed until the person asks for all of them. */
export function signoffRows(tasks: readonly Task[], awaiting: readonly AwaitingSignoff[]): SignoffRow[] {
  return awaiting
    .flatMap((signoff) => {
      const task = tasks.find((t) => t.id === signoff.task_id);
      return task ? [{ signoff, task }] : [];
    })
    .sort((a, b) => b.signoff.at - a.signoff.at || a.task.id.localeCompare(b.task.id));
}

/** How many sign-off rows Waiting for you lists before "Show all": old tasks awaiting a sign-off must not push the
 *  conversations' own lists out of sight. */
export const SIGNOFFS_SHOWN = 3;

/** Said once over the sign-off rows: where the master signs, and the command. Each row's tooltip has its own. */
export function signoffHint(): { where: string; command: string } {
  return {
    where: tr("在你自己的终端里签字：", "Sign in your own terminal: "),
    command: tr("shifu sign --master --task 任务ID 你检查了什么", "shifu sign --master --task TASK-ID WHAT-YOU-CHECKED"),
  };
}

/** What a sign-off row says: who signed and what it checked, and where the master signs. */
export function signoffText(row: SignoffRow): { line: string; how: string } {
  const how = tr(`在你自己的终端里签字：shifu sign --master --task ${row.task.id} 你检查了什么`,
    `Sign in your own terminal: shifu sign --master --task ${row.task.id} WHAT-YOU-CHECKED`);
  const { by, checked } = row.signoff;
  const line = row.signoff.approved === false
    ? tr(`${by} 签了需要修改：${checked}`, `${by} signed with changes requested: ${checked}`)
    : tr(`${by} 已签：${checked}`, `${by} signed: ${checked}`);
  return { line, how };
}
