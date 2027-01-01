import { invoke } from "@tauri-apps/api/core";
import type { Hit } from "./search";
import type { Resources } from "./memory";
import { type AgentView, type AgentsSnapshot, asAgentsSnapshot } from "./format";
import type { Seen } from "./attention";
import type { Limits } from "./limits";
import type { Goals, TaskGoal } from "./progress";
import type { AgentModels } from "./models";
import type { AwaitingSignoff, Changed, TaskFile } from "./tasks";
import type { CatAppearance } from "./cattraits";
import type { WatchSnapshot } from "./computerfeed";
import { previewRefusal, type Grant, type PreviewKind } from "./untrusted";

/** The numbered list; apply it with the store's `receiveAgents`, never `setAgents` (an older list is dropped). */
/** "Not now" (decision queue step 5): snoozes wait `waitId` of `name` until `until` (Unix seconds); refused with
 *  "stale_wait" when that is no longer its wait. */
export const snoozeWait = (name: string, waitId: string, until: number) => invoke<void>("snooze_wait", { name, waitId, until });
/** "Done, let it rest" (#542): ends wait `waitId` of `name`, a finished turn that asks nothing; refused with
 *  "stale_wait" when that is no longer its wait. */
export const restWait = (name: string, waitId: string) => invoke<void>("rest_wait", { name, waitId });
/** Takes question `id`, which the row of `name` says was asked earlier, off it (src/earlier.rs). False, with nothing done,
 *  when that is not the question it says (any more). */
export const dismissQuestion = (name: string, id: string) => invoke<boolean>("dismiss_question", { name, id });
/** Tasks awaiting the master's sign-off, listed read-only in Waiting for you. */
export const signoffsAwaiting = () => invoke<AwaitingSignoff[]>("signoffs_awaiting");
export const agentsList = async () => asAgentsSnapshot(await invoke<AgentsSnapshot | AgentView[]>("agents_list"));
/** The same, with what only a Codex transcript tells of read now too: a question of Codex's own is up to two seconds late in
 *  the other one. */
export const agentsListNow = async () => asAgentsSnapshot(await invoke<AgentsSnapshot | AgentView[]>("agents_list", { questions: true }));
/** Runs before every command that starts an agent's process: on a fresh install it asks the permission question
 *  first (permissions.ts). `kind` is left out where only the agent's name is known. */
let beforeAgentStart: (kind?: string) => Promise<void> = () => Promise.resolve();
export const setBeforeAgentStart = (gate: (kind?: string) => Promise<void>) => {
  beforeAgentStart = gate;
};
const starting = <T>(kind: string | undefined, cmd: string, args: Record<string, unknown>) =>
  beforeAgentStart(kind).then(() => invoke<T>(cmd, args));
/** Runs before an existing conversation's process is started again (Resume, Retry), whoever asks: the sidebar, a
 *  search result, the exited banner. main.ts brings a pinned role's instructions up to date there (#313). */
let beforeRelaunch: (name: string) => Promise<void> = () => Promise.resolve();
export const setBeforeRelaunch = (step: (name: string) => Promise<void>) => {
  beforeRelaunch = step;
};
const relaunching = (name: string, cmd: string, more: Record<string, unknown> = {}) =>
  beforeRelaunch(name).then(() => starting<void>(undefined, cmd, { name, ...more }));

export const agentNew = (kind: string, cwd: string) => starting<string>(kind, "agent_new", { kind, cwd });
/** Ends the agent and takes it off its task. */
export const agentKill = (name: string) => invoke<TaskFile>("agent_kill", { name });
/** null before the first start of this version. */
/** Blank goes back to the conversation topic. */
export const agentRename = (name: string, label: string) => invoke<void>("agent_rename", { name, label });
export const seenLoad = () => invoke<Seen | null>("seen_load");
export const seenSave = (seen: Seen) => invoke<void>("seen_save", { seen });
export const setAttention = (count: number) => invoke<void>("set_attention", { count });
/** Shows a macOS notification; clicking it brings the window forward and answers with the `notify-jump` event. */
export const notifySend = (agent: string, title: string, body: string) =>
  invoke<void>("notify_send", { agent, title, body });
