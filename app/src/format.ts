import { tr } from "./i18n";

export type Status = "starting" | "idle" | "running" | "needs_approval" | "needs_reply" | "exited";

/** A reply in "等你回复" is either new (not looked at yet) or parked (looked at, the agent is just waiting). */
export type Mark = "new" | "parked";

/** What a row shows: the status, with "needs_reply" split by its mark, and a new reply that ends on a question
 *  split off as "asked". */
export type ViewKey = Exclude<Status, "needs_reply"> | Mark | "asked" | "unready" | "asleep";

export const STARTUP_CHECK_SECS = 60;

/** Mirrors `AgentView` in app/src-tauri/src/agents.rs; `mark` is put on by the store (see attention.ts). */
export interface AgentView {
  icon_kind?: string;
  name: string;
  kind: string;
  cwd: string;
  dir_name: string;
  branch: string | null;
  /** Conversation topic from the terminal title, already cleaned; null when there is none. */
  title: string | null;
  /** The name the user gave it (right-click on its tab); shown in place of the topic. */
  label?: string | null;
  status: Status;
  status_since: number;
  last_message: string | null;
  /** One line on what it waits for: the question asked, the command to approve, or the reply's closing line.
   *  Absent in records an older `shifu` wrote. */
  waiting_for?: string | null;
  /** Explicit unanswered questions from this local Codex session, independent of whether it is still running. */
  pending_questions?: string[];
  /** Stable call/question identities, in the same order as pending_questions. */
  pending_question_ids?: string[];
  /** What it waits on the person for (`WaitKind` in src/status.rs); "none" when it waits on nobody. Absent from an
   *  older backend. */
  wait_kind?: "none" | "approval" | "question_tool" | "turn_question" | "turn_done";
  /** The id of the wait the hooks recorded; absent when there is none (a wait from before ids were recorded). */
  wait_id?: string;
  /** "Not now": that wait is put aside until then (Unix seconds; src/snooze.rs), and left out of Waiting for you, the
   *  Dock badge and ⌘J while it is ahead of the clock (snooze.ts `isSnoozed`). It stays for two days after its time,
   *  as when the wait came back (sleep counts from it, memory.ts), so always compare it with the clock. */
  snoozed_until?: number;
  /** "Done, let it rest": the wait of its finished turn was ended (src/rest.rs), so it is left out of Waiting for you,
   *  the Dock badge and ⌘J and counts as read. The rest of the view still says a finished turn: sleep goes by it. */
  rested?: boolean;
  pane_id?: string;
  /** The question it has open to the person (`shifu ask --you`, step 3), asked at `at` (Unix seconds). The backend alone
   *  decides when there is one, whatever the conversation does; `shownAsk` says when the window shows it. */
  ask?: { id: string; question: string; options: string[]; at?: number } | null;
  /** The question it ended an earlier reply with, at `at` (Unix seconds), which something other than the person has begun a
   *  turn over since (src/earlier.rs). Its rows say it until the person writes there or dismisses it, its own row on hover
   *  only while it waits on something else (sidebar.ts); nothing else goes by it. */
  asked_earlier?: { id: string; text: string; at: number } | null;
  /** Claude's session id from the hooks; null before the first one. */
  session_id?: string | null;
  /** Its last report was a finished turn (`Agent::turn_done`); absent in records from before the marker. */
  turn_done?: boolean;
  /** `last_message` is from an earlier turn (`Agent::silent`): the last one said nothing, or has not yet. */
  silent?: boolean;
  /** Its own last Stop said background tasks or scheduled wakeups are still coming (`Agent::pending_work`, #529);
   *  absent when nothing is. Such a conversation is not offered for sleep or closing. */
  pending_work?: boolean;
  /** The record's revision, raised by every save (`Agent::rev`). Current where the page closes by it (a conversation
   *  waiting on a reply to a finished turn); elsewhere it can lag until the next list (agents.rs `same_for_page`). */
  rev?: number;
  exited: boolean;
  /** Ended because Shifu put it to sleep to free memory (#361); opening it or a message wakes it. */
  asleep?: boolean;
  /** A relaunch of it reopens its saved conversation by id (`app_session::restartable`): Restart can bring back the
   *  same conversation. Absent when it cannot. */
  restartable?: boolean;
  progress?: {
    run_id: string;
    batch: string | null;
    completed: number | null;
    verified_total?: number | null;
    target: number;
    last_progress_at: number;
    deadline: string;
    phase: "observing" | "met" | "stalled" | "invalid" | "stopped";
    error: string | null;
    review?: ReviewUsage | null;
    receipt?: { id: string; evidence: string; sha256: string } | null;
  } | null;
  progress_error?: string | null;
  /** Messages from other conversations queued for it for over a minute: how many, when the oldest was queued
   *  (Unix seconds) and why delivery holds them, already in the window's language. Absent when none wait. */
  held?: { count: number; since: number; reason: string } | null;
  mark?: Mark;
}

