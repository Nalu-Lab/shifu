/** What agents did on this Mac through Shifu computer use, as the watch view shows it (docs/design/computer-use.md,
 *  PR E). The backend (computerwatch.rs) hands over the relay's newest action lines as they are; this turns them
 *  into actions, drops what is not one, groups them by conversation and says who is acting right now. No DOM. */

/** A conversation counts as acting for this long after its last action. */
export const ACTIVE_MS = 5000;

export type Outcome = "verified" | "done" | "failed" | "refused";

export interface ComputerAction {
  id: string;
  /** When, in milliseconds since 1970. */
  at: number;
  conversation: string;
  task: string | null;
  app: string;
  bundleId: string | null;
  kind: string;
  /** Short text for people (`click "Save"`); never typed text. */
  summary: string;
  ok: boolean;
  /** The helper's verification state (`verified`, `unverified`, …), when it gave one. */
  verification: string | null;
  error: string | null;
  outcome: Outcome;
  before: string | null;
  after: string | null;
}

export interface Control {
  /** True also when the switch is unreadable: the relay counts that as stopped (fail closed), so the page does too. */
  stopped: boolean;
  /** The relay believes the switch as written. When false only Stop rewrites it; Resume and the overlay are refused. */
  readable: boolean;
  /** Raised by every Stop; a Resume names the one it saw. */
  stopGeneration: number;
  /** Milliseconds since 1970, when known. */
  stoppedAt: number | null;
  overlay: boolean;
}

export interface Hotkey {
  registered: boolean;
  error: string | null;
}

/** What the backend sends (`computer_watch_get`, the `computer` event). */
export interface WatchSnapshot {
  actions: unknown[];
  skipped: number;
  control: Record<string, unknown>;
  controlError: string | null;
  hotkey: Hotkey;
  /** Only in Stop's answer: Stop is on, but these permissions could not be withdrawn. */
  revokeError?: string | null;
}

const text = (v: unknown): string | null => (typeof v === "string" && v.trim() ? v.trim() : null);

/** A time as the record may write it: an ISO 8601 string, or a number of seconds or milliseconds. */
/** The latest time a JavaScript Date can hold; anything later is not a time. */
const MAX_TIME = 8.64e15;

export function parseTime(v: unknown): number | null {
  if (typeof v === "number" && Number.isFinite(v) && v > 0) {
    const ms = v < 1e11 ? v * 1000 : v;
    return ms <= MAX_TIME ? ms : null;
  }
  if (typeof v === "string" && v.trim()) {
    const n = Number(v);
    if (Number.isFinite(n) && /^\d+(\.\d+)?$/.test(v.trim())) return parseTime(n);
    const t = Date.parse(v);
    return Number.isNaN(t) ? null : t;
  }
  return null;
}

/** An error code or message, whether the record writes a string or `{code, message}`. */
function errorText(v: unknown): string | null {
  if (typeof v === "string") return text(v);
  if (v && typeof v === "object") {
    const o = v as Record<string, unknown>;
    return text(o.code) ?? text(o.message);
  }
  return null;
}

/** Refused before it reached the screen, by the relay's codes (PR C): Stop (`computer_stopped`), a blocked app
 *  (`app_blocked`), a protected prompt, field or Shifu window (`*_protected`), the person at the keyboard
 *  (`user_active`), no foreground (`foreground_disabled`); and no grant (PR D). */
const REFUSAL = /computer_stopped|_protected$|blocked|user_active|foreground_disabled|refus|grant|forbidden|not_allowed/i;

function outcomeOf(raw: Record<string, unknown>, ok: boolean, verification: string | null, error: string | null): Outcome {
  if (raw.refused === true || raw.kind === "refusal" || raw.kind === "refused" || (!ok && error && REFUSAL.test(error))) return "refused";
  if (!ok) return "failed";
  return verification === "verified" ? "verified" : "done";
}

/** A screenshot name as the record gives it: a plain file name in `actions/shots/` (the backend checks again). */
const shot = (v: unknown): string | null => {
  const name = text(v);
  return name && /^[A-Za-z0-9][A-Za-z0-9._-]*\.(png|jpe?g)$/i.test(name) ? name : null;
};

