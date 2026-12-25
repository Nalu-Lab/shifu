import { workbenchOnlyText } from "./attacherror";
import { markAgents, recordViewed, type Seen } from "./attention";
import type { AgentView, AgentsSnapshot } from "./format";
import { type AwaitingSignoff, type Task, type TaskFile, signoffRows, waitingGroup, waitingList } from "./tasks";
import { type WaitingSeen, forgetWaitingOpened, recordWaitingOpened, waitingKeys } from "./waitingseen";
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
/** Marked unread while in front: stays unread until the user switches away and back, or opens it again. Closing Shifu is
 *  neither, so it is saved: after a restart, for an update too, the same conversation is in front again. */
let unreadHold: string | null = null;
let saveUnreadHold: (name: string | null) => void = () => {};
/** The window is putting the task that was on screen back: what comes to the front on the way is not the person's doing. */
let restoring = false;
let pinnedTasks: ReadonlySet<string> = new Set();
let savePinned: (ids: string[]) => void = () => {};
let settleTimer: ReturnType<typeof setTimeout> | undefined;
/** Something lies over the panel in front (`setCovered`). */
let covered = false;
/** The conversation in front of the person, what it asks them, and since when (ms). */
let front: { agent?: AgentView; asks?: string; since: number } = { since: 0 };
/** The last question that was in front for `VIEW_SETTLE_MS`: it counts as opened once they open another conversation. */
let lastRead: AgentView | undefined;
let lastAttention = -1;
const listeners = new Set<Listener>();
const seenListeners = new Set<(seen: Seen) => void>();
const attentionListeners = new Set<(count: number) => void>();
const waitingOpenedListeners = new Set<(seen: WaitingSeen) => void>();
const receivedListeners = new Set<() => void>();
/** "Hide conversations I've read from Waiting for you" (Appearance, hideread.ts). */
let hideRead = true;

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
/** `hide`: without the questions that were read, as the switch in Appearance has it. */
export const getWaitingList = (hide = hideRead) => waitingList(tasks, agents, waitingOpened, undefined, hide);
export const getHideRead = () => hideRead;
/** Applied at once: the list, the Dock badge, ⌘J and the daily nudge all read `getWaitingList`. */
export function setHideRead(hide: boolean): void {
  if (hide === hideRead) return;
  hideRead = hide;
  emit();
}
/** Text typed in this window and neither sent, saved nor cleared, whatever became of the wait it was typed for. */
export interface Draft {
  /** Which kind of field holds it, and what it is for: a conversation's name, a task's id. */
  field: string;
  of: string;
  /** `of` as the person knows it. Two drafts may have the same. */
  label: string;
  text: string;
}
const draftSources = new Set<() => Iterable<Draft>>();
/** A part of the window where text is typed says what it holds. */
export function addDraftSource(source: () => Iterable<Draft>): void {
  draftSources.add(source);
}
/** Every draft in the window. Read as it is now; ask before anything that would drop them. */
export const drafts = (): Draft[] => [...draftSources].flatMap((source) => [...source()]);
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

/** What is asked in front is about to change: was it there long enough to be read? */
function noteRead(): void {
  if (front.asks && performance.now() - front.since >= VIEW_SETTLE_MS) lastRead = front.agent;
}

/** Marks the agents, first recording the one in front of the user as seen, then tells whoever listens. */
function refresh(): void {
  const viewed = viewSettled && activeAgent !== unreadHold ? activeAgent : null;
  const waiting = windowFocused && viewed ? rawAgents.find((agent) => agent.name === viewed) : undefined;
  const now = Date.now() / 1000;
  let opened = waitingOpened;
  // A finished turn in front is recorded as opened, by its wait: a timestamp alone cannot tell two in the same second
  // apart. So is one under an open `shifu ask --you` question. A question is not: it may be covered there or scrolled
  // away, and once opened it can leave the list, so only the person's own opening counts (`dismissWaitingFor`). Nor is a
  // snoozed wait: it comes back unseen at its time.
  if (waiting?.status === "needs_reply" && waitingGroup({ ...waiting, ask: null }) === "new" && waiting.wait_id && !waiting.pending_questions?.length && !isSnoozed(waiting, now)) {
    opened = recordWaitingOpened(opened, waiting, true);
  }
  // Snoozed here, from the CLI or from the phone: whatever said it was opened before is forgotten (step 5).
  for (const agent of rawAgents) if (isSnoozed(agent, now)) opened = forgetWaitingOpened(opened, agent);
  if (opened !== waitingOpened) {
    waitingOpened = opened;
    waitingOpenedListeners.forEach((listener) => listener(waitingOpened));
  }
  // Nor is it read by being in front: it comes back as new.
  const snoozedInFront = !!waiting && isSnoozed(waiting, now);
  const next = recordViewed(seen, rawAgents, snoozedInFront ? null : viewed, windowFocused);
  if (next !== seen) {
    seen = next;
    seenListeners.forEach((l) => l(seen));
  }
  // What is asked in front of the person: nothing by a conversation marked unread, or whose wait is put aside.
  const unread = (name: string | null) => name === unreadHold || rawAgents.some((a) => a.name === name && isSnoozed(a, now));
  const agent = windowFocused && !covered && !unread(activeAgent) ? rawAgents.find((a) => a.name === activeAgent) : undefined;
  // It is the same question while its conversation works on, or ends a turn, under it: `state` is left out.
  const asks = agent && waitingGroup(agent) === "asked" ? JSON.stringify([agent.name, agent.session_id, { ...waitingKeys(agent), state: null }]) : undefined;
  if (asks !== front.asks) {
    noteRead();
    front = { asks, since: performance.now() };
  }
  front.agent = agent;
  if (lastRead && unread(lastRead.name)) lastRead = undefined;
  agents = markAgents(rawAgents, seen);
  emit();
  wakeAtSnoozeEnd(now);
}

