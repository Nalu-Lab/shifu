/** "Not now" on a Waiting row (decision queue step 5, Eddie 2026-12-16): a wait is put aside until a time, and comes
 *  back unseen then. The snooze itself is kept in the Shifu home (src/snooze.rs), one per wait id, so the CLI
 *  (`shifu status`, `shifu jump`) and the phone see the same one; this module only names the times, in the Mac's local
 *  time, and reads a view's `snoozed_until`. The times are defined here and nowhere else. */
import type { AgentView } from "./format";
import { tr } from "./i18n";

/** "This evening" is 18:00 today. It is offered only while it is more than an hour away, so it always means later
 *  than "In an hour". */
export const EVENING_HOUR = 18;
/** "Tomorrow morning" is 09:00 the next day... */
export const MORNING_HOUR = 9;
/** ...except in the small hours: before 05:00 the night still counts as the day before, and it is 09:00 today. */
export const NIGHT_ENDS_HOUR = 5;
const HOUR_MS = 3600_000;

export type SnoozeChoice = "hour" | "evening" | "morning";

/** The times offered at `now`, in order, each with its label and its end in Unix seconds. */
export function snoozeChoices(now: Date): { key: SnoozeChoice; label: string; until: number }[] {
  const at = (date: Date) => Math.floor(date.getTime() / 1000);
  const evening = new Date(now.getFullYear(), now.getMonth(), now.getDate(), EVENING_HOUR, 0, 0, 0);
  const morningDay = now.getHours() < NIGHT_ENDS_HOUR ? now.getDate() : now.getDate() + 1;
  const morning = new Date(now.getFullYear(), now.getMonth(), morningDay, MORNING_HOUR, 0, 0, 0);
  return [
    { key: "hour" as const, label: tr("1 小时后", "In an hour"), until: at(new Date(now.getTime() + HOUR_MS)) },
    ...(evening.getTime() - now.getTime() > HOUR_MS
      ? [{ key: "evening" as const, label: tr("今晚", "This evening"), until: at(evening) }] : []),
    { key: "morning" as const, label: tr("明早", "Tomorrow morning"), until: at(morning) },
  ];
}

/** Whether the wait `agent` shows is snoozed at `nowSecs`. The backend keeps `snoozed_until` for a while after its time
 *  (when the wait came back, for sleep: memory.ts `toSleep`), so the clock decides; the store wakes at that time. */
export const isSnoozed = (agent: Pick<AgentView, "snoozed_until">, nowSecs: number): boolean =>
  typeof agent.snoozed_until === "number" && agent.snoozed_until > nowSecs;

/** What a "Not now" press is bound to (onetap.ts): the conversation and the wait it shows. A row without a recorded
 *  wait (one from before wait ids, or a Codex question read from the transcript) cannot be snoozed. */
export function snoozeIdentity(agent: Pick<AgentView, "name" | "wait_id" | "status" | "exited" | "pending_questions" | "rested">): string | null {
  // Its row is there only for text typed in it (sidebar.ts `shownWaiting`): its wait is over.
  if (agent.rested) return null;
  if (agent.exited || !agent.wait_id?.trim() || (agent.status !== "needs_reply" && agent.status !== "needs_approval")) return null;
  // A row that shows Codex questions read from the transcript would hide them too: they have no wait id of their own.
  if (agent.pending_questions?.length) return null;
  return JSON.stringify([agent.name, agent.wait_id]);
}
