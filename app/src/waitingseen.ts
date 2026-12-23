import type { AgentView } from "./format";

export interface WaitingSeenEntry {
  session: string | null;
  /** What was opened. */
  keys: string[];
  /** What of it was also on screen in front of the person. Not in what 0.4.34 and before it saved. */
  onScreen?: string[];
}

export type WaitingSeen = Record<string, WaitingSeenEntry>;
export type WaitingAgent = AgentView & { waiting_state_seen?: boolean };
export const WAITING_SEEN_KEY = "shifu.waiting-seen";

// Persist an identifier for a state, without retaining its question or response text.
function textKey(text: string): string {
  let hash = 2166136261;
  for (let i = 0; i < text.length; i++) hash = Math.imul(hash ^ text.charCodeAt(i), 16777619);
  return (hash >>> 0).toString(36);
}

export function waitingKeys(agent: AgentView): { state: string | null; questions: string[] } {
  const state = agent.status === "needs_reply" || agent.status === "needs_approval"
    ? agent.wait_id ? `${agent.status}:wait:${agent.wait_id}` : `${agent.status}:${agent.status_since}:${textKey(`${agent.waiting_for ?? ""}\n${agent.last_message ?? ""}`)}`
    : null;
  const questions = agent.kind === "codex" && !agent.exited && agent.status !== "exited"
    ? (agent.pending_questions ?? []).map((text, index) => `question:${agent.pending_question_ids?.[index] ?? textKey(text)}`)
    : [];
  return { state, questions };
}

/** What is known of the session `agent` is in now. */
const entryOf = (seen: WaitingSeen, agent: AgentView): WaitingSeenEntry | undefined =>
  seen[agent.name]?.session === (agent.session_id ?? null) ? seen[agent.name] : undefined;

export function recordWaitingOpened(seen: WaitingSeen, agent: AgentView): WaitingSeen {
  const { state, questions } = waitingKeys(agent);
  const keys = [...(state ? [state] : []), ...questions];
  if (keys.length === 0) return seen;
  const known = entryOf(seen, agent) ?? { session: agent.session_id ?? null, keys: [] };
  if (keys.length === known.keys.length && keys.every((key) => known.keys.includes(key))) return seen;
  return { ...seen, [agent.name]: { ...known, keys } };
}

/** What a row shows, each by its key. A `shifu ask --you` question has its own id: it can come on a wait that was on
 *  screen without it, and it still waits, with no wait id left, once the conversation is put to sleep. */
function shownKeys(agent: WaitingAgent): string[] {
  const { state, questions } = waitingKeys(agent);
  const ask = agent.ask?.id && (agent.status === "needs_reply" || agent.asleep) ? [`ask:${agent.ask.id}`] : [];
  return [...(agent.waiting_state_seen ? [] : [...(state ? [state] : []), ...ask]), ...questions];
}

/** `agent` is on screen in front of the person: so is what of it was opened. */
export function recordWaitingOnScreen(seen: WaitingSeen, agent: AgentView): WaitingSeen {
  const entry = entryOf(seen, agent);
  if (!entry) return seen;
  const onScreen = shownKeys(agent).filter((key) => entry.keys.includes(key) || key.startsWith("ask:"));
  return onScreen.every((key) => entry.onScreen?.includes(key)) ? seen : { ...seen, [agent.name]: { ...entry, onScreen } };
}

/** Whether all that a row shows was opened and on screen. */
export function wasOnScreen(agent: WaitingAgent, seen: WaitingSeen): boolean {
  const onScreen = entryOf(seen, agent)?.onScreen;
  return !!onScreen && shownKeys(agent).every((key) => onScreen.includes(key));
}

/** Forgets that the wait `agent` shows now was opened, so it comes back unseen when its snooze ends (decision queue
 *  step 5). Its Codex questions keep their own marks. */
export function forgetWaitingOpened(seen: WaitingSeen, agent: AgentView): WaitingSeen {
  const entry = seen[agent.name];
  const { state } = waitingKeys(agent);
  if (!entry || !state || !entry.keys.includes(state)) return seen;
  const others = (keys: string[]) => keys.filter((key) => key !== state);
  return { ...seen, [agent.name]: { ...entry, keys: others(entry.keys), onScreen: entry.onScreen && others(entry.onScreen) } };
}

/** A waiting row can contain only the newly arrived questions from the same conversation. */
export function unseenWaitingAgent(agent: AgentView, seen: WaitingSeen): WaitingAgent | null {
  const entry = seen[agent.name];
  if (!entry || entry.session !== (agent.session_id ?? null)) return agent;
  const keys = waitingKeys(agent);
  const remaining = keys.questions.map((key, index) => ({ key, index })).filter(({ key }) => !entry.keys.includes(key));
  const stateUnseen = keys.state !== null && !entry.keys.includes(keys.state);
  if (!stateUnseen && remaining.length === 0) return null;
  if (remaining.length === keys.questions.length && stateUnseen) return agent;
  return {
    ...agent,
    waiting_state_seen: keys.state !== null && !stateUnseen,
    pending_questions: remaining.map(({ index }) => agent.pending_questions![index]),
    pending_question_ids: remaining.map(({ index }) => agent.pending_question_ids?.[index] ?? keys.questions[index]),
  };
}

/** Saves what changed from `before` to `after` into what is stored now: a second copy of the app shares the storage,
 *  and what it opened or marked unread meanwhile is not undone. */
export function saveWaitingSeen(storage: Pick<Storage, "getItem" | "setItem">, before: WaitingSeen, after: WaitingSeen): void {
  const stored = loadWaitingSeen(storage);
  for (const name of new Set([...Object.keys(before), ...Object.keys(after)])) {
    if (before[name] === after[name]) continue;
    if (after[name]) stored[name] = after[name];
    else delete stored[name];
  }
  storage.setItem(WAITING_SEEN_KEY, JSON.stringify(stored));
}

/** Local preferences can be absent or come from an interrupted or older write. */
export function loadWaitingSeen(storage: Pick<Storage, "getItem">): WaitingSeen {
  try {
    const parsed: unknown = JSON.parse(storage.getItem(WAITING_SEEN_KEY) ?? "{}");
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const entries = Object.entries(parsed).filter(([, entry]) => {
      if (!entry || typeof entry !== "object") return false;
      const value = entry as Partial<WaitingSeenEntry>;
      return (value.session === null || typeof value.session === "string")
        && [value.keys, value.onScreen ?? []].every((keys) => Array.isArray(keys) && keys.every((key) => typeof key === "string"));
    });
    return Object.fromEntries(entries) as WaitingSeen;
  } catch {
    return {};
  }
}