/** The daily nudge (notify.ts `dailyNudger`): true only for the first window, run or restart to take `day` (local
 *  `YYYY-MM-DD`), kept in the Shifu home. */
export const nudgeClaim = (day: string) => invoke<boolean>("nudge_claim", { day });
/** Takes these agents' notifications out of Notification Center; the others stay. */
export const notifyRemove = (agents: string[]) => invoke<void>("notify_remove", { agents });
/** The end of Jev's waiting log (see jev.ts); null when the file does not exist. */
export const jevLogTail = () => invoke<string | null>("jev_log_tail");
export const limitsGet = () => invoke<Limits>("limits_get");
export const limitsRefresh = () => invoke<void>("limits_refresh");
export const goalsGet = () => invoke<Goals>("goals_get");
export const resourcesGet = () => invoke<Resources>("resources_get");
/** The conversations on screen now; a close in flight stops for any of them (`app_session::set_on_screen`). */
export const onScreenSet = (names: string[]) => invoke<void>("on_screen_set", { names });
/** Whether the window is hidden; the backend polls less while it is (`hidden.rs`). */
export const windowHiddenSet = (hidden: boolean) => invoke<void>("window_hidden_set", { hidden });
/** Ends one idle conversation, as the user saw it (its record's revision), to free memory; it reopens exactly by
 *  its saved session id. Rejects with the reason when it was left open. */
export const agentCloseIdle = (seen: { name: string; session_id: string; rev: number; sleep?: boolean }) => invoke<void>("agent_close_idle", { seen });
export type PowerMode = "off" | "system" | "display";
export interface PowerStatus {
  mode: PowerMode;
  until: number | null;
  minutes: number | null;
  lid: { enabled: boolean; active: boolean; ready: boolean; paused: "hot" | "low_battery" | null; error: string | null };
}
export const powerGet = () => invoke<PowerStatus>("power_get");
export const powerSet = (mode: PowerMode) => invoke<PowerStatus>("power_set", { mode });
export const powerTimer = (minutes: number | null) => invoke<PowerStatus>("power_timer", { minutes });
export const powerLid = (enabled: boolean) => invoke<PowerStatus>("power_lid", { enabled });
export const powerLidSetup = () => invoke<PowerStatus>("power_lid_setup");
export type BotId = string;
export interface BotProfile {
  name: string;
  purpose: string;
  appearance: CatAppearance | null;
}
export interface ResidentBot extends BotProfile {
  id: BotId;
  dir: string;
  joined: boolean;
}
export const botList = () => invoke<ResidentBot[]>("bot_list");
export const botJoin = (id: BotId) => invoke<ResidentBot[]>("bot_join", { id });
export const botLeave = (id: BotId) => invoke<ResidentBot[]>("bot_leave", { id });
export const botSave = (id: BotId, profile: BotProfile) => invoke<ResidentBot[]>("bot_save", { id, profile });
/** A new name alone; its role and look stay as saved (`Bots::rename`). */
export const botRename = (id: BotId, name: string) => invoke<ResidentBot[]>("bot_rename", { id, name });
export const botOpen = (id: BotId, kind: string, pick: PickArgs) => starting<Changed>(kind, "bot_open", { id, kind, ...pick });

export const pmDir = () => invoke<string>("pm_dir");
/** The pinned roles in 我的 Bot (`shown`, null until decided) and the roles whose folder an earlier version left. */
export const rolesGet = () => invoke<{ shown: string[] | null; present: string[] } | null>("roles_get");
export const rolesSet = (roles: string[]) => invoke<void>("roles_set", { roles });
/** `<home>/bots`, where every resident bot's own folder is. */
export const botsDir = () => invoke<string>("bots_dir");
/** Brings an open pinned role's Shifu-made instructions up to date (language, version); the user's edits stay. */
export const roleRefresh = (role: string) => invoke<void>("role_refresh", { role });
/** Why the installed `shifu` CLI does not match this app, or null when it does. */
export const cliMismatch = () => invoke<string | null>("cli_mismatch");
/** After an update that changed the signing certificate: whether the chats still run under the old build (F28). */
export const staleTerminalCheck = () => invoke<{ chats: number } | null>("stale_terminal_check");
export const staleTerminalRestart = () => invoke<void>("stale_terminal_restart");
export const staleTerminalDismiss = () => invoke<void>("stale_terminal_dismiss");
export const pmOpen = (kind: string, pick: { model: string | null; effort: string | null }) =>
  starting<Changed>(kind, "pm_open", { kind, ...pick });
