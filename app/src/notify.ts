/**
 * Background notifications (APP-SPEC-B4). An agent that becomes "waiting for approval" or "new reply" gets one
 * macOS notification, and only when the window is not in front. `notified` holds which wait of which agent was
 * already dealt with, so the same one never notifies twice.
 */
import { type AgentView, agentLabel, lastReply, needsYou, waitSince } from "./format";
import { tr } from "./i18n";
import type { Waiting } from "./tasks";

export interface Notice {
  /** Agent name, handed back to the page when the notification is clicked. */
  agent: string;
  title: string;
  body: string;
  /** Set for a new reply of a Claude agent whose session is known: Jev's verdict is asked before it is sent
   *  (APP-SPEC-C1). `since` is the reply's `status_since`. Approvals, a question tool's question, Codex and unknown
   *  sessions never wait: Jev judges finished turns. */
  jev?: { session: string; since: number };
}

export type Notified = ReadonlySet<string>;

const BODY_MAX = 80;

/** One wait can replace another without a change of status: a question asked after a finished reply. */
const keyOf = (a: Pick<AgentView, "name" | "status_since" | "wait_id">) => `${a.name}|${a.wait_id ?? a.status_since}`;

/** Approval states say so, with what is to be approved when known; a question tool's question is itself, and one that is
 *  not known is said to be one; a reply shows its start, cut short; no text at all reads "答完了". */
export function bodyOf(agent: Pick<AgentView, "status" | "last_message" | "waiting_for" | "wait_kind" | "silent">): string {
  if (agent.status === "needs_approval") return agent.waiting_for ? tr(`等你批准　${agent.waiting_for}`, `Needs your approval: ${agent.waiting_for}`) : tr("等你批准", "Needs your approval");
  if (agent.wait_kind === "question_tool" && !agent.waiting_for) return tr("有问题问你", "Has a question for you");
  // A turn can end on its question to the person (`shifu ask --you`) without another word.
  const text = (lastReply(agent) || agent.waiting_for || "").replace(/\s+/g, " ").trim();
  if (!text) return tr("答完了", "Done");
  const chars = [...text];
  return chars.length <= BODY_MAX ? text : `${chars.slice(0, BODY_MAX).join("")}…`;
}

function noticeOf(a: AgentView): Notice {
  const notice: Notice = { agent: a.name, title: agentLabel(a), body: bodyOf(a) };
  const askJev = a.kind === "claude" && a.status === "needs_reply" && a.wait_kind !== "question_tool" && a.session_id;
  return askJev ? { ...notice, jev: { session: a.session_id as string, since: a.status_since } } : notice;
}

/** Every agent that needs the user right now (the start-up list: nothing is announced for those). */
export function currentlyNeeding(agents: readonly AgentView[]): Notified {
  return new Set(agents.filter(needsYou).map(keyOf));
}

/** What to send for this agent list. A change that arrives while the window is in front is recorded without a
 *  notice: the sidebar already shows it. `agents` must carry the new/parked marks. */
export function nextNotices(
  notified: Notified,
  agents: readonly AgentView[],
  windowFocused: boolean,
): { notices: Notice[]; notified: Notified } {
  const fresh = agents.filter((a) => needsYou(a) && !notified.has(keyOf(a)));
  if (fresh.length === 0) return { notices: [], notified };
  const next = new Set([...notified, ...fresh.map(keyOf)]);
  const notices = windowFocused ? [] : fresh.map(noticeOf);
  return { notices, notified: next };
}

/** The agents whose notification should come out of Notification Center now: the ones that no longer need the user
 *  (seen, approved, gone) and the one in front of them while the window is focused. Only these go: opening one
 *  waiting session leaves the other sessions' notifications where they are. */
export function staleNotices(
  shown: ReadonlySet<string>,
  agents: readonly AgentView[],
  active: string | null,
  windowFocused: boolean,
): string[] {
  const waiting = new Set(agents.filter(needsYou).map((a) => a.name));
  return [...shown].filter((name) => !waiting.has(name) || (windowFocused && name === active));
}

