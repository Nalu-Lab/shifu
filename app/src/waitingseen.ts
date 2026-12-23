import type { AgentView } from "./format";

export interface WaitingSeenEntry {
  session: string | null;
  keys: string[];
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

/** The `shifu ask --you` question it shows, by its own id: one asked on a wait that was already opened is not read, and
 *  a conversation put to sleep has no wait id left to know its question by. */
const askKey = (agent: AgentView): string | null =>
  agent.ask?.id && (agent.status === "needs_reply" || agent.asleep) ? `ask:${agent.ask.id}` : null;

export function recordWaitingOpened(seen: WaitingSeen, agent: AgentView): WaitingSeen {
  const { state, questions } = waitingKeys(agent);
  const ask = askKey(agent);
  const keys = [...(state ? [state] : []), ...(ask ? [ask] : []), ...questions];
  if (keys.length === 0) return seen;
  const previous = seen[agent.name];
  const session = agent.session_id ?? null;
  const known = previous?.session === session ? previous.keys : [];
  if (keys.length === known.length && keys.every((key) => known.includes(key))) return seen;
  return { ...seen, [agent.name]: { session, keys } };
}

/** Forgets that the wait `agent` shows now was opened, so it comes back unseen when its snooze ends (decision queue
 *  step 5). Its Codex questions keep their own marks. */
export function forgetWaitingOpened(seen: WaitingSeen, agent: AgentView): WaitingSeen {
  const entry = seen[agent.name];
  const { state } = waitingKeys(agent);
  if (!entry || !state || !entry.keys.includes(state)) return seen;
  return { ...seen, [agent.name]: { ...entry, keys: entry.keys.filter((key) => key !== state) } };
}

/** A waiting row can contain only the newly arrived questions from the same conversation. */
export function unseenWaitingAgent(agent: AgentView, seen: WaitingSeen): WaitingAgent | null {
  const entry = seen[agent.name];
  if (!entry || entry.session !== (agent.session_id ?? null)) return agent;
  const keys = waitingKeys(agent);
  const remaining = keys.questions.map((key, index) => ({ key, index })).filter(({ key }) => !entry.keys.includes(key));
  const ask = askKey(agent);
  const stateUnseen = (keys.state !== null && !entry.keys.includes(keys.state)) || (ask !== null && !entry.keys.includes(ask));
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
        && Array.isArray(value.keys) && value.keys.every((key) => typeof key === "string");
    });
    return Object.fromEntries(entries) as WaitingSeen;
  } catch {
    return {};
  }
}
