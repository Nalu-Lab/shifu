import { type AgentView, displayKey, shownAsk } from "./format";

export interface WaitingSeenEntry {
  session: string | null;
  keys: string[];
}

export type WaitingSeen = Record<string, WaitingSeenEntry>;
/** `ask_seen`: its question to the person was read, and the turn that ended since was not. */
export type WaitingAgent = AgentView & { waiting_state_seen?: boolean; ask_seen?: boolean };
export const WAITING_SEEN_KEY = "shifu.waiting-seen";

// Persist an identifier for a state, without retaining its question or response text.
function textKey(text: string): string {
  let hash = 2166136261;
  for (let i = 0; i < text.length; i++) hash = Math.imul(hash ^ text.charCodeAt(i), 16777619);
  return (hash >>> 0).toString(36);
}

/** What `agent` shows, by identity: its wait, as every version has recorded it, and what it asks the person. The marks
 *  of a question begin with `read:`, which no version up to 0.4.35 wrote. That one recorded (as `ask:`, `asked:`) also a
 *  question opened where nobody could see it, under another page or in a window that was away; those before it a wait for
 *  being in front, and a question behind a drawer. */
export function waitingKeys(agent: AgentView): { state: string | null; asks: string[]; questions: string[] } {
  const state = agent.status === "needs_reply" || agent.status === "needs_approval"
    ? agent.wait_id ? `${agent.status}:wait:${agent.wait_id}` : `${agent.status}:${agent.status_since}:${textKey(`${agent.waiting_for ?? ""}\n${agent.last_message ?? ""}`)}`
    : null;
  const questions = agent.kind === "codex" && !agent.exited && agent.status !== "exited"
    ? (agent.pending_questions ?? []).map((text, index) => `read:question:${agent.pending_question_ids?.[index] ?? textKey(text)}`)
    : [];
  const asks: string[] = [];
  // A `shifu ask --you` question goes by its id: it outlives the waits, and has none while its conversation works or
  // sleeps.
  const ask = shownAsk(agent);
  if (ask) asks.push(`read:ask:${ask.id}`);
  // One in its last line goes by the wait, also beside the other: it is what is left when that one is taken back.
  if (agent.status === "needs_reply" && displayKey(agent) === "asked") asks.push(`read:${state}`);
  return { state, asks, questions };
}

/** `inFront`: a finished turn that was only in front of the person, which opens no question. That, and an opening while
 *  an approval or a menu covers the open question (`menuUp`), leaves the question read or unread, as it was.
 *  `now`: the conversation as it is, where `agent` is as it was a while ago, or as its row shows it, without the questions
 *  that were read: a turn recorded since, and a question it still asks, stay recorded. */
export function recordWaitingOpened(seen: WaitingSeen, agent: AgentView, inFront = false, now = agent): WaitingSeen {
  const { state, asks, questions } = waitingKeys(agent);
  const previous = seen[agent.name];
  const session = agent.session_id ?? null;
  const known = previous?.session === session ? previous.keys : [];
  const is = waitingKeys(now), still = [`read:ask:${now.ask?.id}`, is.state, ...is.asks, ...is.questions];
  const keys = [...new Set([...(state ? [state] : []), ...(inFront ? [] : asks),
    ...known.filter((key) => still.includes(key)), ...questions])];
  if (keys.length === 0) return seen;
  if (keys.length === known.length && keys.every((key) => known.includes(key))) return seen;
  return { ...seen, [agent.name]: { session, keys } };
}

/** Forgets that the wait `agent` shows now was opened, with what it asks, so it comes back unseen when its snooze ends
 *  (decision queue step 5). Its Codex questions keep their own marks. */
export function forgetWaitingOpened(seen: WaitingSeen, agent: AgentView): WaitingSeen {
  const entry = seen[agent.name];
  const { state, asks } = waitingKeys(agent);
  const keys = entry?.keys.filter((key) => key !== state && !asks.includes(key));
  if (!keys || !state || keys.length === entry.keys.length) return seen;
  return { ...seen, [agent.name]: { ...entry, keys } };
}

/** A waiting row can contain only the newly arrived questions from the same conversation. */
export function unseenWaitingAgent(agent: AgentView, seen: WaitingSeen): WaitingAgent | null {
  const entry = seen[agent.name];
  if (!entry || entry.session !== (agent.session_id ?? null)) return agent;
  const keys = waitingKeys(agent);
  const remaining = keys.questions.map((key, index) => ({ key, index })).filter(({ key }) => !entry.keys.includes(key));
  const stateUnseen = [keys.state, ...keys.asks].some((key) => key !== null && !entry.keys.includes(key));
  if (!stateUnseen && remaining.length === 0) return null;
  const ask = shownAsk(agent);
  if (ask && entry.keys.includes(`read:ask:${ask.id}`)) return { ...agent, ask_seen: true };
  if (remaining.length === keys.questions.length && stateUnseen) return agent;
  return {
    ...agent,
    // Codex questions cover it also when none of them is left here.
    ask: null,
    waiting_state_seen: keys.state !== null && !stateUnseen,
    pending_questions: remaining.map(({ index }) => agent.pending_questions![index]),
    pending_question_ids: remaining.map(({ index }) => agent.pending_question_ids?.[index] ?? keys.questions[index]),
  };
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
