import { onTerminalPersonInput } from "./terminal";
import { PastTasks, originalResumeOffered, resumeOriginal, pastTaskOrder, pastTaskError } from "./pasttasks";
import { toRequests, type WatchSnapshot } from "./computerfeed";
import { agentResumeOriginal, pastTasksCheck } from "./api";
import { listen } from "@tauri-apps/api/event";
import { open as openPanel } from "@tauri-apps/plugin-dialog";
import { pickedPaths } from "./filekind";
import { applyStoredFontSizes, stepSidebar, stepTerminal } from "./fontsize";
import "@xterm/xterm/css/xterm.css";
import "dockview/dist/styles/dockview.css";
import "./style.css";
import { showAppearancePopover } from "./appearance";
import { loadHideRead } from "./hideread";
import { sidebarSignoffs } from "./sidebarsignoffs";
import { bindSidebarResize } from "./sidebarresize";
import { holdRefitsWhileWindowResizes } from "./refits";
import { checkForUpdates, startUpdateChecks, updateButton } from "./update";
import { applyStoredTheme } from "./theme";
import { ProgressPage } from "./progress";
import { progressReader } from "./progressrefresh";
import { EndNotices } from "./endnotices";
import { storageMenu } from "./storage";
import { getClis, onClisChange, pickArgs, pickFor, refreshClis, refreshModels, setClis, specOf, usableKind } from "./models";
import {
  agentKill,
  agentsList,
  botList,
  botJoin,
  botLeave,
  botOpen,
  botRename,
  botSave,
  type ResidentBot,
  goalsGet,
  jevLogTail,
  notifyRemove,
  notifySend,
  nudgeClaim,
  onScreenSet,
  windowHiddenSet,
  pathReveal,
  cliMismatch,
  staleTerminalCheck,
  staleTerminalRestart,
  staleTerminalDismiss,
  pmDir,
  pmOpen,
  rolesGet,
  rolesSet,
  botsDir,
  roleRefresh,
  dailyDir,
  dailyOpen,
  fullscreenInset,
  type FullscreenInset,
  projectReorder,
  seenLoad,
  seenSave,
  setAttention,
  taskAddAgent,
  taskDelete,
  taskMoveAgent,
  taskNewWithAgent,
  taskNew,
  taskRename,
  taskReorder,
  agentReorder,
  taskMakeLead,
  taskSetQuietReports,
  guideDoneGet,
  teamIntroSeenGet,
  teamIntroSeenSet,
  teamDefaultSet,
  taskSetTeam,
  showTeamDailyGet,
  taskGoalsGet,
  taskSetCurrent,
  tasksLoad,
  cliTabsApplied,
  type CliReport,
  setBeforeAgentStart,
  setBeforeRelaunch,
  setupRun,
  uiChinese,
  languageGet,
  languageSet,
  taskRecordNew,
  taskRecordUnread,
  signoffsAwaiting,
} from "./api";
import { handleLanguageMenu, initLanguage } from "./language";
import { routeMenu } from "./menuroute";
import { setChinese, tr } from "./i18n";
import { watchAgents } from "./agentwatch";
import { baselineSeen } from "./attention";
import { agentLabel, asAgentsSnapshot, shownAsk, type AgentView, type AgentsSnapshot } from "./format";
import { closeMenu } from "./menu";
import { waitForVerdict } from "./jev";
import { currentlyNeeding, dailyNudger, nextNotices, type Notice, type Notified, NUDGE_NOTICE, nudgeTarget, oldWaits, staleNotices } from "./notify";
import { closeNewPopover, currentDefaultKind, setDefaultKind, showAddAgentPopover, showNewTaskPopover } from "./newpopover";
import { WELCOME_GUIDE, shouldShowGuide, showGuide } from "./onboarding";
import { type TeamPlan, showLeadCard, showTeamIntro, teamIntroAtStart } from "./teamintro";
import { setTeamDailyShown, teamDailyOffered } from "./teamdaily";
import { ensurePermissionsChosen } from "./permissions";
import { type RelaunchAction, relaunchAllowed, relaunchCommand, setRelaunch, showRelaunchBusy } from "./launchfailure";
import { endSetupWait, setSetupTabOpener, setupReady, showSetupChecklist } from "./setupcheck";
import { startPtyBus } from "./ptybus";
import { beginNav, coalescingSync, isLatestNav, latestWriter } from "./nav";
import { HIDDEN_ROLES_KEY, ROLES as ROLE_IDS, Sidebar, type Role, type SidebarView } from "./sidebar";
import { initialShownRoles, knownRoles } from "./roles";
import { storedItem } from "./storedjson";
import { botKindKey } from "./botpicker";
import { MEMORY_NOTICE, MemoryBar, onScreenReporter } from "./memory";
import { LimitsBar } from "./limitsbar";
import { PowerButton } from "./power";
import { RemoteButton } from "./remote";
import { handleRemoteControlMenu, leaveRemoteController } from "./remotecontrol";
import { keepDrafts } from "./keptdrafts";
import {
  getActiveAgent,
  getAgentOrder,
  getPendingCliTabs,
  addDraftSource,
  drafts,
  getWaitingList,
  dismissWaitingFor,
  dropPickedFolder,
  getPickedFolders,
  initUnreadHold,
  initWaitingOpened,
  markUnread,
  initPinnedTasks,
  onAgentsReceived,
  onWaitingOpenedChange,
  getAgents,
  getCurrentId,
  getCurrentTask,
  getProjectOrder,
  getTaskOrder,
  getPinnedTasks,
  getTasks,
  findAgent,
  initSeen,
  onAttentionChange,
  onSeenChange,
  reportError,
  receiveAgents,
  setActiveAgent,
  setAwaitingSignoffs,
  setCovered,
  setCurrent,
  setTaskFile,
  setWindowFocused,
  subscribe,
  windowRestored,
} from "./store";
import { isOwnedDir, isTeam, setupOnlyDirs, newTaskFolders, newTaskPreselect, nextWaiting, ownershipKnown, projectsOf, leadOrder, ownTasks, runningMember, taskLabel, taskLead, taskOfAgent } from "./tasks";
import { loadWaitingSeen, WAITING_SEEN_KEY } from "./waitingseen";

const PINNED_TASKS_KEY = "shifu.pinnedTasks";
const UNREAD_HOLD_KEY = "shifu.unread-in-front";
/** Saved by an older or interrupted write, or absent: then nothing is pinned. */
function loadPinnedTasks(storage: Pick<Storage, "getItem">): string[] {
  try {
    const ids: unknown = JSON.parse(storage.getItem(PINNED_TASKS_KEY) ?? "[]");
    return Array.isArray(ids) ? ids.filter((id): id is string => typeof id === "string") : [];
  } catch {
    return [];
  }
}
import { type Place, Workspace } from "./workspace";
import { TerminalPanel } from "./terminal";
import type { DockviewGroupPanel } from "dockview";
import { TeamBar } from "./teambar";
import { ComputerWatch, STOP_NOTICE } from "./computerwatch";
import { WatchSpot } from "./watchspot";
import { AgentDrawer } from "./drawer";
import { AskReply } from "./askreply";
import { watchRows } from "./onetap";
import { pauseAnimationsWhileAway, whileShown } from "./visibility";
import { reportHidden } from "./backendhidden";
import { setText } from "./settext";
import { SinceLooked } from "./since";
import { showRecord } from "./record";
/** How often the sidebar's "new since you looked" counts are read while the window is shown (#373). */
const SINCE_REFRESH_MS = 20000;