/** A timer stands still while the Mac sleeps and the clock goes on, so the clock is looked at this often. */
const SNOOZE_LOOK_MS = 15_000;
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
  const look = () => {
    const left = next * 1000 - Date.now();
    if (left > 0) {
      snoozeTimer = setTimeout(look, Math.min(left + 50, SNOOZE_LOOK_MS));
      return;
    }
    snoozeTimerAt = Infinity;
    settle();
    refresh();
  };
  look();
}

/** Must come before the first `setAgents`: what the user had seen when the app last ran. */
export function initSeen(initial: Seen): void {
  seen = initial;
}

export function setAgents(next: readonly AgentView[]): void {
  rawAgents = next;
  refresh();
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
  receivedListeners.forEach((listener) => listener());
  return true;
}

/** Told of every list `receiveAgents` took, whichever way it came: once a command's list has brought a change, the
 *  watcher has nothing new to say. */
export const onAgentsReceived = (listener: () => void) => receivedListeners.add(listener);

export function initWaitingOpened(initial: WaitingSeen): void {
  waitingOpened = initial;
}

/** The conversation that was marked unread in front when Shifu last ran, and where to save a change. It holds until
 *  `windowRestored`, whatever panels the window shows until then. */
export function initUnreadHold(name: string | null, save: (name: string | null) => void): void {
  unreadHold = name;
  saveUnreadHold = save;
  restoring = true;
}

/** The task that was on screen is back: from now on another panel in front is the person's doing. */
export function windowRestored(): void {
  restoring = false;
}

function holdUnread(name: string | null): void {
  if (name === unreadHold) return;
  unreadHold = name;
  saveUnreadHold(name);
}

/** Called only after a user-requested opening succeeded. Polling and active-panel restoration do not dismiss. With read
 *  questions hidden, the one they had read in the conversation they came from counts as opened too. A conversation opened
 *  where they cannot see it, under something that stays over it (`setCovered`) or in a window that is away, is in front
 *  and no more. */
export function dismissWaitingFor(name: string): void {
  // The drawer says what was opened before the panel in front changes.
  noteRead();
  if (hideRead && lastRead && lastRead.name !== name) recordOpened([lastRead]);
  lastRead = undefined;
  const agent = agents.find((a) => a.name === name);
  if (covered || !windowFocused || !agent || isSnoozed(agent, Date.now() / 1000)) return;
  // Opened again, it is no longer held unread.
  if (name === unreadHold) holdUnread(null);
  recordOpened([agent]);
}

/** "Mark all read": these finished turns count as opened and as seen, as a click on each would have it, all in one go. One
 *  that has moved on since is left as it is now: what it says since was not read. */
export function markRead(turns: readonly AgentView[]): void {
  if (turns.some((turn) => turn.name === unreadHold && turn.wait_id === findAgent(turn.name)?.wait_id)) holdUnread(null);
  seen = turns.reduce((all, { name }) => recordViewed(all, turns, name, true), seen);
  seenListeners.forEach((l) => l(seen));
  recordOpened(turns);
}

function recordOpened(shown: readonly AgentView[]): void {
  const next = shown.reduce((opened, agent) => recordWaitingOpened(opened, agent, false, findAgent(agent.name)), waitingOpened);
  if (next === waitingOpened) return;
  waitingOpened = next;
  waitingOpenedListeners.forEach((listener) => listener(waitingOpened));
  refresh();
}

/** 标为未读: the reply counts as new again and returns to 在等你. */
export function markUnread(name: string): void {
  const { [name]: _seen, ...restSeen } = seen;
  const { [name]: _opened, ...restOpened } = waitingOpened;
  seen = restSeen;
  waitingOpened = restOpened;
  // One marked elsewhere leaves the one in front as it is.
  if (name === activeAgent) holdUnread(name);
  else if (name === lastRead?.name) lastRead = undefined;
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
    if (!restoring) holdUnread(null);
  }
  activeAgent = name;
  refresh();
}

export const isWindowFocused = () => windowFocused;
export function setWindowFocused(focused: boolean): void {
  if (focused && !windowFocused) settle();
  windowFocused = focused;
  refresh();
}

/** Something came to lie over the panel in front, or went: a question that comes up under it is not in front. */
export function setCovered(on: boolean): void {
  if (on === covered) return;
  covered = on;
  refresh();
}

/** Restart the wait before the panel in front counts as seen, and what is asked there as read. */
function settle(): void {
  noteRead();
  front.since = performance.now();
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
/** How many rows Waiting for you had, seen ones included (#422), when that was last told: the Dock badge's number. */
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