export const dailyDir = () => invoke<string>("daily_dir");
export const dailyOpen = (kind: string, pick: { model: string | null; effort: string | null }) =>
  starting<Changed>(kind, "daily_open", { kind, ...pick });
export const searchConversations = (query: string) => invoke<Hit[]>("search_conversations", { query });
export const modelsList = () => invoke<AgentModels[]>("models_list");
export const cliTabsApplied = (applied: Record<string, string>) => invoke<void>("cli_tabs_applied", { applied });
export const tasksLoad = () => invoke<TaskFile>("tasks_load");
/** An empty `name` makes the backend call the task "任务 N". */
/** `model`/`effort` null = the CLI's own default. */
type PickArgs = { model: string | null; effort: string | null };
export const taskNew = (project: string, name: string, kind: string, pick: PickArgs) =>
  starting<Changed>(kind, "task_new", { project, name, kind, ...pick });
export const taskAddAgent = (id: string, kind: string, pick: PickArgs) =>
  starting<Changed>(kind, "task_add_agent", { id, kind, ...pick });
export const taskRename = (id: string, name: string) => invoke<TaskFile>("task_rename", { id, name });
export const taskSetCurrent = (id: string) => invoke<TaskFile>("task_set_current", { id });
/** Drag an agent's tab onto another task: only its ownership changes, the agent keeps running. */
export const taskMoveAgent = (name: string, toId: string) => invoke<TaskFile>("task_move_agent", { name, toId });
export const taskNewWithAgent = (project: string, name: string) => invoke<TaskFile>("task_new_with_agent", { project, name });
/** `expected`: the conversations the person confirmed ending; the backend ends nothing if the task holds others by
 *  then (another agent may have moved one in while the menu was open). */
export const taskDelete = (id: string, expected?: readonly string[]) => invoke<TaskFile>("task_delete", { id, expected });
/** Drag a project folder onto another: the whole displayed order is sent, and only the order changes. */
export const projectReorder = (paths: string[]) => invoke<TaskFile>("project_reorder", { paths });
export const taskReorder = (project: string, ids: string[]) => invoke<TaskFile>("task_reorder", { project, ids });
/** Drag a conversation within its task: the whole displayed order of that task is sent. */
/** One line of a task's record (#359), as `shifu::record::Event`. */
export interface RecordEvent {
  at: number;
  kind: "told" | "asked" | "answered" | "withdrawn" | "reported" | "signed" | "sent_back";
  from: string | null;
  to: string | null;
  text: string;
  commit?: string;
}
/** What the task's conversations told, asked, answered and signed, oldest first (the last 200). */
export const taskRecord = (id: string) => invoke<RecordEvent[]>("task_record", { id });
/** How many record events each task in `since` has had after the Unix second given for it (#373). */
export const taskRecordNew = (since: Record<string, number>) => invoke<Record<string, number>>("task_record_new", { since });
/** What came into task `id`'s record after `after` (#373): how many, and the first `shown` in the catch-up line's order. */
export interface Unread {
  total: number;
  events: RecordEvent[];
}
export const taskRecordUnread = (id: string, after: number, shown: number) => invoke<Unread>("task_record_unread", { id, after, shown });
/** The team bar's "Reports back" switch (#366): `quiet` stops the task's conversations reporting back. */
export const taskSetQuietReports = (task: string, quiet: boolean) => invoke<TaskFile>("task_set_quiet_reports", { task, quiet });
/** The last `lines` lines a conversation shows, read-only (#364); null when it has no pane of its own to read. */
export const agentPeek = (name: string, lines: number) => invoke<string | null>("agent_peek", { name, lines });
export const agentReorder = (task: string, names: string[]) => invoke<TaskFile>("agent_reorder", { task, names });
/** "Make Lead" (#355): `names` is the new order, the lead first. The lead and the task's others are told. */
export const taskMakeLead = (task: string, names: string[]) => invoke<TaskFile>("task_make_lead", { task, names });
/** Each task's 终点／重点／清单 file, by task id. */
export const taskGoalsGet = () => invoke<Record<string, TaskGoal>>("task_goals_get");
/** Saves an edit made on top of `expected`. `saved` is false when the file changed meanwhile: nothing was written
 *  and `goal` is the file as it is now. */