/** A list of all agents with its place in the backend's order of reads (`Stamped` in agents.rs): a command's
 *  reply and a watcher event travel separately, and the higher `seq` is the later read. Null where the backend
 *  does not number its lists (the mocked ones in tests): those count in the order they arrive. */
export interface AgentsSnapshot {
  seq: number | null;
  agents: AgentView[];
}

/** What `agents_list` answered or an `agents` event carried. */
export function asAgentsSnapshot(payload: AgentsSnapshot | AgentView[]): AgentsSnapshot {
  return Array.isArray(payload) ? { seq: null, agents: payload } : payload;
}

export interface ReviewUsage {
  recorded_judgments: number;
  reported_judgments: number;
  input_tokens: number | null;
  cached_input_tokens: number | null;
  output_tokens: number | null;
}

const LABELS = (): Record<ViewKey, string> => ({
  starting: tr("启动中", "Starting"),
  unready: tr("启动待检查", "Check startup"),
  idle: tr("空闲", "Idle"),
  running: tr("运行中", "Running"),
  needs_approval: tr("等你批准", "Needs your approval"),
  new: tr("做完了", "Done"),
  asked: tr("待回复", "Needs reply"),
  parked: tr("停着", "Stopped"),
  exited: tr("已退出", "Exited"),
  asleep: tr("睡着", "Asleep"),
});

/** Lower number sits higher in the sidebar. */
const RANK: Record<ViewKey, number> = {
  needs_approval: 0,
  asked: 1,
  new: 1,
  running: 2,
  parked: 3,
  starting: 4,
  unready: 4,
  idle: 4,
  exited: 5,
  asleep: 5,
};

/** An unmarked reply counts as new: it is shown rather than hidden. */
/** The last non-empty line ends on a question mark, after trailing Markdown emphasis or code marks. */
function endsOnQuestion(text: string | null): boolean {
  const lines = (text ?? "").trimEnd().split("\n");
  const last = lines.pop() ?? "";
  const plain = last.replace(/^[*_`~\s]+/, "").replace(/[*_`~\s)）]+$/, "").trim();
  // A quote alone, or introduced by a colon, is a sample rather than a request.
  // Keep a request before a quote and questions with an outer question mark.
  const quoted = plain.match(/^(.*)[“「『‘"]([^“”「」『』‘’"\n]*)[”」』’"]$/);
  if (quoted) {
    const lead = quoted[1].replace(/^[\s>]+/, "").trim();
    const previous = lines.reverse().find((line) => line.trim())?.trim() ?? "";
    const direct = /^请回答(?:共 \d+ 问)?[:：]?$/.test(lead || previous);
    return (direct || (!!lead && !/[:：]$/.test(lead))) && /[?？]$/.test(quoted[2]);
  }
  return /[?？]$/.test(plain);
}

type Said = Pick<AgentView, "last_message" | "waiting_for" | "wait_kind" | "silent">;
type Waits = Pick<AgentView, "status" | "mark"> & Said & { asleep?: boolean };

/** The reply its last turn ended with; empty when that turn ended without one, or waits in a question tool: it has not ended. */
export const lastReply = (agent: Said): string => agent.silent || agent.wait_kind === "question_tool" ? "" : agent.last_message ?? "";

/** Whether the saved reply goes on to its closing line, which has no Markdown marks: then it says what came before it. */
const savedWhole = (reply: string, closing: string): boolean => plainLine(reply.trimEnd().split("\n").pop() ?? "").endsWith(closing);

/** A wait recorded as a question is one however it is worded ("Pick a branch:"). Else a reply asks when it ends on a
 *  question mark. `last_message` keeps only the start of a long reply, so the closing line is asked first when it is known. */
const asks = (agent: Said): boolean =>
  agent.wait_kind === "question_tool" || agent.wait_kind === "turn_question" || endsOnQuestion(agent.waiting_for && !savedWhole(agent.last_message ?? "", agent.waiting_for)
    ? agent.waiting_for : lastReply(agent) || agent.waiting_for || null);