/** One line of the record as an action, or null when it is not one (wrong version, no time, no conversation). */
export function toAction(raw: unknown): ComputerAction | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const o = raw as Record<string, unknown>;
  if (o.v !== undefined && o.v !== 1) return null;
  const at = parseTime(o.at);
  const conversation = text(o.conversation);
  if (at === null || !conversation) return null;
  const kind = text(o.kind) ?? "action";
  const ok = o.ok === true;
  const v = o.verification;
  const verification = typeof v === "string" ? text(v) : v && typeof v === "object" ? text((v as Record<string, unknown>).state) : null;
  const error = errorText(o.error);
  return {
    id: text(o.id) ?? `${conversation}@${at}#${kind}`,
    at,
    conversation,
    task: text(o.task),
    app: text(o.app) ?? text(o.bundleId) ?? "",
    bundleId: text(o.bundleId),
    kind,
    summary: text(o.summary) ?? kind,
    ok,
    verification,
    error,
    outcome: outcomeOf(o, ok, verification, error),
    before: shot(o.before),
    after: shot(o.after),
  };
}

/** The record's lines as actions, oldest first; `dropped` counts lines that were not actions. A repeated id keeps
 *  its last line. */
export function toActions(lines: readonly unknown[]): { actions: ComputerAction[]; dropped: number } {
  const byId = new Map<string, ComputerAction>();
  let dropped = 0;
  for (const line of lines) {
    const action = toAction(line);
    if (!action) dropped++;
    else {
      byId.delete(action.id);
      byId.set(action.id, action);
    }
  }
  return { actions: [...byId.values()].sort((a, b) => a.at - b.at), dropped };
}

/** The switch as the relay (src/computer/record.rs) reads it: `stopped` must be true or false and `stopGeneration`,
 *  when there, a whole number; anything else, or a file the backend could not read (`error`), counts as stopped. */
export function toControl(raw: Record<string, unknown> | null | undefined, error?: string | null): Control {
  const generation = raw?.stopGeneration;
  const whole = typeof generation === "number" && Number.isSafeInteger(generation) && generation >= 0;
  const readable = !error && typeof raw?.stopped === "boolean" && (generation === undefined || generation === null || whole);
  return {
    stopped: readable ? raw?.stopped === true : true,
    readable,
    stopGeneration: whole ? generation : 0,
    stoppedAt: parseTime(raw?.stoppedAt),
    overlay: raw?.overlay !== false,
  };
}

export interface ActionGroup {
  conversation: string;
  /** Newest first. */
  actions: ComputerAction[];
  newest: number;
}

/** The record by conversation: the one that acted last first, each one's actions newest first. */
export function groupByConversation(actions: readonly ComputerAction[]): ActionGroup[] {
  const groups = new Map<string, ComputerAction[]>();
  for (const action of actions) {
    const list = groups.get(action.conversation) ?? [];
    list.push(action);
    groups.set(action.conversation, list);
  }
  return [...groups].map(([conversation, list]) => {
    const sorted = [...list].sort((a, b) => b.at - a.at);
    return { conversation, actions: sorted, newest: sorted[0].at };
  }).sort((a, b) => b.newest - a.newest);
}

/** Whether `action` belongs to the task on screen: named for it, or done by one of its conversations. */
export const ofTask = (action: ComputerAction, task: { id: string; agents: readonly string[] }): boolean =>
  action.task === task.id || task.agents.includes(action.conversation);

export interface Acting {
  /** The newest action of the task within `ACTIVE_MS`. */
  latest: ComputerAction;
  /** How many of the task's conversations acted in that window. */
  conversations: number;
  /** When this stops being true, unless something newer comes. */
  until: number;
}

/** Who of the task on screen is acting on the Mac now: something it did within the last `ACTIVE_MS`. A clock that
 *  runs a little behind the relay's still counts a fresh action as fresh. */
export function actingNow(actions: readonly ComputerAction[], task: { id: string; agents: readonly string[] } | null,
  now: number): Acting | null {
  if (!task) return null;
  const recent = actions.filter((a) => ofTask(a, task) && now - a.at < ACTIVE_MS && a.at - now < ACTIVE_MS);
  if (!recent.length) return null;
  const latest = recent.reduce((a, b) => (b.at >= a.at ? b : a));
  return { latest, conversations: new Set(recent.map((a) => a.conversation)).size, until: latest.at + ACTIVE_MS };
}