export const taskGoalSave = (id: string, expected: string, text: string) =>
  invoke<{ saved: boolean; goal: TaskGoal }>("task_goal_save", { id, expected, text });
export interface GoalNotification {
  agent: string;
  state: "queued" | "written" | "unknown" | "unavailable";
  previous: boolean;
}
/** Reports submission outcomes, which do not confirm that the native conversation received them. */
export const taskGoalTell = (id: string, draft: boolean) => invoke<{ notifications: GoalNotification[] }>("task_goal_tell", { id, draft });
/** Gives the task's `index`th checklist line (shown as `text`) to the conversation `agent`. */
export const taskGoalAssign = (id: string, index: number, text: string, agent: string) =>
  invoke<{ goal: TaskGoal; notifications: GoalNotification[] }>("task_goal_assign", { id, index, text, agent });
export const appName = () => invoke<string>("app_name");
/** How much of the window top the full-screen menu bar and title bar strip cover (fullscreen.rs). */
export type FullscreenInset = { fullscreen: boolean; top: number };
export const fullscreenInset = () => invoke<FullscreenInset>("fullscreen_inset");
export const pathReveal = (path: string) => invoke<void>("path_reveal", { path });
export const fileLinkHostname = () => invoke<string>("file_link_hostname");
export const pathsResolve = (paths: string[], cwd: string) =>
  invoke<({ path: string; is_dir: boolean } | null)[]>("paths_resolve", { paths, cwd });
/** A title of a link in a recent Codex reply: a local file's, or, with `other`, any other link's (a web page, a
 *  bookmark), which only tells that the transcript has the reply it is in (`CodexLinkLabel` in search.rs, #494). */
export type CodexFileLink = { label: string; target: string; other?: boolean };
export const codexFileLinkLabels = (name: string, sessionId: string) =>
  invoke<CodexFileLink[]>("codex_file_link_labels", { name, sessionId });
export const pathOpenWith = (path: string) => invoke<void>("path_open_with", { path });
/** A folder in Finder. Never `pathOpen`, which starts a folder that is an app. */
export const folderOpen = (path: string) => invoke<void>("folder_open", { path });
export const pathOpen = (target: string) => invoke<void>("path_open", { target });
export const fileRead = (path: string, limit: number | null) => invoke<ArrayBuffer>("file_read", { path, limit });
export const docxPreview = (path: string) => invoke<string>("docx_preview", { path });
/** Opens what showing `path` as `kind` needs on the `preview:` protocol, which serves nothing otherwise (preview.rs). */
export const previewAllow = (path: string, kind: PreviewKind) =>
  invoke<Grant>("preview_allow", { path, kind }).catch((reason) => { throw previewRefusal(reason); });
export const previewRelease = (id: string) => invoke<void>("preview_release", { id });
export const fileSave = (path: string, expected: string, text: string) => invoke<void>("file_save", { path, expected, text });
/** Raw bytes in the body; the name in a header, percent-encoded because headers are ASCII. */
export const dropSave = (name: string, bytes: ArrayBuffer) =>
  invoke<string>("drop_save", bytes, { headers: { "x-name": encodeURIComponent(name) } });
/** Real paths of dropped files over the copy cap, from the drag pasteboard, matched by name and size (dragpaths.rs). */
export const dropPaths = (files: { name: string; size: number }[]) => invoke<(string | null)[]>("drop_paths", { files });
export const agentResume = (name: string) => relaunching(name, "agent_resume");
/** Starts an agent that ended at its launch again, fresh (see `retry_agent`). */
export const agentRetry = (name: string) => relaunching(name, "agent_retry");
/** Ends a running conversation's agent and resumes the same conversation in its pane (`restart_conversation`).
 *  `confirmed`: the person confirmed it while it was working; without that the backend refuses one that is. */
