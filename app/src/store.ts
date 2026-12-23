import { workbenchOnlyText } from "./attacherror";
import { markAgents, recordViewed, type Seen } from "./attention";
import type { AgentView, AgentsSnapshot } from "./format";
import { type AwaitingSignoff, type Task, type TaskFile, signoffRows, waitingList } from "./tasks";
import { type WaitingSeen, forgetWaitingOpened, recordWaitingOpened, unseenWaitingAgent } from "./waitingseen";
import { isSnoozed } from "./snooze";

type Listener = () => void;

let rawAgents: readonly AgentView[] = [];
/** The agents with their new/parked marks; every reader gets these. */
let agents: readonly AgentView[] = [];
let tasks: readonly Task[] = [];
let projectOrder: readonly string[] = [];
let taskOrder: Readonly<Record<string, readonly string[]>> = {};
let agentOrder: Readonly<Record<string, readonly string[]>> = {};
let currentId: string | null = null;
let seen: Seen = {};
let waitingOpened: WaitingSeen = {};
/** Tasks awaiting the master's sign-off (`signoffs_awaiting`), listed read-only under Waiting for you. */
let awaitingSignoffs: readonly AwaitingSignoff[] = [];
let activeAgent: string | null = null;
let windowFocused = true;
/** The front panel counts as seen only once it has stayed there this long: opening a conversation first restores
 *  its task's layout, whose front panel may be another conversation waiting for the user (Eddie 11-22). */
const VIEW_SETTLE_MS = 1500;
let viewSettled = false;
/** Whether the person can see that conversation: it is the one in front and nothing lies over it (main.ts tells). Only
 *  then does anything in it count as read. */
let inView: (name: string) => boolean = () => true;
export const setInView = (ask: typeof inView): void => { inView = ask; };
/** The person opened the conversation in front while something lay over it: what it waits on, an approval too, counts as
 *  opened once nothing does. */
let openedUnseen = false;
/** Marked unread while in front: stays unread until the user switches away and back. */
let unreadHold: string | null = null;
let pinnedTasks: ReadonlySet<string> = new Set();
let savePinned: (ids: string[]) => void = () => {};
let settleTimer: ReturnType<typeof setTimeout> | undefined;
let lastAttention = -1;
const listeners = new Set<Listener>();
const seenListeners = new Set<(seen: Seen) => void>();
const attentionListeners = new Set<(count: number) => void>();
const waitingOpenedListeners = new Set<(seen: WaitingSeen) => void>();

/** The switch in Appearance: a question that was read stays in Waiting for you, dimmed, until it is answered. */
let keepReadQuestions = false;

/** The Dock badge counts exactly the rows of Waiting for you, seen ones included (#422), so the two never disagree.
 *  Told on every change of agents, tasks or openings, and only when the count moves. */
function tellAttention(): void {
  const attention = getWaitingList().length;
  if (attention === lastAttention) return;
  lastAttention = attention;
  attentionListeners.forEach((l) => l(attention));
}

const emit = () => {
  tellAttention();
  listeners.forEach((l) => l());
};

let pendingCliTabs: Record<string, string> = {};
export const getAgents = () => agents;
export const getTasks = () => tasks;
/** `keepRead`: with the questions that were read, as the switch in Appearance has it. */
export const getWaitingList = (keepRead = keepReadQuestions) => waitingList(tasks, agents, waitingOpened, undefined, keepRead);
const draftSources = new Set<() => Iterable<string>>();
/** A part of the window where replies are typed says which conversations it holds text for. */
export function addDraftSource(source: () => Iterable<string>): void {
  draftSources.add(source);
}
/** The conversations that hold an unsent draft: text typed to them in this window and neither sent nor cleared, whatever
 *  became of the wait it was typed for. Read as it is now; ask before anything that would drop it. */
export const conversationsWithDrafts = (): ReadonlySet<string> => new Set([...draftSources].flatMap((names) => [...names()]));
/** The read-only sign-off rows of Waiting for you; not counted in the Dock badge (tasks.ts `signoffRows`). */
export const getSignoffRows = () => signoffRows(tasks, awaitingSignoffs);
export const getProjectOrder = () => projectOrder;
export const getTaskOrder = () => taskOrder;
export const getAgentOrder = () => agentOrder;
/** Conversations an agent placed with `shifu new --task` / `shifu move` whose tab the window has not applied yet. */
export const getPendingCliTabs = () => pendingCliTabs;
export const getCurrentId = () => currentId;
export const getActiveAgent = () => activeAgent;
export const getCurrentTask = () => tasks.find((t) => t.id === currentId);
export const findAgent = (name: string) => agents.find((a) => a.name === name);

