/** What agents did on this Mac through Shifu computer use, as the watch view shows it (docs/design/computer-use.md,
 *  PR E). The backend (computerwatch.rs) hands over the relay's newest action lines as they are; this turns them
 *  into actions, drops what is not one, groups them by conversation and says who is acting right now. No DOM. */

import { tr } from "./i18n";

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
/** A request an agent made for apps (`shifu computer request`), waiting for the person: src/computer/grants.rs
 *  `list_requests`. The token's hash is never sent to the page. */
export interface GrantRequest {
  id: string;
  conversation: string;
  /** The conversation's title when Shifu launched it (from its launch record, never looked up by name here). */
  title: string | null;
  /** The Shifu home Shifu launched it in, when that is not this app's (`otherHome`): two homes can have
   *  conversations of the same name, with separate grants. */
  home: string | null;
  /** No Shifu launch stands behind it (an MCP client Shifu did not start): its grant holds in no particular task. */
  standalone: boolean;
  task: string | null;
  /** Empty only when the request is for the menu bar alone. */
  apps: string[];
  foreground: boolean;
  /** Screenshots of the menu bar strip (`zoom --menubar`): every app's menu bar icons, the clock and notification
   *  indicators, so the card says so. */
  menubar: boolean;
  /** How long the grant lasts once approved. */
  durationSeconds: number;
  reason: string;
  createdAt: number;
}

const REQUEST_ID = /^[0-9a-f-]{1,40}$/;

/** One waiting request as the backend lists it, or null when it is not one. */
export function toRequest(raw: unknown): GrantRequest | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const r = raw as Record<string, unknown>;
  const id = typeof r.id === "string" && REQUEST_ID.test(r.id) ? r.id : null;
  const conversation = typeof r.conversation === "string" && r.conversation ? r.conversation : null;
  const menubar = r.menubar === true;
  const apps = Array.isArray(r.apps) && (r.apps.length > 0 || menubar) && r.apps.every((a) => typeof a === "string" && a) ? (r.apps as string[]) : null;
  const duration = typeof r.durationSeconds === "number" && Number.isSafeInteger(r.durationSeconds) && r.durationSeconds > 0 ? r.durationSeconds : null;
  const createdAt = parseTime(r.createdAt);
  if (!id || !conversation || !apps || !duration || createdAt === null) return null;
  return {
    id, conversation, apps, durationSeconds: duration, createdAt,
    task: typeof r.task === "string" && r.task ? r.task : null,
    title: typeof r.title === "string" && r.title ? r.title : null,
    home: typeof r.otherHome === "string" && r.otherHome ? r.otherHome : null,
    standalone: r.standalone === true,
    foreground: r.foreground === true,
    menubar,
    reason: typeof r.reason === "string" ? r.reason : "",
  };
}

/** The waiting requests, oldest first; what is not one is left out. */
export function toRequests(raw: unknown): GrantRequest[] {
  if (!Array.isArray(raw)) return [];
  return raw.map(toRequest).filter((r): r is GrantRequest => r !== null).sort((a, b) => a.createdAt - b.createdAt || a.id.localeCompare(b.id));
}

/** "2 h", "30 min": how long a grant lasts. */
export function durationText(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  if (minutes % 60 === 0) return tr(`${minutes / 60} 小时`, `${minutes / 60} h`);
  return minutes < 60 ? tr(`${minutes} 分钟`, `${minutes} min`) : tr(`${Math.floor(minutes / 60)} 小时 ${minutes % 60} 分`, `${Math.floor(minutes / 60)} h ${minutes % 60} min`);
}