export const agentRestart = (name: string, confirmed = false) => relaunching(name, "agent_restart", { confirmed });

/** Why an agent ended right after it started (src/launch_failure.rs). */
export interface LaunchFailure {
  reason: "not_found" | "login" | "node" | "other";
  message: string;
  command: string | null;
  install_url: string | null;
  output: string[];
}
export const agentLaunchFailure = (name: string) => invoke<LaunchFailure | null>("agent_launch_failure", { name });
export const agentReveal = (name: string) => invoke<void>("agent_reveal", { name });
export const recentDirs = () => invoke<string[]>("recent_dirs");
/**
 * This loaded document. Each attachment carries it, so after a reload the native side retires the terminal clients
 * the previous document attached (they would otherwise stay attached, stalled on acknowledgements nobody sends).
 */
export const PAGE_OWNER: string =
  globalThis.crypto?.randomUUID?.() ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
/** When this document's navigation started: orders claims, so a late claim from an older document cannot win. */
export const PAGE_STARTED: number = globalThis.performance?.timeOrigin ?? Date.now();
export const ptyClaim = () => invoke<void>("pty_claim", { owner: PAGE_OWNER, navigatedAt: PAGE_STARTED });
export const termAttach = (name: string, cols: number, rows: number) =>
  invoke<number>("term_attach", { name, cols, rows, owner: PAGE_OWNER });
export const ptyWrite = (id: number, data: string) => invoke<void>("pty_write", { id, data });
export const ptyResize = (id: number, cols: number, rows: number) => invoke<void>("pty_resize", { id, cols, rows });
export const ptyKill = (id: number) => invoke<void>("pty_kill", { id });
export const layoutSave = (taskId: string, json: string) => invoke<void>("layout_save", { taskId, json });
export const layoutLoad = (taskId: string) => invoke<string | null>("layout_load", { taskId });
export const clipboardWrite = (text: string) => invoke<void>("clipboard_write", { text });
export const termShiftEnter = (name: string, id?: number) => invoke<void>("term_shift_enter", { name, id });
export const termLeaveScroll = (name: string, id?: number) => invoke<void>("term_leave_scroll", { name, id });

/** Drag payload type for a sidebar row; the value is the agent name. */
export const AGENT_MIME = "application/x-shifu-agent";

export interface RemoteStatus {
  available: boolean;
  running: boolean;
  managed: boolean;
  compatible: boolean;
  autostart: boolean;
  port: number | null;
  relay: string | null;
  host: string | null;
  status: {state: "connecting" | "online" | "offline"; error: string | null} | null;
  devices: {id: string; name: string; revoked: boolean}[];
  pending: {id: string; name: string}[];
}
export interface RemotePair { url: string; svg: string; expires: number }
export const remoteStatus = () => invoke<RemoteStatus>("remote_status");
export const remoteStart = () => invoke<RemoteStatus>("remote_start");
export const remoteStop = () => invoke<RemoteStatus>("remote_stop");
export const remoteConfigure = (relay: string, token: string) => invoke<void>("remote_configure", {relay, token});
export const remotePair = () => invoke<RemotePair>("remote_pair");
export const remoteApprove = (id: string) => invoke<void>("remote_approve", {id});
export const remoteRevoke = (id: string) => invoke<void>("remote_revoke", {id});
export const remoteAutostart = (enabled: boolean) => invoke<RemoteStatus>("remote_autostart", {enabled});

export interface RemoteMac {
  name: string; relay: string; host: string; credential: {id: string; key: string};
}
export const remoteMacsLoad = () => invoke<RemoteMac[]>("remote_macs_load");
export const remoteMacsSave = (mac: RemoteMac) => invoke<void>("remote_macs_save", {mac});
export const remoteMacsForget = (relay: string, host: string) => invoke<void>("remote_macs_forget", {relay, host});