export function viewKey(agent: Waits): ViewKey {
  if (agent.status === "exited" && agent.asleep) return "asleep";
  if (agent.status !== "needs_reply") return agent.status;
  if (agent.mark === "parked") return "parked";
  return asks(agent) ? "asked" : "new";
}

/** `shifu hook` keeps this many characters of a reply in `last_message` (LAST_MESSAGE_CHARS in src/hook.rs). */
const SAVED_REPLY_CHARS = 300;

/** A line that points at something instead of saying something: a Codex directive, a lone link, URL or path, or
 *  the label above such a list. Mirrors `points_elsewhere` in src/hook.rs, for records written before it. */
const pointsElsewhere = (line: string): boolean =>
  /^:+[A-Za-z][^{]*\{.*\}$/.test(line) || /^\[[^\]]*\]\([^)]*\)$/.test(line) || /^(https?:\/\/|\/|~\/)\S*$/.test(line) || /[:：]$/.test(line);

/** A line of a reply without its Markdown marks. "-17%", "--dry-run", "#587" and ">=90%" begin with none: a mark has a
 *  space after it, a ">" may have the words. "__" around one name is part of it ("__init__.py"), around other words it is
 *  bold ("__Sources:__"). `without_marks` and `without_bold` in src/hook.rs. */