export interface WatchSnapshot {
  actions: unknown[];
  skipped: number;
  control: Record<string, unknown>;
  controlError: string | null;
  hotkey: Hotkey;
  /** Only in Stop's answer: Stop is on, but these permissions could not be withdrawn. */
  revokeError?: string | null;
  /** Requests for apps waiting for the person (PR D). */
  requests?: unknown[];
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

/** Refused before anything reached the screen: the codes the relay, the CLI and the helper record for a request
 *  they did not carry out (src/computer/record.rs and docs/COMPUTER-USE.md, PR C), and PR D's missing grant. */
export const REFUSAL_CODES = [
  "computer_stopped", "client_outdated", "app_blocked", "security_prompt_protected", "secure_field_protected",
  "sign_in_protected", "shifu_protected", "window_unchecked", "recipient_unknown", "user_active", "foreground_disabled",
  "feature_unsupported", "background_only_unsupported", "pixel_fallback_needs_background", "permission_denied", "needs_grants",
  "grant_required", "grant_scope", "grant_expired", "grant_revoked", "task_unknown", "screen_locked",
] as const;
const REFUSED = new Set<string>(REFUSAL_CODES);
/** A newer code of the same families. */
const REFUSAL = /_protected$|_blocked$|refus|grant|forbidden|not_allowed/i;

/** Why a request was not carried out, in words, for the codes the relay, CLI and helper record (PR C, PR D's grant);
 *  `null` for any other code, which is shown as it is. */
export function reasonOf(code: string): string | null {
  switch (code) {
    case "computer_stopped": return tr("你按了停止", "You pressed Stop");
    case "client_outdated": return tr("旧版 shifu 命令，没有执行", "An older shifu command; not run");
    case "app_blocked": return tr("密码管理器，不让 agent 碰", "A password manager; off limits to agents");
    case "security_prompt_protected": return tr("屏幕上有密码或同意提示", "A password or consent prompt is on screen");
    case "secure_field_protected": return tr("密码框，不让 agent 输入", "A password field; agents do not type there");
    case "sign_in_protected": return tr("登录窗口，由你来登录", "A sign-in window; signing in is yours");
    case "shifu_protected": return tr("Shifu 自己的窗口", "Shifu's own window");
    case "window_unchecked": return tr("窗口查不完，可能藏着密码框", "The window could not be checked through; it may hide a password field");
    case "recipient_unknown": return tr("不知道键盘焦点在哪", "Where the keyboard focus is could not be told");
    case "user_active": return tr("你正在用这台 Mac", "You were using this Mac");
    case "foreground_disabled": return tr("前台操作已关闭", "Foreground actions are turned off");
    case "feature_unsupported": return tr("辅助程序不支持，需要更新", "The helper does not support this; it needs updating");
    case "background_only_unsupported": return tr("这一步需要前台", "This step needs the foreground");
    case "pixel_fallback_needs_background": return tr("要改走后台路径", "Needs the background path");
    case "permission_denied": return tr("缺少 macOS 权限", "A macOS permission is missing");
    case "needs_grants": return tr("还没批准", "Not approved yet");
    case "grant_required": return tr("没有你批准的授权", "No permission from you");
    case "grant_scope": return tr("超出你批准的范围", "Outside what you approved");
    case "grant_expired": return tr("授权已到期", "The permission had expired");
    case "grant_revoked": return tr("授权已收回", "The permission was withdrawn");
    case "task_unknown": return tr("看不出属于哪个任务", "Which task it belongs to could not be told");
    case "screen_locked": return tr("屏幕锁着，什么都没发出", "The screen was locked; nothing was sent");
    default: return null;
  }
}

function outcomeOf(raw: Record<string, unknown>, ok: boolean, verification: string | null, error: string | null): Outcome {
  if (raw.refused === true || raw.kind === "refusal" || raw.kind === "refused" || (!ok && error && (REFUSED.has(error) || REFUSAL.test(error)))) return "refused";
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
    // The agent cursor is off unless the person turned it on: only `"overlay": true` counts.
    overlay: raw?.overlay === true,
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
 *  runs a little behind the relay's still counts a fresh action as fresh. A refusal is not acting (nothing reached
 *  the screen): it stays in the record but never lights the chip. */
export function actingNow(actions: readonly ComputerAction[], task: { id: string; agents: readonly string[] } | null,
  now: number): Acting | null {
  if (!task) return null;
  const recent = actions.filter((a) => a.outcome !== "refused" && ofTask(a, task) && now - a.at < ACTIVE_MS && a.at - now < ACTIVE_MS);
  if (!recent.length) return null;
  const latest = recent.reduce((a, b) => (b.at >= a.at ? b : a));
  return { latest, conversations: new Set(recent.map((a) => a.conversation)).size, until: latest.at + ACTIVE_MS };
}