/** Mirrors `Found` in src/clis.rs and `Report` in app/src-tauri/src/clis.rs. */
export interface CliFound {
  kind: string;
  name: string;
  /** Full path of the program; null when it is not installed. */
  path: string | null;
  install_url: string;
  /** One terminal command that installs it, when there is one. */
  install_command?: string | null;
  /** The command that signs in, for agents that have one (the others sign in inside the agent). */
  login_command?: string | null;
  /** Sign-in found in the file the CLI keeps it in; null when it cannot be told without guessing. */
  signed_in?: boolean | null;
  /** "built-in" (status hooks), "plain" (no hooks) or "agents.json" (the user's own). */
  source?: string;
  /** How it reports status; "none" for plain agents. */
  hooks?: string;
  /** Offered only when found; not named under 未安装 when missing. */
  extra?: boolean;
}
export interface CliReport {
  agents: CliFound[];
  tmux: string | null;
  /** That tmux is the one shipped inside Shifu.app. */
  tmux_bundled?: boolean;
  /** npm, which most agents' one-line installers need; null without Node. */
  npm?: string | null;
  shell_read: boolean;
  /** Shifu's own Node (src/node_runtime.rs); missing from an older backend. */
  node?: ManagedNode | null;
}
/** Mirrors `node_runtime::Status`. */
export interface ManagedNode {
  /** Shifu can download Node for this Mac. */
  supported: boolean;
  /** The version in use ("v24.11.0"); null when Shifu's Node is not installed. */
  version: string | null;
  dir?: string;
  /** Programs of the agents installed with it, which go when it is removed. */
  agents: string[];
}
/** The setup actions that type a command into a terminal tab. */
export type SetupTabAction = "install" | "login" | "browser" | "node" | "node-update";
/** The setup checklist's one-click actions (setup.rs). A terminal action opens a tab in task `task` (or, with none,
 *  a new task named `label` in the home folder) and types the command the backend picks for `kind` and `action`. */
export const setupRun = (kind: string, action: SetupTabAction, task: string | null, label: string) =>
  invoke<Changed>("setup_run", { kind, action, task, label });
/** `computer`: "ready", "permissions" (installed, not allowed yet), "install" (carried, not installed) or "missing". */
export interface SetupExtras {
  browser: boolean;
  computer: "ready" | "permissions" | "install" | "missing";
}
export const setupExtras = () => invoke<SetupExtras>("setup_extras");
export const setupOpen = (what: "computer" | "notifications") => invoke<void>("setup_open", { what });
/** Removes Shifu's own Node and the agents installed with it; the version removed, null when there was none. */
/** Mirrors `node_runtime::Removed`: `kept` is what is left of it, because there may be files of the person's in it. */
export const setupNodeRemove = () => invoke<{ version: string; kept: string[] } | null>("setup_node_remove");
/** Whether terminal tab `agent`'s shell is back at its prompt (the typed command exited); null when the tab is gone. */
export const setupTabIdle = (agent: string) => invoke<boolean | null>("setup_tab_idle", { agent });
/** Which agent CLIs (and tmux) are installed here: file checks only, nothing is started. */
export const clisDetect = () => invoke<CliReport>("clis_detect");

/** How agents start: "bypass" adds each CLI's no-approval flag, "own" leaves it to the agent's own settings.
 *  Mirrors `launch::Permissions`; applies to every new or resumed agent. A fresh install reads "own" until the
 *  user answers the first-run question (`permissionsChosen` false until then); earlier users keep "bypass". */