/** Marks the agents, first recording the one in front of the user as seen, then tells whoever listens. */
function refresh(): void {
  const front = windowFocused && viewSettled && activeAgent !== unreadHold
    ? rawAgents.find((agent) => agent.name === activeAgent) : undefined;
  const now = Date.now() / 1000;
  let opened = waitingOpened;
  let next = seen;
  // A snoozed wait is not read by being looked at: it comes back unseen, as new, when its time comes.
  if (front && !isSnoozed(front, now)) {
    // A timestamp alone cannot tell two consecutive questions in the same second apart.
    if (openedUnseen || (front.status === "needs_reply" && front.wait_id && !front.pending_questions?.length)) {
      opened = recordWaitingOpened(opened, front);
    }
    next = recordViewed(seen, rawAgents, front.name, true);
    // Asked only when there is something to record. Not in view, nothing was read: asked again after the usual moment.
    if ((opened !== waitingOpened || next !== seen) && !inView(front.name)) {
      [opened, next] = [waitingOpened, seen];
      settle();
    } else openedUnseen = false;
  }
  // Snoozed here, from the CLI or from the phone: whatever said it was opened before is forgotten (step 5).
  for (const agent of rawAgents) if (isSnoozed(agent, now)) opened = forgetWaitingOpened(opened, agent);
  if (opened !== waitingOpened) {
    waitingOpened = opened;
    waitingOpenedListeners.forEach((listener) => listener(waitingOpened));
  }
  if (next !== seen) {
    seen = next;
    seenListeners.forEach((l) => l(seen));
  }
  agents = markAgents(rawAgents, seen);
  emit();
  wakeAtSnoozeEnd(now);
}

let snoozeTimer: ReturnType<typeof setTimeout> | undefined;
let snoozeTimerAt = Infinity;
/** Wakes the list when the next snooze's time comes: the backend's list does not change then. The conversation in
 *  front at that moment gets the usual moment to settle before it counts as seen, so the wait shows that it is back. */
function wakeAtSnoozeEnd(now: number): void {
  const next = Math.min(...rawAgents.map((a) => a.snoozed_until ?? Infinity).filter((t) => t > now));
  if (next === snoozeTimerAt) return;
  clearTimeout(snoozeTimer);
  snoozeTimerAt = next;
  if (next === Infinity) return;
  snoozeTimer = setTimeout(() => {
    snoozeTimerAt = Infinity;
    settle();
    refresh();
  }, Math.max(0, (next - now) * 1000) + 50);
}

/** Must come before the first `setAgents`: what the user had seen when the app last ran. */
export function initSeen(initial: Seen): void {
  seen = initial;
}

export function setAgents(next: readonly AgentView[]): void {
  rawAgents = next;
  refresh();
}

export const getKeepReadQuestions = () => keepReadQuestions;
/** Applies at once: the list, the Dock badge and ⌘J all read `getWaitingList`. */
export function setKeepReadQuestions(keep: boolean): void {
  if (keep === keepReadQuestions) return;
  keepReadQuestions = keep;
  emit();
}

let agentsSeq = -1;

/** The list from the backend, from a command's reply or a watcher event. One read earlier than the list already
 *  shown is dropped (false): a reply overtaken by an event would otherwise hide a conversation that just started
 *  (#317). */
export function receiveAgents(snapshot: AgentsSnapshot): boolean {
  if (snapshot.seq !== null) {
    if (snapshot.seq <= agentsSeq) return false;
    agentsSeq = snapshot.seq;
  }
  setAgents(snapshot.agents);
  return true;
}

export function initWaitingOpened(initial: WaitingSeen): void {
  waitingOpened = initial;
}

/** What `name` waits on counts as opened if it is in view. False when it is not (yet), and nothing was recorded. */
function recordOpened(name: string): boolean {
  const agent = agents.find((a) => a.name === name);
  if (!agent || isSnoozed(agent, Date.now() / 1000)) return true;
  const next = recordWaitingOpened(waitingOpened, agent);
  if (next === waitingOpened) return true;
  if (!inView(name)) return false;
  waitingOpened = next;
  waitingOpenedListeners.forEach((listener) => listener(waitingOpened));
  emit();
  return true;
}

/** Called only after a user-requested opening succeeded. Polling and active-panel restoration do not dismiss. */
export function dismissWaitingFor(name: string): void {
  if (recordOpened(name)) return;
  // A tab just brought forward is laid out in the next frame.
  requestAnimationFrame(() => {
    if (recordOpened(name) || name !== activeAgent) return;
    openedUnseen = true;
    refresh();
  });
}

/** Whether what `agent` waits on was opened: it can be off the list before it was in front long enough to be parked. */
export const wasOpened = (agent: AgentView): boolean => unseenWaitingAgent(agent, waitingOpened) === null;