/** Who the daily nudge is from (decision queue step 6): a click on it opens the oldest wait, as ⌘J would open a row. */
export const NUDGE_NOTICE = "@nudge";
/** The nudge goes out once a day from this hour, local time (Eddie, 2026-12-16: "one daily summary at 9:00"). */
export const NUDGE_HOUR = 9;
/** A wait counts once it began this long ago. */
export const NUDGE_AGE_SECS = 24 * 3600;

/** The local day of `now` as `YYYY-MM-DD`: the key the Shifu home keeps (app/src-tauri/src/nudge.rs). */
export function localDay(now: Date): string {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
}

/** The rows of Waiting for you whose wait began over a day before `nowSecs`, oldest first. `list` is the list as shown
 *  (tasks.ts `waitingList`): snoozed waits and answered ones are not in it, and sign-off rows are a list of their own. */
export function oldWaits(list: readonly Waiting[], nowSecs: number): Waiting[] {
  return list.filter((w) => nowSecs - waitSince(w.agent) > NUDGE_AGE_SECS)
    .sort((a, b) => waitSince(a.agent) - waitSince(b.agent) || a.agent.name.localeCompare(b.agent.name));
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** The summary for `list` at `nowSecs`, or null when no wait is over a day old. The title names the day: notify.rs
 *  finds a notification by its words, and keeps any that a live one shares, so yesterday's summary left in
 *  Notification Center must not read like today's. */
export function nudgeNotice(list: readonly Waiting[], nowSecs: number): Notice | null {
  const n = oldWaits(list, nowSecs).length;
  if (n === 0) return null;
  const date = new Date(nowSecs * 1000);
  return {
    agent: NUDGE_NOTICE,
    title: tr(`等你的事 · ${date.getMonth() + 1}月${date.getDate()}日`, `Waiting for you · ${MONTHS[date.getMonth()]} ${date.getDate()}`),
    body: tr(`${n} 件等了超过一天`, n === 1 ? "1 wait over a day old" : `${n} waits over a day old`),
  };
}

/** Where a click on the nudge goes: the oldest row of the list as it is at the click (the summary's own may have been
 *  answered since); null when nothing waits. */
export function nudgeTarget(list: readonly Waiting[]): Waiting | null {
  return [...list].sort((a, b) => waitSince(a.agent) - waitSince(b.agent) || a.agent.name.localeCompare(b.agent.name))[0] ?? null;
}

export interface NudgeDeps {
  now: () => Date;
  /** Waiting for you as shown now. */
  waits: () => readonly Waiting[];
  /** Takes `day` in the Shifu home: true only for the first window, run or restart to ask that day. */
  claim: (day: string) => Promise<boolean>;
  send: (notice: Notice) => Promise<void>;
}

/** The daily nudge: a check, called every minute. The first check at or after 09:00 on a day (at
 *  09:00 itself, or the first time the app is running after it) takes the day, and sends the summary when a wait is
 *  over a day old; with none, the day passes without one. Nothing is sent before 09:00, and nothing a second time on
 *  the same day. The notification is sent like any other (notify.rs): it does not bring the window forward. */
export function dailyNudger(deps: NudgeDeps): () => Promise<void> {
  let done: string | null = null;
  return async () => {
    const now = deps.now();
    const day = localDay(now);
    if (done === day || now.getHours() < NUDGE_HOUR) return;
    // Taken before the answer comes: a check while it is on its way, or after a failed claim, does not ask again (a
    // home that cannot be written reports once a day, not every minute).
    done = day;
    if (!(await deps.claim(day))) return;
    // The answer came on another day (past midnight, or the Mac slept on it): that day's summary is not sent late.
    if (localDay(deps.now()) !== day) return;
    // The list as it is once the day is taken: a wait answered or snoozed meanwhile is not counted.
    const notice = nudgeNotice(deps.waits(), Math.floor(deps.now().getTime() / 1000));
    if (notice) await deps.send(notice);
  };
}