async function main() {
  // A fresh install is asked how agents may act before the first one starts (permissions.ts).
  setBeforeAgentStart(ensurePermissionsChosen);
  // The page follows the language chosen in Shifu → Language, else the Mac's (i18n.ts, language.ts).
  setChinese(await uiChinese().catch(() => true));
  initLanguage(await languageGet().catch(() => "system" as const));
  setTeamDailyShown((await showTeamDailyGet().catch(() => false)) === true);
  applyStoredTheme();
  applyStoredFontSizes();
  // The picker uses last launch's list until this answers (a couple of seconds).
  void refreshModels().catch(reportError);
  // Which agent CLIs are installed (file checks); again when the login shell's PATH arrives and on every return
  // to the window, so one installed meanwhile shows up.
  void refreshClis().catch(reportError);
  void listen<CliReport>("clis", ({ payload }) => setClis(payload));
  await startPtyBus();
  const initial = await agentsList();
  // First start with this version: everything that exists counts as seen. The baseline is written right away,
  // so a restart before any reply is seen does not make them all new.
  const stored = await seenLoad();
  const seen = stored ?? baselineSeen(initial.agents);
  if (!stored) await seenSave(seen).catch(reportError);
  initSeen(seen);
  pauseAnimationsWhileAway();
  reportHidden((hidden) => void windowHiddenSet(hidden).catch(reportError));
  initWaitingOpened(loadWaitingSeen(localStorage));
  initUnreadHold(localStorage.getItem(UNREAD_HOLD_KEY), (name) => {
    try {
      if (name === null) localStorage.removeItem(UNREAD_HOLD_KEY);
      else localStorage.setItem(UNREAD_HOLD_KEY, name);
    } catch (error) { reportError(error); }
  });
  initPinnedTasks(loadPinnedTasks(localStorage), (ids) => {
    try { localStorage.setItem(PINNED_TASKS_KEY, JSON.stringify(ids)); } catch (error) { reportError(error); }
  });
  onWaitingOpenedChange((next) => {
    try { localStorage.setItem(WAITING_SEEN_KEY, JSON.stringify(next)); } catch (error) { reportError(error); }
  });
  onSeenChange((next) => void seenSave(next).catch(reportError));
  onAttentionChange((count) => void setAttention(count).catch(reportError));
  loadHideRead();
  setWindowFocused(document.hasFocus());
  window.addEventListener("focus", () => {
    setWindowFocused(true);
    void refreshClis().catch(reportError);
  });
  window.addEventListener("blur", () => setWindowFocused(false));
  receiveAgents(initial);
  // Notifications (APP-SPEC-B4): what already needs the user at start-up is not announced.
  let notified: Notified = currentlyNeeding(getAgents());
  // A new Claude reply waits (at most 3 s) for Jev's verdict; when Jev says it was a report there is no notification.
  const deliver = async (n: Notice) => {
    if (n.jev) {
      const verdict = await waitForVerdict(n.jev.session, n.jev.since, {
        readTail: jevLogTail,
        sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
      });
      if (verdict === "report") return;
    }
    await notifySend(n.agent, n.title, n.body);
    shown.add(n.agent);
  };
  // Agents with a notification in Notification Center. One comes out when its agent no longer needs the user or
  // is the one in front of them; the other agents' stay (each left there also keeps a timer busy on the main
  // thread, see `notify::remove`, so they do not linger past their use).
  const shown = new Set<string>();
  subscribe(() => {
    const agents = getAgents();
    const next = nextNotices(notified, agents, document.hasFocus());
    notified = next.notified;
    for (const n of next.notices) void deliver(n).catch(reportError);
    const stale = staleNotices(shown, agents, getActiveAgent(), document.hasFocus());
    if (stale.length === 0) return;
    stale.forEach((name) => shown.delete(name));
    void notifyRemove(stale).catch(reportError);
  });
  const file = await tasksLoad();
  setTaskFile(file);
  /** The task list, read again after every change and applied one read at a time (nav.ts): a command's own reply
   *  is never applied, since a change made after it may already be on screen (#317). */
  const syncTasks = coalescingSync(tasksLoad, async (latest) => {
    savedCurrent = latest.current;
    setTaskFile(latest);
    // CLI writes can arrive before the agent watcher, or while the app is closed. Use the same
    // serialized layout updates as dragging a tab, without taking focus from the current tab.
    const pending = Object.entries(latest.pending_cli_tabs ?? {});
    if (!pending.length) return;
    if (pending.some(([name]) => !findAgent(name))) await syncAgents();
    const ids = latest.tasks.map(t => t.id);
    const ready = pending.filter(([name, id]) => findAgent(name) && taskOfAgent(latest.tasks, name)?.id === id);
    // A placement whose layout could not be saved stays pending, to be applied again on the next read.
    const applied: [string, string][] = [];
    for (const [name, id] of ready) if (await workspace.moved(name, id, ids, true)) applied.push([name, id]);
    if (applied.length) await cliTabsApplied(Object.fromEntries(applied));
  }, reportError);
  /** The current task as the backend had it at the last read: where to go when the selected task is deleted. */
  let savedCurrent = file.current;
  /** The agent list after a command changed it. The backend numbers its lists, and one older than the list already
   *  shown (a watcher event got here first) is dropped (store.ts `receiveAgents`). */
  const syncAgents = async () => {
    receiveAgents(await agentsList());
  };

  const app = document.getElementById("app")!;
  const dock = document.createElement("div");
  dock.className = "dock";
  // The tabs live under the team bar (#364); 进度 still covers both.
  const dockArea = document.createElement("div");
  dockArea.className = "dock-area";
  dock.append(dockArea);

  /** Saves which task is current, one write at a time and the latest last (nav.ts): `task_set_current` runs off the
   *  main thread, so two saves sent together could land in either order and leave another task stored than the one
   *  on screen. Navigation saves through here, and so does a launch that was overtaken: the backend made its new
   *  task current, and the selection on screen is saved over that again (#317). */
  const persistCurrent = latestWriter(taskSetCurrent, reportError);
  /** Startup's own request for the view (nav.ts): the task open last time is restored unless the user already
   *  asked for something else. */
  const startup = beginNav();
  /** What changed in a task while the person was away (#373); made with the team bar below. */
  let since: SinceLooked | null = null;
  let showingTask: Promise<void> = Promise.resolve();
  /** Make `id` the current task: its layout (or its agents as tabs) replaces the one on screen. */
  const showTask = async (id: string) => {
    const task = getTasks().find((t) => t.id === id);
    if (!task) return;
    setCurrent(id);
    void persistCurrent(id);
    showingTask = workspace.show(task);
    await showingTask;
    // A placement into this task that waited for its first layout is in it now: let the next read acknowledge it.
    if (Object.values(getPendingCliTabs()).includes(id)) void syncTasks();
    // Since you looked (#373): a later switch looks again itself.
    if (getCurrentId() === id) since?.look();
  };
  const selectTask = async (id: string) => {
    if (getCurrentId() !== id) await showTask(id);
    // The sidebar selects immediately, but its saved layout may still be loading.
    else await showingTask;
  };
  /** The conversation the user just opened: called only when it is on screen in front of them because they chose it,
   *  since a question can leave Waiting for you once opened. One whose process is gone (Mac restarted, tmux quit) comes
   *  back on its own here; the others wait until they are opened (Eddie 11-22). */
  const openedByUser = (name: string) => {
    dismissWaitingFor(name);
    resumeExited(name);
  };
  /** The person added this conversation, dropped it here or brought back its tab. Nothing is started for it: one whose
   *  command ended at once is not run again. */
  const wentOnTo = (name: string) => {
    if (getActiveAgent() === name) dismissWaitingFor(name);
  };
  /** Conversations whose resume, retry or restart was asked for and is not answered yet. */
  const relaunching = new Set<string>();
  /** Starts the process of a conversation whose process is gone, when the user chose it: its row in the sidebar, its
   *  tab (#348), or its banner's Resume or Retry; or restarts a running one from its menu (Restart). Asked once:
   *  another start of it while one is on its way would be refused by the backend ("still running"), or launch it
   *  twice when the first dies at once, so the list is read again before the next one may be asked. A Restart holds
   *  the same place: while its process is ended and started again, the row's click, the banner and a wake for a held
   *  message ask for nothing. One that fails is reported and left as it is, until the user chooses it again. */
  const relaunch = (name: string, action: RelaunchAction, confirmed = false) => {
    if (relaunching.has(name) || !relaunchAllowed(findAgent(name), action)) return;
    relaunching.add(name);
    showRelaunchBusy();
    void relaunchCommand(action, confirmed)(name)
      // It started: a list that cannot be read now is that read's failure, not the start's.
      .then(() => syncAgents().catch(reportError), reportError)
      .finally(() => {
        relaunching.delete(name);
        showRelaunchBusy();
      });
  };
  const resumeExited = (name: string) => relaunch(name, "resume");
  setRelaunch({ run: relaunch, busy: (name) => relaunching.has(name) });
  /** An asleep conversation with a message waiting for it (one Shifu queued: a lead note, a late answer) is woken
   *  through the same guarded relaunch, once per sleep (#361). `shifu tell`/`ask` wake it themselves. */
  // Tried once until it is seen awake: a wake that fails leaves it asleep with the message still held, and is not
  // repeated by itself (opening it, or a new `shifu tell`, still tries again).
  const woken = new Set<string>();
  subscribe(() => {
    for (const agent of getAgents()) {
      // A failed wake may be visible as Starting before its process exits.
      if (!agent.exited && agent.status !== "starting" && !relaunching.has(agent.name)) woken.delete(agent.name);
      if (!agent.exited || !agent.asleep || !agent.held || woken.has(agent.name)) continue;
      woken.add(agent.name);
      resumeExited(agent.name);
    }
  });
  /** A click on a task (a request of its own), or the end of a flow that holds `nav`. */
  const openSidebarTask = async (id: string, nav = beginNav()) => {
    await selectTask(id);
    // A later request has the focus now; and the task may not be the one on screen (its switch was overtaken).
    if (!isLatestNav(nav)) return;
    const task = getCurrentTask();
    if (task?.id !== id || workspace.shown !== id) return;
    // Team, one window per task (#369): it opens on its lead; what another conversation waits for shows in the
    // lead's window (the team bar's line). Opening is the user's own click, so an exited lead resumes below, as a
    // click on its row would. Simple, as before: the active conversation if it works, else the first one working. The row
    // of a task of one conversation is that conversation's own: it opens from there, whatever it is doing.
    const door = isTeam(task) ? taskLead(task, getAgents(), getAgentOrder()[id])
      : task.agents.length === 1 ? findAgent(task.agents[0])
      : runningMember(task, getAgents(), workspace.activeAgent(), getAgentOrder()[id]);
    // Nothing stays over it: the drawer goes, and a file's tab in front of it goes behind.
    const over = drawer.showing !== null;
    drawer.close(false);
    if (door && door.name !== workspace.activeAgent()) workspace.open(door.name);
    const opened = workspace.activeAgent();
    if (opened && over) focusSoon(opened);
    if (opened) openedByUser(opened);
  };
  /** A click on a conversation (a request of its own), or the end of a flow that holds `nav`. */
  const focusAgent = async (taskId: string, name: string, nav = beginNav(), originalReady = false) => {
    hideProgress();
    await selectTask(taskId);
    // Its tab opens only in its own task: when another task was picked meanwhile, that one is left alone (#317).
    if (getCurrentId() !== taskId || workspace.shown !== taskId) {
      // Its task is selected but off screen while it is being deleted: remembered in case the delete fails.
      const held = deleting.get(taskId);
      if (held && getCurrentId() === taskId) held.focus = name;
      return;
    }
    // Overtaken by a later request in the same task: the tab still opens, behind the one that request put in front.
    const latest = isLatestNav(nav);
    // One window per task (#369): another conversation of a task of several, without a tab, opens in the drawer
    // over the lead's window instead of a tab of its own.
    const task = getCurrentTask();
    if (latest && task && inDrawer(task, name)) {
      drawer.show(name, false, !originalReady);
      if (originalReady) dismissWaitingFor(name);
      return;
    }
    // A tab chosen in front: the drawer over it goes, and the keyboard goes to the tab.
    if (latest) drawer.close(false);
    workspace.open(name, undefined, !latest);
    if (latest) focusSoon(name);
    if (latest && workspace.activeAgent() === name) {
      if (originalReady) dismissWaitingFor(name);
      else openedByUser(name);
    }
  };
  /** The end of a launch that request `nav` asked for: `agent` (if one started) now runs in task `taskId`.
   *
   *  Who may take the view and whose tab must still be opened are separate questions (#317). The view (the task on
   *  screen, uncovering it from the progress page, the tab in front) goes to the launch only while its request is
   *  still the latest. One exception: while nothing is selected at all (the task the user was in was deleted
   *  meanwhile) an overtaken launch's task is still put on screen, so the dock is not blank, but a progress page
   *  opened since stays open over it. When it was overtaken and a task is selected, that selection is saved again,
   *  because the backend may have made the new task current. The tab is placed either way: opened in its task if that is on screen, else noted in that task's
   *  layout for when the user returns. */
  const landLaunch = async (nav: number, taskId: string, agent?: string | null, place?: Place) => {
    if (isLatestNav(nav) || getCurrentId() === null) {
      if (isLatestNav(nav)) hideProgress();
      await selectTask(taskId);
    } else {
      const here = getCurrentId();
      if (here) void persistCurrent(here);
    }
    if (!agent) return;
    const focus = () => isLatestNav(nav);
    const opened = await placeTab(taskId, agent, focus, place);
    if (opened && focus() && workspace.activeAgent() === agent) openedByUser(agent);
  };
  /** Tasks whose delete is under way, with what has to wait for its outcome: the conversation clicked in it while
   *  its dock was empty, and the tabs of conversations that finished starting in it. If the delete fails they are
   *  put back (`deleteTask`); if it succeeds they are gone with the task. */
  const deleting = new Map<string, { focus: string | null; tabs: string[] }>();
  /** The tab of a conversation that just started in `taskId` (workspace.ts `ensureAgentTab`). */
  const placeTab = async (taskId: string, agent: string, focus: () => boolean, place?: Place): Promise<boolean> => {
    const held = deleting.get(taskId);
    if (held && workspace.shown !== taskId) {
      held.tabs.push(agent);
      return false;
    }
    return workspace.ensureAgentTab(taskId, agent, { focus, place });
  };

  // The setup checklist's Install / Sign In / browser setup: a terminal tab in the current task (or a new one).
  setSetupTabOpener(async (kind, action, label) => {
    // The task it was asked in, read once: the user may switch tasks while the folder is being prepared.
    const taskId = getCurrentId();
    const nav = beginNav();
    await prepareLaunchDir(taskDir(taskId));
    const { file, agent } = await setupRun(kind, action, taskId, label);
    await syncAgents();
    await syncTasks();
    // The tab belongs to the task the terminal was added to (by membership), not to whatever is current now. If the
    // user asked for something else while it started, it is neither opened where they are nor saved in that task's
    // layout: it waits in its own task (`landLaunch`).
    const owner = agent ? taskOfAgent(file.tasks, agent)?.id : undefined;
    if (owner && agent) await landLaunch(nav, owner, agent);
    else if (!isLatestNav(nav)) {
      const here = getCurrentId();
      if (here) void persistCurrent(here);
    }
    return agent ?? null;
  });

  const createTask = async (project: string, name: string, kind: string) => {
    const nav = beginNav();
    // A role's folder is never offered, but one can still be picked by hand.
    await prepareLaunchDir(project);
    const { file, agent } = await taskNew(project, name, kind, pickArgs(pickFor(kind)));
    dropPickedFolder(project);
    // The new agent has to be in the list before its task is shown, or the panel would be dropped as stale.
    await syncAgents();
    await syncTasks();
    // The reply names the new task (it was current when the reply was made); the list itself was read again.
    const made = (agent ? taskOfAgent(file.tasks, agent)?.id : undefined) ?? file.current;
    if (made) await landLaunch(nav, made, agent);
  };

  /** The first-run guide's 开始: one task per ticked folder with `kind`, then the first one opened. A folder that
   *  fails is reported and the rest still go ahead. */
  const createTasks = async (projects: string[], kind: string): Promise<number> => {
    const nav = beginNav();
    let first: string | null = null;
    let made = false;
    for (const project of projects) {
      try {
        // The guide's Choose Folder… can be a role's folder too.
        await prepareLaunchDir(project);
        const { file } = await taskNew(project, "", kind, pickArgs(pickFor(kind)));
        first ??= file.current;
        made = true;
        dropPickedFolder(project);
      } catch (e) {
        reportError(e);
      }
    }
    if (!made) return 0;
    await syncAgents();
    await syncTasks();
    if (first) await landLaunch(nav, first);
    return projects.length;
  };

  /** 添加项目 on the empty page: the folder dialog, then a task there with the default agent. */
  const addProject = async () => {
    const dir = await openPanel({ directory: true, multiple: false, title: tr("添加项目", "Add Project") });
    if (typeof dir === "string") await createTask(dir, "", currentDefaultKind());
  };

  /** Every start and resume goes through here with the folder its process will launch in: a pinned role's folder
   *  gets its Shifu-made instructions brought up to the current language and version first, as opening its row
   *  does; the user's edits stay (#313). Keyed on the launch folder, not the task holding the conversation: a role
   *  conversation moved into a personal task still runs in the role's folder. A failure is reported and the work
   *  goes ahead. */
  async function prepareLaunchDir(dir: string | undefined): Promise<void> {
    const role = dir === undefined ? null : sidebar.roleOfDir(dir);
    if (role) await roleRefresh(role).catch(reportError);
  }
  const taskDir = (taskId: string | null) => getTasks().find((t) => t.id === taskId)?.project;
  // Resume and Retry, from wherever (the sidebar, a search result, the exited banner): the conversation relaunches
  // in its own folder (its cwd), whatever task it is in now.
  setBeforeRelaunch((name) => prepareLaunchDir(findAgent(name)?.cwd ?? taskDir(taskOfAgent(getTasks(), name)?.id ?? null)));

  /** Add an agent to the current task and open it (in `group` if given, or split off it toward `direction`). Every
   *  way of adding a conversation comes here (⌘T, a split, a group's "+"). A task the setup checklist made for an
   *  install terminal is not a place for work: New Task asks for the user's project instead, with the picked agent
   *  (#313). */
  const addAgent = async (kind: string, group?: DockviewGroupPanel, direction?: "below" | "right") => {
    const id = getCurrentId();
    if (!id) throw new Error(tr("先新建一个任务", "Create a task first"));
    if (getTasks().find((t) => t.id === id)?.setup) {
      setDefaultKind(kind);
      requestNewTask(sidebar.newButton);
      return;
    }
    const nav = beginNav();
    await prepareLaunchDir(taskDir(id));
    const { agent } = await taskAddAgent(id, kind, pickArgs(pickFor(kind)));
    if (!agent) return void (await syncTasks());
    // In the list before its tab is placed: a tab noted for a task the user left is opened from the list.
    await syncAgents();
    await syncTasks();
    // Every conversation that started gets its tab in its task, also the earlier of two started in a row and one
    // whose task the user left meanwhile; only the latest request's tab comes to the front (#317).
    await placeTab(id, agent, () => isLatestNav(nav), { group, direction });
    wentOnTo(agent);
  };

  /** Which agent each pinned role is (its model is remembered per agent, like everywhere else). Asked the first
   *  time it starts; later starts, after it was ended, use the same without asking . */
  const ROLES: Record<Role, { kindKey: string; dir: () => Promise<string>; open: typeof pmOpen }> = {
    pm: { kindKey: "shifu.pmKind", dir: pmDir, open: pmOpen },
    daily: { kindKey: "shifu.dailyKind", dir: dailyDir, open: dailyOpen },
  };
  /** `nav`: the request (the row's click, or the agent picked) it was started by. */
  const startRole = async (role: Role, kind: string, nav: number) => {
    const { file, agent } = await ROLES[role].open(kind, pickArgs(pickFor(kind)));
    // A just-started agent has to be in the list before its task is shown, or its panel is dropped as stale.
    if (agent) await syncAgents();
    await syncTasks();
    const dir = await ROLES[role].dir();
    const task = file.tasks.find((t) => t.project === dir);
    if (task) await landLaunch(nav, task.id, agent);
  };
  const openRole = async (role: Role, anchor: HTMLElement) => {
    const nav = beginNav();
    const dir = await ROLES[role].dir();
    // A lookup that failed at startup and works now: the sidebar learns the folder too.
    sidebar.setRoleDir(role, dir);
    const running = getTasks().find((t) => t.project === dir && t.agents.length > 0);
    if (running) {
      // Its Shifu-made instructions follow the current language and version (the user's edits stay); starting it
      // does the same. The role is known here, so it is refreshed directly. A failure is reported and the
      // conversation still opens.
      await roleRefresh(role).catch(reportError);
      // A task or conversation picked while it refreshed keeps the view (#317).
      if (isLatestNav(nav)) await openSidebarTask(running.id, nav);
      return;
    }
    // A saved agent that is gone (its agents.json entry removed, the CLI uninstalled) is asked for again.
    const kind = usableKind(getClis(), localStorage.getItem(ROLES[role].kindKey));
    // With a saved agent the role still starts when another request came during the lookup: the user asked for
    // it, and `landLaunch` leaves the view alone. The picker is different: it would pop up over what they are
    // doing now, so it is only shown to the latest request.
    if (kind) return startRole(role, kind, nav);
    if (!isLatestNav(nav)) return;
    showAddAgentPopover(anchor, async (picked) => {
      localStorage.setItem(ROLES[role].kindKey, picked);
      await startRole(role, picked, beginNav());
    }, { agentsOnly: true });
  };

  const openBot = async (bot: ResidentBot, anchor: HTMLElement) => {
    const clicked = beginNav();
    const existing = getTasks().find((task) => task.project === bot.dir);
    if (existing?.agents.length) return focusAgent(existing.id, existing.agents[0], clicked);

    const kindKey = botKindKey(bot.id);
    const start = async (kind: string, nav: number) => {
      const { file, agent } = await botOpen(bot.id, kind, pickArgs(pickFor(kind)));
      if (agent) await syncAgents();
      await syncTasks();
      const task = file.tasks.find((item) => item.project === bot.dir);
      const name = agent ?? task?.agents[0];
      if (!task || !name) throw new Error(tr(`无法打开${bot.name}的对话`, `Couldn't open ${bot.name}'s conversation`));
      localStorage.setItem(kindKey, kind);
      await landLaunch(nav, task.id, name);
    };
    const kind = usableKind(getClis(), localStorage.getItem(kindKey));
    if (kind) await start(kind, clicked);
    else showAddAgentPopover(anchor, (picked) => start(picked, beginNav()), { agentsOnly: true });
  };

  const deleteTask = async (id: string, expected: readonly string[]) => {
    // Asked again while it is being deleted (its row stays until the backend answers): the delete under way is
    // the one. A second one would fail with "no task" once the first went through, and its recovery would put the
    // deleted task back on screen and let its layout be saved again.
    if (deleting.has(id)) return;
    const wasCurrent = getCurrentId() === id;
    const held = { focus: null as string | null, tabs: [] as string[] };
    deleting.set(id, held);
    // From here its layout is not saved again, whatever happens on screen meanwhile: a save landing after the
    // backend removed the file would bring it back. Its panels go first when it is the task on screen.
    workspace.dropLayout(id);
    if (wasCurrent) {
      // Emptying waits its turn behind whatever the dock is doing. A conversation of this task clicked before then
      // waits for it too (`selectTask`), so it is remembered for a failed delete, not opened into the dock that is
      // about to be emptied.
      showingTask = workspace.detach().then(() => {});
      await showingTask;
    }
    try {
      await taskDelete(id, expected);
    } catch (e) {
      reportError(e);
      deleting.delete(id);
      workspace.keepLayout(id);
      // The task is still there. Its layout comes back only where the delete left a hole: it is still the selected
      // task and the dock is still empty. If the user picked another task meanwhile, that one stays (#317).
      const task = getTasks().find((t) => t.id === id);
      if (wasCurrent && task && getCurrentId() === id && workspace.shown === null) await workspace.show(task);
      for (const tab of held.tabs) await workspace.ensureAgentTab(id, tab, { focus: () => false });
      // The conversation clicked while the dock was empty is the one in front.
      if (held.focus && getCurrentId() === id && workspace.shown === id) {
        workspace.open(held.focus);
        if (workspace.activeAgent() === held.focus) openedByUser(held.focus);
      }
      return;
    }
    try {
      // It may have become the selected task while it was being deleted (the user clicked into it).
      const selected = wasCurrent || getCurrentId() === id;
      await syncTasks();
      await syncAgents();
      // After the read no switch to it can start any more; one already under way is emptied here, unsaved.
      const emptied = await workspace.detach(id);
      // The selected task is gone and the user picked no other: on to the task the backend made current, or else
      // the newest, so the dock is not left blank while tasks exist. A selection made meanwhile stays.
      if (getCurrentId() === null && (selected || emptied)) {
        const tasks = getTasks();
        const next = tasks.find((t) => t.id === savedCurrent) ?? [...tasks].sort((a, b) => b.created_at - a.created_at)[0];
        if (next) await showTask(next.id);
      }
    } catch (e) {
      reportError(e);
    } finally {
      deleting.delete(id);
    }
  };

  /** New Task, from the sidebar's "+", ⌘N or a project row's "+" (`project`). It never starts in a pinned role's or
   *  bot's own folder: after the 项目经理 was opened it takes the user's newest project, or asks for one (#313). */
  const requestNewTask = (anchor: HTMLElement, project?: string) => {
    const owned = sidebar.ownedDirs();
    // While Shifu's own folders are not known, nothing is offered that could be one: the user picks a folder.
    const known = ownershipKnown(owned);
    // The home folder an install terminal was opened in is not offered from the recent list either.
    const setupOnly = setupOnlyDirs(getTasks(), owned, getPickedFolders());
    void showNewTaskPopover(anchor, {
      projects: known ? newTaskFolders(getTasks(), getProjectOrder(), getPickedFolders(), owned) : [],
      // A project row's "+" names its folder; while ownership is unknown such a row can be a role's or bot's, so it
      // gets the same check as the current task's folder.
      preselect: newTaskPreselect(project ?? getCurrentTask()?.project, getTasks(), owned, getPickedFolders()),
      exclude: (dir) => !known || isOwnedDir(dir, owned) || setupOnly.has(dir),
      create: createTask,
    });
  };

  const pastTasks = new PastTasks(localStorage, pastTasksCheck, () => sidebar.refreshPastTasks());
  const pastState = () => ({ tasks: getTasks(), agents: getAgents(), drafts: drafts() });
  const sidebar = new Sidebar({
    isPastTask: id => pastTasks.has(id),
    movePastTask: id => {
      const task = getTasks().find(task => task.id === id);
      if (task) void pastTasks.move(task, getAgents(), drafts(), pastState).catch(error => reportError(pastTaskError(error)));
    },
    returnPastTask: id => { try { pastTasks.returnToList(id); } catch (error) { reportError(error); } },
    showAllTasks: () => pastTasks.setEnabled(false),
    resumePastMember: async (task, agent) => {
      if (!originalResumeOffered(agent.kind, localStorage)) throw new Error(tr("此环境尚未启用接回原对话。", "Resume Original Conversation is not enabled for this environment."));
      if (relaunching.has(agent.name)) return;
      const nav = beginNav();
      relaunching.add(agent.name);
      showRelaunchBusy();
      try {
        await resumeOriginal(task, agent, {
          returnToList: id => pastTasks.returnToList(id),
          resume: agentResumeOriginal,
          refresh: syncAgents,
          current: pastState,
          open: async (id, name) => {
            // Only a confirmed exact resume may open this member; no name-only relaunch after success.
            if (isLatestNav(nav)) await focusAgent(id, name, nav, true);
          },
        });
      } finally { relaunching.delete(agent.name); showRelaunchBusy(); }
    },
    selectTask: (id) => {
      hideProgress();
      void openSidebarTask(id).catch(reportError);
    },
    focusAgent: (taskId, name) => void focusAgent(taskId, name).catch(reportError),
    putAway: (name) => (workspace.api.getPanel(name) ? () => workspace.closeTab(name) : undefined),
    moveAgent: (name, toId) =>
      void taskMoveAgent(name, toId)
        .then(() => syncTasks())
        .then(() => workspace.moved(name, toId, getTasks().map((task) => task.id)))
        .catch(reportError),
    moveAgentToFolder: (name, project) =>
      void taskNewWithAgent(project, name)
        .then(() => syncTasks())
        .then(() => {
          dropPickedFolder(project);
          const made = getTasks().find((task) => task.agents.includes(name));
          return made ? workspace.moved(name, made.id, getTasks().map((task) => task.id)) : undefined;
        })
        .catch(reportError),
    removeEmptyFolder: (project) => dropPickedFolder(project),
    killAgent: endAgent,
    makeLead,
    chooseLead: (id) => leadCard(id),
    setTeam: (id, team) => void taskSetTeam(id, team).then(syncTasks).then(() => {
      // Simple has no drawer: a teammate open in it moves to a tab of its own, as Open as tab does.
      const shown = drawer.showing;
      if (team || !shown || taskOfAgent(getTasks(), shown)?.id !== id) return;
      drawer.close(false);
      workspace.open(shown);
    }).catch(reportError),
    reorderProject: (paths) => void projectReorder(paths).then(syncTasks).catch(reportError),
    reorderTask: (project, ids) => {
      const full = projectsOf(getTasks(), getProjectOrder(), getTaskOrder(), getPinnedTasks()).find(item => item.path === project)?.tasks.map(task => task.id) ?? ids;
      void taskReorder(project, pastTaskOrder(full, ids)).then(syncTasks).catch(reportError);
    },
    reorderAgents: (task, names) => void agentReorder(task, names).then(syncTasks).catch(reportError),
    renameTask: (id, name) => void taskRename(id, name).then(syncTasks).catch(reportError),
    revealPath: (path) => void pathReveal(path).catch(reportError),
    deleteTask: (id, expected) => void deleteTask(id, expected),
    // The panel is about the whole Mac, not this task: it opens where the user is, and the task (and its lead,
    // waiting or exited) is left exactly as it was.
    openComputer: () => {
      hideProgress();
      watch.open();
    },
    computerBadge: () => watch.badge(),
    requestNewTask,
    // The progress page is a request for the view too: a launch that finishes later does not close it.
    showProgress: () => {
      beginNav();
      showProgress();
    },
    openRole: (role, anchor) => {
      hideProgress();
      void openRole(role, anchor).catch(reportError);
    },
    repickRole: (role) => localStorage.removeItem(ROLES[role].kindKey),
    saveRoles: rolesSet,
    loadRoles: () => readRoles(false),
    listBots: botList,
    joinBot: botJoin,
    leaveBot: botLeave,
    saveBot: botSave,
    renameBot: botRename,
    openBot: (bot, anchor) => void openBot(bot, anchor).catch(reportError),
  });
  keepDrafts();
  try {
    const bots = await botList();
    if (bots) sidebar.setBots(bots);
  } catch (error) {
    reportError(error);
    // The cat retries the catalog if the initial read failed.
  }
  void cliMismatch().then((why) => why && sidebar.setNotice(why)).catch(reportError);
  void staleTerminalCheck().then((found) => found && sidebar.setNotice(
    found.chats > 0
      ? tr(`更新前的旧版 Shifu 留下了后台程序，${found.chats} 个对话也还在旧版下运行。macOS 若反复询问文件夹权限，点「重启对话」：正在进行的工作会停下，每个对话点开时恢复。`,
        `Programs from the Shifu build before this update are still running, including ${found.chats} chat(s). If macOS keeps asking for folder access, click "Restart chats": work in progress stops, and each chat comes back when you open it.`)
      : tr("更新前的旧版 Shifu 留下了后台程序。macOS 若反复询问文件夹权限，点「清理」。",
        "Programs from the Shifu build before this update are still running. If macOS keeps asking for folder access, click \"Clean up\"."),
    [
      { label: found.chats > 0 ? tr("重启对话", "Restart chats") : tr("清理", "Clean up"), run: staleTerminalRestart },
      { label: tr("以后再说", "Not now"), run: staleTerminalDismiss },
    ],
    true,
  )).catch(reportError);
  startUpdateChecks((why) => sidebar.setNotice(why));
  // The roles' folders are only named here, not made (that waits until a role is opened). Awaited: the first-run
  // guide below leaves their tasks out. Preview mocks answer unknown commands with null; the 每日分析 row then
  // stays hidden.
  // Bots are told by their folder under `<home>/bots`, not by their profiles, which may fail to load.
  const [pmPath, dailyPath, botsPath] = await Promise.all([pmDir(), dailyDir(), botsDir()].map((dir) => dir.catch((e) => {
    reportError(e);
    return null;
  })));
  if (pmPath) sidebar.setRoleDir("pm", pmPath);
  if (dailyPath) sidebar.setRoleDir("daily", dailyPath);
  if (botsPath) sidebar.setBotsRoot(botsPath);
  const guideDone = await guideDoneGet().catch(() => true);
  /** 我的 Bot's pinned roles: as saved, or decided once from what an earlier version left (roles.ts, #313), then
   *  `save`d. Null while settings.json cannot be read, after a few tries: a guess must not replace a saved choice
   *  (a preview, with no backend, gets the guess and saves nothing). */
  async function readRoles(retry: boolean): Promise<{ roles: Role[]; save: boolean } | null> {
    for (let attempt = 1; ; attempt++) {
      try {
        const state = await rolesGet();
        if (state?.shown) return { roles: knownRoles(state.shown, ROLE_IDS), save: false };
        const roles = initialShownRoles(ROLE_IDS, {
          // The setup checklist's install terminals are not use of Shifu by the person.
          tasks: getTasks().filter((t) => !t.setup).length,
          guideDone,
          present: state?.present ?? [],
          hiddenRaw: storedItem(HIDDEN_ROLES_KEY),
        });
        return { roles, save: state !== null };
      } catch (e) {
        if (!retry || attempt >= 3) {
          reportError(e);
          return null;
        }
        await new Promise((resolve) => setTimeout(resolve, 300 * attempt));
      }
    }
  }
  const roles = await readRoles(true);
  if (roles) sidebar.setShownRoles(roles.roles, roles.save);
  else sidebar.setRolesUnknown();
  const body = document.createElement("div");
  body.className = "app-body";
  const tools = document.createElement("nav");
  tools.className = "tool-rail";
  tools.setAttribute("aria-label", tr("工作区工具栏", "Workspace tools"));
  const search = document.createElement("button");
  search.className = "icon-btn";
  search.title = tr("搜索对话  ⌘K", "Search Conversations  ⌘K");
  search.setAttribute("aria-label", tr("搜索对话", "Search conversations"));
  search.innerHTML = '<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><circle cx="7.5" cy="7.5" r="4.8"/><path d="m11 11 4.3 4.3"/></svg>';
  const focusSearch = () => {
    setSidebarHidden(false);
    sidebar.focusSearch();
  };
  search.addEventListener("click", focusSearch);
  tools.append(sidebar.projectsButton, sidebar.bell, search, sidebar.botSection, updateButton());
  const statusbar = document.createElement("footer");
  statusbar.className = "statusbar";
  statusbar.setAttribute("aria-label", tr("用量与进程监控", "Usage & Process Monitor"));
  const usage = document.createElement("div");
  usage.className = "status-usage";
  const limitsBar = new LimitsBar(() => setSidebarHidden(false));
  body.append(tools, sidebar.element, dock);
  bindSidebarResize(sidebar.element);
  holdRefitsWhileWindowResizes();
  usage.append(limitsBar.element);
  /** The saved task is back on screen after startup (see `ready` below). */
  let startupShown = false;
  const memoryBar = new MemoryBar({
    trimTerminals: TerminalPanel.trimParked,
    focusAgent: (id, name) => void focusAgent(id, name).catch(reportError),
    openAgent: (name) => { hideProgress(); workspace.open(name); },
    notify: (title, body) => void notifySend(MEMORY_NOTICE, title, body).catch(reportError),
    visibleAgents: () => withReplyEditors(workspace.visibleAgents()),
    // Nothing sleeps before the saved task is back on screen: its tabs are what "on screen" means (#361).
    ready: () => startupShown,
  });
  statusbar.append(usage, memoryBar.element, new RemoteButton().element, new PowerButton().element);
  app.append(body, statusbar);

  // 进度 covers the task layout without touching it; picking any task or agent brings the layout back.
  const progress: ProgressPage = new ProgressPage(
    (name) => {
      const task = taskOfAgent(getTasks(), name);
      if (task) void focusAgent(task.id, name).catch(reportError);
    },
    () => sidebar.shownProjects().flatMap((p) => p.tasks),
    () => void refreshTaskGoals(true),
  );
  addDraftSource(() => progress.drafts);
  const refreshTaskGoals = progressReader(taskGoalsGet, (goals) => progress.setTaskGoals(goals), reportError);
  const refreshProjectGoals = progressReader(goalsGet, (goals) => progress.setGoals(goals), reportError);
  dock.append(progress.element);
  const reconcilePast = () => void pastTasks.reconcile(getTasks(), getAgents(), drafts()).catch(reportError);
  /** An event that names whose it is: only the tasks of those conversations are looked at again. */
  const recheckPast = (names: readonly string[]) => {
    const owners = names.flatMap(name => taskOfAgent(getTasks(), name)?.id ?? []);
    void pastTasks.recheck(owners).catch(reportError);
  };
  subscribe(reconcilePast);
  document.addEventListener("input", () => pastTasks.drafted(getTasks(), drafts()));
  // Text written there makes the task the person's again. What anything else did, its member's input box tells.
  onTerminalPersonInput((name, input) => {
    if (input === "other") return recheckPast([name]);
    const task = taskOfAgent(getTasks(), name);
    if (!task) return;
    try { pastTasks.typed(task.id); } catch (error) { reportError(error); }
  });
  // Asked for before the first look at each past task, so that nothing which comes after that look is missed.
  void Promise.all([
    listen<string[]>("pasttasks-state-changed", ({ payload }) => recheckPast(payload ?? [])),
    listen<string[]>("signoffs-changed", ({ payload }) => void pastTasks.recheck(payload ?? []).catch(reportError)),
    listen<WatchSnapshot>("computer", ({ payload }) =>
      recheckPast(toRequests(payload?.requests).filter(request => !request.home).map(request => request.conversation))),
  ]).catch(reportError);
  reconcilePast();
  subscribe(() => progress.setAgents(getAgents()));
  let progressTimer: number | undefined;
  const refreshGoals = () => {
    void refreshProjectGoals();
    void refreshTaskGoals();
  };
  function showProgress(): void {
    progress.element.hidden = false;
    spot.cover({ page: true });
    watch.render();
    progress.setAgents(getAgents());
    sidebar.setProgressActive(true);
    refreshGoals();
    window.clearInterval(progressTimer);
    // Nobody reads the progress page while the window is hidden; it refreshes when shown (#361).
    progressTimer = window.setInterval(() => { if (!document.hidden) refreshGoals(); }, 5000);
  }
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && !progress.element.hidden) refreshGoals();
  });
  function hideProgress(): void {
    if (progress.element.hidden) return;
    progress.element.hidden = true;
    spot.cover({ page: false });
    watch.render();
    sidebar.setProgressActive(false);
    window.clearInterval(progressTimer);
  }

  // Progress, a remote Mac and a guide lie over the conversation in front.
  const covers = new MutationObserver(() => setCovered(!progress.element.hidden || body.inert || !!document.querySelector("body > .guide:not([hidden]), .storage-dialog[open]")));
  covers.observe(progress.element, { attributeFilter: ["hidden"] });
  covers.observe(body, { attributeFilter: ["inert"] });
  covers.observe(document.body, { childList: true });

  const undoNotice = document.createElement("div");
  undoNotice.className = "undo-close";
  undoNotice.hidden = true;
  const undoMessage = document.createElement("span");
  undoMessage.setAttribute("role", "status");
  const undoButton = document.createElement("button");
  undoButton.textContent = tr("撤销", "Undo");
  undoButton.title = tr("重新打开关闭的标签（⇧⌘T）", "Reopen closed tab (⇧⌘T)");
  const dismissUndo = document.createElement("button");
  dismissUndo.textContent = "×";
  dismissUndo.className = "undo-dismiss";
  dismissUndo.setAttribute("aria-label", tr("关闭撤销提示", "Dismiss undo notice"));
  undoNotice.append(undoMessage, undoButton, dismissUndo);
  const endNotices = new EndNotices(async (name) => {
    workspace.endingHere.add(name);
    try {
      await agentKill(name);
      await syncTasks();
      workspace.closePanel(name);
    } finally {
      workspace.endingHere.delete(name);
    }
  }, () => workspace.api.activePanel?.view.content.focus?.());
  function endAgent(name: string): void {
    const agent = findAgent(name);
    if (agent) endNotices.schedule(name, agentLabel(agent));
  }
  /** "Make Lead" on a tab or a sidebar row (#355): it moves to the top of its task's order, which is what leads. */
  function makeLead(name: string): void {
    void setLead(name).catch(reportError);
  }
  /** `expected`: the task the person picked in ("Choose Lead…"); a conversation that has moved to another task since
   *  is not made that task's lead. */
  async function setLead(name: string, expected?: string): Promise<void> {
    const task = taskOfAgent(getTasks(), name);
    if (!task) return;
    if (expected !== undefined && task.id !== expected) throw new Error(tr("这个对话已经不在这个任务里了", "That conversation is no longer in this task"));
    await taskMakeLead(task.id, leadOrder(task, getAgents(), sidebar.listed(task.id) ?? getAgentOrder()[task.id], name));
    await syncTasks();
  }
  const taskState = () => ({ tasks: getTasks(), agents: getAgents(), orders: getAgentOrder() });
  /** The pop-up's tasks: the person's own. A pinned role's or resident bot's is always Simple (taskmode.rs) and its
   *  row has no mode switch, so neither the list nor All tasks touches it. */
  const introState = () => ({ ...taskState(), tasks: ownTasks(getTasks(), sidebar.ownedDirs()) });
  const kindName = (kind: string) => specOf(kind)?.name ?? kind;
  /** "Choose Lead…" on a Team task's menu (teamintro.ts), in the bottom-right notices. */
  function leadCard(task: string): void {
    showLeadCard(notices, { task, read: taskState, kindName, makeLead: (id, name) => setLead(name, id) });
  }
  /** "Turn On Team Mode" in the pop-up: a picked lead goes first in its task's order without telling anyone, then
   *  Team goes on, which tells the lead and the others who leads (as Make Lead does). A task that is Team already
   *  (turned on meanwhile, or before the card was reopened) gets a changed lead through Make Lead itself. */
  async function turnOnTeam(plan: TeamPlan): Promise<void> {
    if (plan.all) await teamDefaultSet(true);
    for (const id of plan.tasks) {
      const task = getTasks().find((t) => t.id === id);
      // Deleted since the card read it: nothing to turn on.
      if (!task) continue;
      const lead = plan.leads[id];
      if (isTeam(task)) {
        if (lead) await setLead(lead, id);
        continue;
      }
      if (lead) await agentReorder(id, leadOrder(task, getAgents(), getAgentOrder()[id], lead));
      await taskSetTeam(id, true);
    }
    await syncTasks();
  }
  /** The "New: Team mode" pop-up (teamintro.ts): once after updating without focus, or from Shifu → Team Mode…. */
  function teamIntro(focus = false): void {
    showTeamIntro(notices, { read: introState, kindName, turnOn: turnOnTeam, focus });
  }
  const notices = document.createElement("div");
  notices.className = "undo-notices";
  notices.append(undoNotice, endNotices.element);
  document.body.append(notices);
  let undoTimer: number | undefined;
  const hideUndo = () => {
    window.clearTimeout(undoTimer);
    undoNotice.hidden = true;
  };
  const expireUndo = () => {
    window.clearTimeout(undoTimer);
    undoTimer = window.setTimeout(hideUndo, 8000);
  };
  undoNotice.addEventListener("mouseenter", () => window.clearTimeout(undoTimer));
  undoNotice.addEventListener("mouseleave", expireUndo);
  undoNotice.addEventListener("focusin", () => window.clearTimeout(undoTimer));
  undoNotice.addEventListener("focusout", expireUndo);
  dismissUndo.addEventListener("click", hideUndo);
  /** File > Open File (Cmd+O): the picked files open as tabs beside the current conversation, or alone with no task. */
  const openPickedFiles = async () => {
    const picked = await openPanel({ multiple: true, directory: false, title: tr("打开文件", "Open File"), defaultPath: getCurrentTask()?.project });
    const paths = pickedPaths(picked);
    if (paths.length) hideProgress();
    for (const path of paths) workspace.openFile(path, undefined);
  };
  let reopening: Promise<void> = Promise.resolve();
  const reopenClosed = () => {
    hideUndo();
    hideProgress();
    reopening = reopening.then(() => workspace.reopenClosed()).catch(reportError);
  };
  undoButton.addEventListener("click", reopenClosed);

  /** The conversation in the drawer (#369), if any: it is the one being looked at, ahead of the tab in front. */
  let inDrawerNow: string | null = null;
  /** The conversation the person is looking at: the drawer's, else the tab in front. Its reply is the one seen. */
  const looking = (name: string | null) => {
    sidebar.setActive(name);
    setActiveAgent(name);
  };
  const workspace = new Workspace(dockArea, {
    requestAddAgent: (anchor, group) => showAddAgentPopover(anchor, (kind) => addAgent(kind, group)),
    requestSplit: (anchor, group, direction) => split(direction, group, anchor),
    addAgent: (kind) => void addAgent(kind).catch(reportError),
    requestNewTask: (anchor) => requestNewTask(anchor),
    addProject: () => void addProject().catch(reportError),
    activeChanged: (name) => {
      if (!inDrawerNow) looking(name);
    },
    // The person's own choice of a tab (#386: for a conversation with a tab, its tab is the one place to switch to it,
    // as its chip was). As a chip's click did, it counts as the latest request and as opening what it waits for, and
    // the keyboard goes to its terminal, the tab in front included (whose choice changes no panel). The header keeps
    // the keyboard only while the arrow keys move along the tabs, which choose nothing.
    tabChosen: (name) => {
      beginNav();
      // Chosen without a press in the dock (an assistive technology's click): the drawer over it goes all the same.
      drawer.close(false);
      // A click alone (an assistive technology's) does not bring a tab forward in dockview: it is brought here, and
      // what it waits for counts as opened only once it is in front.
      workspace.open(name);
      if (workspace.activeAgent() === name) openedByUser(name);
      focusSoon(name);
    },
    wentOnTo,
    // ⇧⌘T for a tab of another task is a request for the view.
    selectTask: (id) => {
      if (getCurrentId() !== id) beginNav();
      return selectTask(id);
    },
    endAgent,
    makeLead,
    tabClosed: (message) => {
      undoMessage.textContent = message;
      undoNotice.hidden = false;
      expireUndo();
    },
  });
  // The tabs and End notices of conversations that are gone go with the list that says so.
  onAgentsReceived(() => {
    workspace.reconcile();
    endNotices.forget((name) => !findAgent(name));
  });
  const reportOnScreen = onScreenReporter((names) => void onScreenSet(names).catch(reportError));
  // Computer use (docs/design/computer-use.md, PR E): who acts on this Mac, the record, and Stop. Its button stays in
  // the window's top-right corner (`spot`, below), its panel opens over the right of the task area.
  const watch = new ComputerWatch({
    currentTask: () => {
      const task = progress.element.hidden ? getCurrentTask() : undefined;
      return task ? { id: task.id, agents: task.agents } : null;
    },
    label: (name) => {
      const agent = findAgent(name);
      return agent ? agentLabel(agent) : name;
    },
    chipChanged: () => spot.said(),
    report: reportError,
  });
  // Glass walls (#364): the task on screen's conversations, the lead first, each one look away.
  const teamBar = new TeamBar({
    current: () => {
      const task = getCurrentTask();
      if (!task || workspace.shown !== task.id) return null;
      return { task, agents: getAgents(), order: getAgentOrder()[task.id] };
    },
    onScreen: () => onScreenNow(),
    openTabs: () => workspace.openAgents(),
    open: (name) => {
      const id = workspace.shown;
      if (id) void focusAgent(id, name).catch(reportError);
    },
    onlyLead: (lead, others) => workspace.onlyLead(lead, others),
    find: findAgent,
    setQuietReports: (taskId, quiet) => void taskSetQuietReports(taskId, quiet).then(setTaskFile).catch(reportError),
    answer: (name) => {
      hideProgress();
      if (workspace.api.getPanel(name)) {
        drawer.close(false);
        workspace.open(name);
        if (workspace.activeAgent() === name) openedByUser(name);
        focusSoon(name);
      } else drawer.show(name, true);
    },
    drawerShowing: () => drawer.showing,
    waiting: getWaitingList,
  });
  dock.prepend(teamBar.element);
  // A conversation with a tab has no chip (#386): hovering its tab, when another is in front, shows its last lines.
  teamBar.watchTabs(dockArea);
  teamBar.element.after(teamBar.asks);
  // Since you looked (#373): what the task's record got while the person was away, under the team bar.
  since = new SinceLooked({
    current: () => {
      const task = getCurrentTask();
      return task && workspace.shown === task.id ? { id: task.id, title: taskLabel(task, getAgents()) } : null;
    },
    tasks: () => getTasks().map((task) => task.id),
    looking: () => !document.hidden && document.hasFocus(),
    unread: taskRecordUnread,
    counts: taskRecordNew,
    setCounts: (counts) => sidebar.setNewCounts(counts),
    showRecord,
    report: reportError,
  });
  teamBar.asks.after(since.element);
  // The Computer Use button, over whichever row is on top (#406).
  const spot = new WatchSpot(watch.chip, dock, teamBar.element, teamBar.end);
  dockArea.before(spot.element);
  watch.render();
  window.addEventListener("focus", () => since?.look());
  window.addEventListener("blur", () => since?.away());
  document.addEventListener("visibilitychange", () => document.hidden ? since?.away() : since?.look());
  whileShown(() => void since?.refresh(), SINCE_REFRESH_MS);
  void since.refresh();
  // One window per task (#369): the task's other conversations open here, over the lead's window.
  const drawer = new AgentDrawer({
    find: findAgent,
    taskAgents: () => {
      const task = getCurrentTask();
      return task && workspace.shown === task.id ? task.agents : [];
    },
    openAsTab: (name) => {
      workspace.open(name);
      if (workspace.activeAgent() === name) openedByUser(name);
    },
    opened: openedByUser,
    endedOutside: (name) => (!findAgent(name) || !taskOfAgent(getTasks(), name)) && !workspace.endingHere.has(name),
    changed: () => {
      renderDrawerAsk();
      inDrawerNow = drawer.showing;
      looking(drawer.showing ?? workspace.activeAgent());
      reportSleepProtection();
      teamBar.render();
      spot.cover({ drawer: drawer.showing !== null });
    },
    restoreFocus: () => requestAnimationFrame(() => {
      // Nothing else took the keyboard meanwhile: it is nowhere, or still on the hidden drawer's own button.
      const at = document.activeElement;
      if (!drawer.showing && (at === null || at === document.body || drawer.element.contains(at))) workspace.focusActive();
    }),
    hasDraft: () => drawerAsk.draftOf !== null,
    dropDraft: () => drawerAsk.dropDraft(),
  });
  // Above the drawer's terminal: the `shifu ask --you` question it waits on, with its buttons (decision queue step 4).
  const drawerAsk = new AskReply(() => { if (drawer.showing) drawer.show(drawer.showing); });
  addDraftSource(() => {
    const of = drawerAsk.draftOf, agent = of === null ? undefined : findAgent(of);
    return of === null ? [] : [{ field: "drawer", of, label: agent ? agentLabel(agent) : of, text: drawerAsk.draftText }];
  });
  drawer.top.append(drawerAsk.element);
  // The drawer fills the area under the team bar: a line appearing there moves its buttons too.
  watchRows(drawer.top, [drawer.element]);
  // The tab in front has no such card: while its question is hidden from Waiting for you as it was read, one line under
  // its terminal says it still waits, and brings back its row, where it is answered.
  const tabAsk = Object.assign(document.createElement("div"), { className: "tab-ask", hidden: true });
  const tabAskText = document.createElement("span");
  dockArea.after(tabAsk);
  const renderTabAsk = () => {
    const agent = drawer.showing ? undefined : findAgent(workspace.activeAgent() ?? "");
    const ask = shownAsk(agent);
    const listed = (hide?: boolean) => getWaitingList(hide).some((w) => w.agent.name === agent?.name);
    tabAsk.hidden = !agent || !ask || listed() || !listed(false);
    if (tabAsk.hidden || !agent || !ask) return;
    setText(tabAskText, tabAskText.title = ask.question);
    if (tabAsk.dataset.ask === ask.id) return;
    // A button of its own for each question: a press that began on another one's ends in nothing.
    tabAsk.dataset.ask = ask.id;
    const show = Object.assign(document.createElement("button"), { type: "button", className: "btn", textContent: tr("放回「在等你」", "Show in Waiting for you") });
    show.addEventListener("click", () => {
      showView("waiting");
      markUnread(agent.name);
    });
    tabAsk.replaceChildren(tabAskText, show);
  };
  const renderDrawerAsk = () => drawerAsk.update(drawer.showing ? findAgent(drawer.showing) : null);
  /** The keyboard to `name`'s tab once it is laid out in front, unless something newer took the front meanwhile. */
  function focusSoon(name: string): void {
    requestAnimationFrame(() => {
      if (!drawer.showing && workspace.activeAgent() === name) workspace.focusActive();
    });
  }
  /** The conversations on screen: the front tab of every group, and the one in the drawer. */
  function onScreenNow(): string[] {
    const names = workspace.visibleAgents();
    return drawer.showing && !names.includes(drawer.showing) ? [...names, drawer.showing] : names;
  }
  function withReplyEditors(visible: readonly string[]): string[] {
    const names = new Set(visible);
    sidebar.element.querySelectorAll<HTMLElement>(".wait-reply-form[data-agent], .ask-other[data-agent]").forEach((form) => {
      if (form.dataset.agent) names.add(form.dataset.agent);
    });
    return [...names];
  }
  function reportSleepProtection(): void {
    reportOnScreen(withReplyEditors(onScreenNow()));
  }
  // Search and hiding the sidebar leave drafts intact. Only removing the editor ends its protection.
  const replyEditors = new MutationObserver(reportSleepProtection);
  replyEditors.observe(sidebar.element, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-agent"] });
  dockArea.append(drawer.element);
  dockArea.append(watch.panel);
  // A click or the keyboard landing anywhere in the dock outside the drawer (a tab header, the visible part of the
  // terminal under it) chooses that window: the drawer goes, and that one is looked at and typed into. The keyboard that
  // comes to the tab under it while it opens is no choice (`settled`).
  const leaveDrawer = (e: Event) => {
    if (!drawer.showing || !(e.target instanceof Node) || drawer.element.contains(e.target)) return;
    if (e.type === "pointerdown" || drawer.settled) drawer.close(false);
  };
  dockArea.addEventListener("pointerdown", leaveDrawer, true);
  dockArea.addEventListener("focusin", leaveDrawer, true);
  /** Whether `name` opens in the drawer: a conversation of a Team task of several that is not its lead and has no
   *  tab. In a Simple task every conversation opens as a tab, as before. */
  function inDrawer(task: NonNullable<ReturnType<typeof getCurrentTask>>, name: string): boolean {
    if (!isTeam(task)) return false;
    const present = task.agents.filter((member) => findAgent(member));
    const lead = taskLead(task, getAgents(), getAgentOrder()[task.id]);
    return present.length > 1 && present.includes(name) && lead?.name !== name && !workspace.api.getPanel(name);
  }
  subscribe(() => teamBar.render());
  subscribe(() => drawer.render());
  subscribe(renderDrawerAsk);
  subscribe(renderTabAsk);
  subscribe(() => watch.render());
  void watch.start().catch(reportError);
  workspace.watchOnScreen(() => {
    reportSleepProtection();
    // The task on screen may be another one now: its chip says who of it acts.
    watch.render();
    teamBar.render();
  });

  /** Split a group (the active one by default): its front tab moves over, or a new agent opens on that side. */
  function split(direction: "below" | "right", group = workspace.api.activeGroup, anchor?: HTMLElement): void {
    if (!group || workspace.split(direction, group)) return;
    const at = anchor ?? workspace.addButtonOf(group) ?? sidebar.newButton;
    showAddAgentPopover(at, (kind) => addAgent(kind, group, direction));
  }

  // Hiding the conversation list leaves the tools accessible. The choice survives a restart.
  const SIDEBAR_KEY = "shifu.sidebarHidden";
  const lightsDrag = document.createElement("div");
  lightsDrag.className = "lights-drag";
  lightsDrag.dataset.tauriDragRegion = "";
  document.body.append(lightsDrag);
  const setSidebarHidden = (hidden: boolean) => {
    if (hidden) limitsBar.close();
    document.body.classList.toggle("side-hidden", hidden);
    sidebar.paintStrip();
    localStorage.setItem(SIDEBAR_KEY, hidden ? "1" : "0");
  };
  const sidebarHidden = () => document.body.classList.contains("side-hidden");
  const toggleSidebar = () => setSidebarHidden(!sidebarHidden());
  // Which view the sidebar shows changes with the person's press alone: these two buttons, and "Show in Waiting for
  // you" under a terminal. The first stands for the projects, and puts the sidebar away when they are what it shows.
  const showView = (view: SidebarView) => {
    setSidebarHidden(false);
    sidebar.show(view);
  };
  sidebar.projectsButton.addEventListener("click", () => sidebar.showing === "waiting" ? showView("projects") : toggleSidebar());
  sidebar.bell.addEventListener("click", () => showView(!sidebarHidden() && sidebar.showing === "waiting" ? "projects" : "waiting"));
  // With the sidebar hidden, the top-left tab group leaves room for the macOS traffic lights.
  const markCorner = () => {
    dock.querySelectorAll(".under-lights").forEach((g) => g.classList.remove("under-lights"));
    dock.querySelector(".dv-groupview")?.classList.add("under-lights");
    markTitleBar();
    spot.mark(dockArea);
  };
  // The window has no title bar, so the empty part of the tab bars along its top edge moves the window (and a
  // double click zooms it), like a title bar. Lower groups keep that space for dragging the whole group elsewhere.
  const markTitleBar = () => {
    const top = dock.getBoundingClientRect().top;
    dock.querySelectorAll<HTMLElement>(".dv-groupview").forEach((g) => {
      const strip = g.querySelector<HTMLElement>(".dv-void-container");
      if (!strip) return;
      const onTop = Math.abs(g.getBoundingClientRect().top - top) < 2 && !g.closest(".dv-resize-container");
      if (onTop) strip.dataset.tauriDragRegion = "";
      else delete strip.dataset.tauriDragRegion;
    });
  };
  workspace.api.onDidLayoutChange(markCorner);
  // The sidebar's width gives way to what the dock's groups need side by side (style.css `.sidebar`).
  const dockMinimum = () => document.documentElement.style.setProperty("--dock-min", `${workspace.api.minimumWidth}px`);
  workspace.api.onDidLayoutChange(dockMinimum);
  dockMinimum();
  markCorner();
  setSidebarHidden(localStorage.getItem(SIDEBAR_KEY) === "1");
  // In full screen macOS draws the menu bar and the title bar strip (traffic lights) over the top of the page, and
  // slides them in and out; the backend reports how much they cover so the sidebar head and tab bars stay visible.
  const applyFullscreen = ({ fullscreen, top }: FullscreenInset) => {
    document.body.classList.toggle("fullscreen", fullscreen);
    document.documentElement.style.setProperty("--fullscreen-top", `${top}px`);
  };
  await listen<FullscreenInset>("fullscreen-inset", ({ payload }) => applyFullscreen(payload));
  fullscreenInset().then(applyFullscreen, reportError);
  // The statusbar is already visible while restoring a task; its sidebar action must be ready first. So is the
  // sidebar: a task picked there in that moment keeps the view (#317).
  if (file.current && isLatestNav(startup)) await showTask(file.current);
  startupShown = true;
  windowRestored();
  memoryBar.restored();
  // A restored role task: its folder's instructions are brought up to date before anything new starts there.
  // The task list changed on disk (#415): another Shifu command or a conversation may have written it, and the
  // sidebar would otherwise keep the old list until a restart.
  await listen("tasks-changed", () => void syncTasks());
  // A change written between the first read and the listener being in place would wait for the next one.
  void syncTasks();
  const signoffs = sidebarSignoffs(signoffsAwaiting, setAwaitingSignoffs, reportError);
  await listen("signoffs-changed", () => void signoffs.refresh());
  void signoffs.refresh();
  await prepareLaunchDir(taskDir(file.current));
  // First open: the one-screen guide (docs/ONBOARDING.md, 第 3 阶段). A failed read shows nothing. Only the
  // user's own tasks count: having opened the 项目经理 or a bot does not make it a returning start (#313).
  // While which folders are Shifu's own is not known, no task counts (`ownershipKnown`).
  const owned = sidebar.ownedDirs();
  const ownCount = ownershipKnown(owned) ? ownTasks(file.tasks, owned).length : 0;
  const guideShown = shouldShowGuide(ownCount, guideDone);
  if (guideShown) showGuide(createTasks, teamDefaultSet);
  // Otherwise, while tmux or every agent CLI is missing, the setup checklist (the guide has it in step 1).
  else {
    const check = () => {
      const report = getClis();
      if (!report) return;
      stopCheck();
      if (!setupReady(report)) showSetupChecklist();
    };
    const stopCheck = onClisChange(check);
    check();
  }
  // Once after updating to the version with two modes: every task is Simple now, so the pop-up says what Team
  // mode adds and offers it back (teamintro.ts). Saved as seen whether shown or not needed. A failed read shows
  // nothing, as for the guide.
  // While Team mode is not offered (teamdaily.ts) it is neither shown nor counted as seen.
  if (teamDailyOffered()) void teamIntroSeenGet().catch(() => true).then((seen) => {
    // Any task counts here, a role's too: its conversations change mode as well.
    const now = teamIntroAtStart(seen, guideShown, getTasks().filter((t) => !t.setup).length);
    if (now === "none") return;
    if (now === "show") teamIntro();
    return teamIntroSeenSet();
  }).catch(reportError);

  await watchAgents(
    receive => listen<AgentsSnapshot | AgentView[]>("agents", ({ payload }) => receive(asAgentsSnapshot(payload))),
    agentsList,
    snapshot => {
      // An event older than a list a command already brought is dropped.
      if (!receiveAgents(snapshot)) return;
      // Remote sessions join their existing task. A slow membership read must not hold up status changes.
      if (snapshot.agents.some(agent => !taskOfAgent(getTasks(), agent.name))) void syncTasks();
    },
  ).catch(reportError);

  // The backend brings the window forward when a notification is clicked, then names the agent to jump to.
  await listen<{ agent: string }>("notify-jump", ({ payload }) => {
    // Its own `focus` may come after this: what is opened here is seen all the same.
    setWindowFocused(true);
    if (!leaveRemoteController()) return;
    closeMenu();
    closeNewPopover();
    if (payload.agent === MEMORY_NOTICE) return memoryBar.unfold();
    // As from the menu: out of Progress, then the panel over the task.
    if (payload.agent === STOP_NOTICE) { hideProgress(); return watch.open(); }
    // The daily nudge: the oldest wait listed now, opened as ⌘J opens a row.
    if (payload.agent === NUDGE_NOTICE) {
      const oldest = nudgeTarget(getWaitingList());
      if (oldest) void focusAgent(oldest.task.id, oldest.agent.name).catch(reportError);
      return;
    }
    const task = taskOfAgent(getTasks(), payload.agent);
    if (task) void focusAgent(task.id, payload.agent).catch(reportError);
  });
  await listen<string>("notify-error", ({ payload }) => reportError(payload));

  // The daily nudge (decision queue step 6): from 09:00, once a day across windows and restarts, "N waits over a day
  // old". Checked every minute, the first time a minute after start, so that a start after 09:00 sends the day's
  // (if no window has) from a full list: the Codex questions read from transcripts come in a moment after the agents.
  // It is taken out of Notification Center whenever no wait over a day old is left, whichever page sent it (one
  // reloaded since, too): nothing in it is left to open.
  /** Whether a wait over a day old was listed at the last look; null before the first. */
  let oldWaitsLeft: boolean | null = null;
  const noOldWaits = () => oldWaits(getWaitingList(), Date.now() / 1000).length === 0;
  const withdrawNudge = () => void notifyRemove([NUDGE_NOTICE]).catch(reportError);
  const nudge = dailyNudger({
    now: () => new Date(),
    waits: () => getWaitingList(),
    claim: nudgeClaim,
    send: async (n) => {
      await notifySend(n.agent, n.title, n.body);
      // Out now: it is withdrawn once no old wait is left, also when the list has moved on while it was on its way,
      // or the waits it counts turned a day old with no change to the list.
      oldWaitsLeft = true;
      reconcileNudge();
    },
  });
  setInterval(() => void nudge().catch(reportError), 60_000);
  const reconcileNudge = () => {
    const left = !noOldWaits();
    if (!left && oldWaitsLeft !== false) withdrawNudge();
    oldWaitsLeft = left;
  };
  reconcileNudge();
  subscribe(reconcileNudge);

  // Cmd+N / Cmd+T / Cmd+W / Cmd+J / Cmd+O come from the native menu (the default Cmd+W would close the window).
  // Shifu → Language is saved whatever is in front, even the remote controller (menuroute.ts); when the window needs a
  // restart to show it, the Appearance panel says so and offers the restart.
  const languageMenu = (payload: string) => handleLanguageMenu(payload, languageSet, () => {
    if (!document.querySelector(".theme-pop")) showAppearancePopover(sidebar.newButton, signoffs);
  }, reportError);
  await listen<string>("menu", ({ payload }) => routeMenu(payload, { app: languageMenu, remote: handleRemoteControlMenu, leaveRemote: leaveRemoteController, workspace: workspaceMenu }));
  function workspaceMenu(payload: string): void {
    if (storageMenu(payload)) return;
    closeMenu();
    if (payload === "new-task") requestNewTask(sidebar.newButton);
    else if (payload === "new")
      showAddAgentPopover(sidebar.newButton, (kind) => addAgent(kind, workspace.api.activeGroup));
    else if (payload === "close") workspace.closeActive();
    else if (payload === "reopen-closed") reopenClosed();
    else if (payload === "open-file") void openPickedFiles().catch(reportError);
    else if (payload === "split-down") split("below");
    else if (payload === "split-right") split("right");
    else if (payload === "sidebar") toggleSidebar();
    else if (payload === "computer-watch") {
      hideProgress();
      watch.open();
    }
    else if (payload === "font-bigger") stepTerminal(1);
    else if (payload === "font-smaller") stepTerminal(-1);
    else if (payload === "font-default") stepTerminal(0);
    else if (payload === "sidebar-font-bigger") stepSidebar(1);
    else if (payload === "sidebar-font-smaller") stepSidebar(-1);
    else if (payload === "sidebar-font-default") stepSidebar(0);
    else if (payload === "search") focusSearch();
    else if (payload === "appearance") showAppearancePopover(sidebar.newButton, signoffs);
    else if (payload === "check-update") checkForUpdates();
    // Help → Welcome Guide: the first-run guide again, at any time, over the Setup Checklist too (#313). One at a
    // time. The remote controller steps aside for it (menuroute.ts). A guide (or checklist) waiting behind "Back to
    // Setup" is brought back first, so the guide in the page is the one on screen (#322).
    else if (payload === "welcome-guide") {
      endSetupWait();
      if (!document.querySelector(`.${WELCOME_GUIDE}`)) showGuide(createTasks, teamDefaultSet);
    }
    else if (payload === "team-mode") teamIntro(true);
    else if (payload === "setup-check") {
      void refreshClis().catch(reportError);
      showSetupChecklist();
    }
    else if (payload === "jump") {
      closeNewPopover();
      // The next row of Waiting for you after the one being looked at (drawer, else tab), unseen ones first (#422).
      const next = nextWaiting(getWaitingList(), getActiveAgent());
      if (next) void focusAgent(next.task.id, next.agent.name).catch(reportError);
    }
  }
}

main().catch((e) => {
  const why = e instanceof Error ? e.message : String(e);
  document.body.textContent = tr(`Shifu 没能启动: ${why}`, `Shifu couldn't start: ${why}`);
});