/** 标为未读: the reply counts as new again and returns to 在等你. */
export function markUnread(name: string): void {
  const { [name]: _seen, ...restSeen } = seen;
  const { [name]: _opened, ...restOpened } = waitingOpened;
  seen = restSeen;
  waitingOpened = restOpened;
  unreadHold = name;
  seenListeners.forEach((l) => l(seen));
  waitingOpenedListeners.forEach((listener) => listener(waitingOpened));
  refresh();
}

export const getPinnedTasks = () => pinnedTasks;

/** What was pinned when the app last ran, and where to save changes. */
export function initPinnedTasks(ids: readonly string[], save: (ids: string[]) => void): void {
  pinnedTasks = new Set(ids);
  savePinned = save;
}

/** 置顶: the task stays first in its project. */
export function setTaskPinned(id: string, pinned: boolean): void {
  const next = new Set(pinnedTasks);
  if (pinned) next.add(id);
  else next.delete(id);
  pinnedTasks = next;
  savePinned([...next]);
  emit();
}

let pickedFolders: readonly string[] = [];

/** Folders picked in the new-task popover this session, newest first; the sidebar shows the ones without a task. */
export const getPickedFolders = () => pickedFolders;

export function addPickedFolder(dir: string): void {
  pickedFolders = [dir, ...pickedFolders.filter((d) => d !== dir)];
  emit();
}

/** A task was made in `dir`, so it is a project now and no longer needs the picked-folder row. */
export function dropPickedFolder(dir: string): void {
  if (!pickedFolders.includes(dir)) return;
  pickedFolders = pickedFolders.filter((d) => d !== dir);
  emit();
}

export const onWaitingOpenedChange = (listener: (seen: WaitingSeen) => void) => waitingOpenedListeners.add(listener);

/** The panel in front (null when there is none). */
export function setActiveAgent(name: string | null): void {
  if (name !== activeAgent) {
    settle();
    unreadHold = null;
    openedUnseen = false;
  }
  activeAgent = name;
  refresh();
}

export function setWindowFocused(focused: boolean): void {
  if (focused && !windowFocused) settle();
  windowFocused = focused;
  refresh();
}

/** Restart the wait before the panel in front counts as seen. */
function settle(): void {
  viewSettled = false;
  clearTimeout(settleTimer);
  settleTimer = setTimeout(() => {
    viewSettled = true;
    refresh();
  }, VIEW_SETTLE_MS);
}

/** The task list from the backend. The current task is only changed by `setCurrent`, so a reply that was
 *  overtaken by a click cannot flip the sidebar back. */
export function setTaskFile(file: TaskFile): void {
  tasks = file.tasks;
  projectOrder = file.project_order ?? [];
  taskOrder = file.task_order ?? {};
  agentOrder = file.agent_order ?? {};
  pendingCliTabs = file.pending_cli_tabs ?? {};
  if (currentId !== null && !tasks.some((t) => t.id === currentId)) currentId = null;
  emit();
}

export function setCurrent(id: string | null): void {
  currentId = id;
  emit();
}

export function subscribe(l: Listener): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** Called with the whole map whenever a reply was seen; the owner stores it. */
export const onSeenChange = (l: (seen: Seen) => void) => seenListeners.add(l);
/** Called when the number of rows in Waiting for you changes (#422), the Dock badge's number. */
export const onAttentionChange = (l: (count: number) => void) => attentionListeners.add(l);
/** How many rows Waiting for you lists now, seen ones included (#422): the number the Dock badge and the rail's
 *  sidebar button show (0 before the first list). */
export const attentionCount = () => Math.max(lastAttention, 0);

/** Errors from backend commands show in the sidebar footer. */
const errorListeners = new Set<(message: string, keep?: boolean) => void>();
export const onError = (l: (message: string, keep?: boolean) => void) => errorListeners.add(l);
export function reportError(e: unknown): void {
  const raw = e instanceof Error ? e.message : String(e);
  // Close and other actions can meet a conversation only the workbench can move; say what to run.
  const message = workbenchOnlyText(raw) ?? raw;
  for (const l of errorListeners) l(message);
}
/** An error that quotes words the person typed, which are nowhere else: told as it is, until they close it. */
export function reportKept(message: string): void {
  for (const l of errorListeners) l(message, true);
}
/** Something the person should know that is not a failure, shown where errors are (the sidebar footer). */
export function reportNotice(message: string): void {
  for (const l of errorListeners) l(message);
}

/** The tasks awaiting the master's sign-off, as the backend read them (`signoffs_awaiting`). */
export function setAwaitingSignoffs(next: readonly AwaitingSignoff[] | null | undefined): void {
  // An older backend has no such command and answers nothing.
  awaitingSignoffs = Array.isArray(next) ? next : [];
  emit();
}