export type Permissions = "bypass" | "own";
export const permissionsGet = () => invoke<Permissions>("permissions_get");
export const permissionsChosen = () => invoke<boolean>("permissions_chosen");
export const permissionsSet = (mode: Permissions) => invoke<void>("permissions_set", { mode });
/** Whether the first-run guide was finished or skipped (`guide_done` in settings.json). */
export const guideDoneGet = () => invoke<boolean>("guide_done_get");
export const guideDoneSet = () => invoke<void>("guide_done_set");
/** Whether the "New: Team mode" pop-up was shown once after updating (`team_intro_seen` in settings.json). */
export const teamIntroSeenGet = () => invoke<boolean>("team_intro_seen_get");
export const teamIntroSeenSet = () => invoke<void>("team_intro_seen_set");
/** Whether new tasks start in Team mode (`task_mode` in settings.json; Simple unless "team"). */
export const teamDefaultGet = () => invoke<boolean>("team_default_get");
export const teamDefaultSet = (team: boolean) => invoke<void>("team_default_set", { team });
/** Whether Shifu offers Team mode and the daily analysis (`show_team_daily` in settings.json); see teamdaily.ts. */
export const showTeamDailyGet = () => invoke<boolean>("show_team_daily_get");
export const showTeamDailySet = (on: boolean) => invoke<void>("show_team_daily_set", { on });
/** A task's Team mode switch. Turned on, its stored lead and the others are told who leads. */
export const taskSetTeam = (task: string, team: boolean) => invoke<TaskFile>("task_set_team", { task, team });

/** Whether the window is Chinese: the language chosen in Shifu → Language, else the Mac's; see i18n.ts. */
export const uiChinese = () => invoke<boolean>("ui_chinese");
/** The stored language choice (language.ts): follow the Mac, English or Chinese. */
export type LanguageChoice = "system" | "en" | "zh";
export const languageGet = () => invoke<LanguageChoice>("language_get");
/** Stores the choice; answers whether the window will be Chinese after a restart. */
export const languageSet = (choice: LanguageChoice) => invoke<boolean>("language_set", { choice });
/** Restarts Shifu (agents keep running in tmux). */
export const appRelaunch = () => invoke<void>("app_relaunch");

/** A folder the first-run scan found (projectscan.rs): only names and times were read. */
export interface FoundProject {
  path: string;
  name: string;
  git: boolean;
  modified: number;
  /** The agent CLI whose own record named it (Claude Code's or Codex's), when it came from one. */
  from?: "claude" | "codex";
  /** Listed as that record has it, not looked at: it is in Desktop, Documents or Downloads (or on another volume),
   *  where macOS asks first, and the person has not tapped to have those looked through. */
  unverified?: boolean;
}
export interface ProjectScan {
  projects: FoundProject[];
  /** Desktop, Documents, Downloads where they exist and were not looked through (macOS asks first). */
  protected_left: string[];
  partial: boolean;
}
/** `protectedToo` also looks through Desktop, Documents and Downloads, which makes macOS ask the first time. */
export const projectsScan = (protectedToo: boolean) => invoke<ProjectScan>("projects_scan", { protected: protectedToo });

/** Shifu computer use (computerwatch.rs): the action record, the Stop switch and the hotkey's state. */
export const computerWatchGet = () => invoke<WatchSnapshot>("computer_watch_get");
/** Stop (`stopped: true`, which also takes back every grant), Resume (`false`, with the `generation` of the Stop
 *  the person saw: refused if another came since), the agent cursor (`overlay`). */
export const computerControlSet = (change: { stopped?: boolean; overlay?: boolean; generation?: number }) =>
  invoke<WatchSnapshot>("computer_control_set", change);
/** A screenshot of the record (`actions/shots/<name>`), as bytes. */
export const computerShot = (name: string) => invoke<ArrayBuffer>("computer_shot", { name });
/** The person's answer to an agent's request for apps (PR D): approve writes its grant, deny drops it. */
export const computerGrantAnswer = (id: string, approve: boolean) => invoke<WatchSnapshot>("computer_grant_answer", { id, approve });

export const claudeReadFolders = (name: string, review: boolean) => invoke<void>("claude_read_folders", { name, review });

/** Exact identity-gated resume; never substitute the ordinary name-only relaunch. */
export const agentResumeOriginal = (taskId: string, name: string, sessionId: string, cwd: string, kind: string) =>
  invoke<void>("agent_resume_original", { taskId, name, sessionId, cwd, kind });
/** `kept`: the mark the task was moved with, to ask whether it stays; null to ask whether it may be moved. */
export const pastTasksCheck = (taskId: string, kept: string | null) =>
  invoke<import("./pasttasks").PastCheck>("pasttasks_check", { taskId, kept });

export const pastTasksOpenDeliverable = (path: string) => invoke<void>("pasttasks_open_deliverable", { path });