export const plainLine = (line: string): string => line
  .replace(/(^|\W)__(?=\S)(.*?)__(?!\w)/g, (all: string, before: string, words: string) => (/\W/.test(words) ? before + words : all))
  .replace(/\*\*|`/g, "").replace(/^(?:\s|>(?![=\d])|[#*+-]+(?=\s|$))+/, "").trim();

/** What a waiting agent wants, in one line; empty when it does not wait or nothing says. */
export function waitingFor(agent: Pick<AgentView, "status"> & Said): string {
  if (agent.status !== "needs_approval" && agent.status !== "needs_reply") return "";
  if (agent.status === "needs_approval") return agent.waiting_for ?? "";
  if (agent.waiting_for && (agent.wait_kind === "question_tool" || !pointsElsewhere(agent.waiting_for))) return agent.waiting_for;
  // A record from an older `shifu`: the saved start of a reply ends where the reply does only when it was short.
  const reply = lastReply(agent);
  if ([...reply].length >= SAVED_REPLY_CHARS) return "";
  const lines = reply.split("\n").map(plainLine).filter((l) => l && !pointsElsewhere(l));
  return lines[lines.length - 1] ?? "";
}

/** Tools whose approval is about a command, a file change, a file read, a page or a search, by the names Claude
 *  Code, Codex, Kimi, Qwen and opencode give them in `PermissionRequest` (see `tool_detail` in src/hook.rs). */
const RUNS = new Set(["Bash", "bash", "shell", "Shell", "exec_command", "local_shell", "run_shell_command", "terminal"]);
const EDITS = new Set(["Edit", "MultiEdit", "Write", "NotebookEdit", "apply_patch", "edit", "write", "write_file", "replace", "patch"]);
const READS = new Set(["Read", "read", "read_file", "Glob", "glob", "Grep", "grep", "LS", "list", "list_directory"]);
const FETCHES = new Set(["WebFetch", "web_fetch", "webfetch", "fetch"]);
const SEARCHES = new Set(["WebSearch", "web_search", "websearch", "google_web_search"]);

/** An approval in words: `src/hook.rs` records it as "<tool>：<what it touches>" ("Bash：git push"); this says
 *  "要运行：git push". Text that is not in that form (Kimi's own wording, older records) is kept as it is. */
export function approvalSummary(what: string): string {
  const text = what.trim();
  const split = text.match(/^([A-Za-z_][\w.:-]*)：([\s\S]*)$/);
  const [tool, detail] = split ? [split[1], split[2].trim()] : /^[A-Za-z_][\w.:-]*$/.test(text) ? [text, ""] : ["", text];
  if (!tool) return detail;
  const command = detail.replace(/^(?:\S*\/)?(?:ba|z)?sh\s+-l?c\s+/, "");
  const say = (verb: string, alone: string, shown = detail) => (detail ? tr(`${verb}：${shown}`, `${verb}: ${shown}`) : alone);
  if (RUNS.has(tool)) return say(tr("要运行", "Run"), tr("要运行命令", "Run a command"), command);
  if (EDITS.has(tool)) return say(tr("要改", "Edit"), tr("要改文件", "Edit a file"));
  if (READS.has(tool)) return say(tr("要读", "Read"), tr("要读文件", "Read a file"));
  if (FETCHES.has(tool)) return say(tr("要访问", "Open"), tr("要访问网页", "Open a web page"));
  if (SEARCHES.has(tool)) return say(tr("要搜索", "Search"), tr("要上网搜索", "Search the web"));
  if (tool === "ExitPlanMode" || tool === "exit_plan_mode") return tr("计划写好了，等你批准", "Plan ready, needs your approval");
  const mcp = tool.match(/^mcp__(.+?)__(.+)$/);
  const name = mcp ? tr(`${mcp[1]} 的 ${mcp[2]}`, `${mcp[2]} from ${mcp[1]}`) : tool;
  return detail ? tr(`要用 ${name}：${detail}`, `Use ${name}: ${detail}`) : tr(`要用 ${name}`, `Use ${name}`);
}

/** Whether `line` is a closing line that can lack its beginning, which may be a "not": the hooks keep the last 1,000
 *  characters of a longer one (hook.rs `CLOSING_LINE_CHARS`), and kept 200 until 0.4.36. */
export function cutInFront(agent: Pick<AgentView, "status" | "waiting_for" | "wait_kind">, line: string): boolean {
  const kept = agent.status === "needs_reply" && agent.wait_kind !== "question_tool" ? agent.waiting_for ?? "" : "";
  return [200, 1000].includes([...kept].length) && line.trim() === kept.trim();
}

/** One line of at most `max` characters, whitespace collapsed. A command, a path or a result is cut at its end; a
 *  question keeps its end ("…要我现在合并吗？"), and so does a result that has one there ("… Deploy it? (yes/no)"). */
export function clip(text: string, max: number, keep: "start" | "end"): string {
  const flat = text.replace(/\s+/g, " ").trim();
  const chars = [...flat];
  if (chars.length <= max) return flat;
  return keep === "start" ? `${chars.slice(0, max - 1).join("").trimEnd()}…` : `…${chars.slice(chars.length - max + 1).join("").trimStart()}`;
}

/** Reading a follow-up is not answering it. Keep its icon until the reported status changes.
 *  A missing readiness callback is a reason to inspect the terminal, not proof of idle or an approval. */
export function displayKey(agent: AgentView, nowSecs = Math.floor(Date.now() / 1000)): ViewKey {
  if (agent.status === "needs_reply" && asks(agent)) return "asked";
  return agent.status === "starting" && nowSecs - agent.status_since >= STARTUP_CHECK_SECS
    ? "unready" : viewKey(agent);
}

/** An approval or a menu of the conversation's own is up. The window shows only that then: a button of its question to
 *  the person beside it would be taken for an answer to it. */
export const menuUp = (agent: AgentView): boolean =>
  agent.status === "needs_approval" || agent.wait_kind === "question_tool" || !!agent.pending_questions?.length;

/** The question to the person that the window shows: the open one, also while its conversation works or sleeps. */
export function shownAsk(agent: AgentView | null | undefined): NonNullable<AgentView["ask"]> | null {
  if (!agent?.ask?.id || typeof agent.ask.question !== "string") return null;
  return menuUp(agent) || (agent.exited && !agent.asleep) ? null : agent.ask;
}

/** Since when it waits on the person: since it asked, whatever it has done since, else since its state began. */
export const waitSince = (agent: AgentView): number => shownAsk(agent)?.at || agent.status_since;

export const statusLabel = (key: ViewKey): string => LABELS()[key];

export const statusHint = (key: ViewKey): string =>
  key === "unready" ? tr("尚未收到就绪状态，打开终端查看提示。", "No ready signal yet. Open the terminal to check.")
    : key === "asked" ? tr("打开会话回复追问。", "Open the conversation to answer the follow-up question.")
    : key === "exited" ? tr("点开会自动恢复；没接回的话，点它终端上方横条里的「恢复会话」或「重试」。", "Click to resume; if it does not come back, use Resume or Retry on the bar above its terminal.")
    : key === "asleep" ? tr("Shifu 让它睡了以省内存。点开它，或别的对话给它发消息，就会接回原来的对话。", "Shifu put it to sleep to save memory. Opening it, or a message from another conversation, brings back the same conversation.") : "";

export const viewRank = (agent: Waits): number => RANK[viewKey(agent)];

/** The name to show for an agent: the user's own name for it, else its topic, else the session name. */
export const agentLabel = (agent: Pick<AgentView, "label" | "title" | "name">): string =>
  agent.label || agent.title || agent.name;

export function ageText(secs: number): string {
  if (secs < 60) return tr("刚刚", "just now");
  if (secs < 3600) return tr(`${Math.floor(secs / 60)} 分钟`, `${Math.floor(secs / 60)}m`);
  if (secs < 86400) return tr(`${Math.floor(secs / 3600)} 小时`, `${Math.floor(secs / 3600)}h`);
  return tr(`${Math.floor(secs / 86400)} 天`, `${Math.floor(secs / 86400)}d`);
}

/** What a row says of the question its conversation asked earlier; empty when there is none. `nowSecs`: with its age. */
export function askedEarlier(agent: Pick<AgentView, "asked_earlier">, nowSecs?: number): string {
  const question = agent.asked_earlier;
  if (!question) return "";
  const age = nowSecs === undefined ? "" : ageText(nowSecs - question.at);
  return tr(`之前问过${age && `（${age}）`}：${question.text}`, `Asked earlier${age && ` (${age})`}: ${question.text}`);
}

/** What a row says about messages held in its queue ("1 条消息已等 3 分钟：…"); empty when none are. */
export function heldText(agent: Pick<AgentView, "held">, nowSecs: number): string {
  const held = agent.held;
  if (!held || held.count < 1) return "";
  // Held queues are reported after a minute; a clock slightly behind must not read "just now".
  const age = ageText(Math.max(60, nowSecs - held.since));
  return tr(`${held.count} 条消息已等 ${age}：${held.reason}`, `${held.count} ${held.count === 1 ? "message" : "messages"} waiting ${age}: ${held.reason}`);
}

/** The same for a row that stands for several conversations (a folded task, a role, a bot): how many messages are
 *  held among them, and one line per conversation that has some, each starting with its name. */
export function heldSummary(agents: readonly Pick<AgentView, "held" | "label" | "title" | "name">[], nowSecs: number): { count: number; text: string } {
  const holding = agents.filter((a) => heldText(a, nowSecs));
  return {
    count: holding.reduce((sum, a) => sum + (a.held?.count ?? 0), 0),
    text: holding.map((a) => `${agentLabel(a)}${tr("：", ": ")}${heldText(a, nowSecs)}`).join("\n"),
  };
}

export function statusLine(agent: AgentView, nowSecs: number): string {
  const key = displayKey(agent, nowSecs);
  const age = ageText(nowSecs - agent.status_since);
  return key === "asked" ? age : `${statusLabel(key)} ${age}`;
}

/** A row's second line while its conversation has nothing to say (tasks.ts `rowSaid`): the state word, then the
 *  conversation's title unless it nearly repeats the name on the first line (#423). A follow-up question says no word, as
 *  in `statusLine`. */
export function rowSubline(agent: AgentView, nowSecs: number, name: string): string {
  const key = displayKey(agent, nowSecs);
  const state = key === "asked" ? "" : statusLabel(key);
  const title = agentLabel(agent);
  return [state, nearlySame(title, name) ? "" : title].filter(Boolean).join(" · ");
}

/** Two names that say the same: equal, or one inside the other, ignoring case and white space ("Login bug" and
 *  "Fix the login bug"). An empty one repeats anything. */
export function nearlySame(a: string, b: string): boolean {
  const flat = (s: string) => s.replace(/\s+/g, "").toLocaleLowerCase();
  const x = flat(a);
  const y = flat(b);
  return x.includes(y) || y.includes(x);
}

export function sortAgents(agents: readonly AgentView[]): AgentView[] {
  return [...agents].sort(
    (a, b) => viewRank(a) - viewRank(b) || a.status_since - b.status_since || a.name.localeCompare(b.name),
  );
}

/** Needs the user now: waiting for an approval, or a reply not looked at yet. Parked replies do not. */
export function needsYou(agent: Waits): boolean {
  const key = viewKey(agent);
  return key === "needs_approval" || key === "new" || key === "asked";
}

/** The last three folders of a path, for places too narrow for the whole thing. */
export function shortPath(path: string, keep = 3): string {
  const parts = path.split("/").filter(Boolean);
  return parts.length <= keep ? path.replace(/\/$/, "") : `…/${parts.slice(-keep).join("/")}`;
}
