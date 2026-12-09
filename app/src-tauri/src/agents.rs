//! What the sidebar shows: every agent record, corrected against the live tmux panes, plus a watcher
//! that pushes the whole list to the frontend whenever it changes.

use serde::Serialize;
use shifu::agent::{self, Agent, PaneInfo};
use shifu::topic::{clean_title, hostname};
use shifu::status::Status;
use shifu::tmux::{PaneSnapshot, Tmux};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const POLL: Duration = Duration::from_millis(500);
const BRANCH_TTL: Duration = Duration::from_secs(5);
/// While the window is hidden: a branch nobody can see is read again this often...
const BRANCH_TTL_HIDDEN: Duration = Duration::from_secs(60);
/// ...and tmux's pane table (pane gone or dead, terminal titles) this often, or at once for a pane not seen before.
/// Agent records are still read every `POLL`: their status drives the needs-you notifications and the inbox.
const PANES_HIDDEN: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AgentView {
    pub name: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_kind: Option<&'static str>,
    pub cwd: String,
    pub dir_name: String,
    pub branch: Option<String>,
    /// The conversation's topic from the terminal title, cleaned; `None` when the title says nothing.
    pub title: Option<String>,
    /// The name the user gave it; shown in place of `title`.
    pub label: Option<String>,
    pub status: Status,
    pub status_since: u64,
    pub last_message: Option<String>,
    /// One line on what it waits for (see `Agent::waiting_for`).
    pub waiting_for: Option<String>,
    /// Unanswered question tools in this local Codex session, including while it keeps working.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending_questions: Vec<String>,
    /// Stable identities in the same order as pending_questions; scoped by session_id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending_question_ids: Vec<String>,
    /// Claude's session id as the hooks recorded it; Jev's log names turns by it. `None` before the first hook.
    pub session_id: Option<String>,
    /// Its last report was a finished turn (`Agent::turn_done`); only such a conversation is offered for closing.
    pub turn_done: bool,
    /// The record's revision (`Agent::rev`): a close goes ahead only while it is still this one.
    pub rev: u64,
    pub exited: bool,
    /// Ended because Shifu put it to sleep to free memory (#361); opening it or a message wakes it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asleep: bool,
    pub progress: Option<shifu::supervision::Progress>,
    pub progress_error: Option<String>,
    /// Messages from other conversations queued for it for over a minute (`HeldMessages`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<HeldView>,
}

/// A queue that has waited: how many messages, when the oldest was queued (Unix seconds; the page words the age),
/// and why the last delivery check held it, in the window's language.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HeldView {
    pub count: usize,
    pub since: u64,
    pub reason: String,
}

/// A queue is shown once its oldest message has waited this long, as `shifu status` does.
const HELD_AFTER_SECS: u64 = 60;

/// What the inbox pump found waiting on its last pass, published by the watcher. Building the views never reads
/// an inbox for this.
#[derive(Default)]
pub struct HeldMessages {
    queues: Mutex<HashMap<String, shifu::inbox::Queued>>,
}

impl HeldMessages {
    pub fn replace(&self, queues: &HashMap<String, shifu::inbox::Queued>) {
        let mut current = self.queues.lock().unwrap_or_else(|e| e.into_inner());
        if *current != *queues { current.clone_from(queues); }
    }

    /// The view carries no age, so it changes when a queue passes the minute and not every second after.
    fn apply(&self, views: &mut [AgentView], now: u64, english: bool) {
        let queues = self.queues.lock().unwrap_or_else(|e| e.into_inner());
        for view in views {
            view.held = queues.get(&view.name).filter(|q| now.saturating_sub(q.oldest) > HELD_AFTER_SECS).map(|q| HeldView {
                count: q.count,
                since: q.oldest,
                reason: q.reason.description_in(english).to_string(),
            });
        }
    }
}

/// `branch` is looked up by the caller (it costs a process spawn); `raw_title` is the pane's tmux title.
pub fn build_view(
    agent: &Agent,
    panes: &HashMap<String, PaneInfo>,
    branch: Option<String>,
    raw_title: Option<&str>,
) -> AgentView {
    // The file says what the last hook reported; tmux knows if the pane is gone or dead.
    let status = agent.effective_status(panes);
    let dir_name = Path::new(&agent.cwd).file_name().and_then(|n| n.to_str()).unwrap_or(&agent.cwd).to_string();
    let (progress, progress_error) = match shifu::supervision::read(&agent::shifu_home(), agent) {
        Ok(value) => (value, None), Err(error) => (None, Some(error)),
    };
    AgentView {
        progress, progress_error,
        name: agent.name.clone(),
        kind: agent.kind.as_str().to_string(),
        icon_kind: (agent.kind == agent::Kind::Other && agent.command == "minimax-code").then_some("minimax-code"),
        cwd: agent.cwd.clone(),
        title: raw_title.and_then(|t| clean_title(t, &dir_name, hostname())),
        label: agent.label.clone(),
        dir_name,
        branch,
        status,
        status_since: agent.status_since,
        last_message: agent.last_message.clone(),
        waiting_for: agent.waiting_for.clone(),
        pending_questions: Vec::new(),
        pending_question_ids: Vec::new(),
        session_id: agent.session_id.clone(),
        turn_done: agent.turn_done,
        rev: agent.rev,
        exited: status == Status::Exited,
        asleep: agent.asleep && status == Status::Exited,
        held: None,
    }
}

#[derive(Default)]
struct Lookup {
    at: Option<Instant>,
    branch: Option<String>,
    running: bool,
}

/// Git branch per directory, refreshed at most once per `BRANCH_TTL` (`BRANCH_TTL_HIDDEN` while the window is
/// hidden).
///
/// The branch is read from the repository's files (`githead`); `git` is started only for a layout those files do not
/// settle. Asking never waits for the lookup: the answer is what the last lookup found (nothing before the first one
/// returns), and a stale directory is looked up on its own thread, one lookup per directory at a time. Reading a
/// folder can sit for as long as a macOS folder-access prompt stays open; when the lookup ran under the lock, on the
/// caller's thread, that froze the whole window.
#[derive(Default)]
pub struct Branches {
    seen: Arc<Mutex<HashMap<String, Lookup>>>,
}

/// Small projection published by the transcript reader. Sidebar and inbox polling never wait for its file reads.
#[derive(Default)]
pub struct PendingQuestions {
    sessions: Mutex<HashMap<String, (String, Vec<crate::search::PendingQuestion>)>>,
}

impl PendingQuestions {
    pub fn replace(&self, agents: &[Agent], pending: HashMap<String, Vec<crate::search::PendingQuestion>>) {
        let next = agents.iter().filter_map(|agent| {
            if agent.kind != agent::Kind::Codex || agent.status == Status::Exited {
                return None;
            }
            let session = agent.session_id.as_ref()?;
            let questions = pending.get(session)?;
            if questions.is_empty() { return None; }
            Some((agent.name.clone(), (session.clone(), questions.clone())))
        }).collect();
        *self.sessions.lock().unwrap_or_else(|e| e.into_inner()) = next;
    }

    fn apply(&self, views: &mut [AgentView]) {
        let pending = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        for view in views {
            view.pending_questions.clear();
            view.pending_question_ids.clear();
            if view.kind != "codex" || view.exited { continue; }
            if let Some((session, questions)) = pending.get(&view.name)
                && view.session_id.as_ref() == Some(session)
            {
                for question in questions {
                    view.pending_questions.push(question.title.clone());
                    view.pending_question_ids.push(question.id.clone());
                }
            }
        }
    }
}

/// Every folder `git_branch` started git for, so a test can tell the watcher no longer does for an ordinary one.
#[cfg(test)]
static GIT_STARTED_IN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What `git branch --show-current` prints in `cwd`, or `None` when it prints nothing or fails. Starts a process.
pub(crate) fn git_branch(cwd: &str) -> Option<String> {
    #[cfg(test)]
    GIT_STARTED_IN.lock().unwrap().push(cwd.to_string());
    let out = Command::new("git").args(["-C", cwd, "branch", "--show-current"]).output().ok();
    out.filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|b| !b.is_empty())
}

impl Branches {
    fn of(&self, cwd: &str, hidden: bool) -> Option<String> {
        let ttl = if hidden { BRANCH_TTL_HIDDEN } else { BRANCH_TTL };
        self.of_with(cwd, ttl, |cwd| crate::githead::current_branch(Path::new(cwd)).unwrap_or_else(|| git_branch(cwd)))
    }

    fn of_with(&self, cwd: &str, ttl: Duration, look_up: impl FnOnce(&str) -> Option<String> + Send + 'static) -> Option<String> {
        let mut seen = self.seen.lock().unwrap();
        let entry = seen.entry(cwd.to_string()).or_default();
        let fresh = entry.at.is_some_and(|at| at.elapsed() < ttl);
        if !fresh && !entry.running {
            entry.running = true;
            let (seen, cwd) = (Arc::clone(&self.seen), cwd.to_string());
            std::thread::spawn(move || {
                let branch = look_up(&cwd);
                seen.lock().unwrap().insert(cwd, Lookup { at: Some(Instant::now()), branch, running: false });
            });
        }
        entry.branch.clone()
    }
}

/// The watcher's copy of tmux's pane table. While the window shows it is read on every poll, as before; while it is
/// hidden, every `PANES_HIDDEN`, and at once when a record names a pane the last read was not asked about (a new or
/// resumed conversation), so a new pane is never taken for a gone one. What it holds back while hidden is only a
/// pane that ended (shown as running a few seconds longer) and terminal titles; the records themselves, with the
/// status that notifications and the inbox follow, are read on every poll.
#[derive(Default)]
pub struct Panes {
    table: PaneSnapshot,
    at: Option<Instant>,
    asked: HashSet<String>,
}

impl Panes {
    fn get(&mut self, agents: &[Agent], hidden: bool, now: Instant, read: impl FnOnce(&[Agent]) -> PaneSnapshot) -> &PaneSnapshot {
        let due = !hidden
            || self.at.is_none_or(|at| now.saturating_duration_since(at) >= PANES_HIDDEN)
            || agents.iter().any(|a| a.pane_id.as_ref().is_some_and(|id| !self.asked.contains(id)));
        if due {
            self.table = read(agents);
            // `pane_snapshot` answers an empty table when tmux could not be asked: that is not kept as fresh while
            // conversations name panes, so the next poll asks again instead of showing them all gone for 5 s.
            let failed = self.table.panes.is_empty() && agents.iter().any(|a| a.pane_id.is_some());
            self.at = (!failed).then_some(now);
            self.asked = agents.iter().filter_map(|a| a.pane_id.clone()).collect();
        }
        &self.table
    }
}

/// Orders the agent lists sent to the page. The watcher's `agents` events and the `agents_list` replies travel
/// separately, so a reply read before an event can arrive after it; the page keeps the list with the highest `seq`
/// (store.ts `receiveAgents`, #317). Reading and numbering are one step under the lock, so a higher number is
/// always a later read. `sent` is the newest list handed to the page by either path: the watcher sends again
/// whenever what it reads differs from that, so the page ends up on the current list. The pane table both paths
/// read is kept here too, so a newer read of tmux is never followed by an older one (`Panes`).
#[derive(Default)]
pub struct SnapshotClock(Mutex<Sent>);

#[derive(Default)]
struct Sent {
    seq: u64,
    agents: Option<Vec<AgentView>>,
    panes: Panes,
}

/// A list of all agents with its place in the order of reads.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stamped {
    pub seq: u64,
    pub agents: Vec<AgentView>,
}

impl SnapshotClock {
    /// Reads the list and numbers it; the page is always given it (a command's reply).
    pub fn read(&self, read: impl FnOnce(&mut Panes) -> Vec<AgentView>) -> Stamped {
        let mut sent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let agents = read(&mut sent.panes);
        sent.seq += 1;
        sent.agents = Some(agents.clone());
        Stamped { seq: sent.seq, agents }
    }

    /// The watcher's read: numbered like any other, and `Some` only when it differs from the newest list the page
    /// was given (`extra` is whatever else the read produced).
    fn read_changed<T>(&self, read: impl FnOnce(&mut Panes) -> (T, Vec<AgentView>)) -> (T, Option<Stamped>) {
        let mut sent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (extra, agents) = read(&mut sent.panes);
        sent.seq += 1;
        if sent.agents.as_ref() == Some(&agents) {
            return (extra, None);
        }
        sent.agents = Some(agents.clone());
        (extra, Some(Stamped { seq: sent.seq, agents }))
    }
}

/// All agents ordered by name, numbered for the page; the frontend decides the display order.
pub fn snapshot(clock: &SnapshotClock, branches: &Branches, pending: &PendingQuestions, held: &HeldMessages) -> Stamped {
    let tmux = Tmux::from_env();
    let hidden = crate::hidden::WINDOW.hidden();
    clock.read(|panes| {
        let agents = agent::list().0;
        // A command's reply always asks tmux, and what it read is what the watcher goes on from.
        let table = panes.get(&agents, false, Instant::now(), |agents| tmux.pane_snapshot(agents));
        collect(branches, pending, held, hidden, agents, table).1
    })
}

fn collect(branches: &Branches, pending: &PendingQuestions, held: &HeldMessages, hidden: bool, mut agents: Vec<Agent>, table: &PaneSnapshot) -> (Vec<Agent>, Vec<AgentView>) {
    let mut views = Vec::with_capacity(agents.len());
    for agent in &mut agents {
        let status = agent.effective_status(&table.panes);
        let branch = if status == Status::Exited { None } else { branches.of(&agent.cwd, hidden) };
        let title = agent.pane_id.as_ref().and_then(|id| table.titles.get(id)).map(String::as_str);
        views.push(build_view(agent, &table.panes, branch, title));
        agent.status = status;
    }
    views.sort_by(|a, b| a.name.cmp(&b.name));
    pending.apply(&mut views);
    held.apply(&mut views, agent::now_secs(), !crate::ui_chinese());
    (agents, views)
}

/// One read of the watcher: the records, the pane table (see `Panes`), the views; `Some` when the page should get
/// them (see `SnapshotClock::read_changed`).
fn poll(clock: &SnapshotClock, branches: &Branches, pending: &PendingQuestions, held: &HeldMessages, tmux: &Tmux, hidden: bool) -> (Vec<Agent>, Option<Stamped>) {
    clock.read_changed(|panes| {
        let agents = agent::list().0;
        let table = panes.get(&agents, hidden, Instant::now(), |agents| tmux.pane_snapshot(agents));
        collect(branches, pending, held, hidden, agents, table)
    })
}

pub fn window_title(waiting: usize) -> String {
    let name = crate::config::app_name();
    if waiting == 0 { name.to_string() } else { crate::trf!("{name} — {waiting} 个在等你", "{name} — {waiting} waiting") }
}

/// Window title and Dock badge for the number of agents that need the user. The frontend counts (it alone knows
/// which replies are new) and calls this through the `set_attention` command.
pub fn show_waiting(app: &AppHandle, waiting: usize) {
    let Some(window) = app.get_webview_window("main") else { return };
    if let Err(e) = window.set_title(&window_title(waiting)) {
        eprintln!("shifu-app: set title failed: {e}");
    }
    let badge = (waiting > 0).then_some(waiting as i64);
    if let Err(e) = window.set_badge_count(badge) {
        eprintln!("shifu-app: set badge failed: {e}");
    }
}

/// Reads every `POLL`, emits `agents` with the whole list (numbered, see `SnapshotClock`) only when it differs from
/// the newest list the page was given, and serves the inboxes. The period stays `POLL` while the window is hidden:
/// a conversation that starts waiting is notified about and a queued message delivered as fast as before. What
/// slows down while hidden is what the records do not carry: tmux's pane table (`Panes`) and branches. Shown again,
/// the wait ends at once and both are read fresh.
pub fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let branches = app.state::<Branches>();
        let pending = app.state::<PendingQuestions>();
        let held = app.state::<HeldMessages>();
        let clock = app.state::<SnapshotClock>();
        let mut input_error = None;
        let mut inbox = shifu::inbox::InboxPump::default();
        let mut newcomers = crate::taskgoals::NewcomerWatcher::default();
        loop {
            let tmux = Tmux::from_env();
            let hidden = crate::hidden::WINDOW.hidden();
            let (records, changed) = poll(&clock, &branches, &pending, &held, &tmux, hidden);
            if let Some(stamped) = changed {
                if let Err(e) = app.emit("agents", &stamped) {
                    eprintln!("shifu-app: emit agents failed: {e}");
                }
            }
            let result = inbox.tick(&agent::shifu_home(), &records, &tmux, |pane, send| {
                // A pane whose gate is held (a keystroke still being written) keeps its message queued for a later
                // tick; the other conversations are served meanwhile.
                app.state::<crate::pty::Ptys>().try_serialize_input(pane, send).unwrap_or(Ok(()))
            });
            // Shown from the next poll on.
            held.replace(inbox.held());
            let goals = newcomers.tick(&app.state::<crate::config::Config>(), &records);
            let error = result.and(goals).err();
            if error != input_error {
                if let Some(ref message) = error { eprintln!("shifu-app: queued input: {message}"); }
                input_error = error;
            }
            crate::hidden::WINDOW.pause(POLL, POLL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use shifu::agent::Kind;
    use std::sync::mpsc;

    fn eventually(mut check: impl FnMut() -> bool) -> bool {
        (0..400).any(|_| check() || { std::thread::sleep(Duration::from_millis(5)); false })
    }

    #[test]
    fn asking_for_a_branch_never_waits_for_git() {
        let branches = Branches::default();
        let (release, held) = mpsc::channel::<()>();
        let (started, starts) = mpsc::channel::<()>();
        let stuck = move |_: &str| { started.send(()).unwrap(); held.recv().ok(); Some("main".to_string()) };
        // git sits in /stuck (a folder-access prompt): the caller gets an answer at once, and so does every other directory.
        assert_eq!(branches.of_with("/stuck", BRANCH_TTL, stuck), None);
        starts.recv().unwrap();
        assert_eq!(branches.of_with("/stuck", BRANCH_TTL, |_| panic!("a second lookup while the first one runs")), None);
        assert_eq!(branches.of_with("/other", BRANCH_TTL, |_| Some("dev".to_string())), None);
        assert!(eventually(|| branches.of_with("/other", BRANCH_TTL, |_| Some("dev".to_string())).as_deref() == Some("dev")));
        // Once git returns, the next ask has the branch.
        release.send(()).unwrap();
        assert!(eventually(|| branches.of_with("/stuck", BRANCH_TTL, |_| Some("main".to_string())).as_deref() == Some("main")));
    }

    #[test]
    fn the_watcher_reads_branches_from_the_files_without_starting_git() {
        use crate::githead::tests::{Temp, git};
        let temp = Temp::new("watcher");
        let root = temp.0.as_path();
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&repo, &["worktree", "add", "-q", "-b", "side", root.join("wt").to_str().unwrap()]);
        let detached = root.join("detached");
        git(&repo, &["worktree", "add", "-q", "--detach", detached.to_str().unwrap()]);
        let plain = root.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        let bare = root.join("bare.git");
        git(root, &["init", "-q", "--bare", "-b", "trunk", bare.to_str().unwrap()]);

        let path = |p: &std::path::Path| p.to_str().unwrap().to_string();
        let started_here = || GIT_STARTED_IN.lock().unwrap().iter().filter(|dir| dir.starts_with(root.to_str().unwrap())).count();
        let expected = [(path(&repo), Some("main")), (path(&root.join("wt")), Some("side")), (path(&detached), None), (path(&plain), None)];
        for (dir, branch) in &expected {
            // What the sidebar showed before this change: git's own answer.
            let mut command = std::process::Command::new("git");
            for (key, _) in std::env::vars_os() {
                if key.to_string_lossy().starts_with("GIT_") { command.env_remove(&key); }
            }
            let out = command.args(["-C", dir, "branch", "--show-current"]).output().unwrap();
            let printed = String::from_utf8_lossy(&out.stdout).trim().to_string();
            assert_eq!((!printed.is_empty()).then_some(printed.as_str()), *branch, "{dir}");
        }
        for hidden in [false, true] {
            let branches = Branches::default();
            for (dir, branch) in &expected {
                branches.of(dir, hidden);
                assert!(eventually(|| branches.seen.lock().unwrap().get(dir).is_some_and(|l| l.at.is_some())), "{dir}");
                assert_eq!(branches.of(dir, hidden).as_deref(), *branch, "{dir}");
            }
        }
        assert_eq!(started_here(), 0, "the watcher started git for an ordinary repository");
        // A layout the files do not settle still gets git's answer.
        let (branches, bare) = (Branches::default(), path(&bare));
        branches.of(&bare, false);
        assert!(eventually(|| branches.of(&bare, false).as_deref() == Some("trunk")));
        assert_eq!(started_here(), 1);
    }

    #[test]
    fn a_hidden_branch_is_read_again_less_often_and_at_the_normal_pace_once_shown() {
        let branches = Branches::default();
        let lookups = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ask = |ttl| {
            let lookups = Arc::clone(&lookups);
            branches.of_with("/r", ttl, move |_| { lookups.fetch_add(1, std::sync::atomic::Ordering::SeqCst); Some("main".into()) })
        };
        ask(BRANCH_TTL);
        assert!(eventually(|| ask(BRANCH_TTL).is_some()));
        // Six seconds later: stale for a shown window, still fresh for a hidden one.
        branches.seen.lock().unwrap().get_mut("/r").unwrap().at = Some(Instant::now() - Duration::from_secs(6));
        ask(BRANCH_TTL_HIDDEN);
        assert_eq!(lookups.load(std::sync::atomic::Ordering::SeqCst), 1);
        ask(BRANCH_TTL);
        assert!(eventually(|| lookups.load(std::sync::atomic::Ordering::SeqCst) == 2));
    }

    /// Polls the pane cache once every `POLL` for a minute of made-up time; returns how many times tmux was asked.
    fn tmux_reads_in_a_minute(panes: &mut Panes, agents: &[Agent], hidden: impl Fn(u32) -> bool, start: Instant) -> usize {
        let mut reads = 0;
        for tick in 0..120u32 {
            let now = start + POLL * tick;
            panes.get(agents, hidden(tick), now, |agents| { reads += 1; table_of(agents) });
        }
        reads
    }

    fn table_of(agents: &[Agent]) -> PaneSnapshot {
        PaneSnapshot { panes: agents.iter().filter_map(|a| a.pane_id.clone()).map(|id| (id, PaneInfo { dead: false, window_id: "@1".into(), index: 0 })).collect(), ..Default::default() }
    }

    #[test]
    fn while_hidden_the_pane_table_is_read_every_five_seconds_and_at_once_for_a_new_pane() {
        let twenty: Vec<Agent> = (0..20).map(|i| agent(&format!("a{i}"), Status::Running, Some(&format!("%{i}")))).collect();
        let start = Instant::now();
        // Shown: every poll asks tmux, as before.
        assert_eq!(tmux_reads_in_a_minute(&mut Panes::default(), &twenty, |_| false, start), 120);
        // Hidden: once per five seconds.
        assert_eq!(tmux_reads_in_a_minute(&mut Panes::default(), &twenty, |_| true, start), 12);
        // Shown again after 30 s: the very next poll reads, and every one after it.
        assert_eq!(tmux_reads_in_a_minute(&mut Panes::default(), &twenty, |tick| tick < 60, start), 6 + 60);
        // No agent with a pane: tmux is not asked at all (`pane_snapshot` returns at once), hidden or not.
        let mut panes = Panes::default();
        let mut asked = 0;
        for tick in 0..120u32 {
            panes.get(&[], true, start + POLL * tick, |agents| { if agents.iter().any(|a| a.pane_id.is_some()) { asked += 1; } table_of(agents) });
        }
        assert_eq!(asked, 0);

        // A conversation that starts while hidden is read at once, so its new pane is never taken for a gone one.
        let mut panes = Panes::default();
        let t0 = start;
        assert_eq!(panes.get(&twenty, true, t0, table_of).panes.len(), 20);
        let mut more = twenty.clone();
        more.push(agent("new", Status::Starting, Some("%99")));
        let table = panes.get(&more, true, t0 + POLL, table_of);
        assert!(table.panes.contains_key("%99"));
        assert_eq!(more.last().unwrap().effective_status(&table.panes), Status::Starting);
        // tmux could not be asked (an empty table while records name panes): asked again on the next poll.
        let mut failing = Panes::default();
        let mut reads = 0;
        for tick in 0..3u32 {
            failing.get(&twenty, true, start + POLL * tick, |agents| { reads += 1; if tick == 0 { PaneSnapshot::default() } else { table_of(agents) } });
        }
        assert_eq!(reads, 2, "the failed read and the one after it; then the 5 s period");
        // A conversation whose pane ended stays in the records; it does not make every poll ask tmux again.
        let mut reads = 0;
        for tick in 2..13u32 {
            panes.get(&more, true, t0 + POLL * tick, |agents| { reads += 1; let mut t = table_of(agents); t.panes.remove("%3"); t });
        }
        assert_eq!(reads, 1, "only the five-second read");
    }

    /// Measures the processes the watcher starts in a minute, for 0, 5 and 20 conversations (in up to 8 folders,
    /// each an ordinary git repository), with the window shown and hidden: real tmux on a private socket in a private
    /// folder, real git, each behind a counting stand-in. The measuring runs in a child test process whose
    /// environment holds only the temporary homes (no `TMUX`, `TMUX_PANE`, `SHIFU_ID`, `SHIFU_SOCKET` or `GIT_*` of
    /// the caller). `SPAWN_SECONDS` per scene (60):
    /// `cargo test --locked spawns_per_minute -- --ignored --nocapture`.
    #[test]
    #[ignore = "measurement; runs for minutes"]
    fn spawns_per_minute() {
        use std::process::Command as Cmd;
        let Some(root) = std::env::var_os("SHIFU_SPAWN_MEASURE").map(std::path::PathBuf::from) else {
            let temp = crate::githead::tests::Temp::new("spawns");
            let root = temp.0.clone();
            let which = |name: &str| String::from_utf8(Cmd::new("/usr/bin/which").arg(name).output().unwrap().stdout).unwrap().trim().to_string();
            let (real_tmux, real_git) = (which("tmux"), which("git"));
            let bin = root.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let log = root.join("spawns.log");
            for (name, real) in [("tmux", &real_tmux), ("git", &real_git)] {
                let shim = bin.join(name);
                std::fs::write(&shim, format!("#!/bin/sh\necho \"{name} $1 $2 $3 $4 $5 $6\" >> '{}'\nexec '{real}' \"$@\"\n", log.display())).unwrap();
                Cmd::new("/bin/chmod").arg("+x").arg(&shim).status().unwrap();
            }
            // tmux puts its socket under TMUX_TMPDIR; kept short, a socket path has a length limit.
            let sockets = std::env::temp_dir().join(format!("sc{}", std::process::id()));
            std::fs::create_dir_all(&sockets).unwrap();
            let mut child = Cmd::new(std::env::current_exe().unwrap());
            child.args(["--exact", "agents::tests::spawns_per_minute", "--ignored", "--nocapture", "--test-threads=1"]);
            for (key, _) in std::env::vars_os() {
                let key_text = key.to_string_lossy();
                if key_text.starts_with("GIT_") || key_text.starts_with("TMUX") || key_text.starts_with("SHIFU_") { child.env_remove(&key); }
            }
            let status = child
                .env("SHIFU_SPAWN_MEASURE", &root)
                .env("SHIFU_HOME", root.join("home"))
                .env("SHIFU_SOCKET", "s")
                .env("SHIFU_TMUX", bin.join("tmux"))
                .env("TMUX_TMPDIR", &sockets)
                .env("REAL_TMUX", &real_tmux)
                .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()))
                .status().unwrap();
            let _ = Cmd::new(&real_tmux).env("TMUX_TMPDIR", &sockets).args(["-L", "s", "kill-server"]).output();
            let _ = std::fs::remove_dir_all(&sockets);
            assert!(status.success());
            return;
        };
        // The child. Its home is the measurement folder's, and nothing is written unless the records really go there.
        let seconds: u64 = std::env::var("SPAWN_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let (home, log, real_tmux) = (root.join("home"), root.join("spawns.log"), std::env::var("REAL_TMUX").unwrap());
        assert!(root.starts_with(std::env::temp_dir()) && root.file_name().unwrap().to_string_lossy().starts_with("shifu-githead-spawns-"),
            "not a measurement folder: {}", root.display());
        assert_eq!(agent::shifu_home(), home, "the records would not go to the measurement's own home");
        assert!(std::env::var_os("TMUX_TMPDIR").is_some() && std::env::var("SHIFU_SOCKET").as_deref() == Ok("s"), "no private tmux");
        std::fs::create_dir_all(home.join("agents")).unwrap();
        let tmux = |args: &[&str]| {
            let out = Cmd::new(&real_tmux).args(["-L", "s", "-f", "/dev/null"]).args(args).output().unwrap();
            assert!(out.status.success(), "tmux {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let mut panes = vec![tmux(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "s", "-x", "120", "-y", "40", "sleep 900"])];
        for _ in 1..20 { panes.push(tmux(&["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "s", "sleep 900"])); }
        let repos: Vec<String> = (0..8).map(|i| {
            let dir = root.join(format!("repos/r{i}"));
            std::fs::create_dir_all(&dir).unwrap();
            crate::githead::tests::git(&dir, &["init", "-q", "-b", &format!("branch-{i}")]);
            crate::githead::tests::git(&dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
            dir.to_str().unwrap().to_string()
        }).collect();
        let mut report = Vec::new();
        for count in [0usize, 5, 20] {
            for entry in std::fs::read_dir(home.join("agents")).unwrap() { std::fs::remove_file(entry.unwrap().path()).unwrap(); }
            for i in 0..count {
                let mut record = agent(&format!("a{i}"), Status::Running, Some(&panes[i]));
                record.cwd = repos[i % repos.len()].clone();
                agent::save(&record).unwrap();
            }
            for hidden in [false, true] {
                let _ = std::fs::remove_file(&log);
                let scene = measure_scene(hidden, Duration::from_secs(seconds));
                let lines = std::fs::read_to_string(&log).unwrap_or_default();
                let tmux_n = lines.lines().filter(|l| l.starts_with("tmux ")).count();
                let git_n = lines.lines().filter(|l| l.starts_with("git ")).count();
                let per_minute = |n: usize| n as f64 * 60.0 / seconds as f64;
                report.push(format!("{count:>2} agents, {:<7}: {:>6.1} tmux + {:>5.1} git = {:>6.1} spawns/min ({scene} polls)",
                    if hidden { "hidden" } else { "shown" }, per_minute(tmux_n), per_minute(git_n), per_minute(tmux_n + git_n)));
            }
        }
        println!("\n{}", report.join("\n"));
    }

    /// One scene of `spawns_per_minute`: the watcher's poll as `spawn_watcher` runs it (records, pane table, views,
    /// inbox), every `POLL`, for `length`; returns how many polls ran.
    fn measure_scene(hidden: bool, length: Duration) -> usize {
        let (clock, branches, pending, held) = (SnapshotClock::default(), Branches::default(), PendingQuestions::default(), HeldMessages::default());
        let mut inbox = shifu::inbox::InboxPump::default();
        let started = Instant::now();
        let mut polls = 0;
        while started.elapsed() < length {
            let tmux = Tmux::from_env();
            let (records, _) = poll(&clock, &branches, &pending, &held, &tmux, hidden);
            inbox.tick(&agent::shifu_home(), &records, &tmux, |_, send| send()).unwrap();
            polls += 1;
            std::thread::sleep(POLL);
        }
        polls
    }

    #[test]
    fn a_hidden_poll_goes_on_from_the_newest_pane_table_whichever_path_read_it() {
        let clock = SnapshotClock::default();
        let records = [agent("a", Status::Running, Some("%1"))];
        let alive = |_: &[Agent]| table_of(&records);
        let gone = |agents: &[Agent]| { let mut t = table_of(agents); t.panes.get_mut("%1").unwrap().dead = true; t };
        let t0 = Instant::now();
        let status = |table: &PaneSnapshot| records[0].effective_status(&table.panes);
        // The watcher reads while hidden, then a command's reply sees the pane dead...
        clock.read_changed(|panes| ((), vec![build_view(&records[0], &panes.get(&records, true, t0, alive).panes, None, None)]));
        let reply = clock.read(|panes| vec![build_view(&records[0], &panes.get(&records, false, t0 + POLL, gone).panes, None, None)]);
        assert!(reply.agents[0].exited);
        // ...and the watcher's next hidden poll, with no read of its own due, goes on from that, not the older table.
        let (seen, _) = clock.read_changed(|panes| (status(panes.get(&records, true, t0 + POLL * 2, |_| panic!("not due"))), Vec::new()));
        assert_eq!(seen, Status::Exited);
    }

    fn agent(name: &str, status: Status, pane: Option<&str>) -> Agent {
        Agent {
            name: name.to_string(),
            kind: Kind::Claude,
            command: "claude".to_string(),
            cwd: "/work/中文 proj".to_string(),
            created_at: 1,
            status,
            status_since: 42,
            window_id: None,
            pane_id: pane.map(str::to_string),
            session_id: None,
            last_message: Some("done".to_string()),
            waiting_for: Some("要合并吗？".to_string()),
            approval: None,
            model: None,
            effort: None,
            label: None,
            turn_done: false, prompted: None, asleep: false, rev: 0,
        }
    }

    fn panes(list: &[(&str, bool)]) -> HashMap<String, PaneInfo> {
        list.iter().map(|(id, dead)| (id.to_string(), PaneInfo { dead: *dead, window_id: "@1".to_string(), index: 0 })).collect()
    }

    #[test]
    fn custom_minimax_session_keeps_other_kind_with_its_own_icon() {
        let mut record = agent("session", Status::Starting, None);
        record.kind = Kind::Other;
        record.command = "minimax-code".into();
        let view = build_view(&record, &HashMap::new(), None, None);
        assert_eq!(view.kind, "other");
        assert_eq!(view.icon_kind, Some("minimax-code"));
        record.command = "another-cli".into();
        assert_eq!(build_view(&record, &HashMap::new(), None, None).icon_kind, None);
    }

    #[test]
    fn live_agent_shows_the_status_from_its_file() {
        let v = build_view(&agent("a", Status::NeedsApproval, Some("%1")), &panes(&[("%1", false)]), Some("main".into()), None);
        assert_eq!(v.status, Status::NeedsApproval);
        assert!(!v.exited);
        assert_eq!(v.dir_name, "中文 proj");
        assert_eq!(v.branch.as_deref(), Some("main"));
        assert_eq!(v.status_since, 42);
        assert_eq!(v.last_message.as_deref(), Some("done"));
        assert_eq!(v.waiting_for.as_deref(), Some("要合并吗？"));
    }

    #[test]
    fn a_queue_shows_on_its_conversation_once_it_has_waited_a_minute() {
        use shifu::inbox::{QueueWait, Queued};
        let held = HeldMessages::default();
        held.replace(&HashMap::from([("a".to_string(), Queued { count: 2, oldest: 1000, reason: QueueWait::Composer })]));
        let table = panes(&[("%1", false)]);
        let mut views = vec![
            build_view(&agent("a", Status::Idle, Some("%1")), &table, None, None),
            build_view(&agent("b", Status::Idle, Some("%1")), &table, None, None),
        ];
        assert_eq!(views[0].held, None);
        assert!(serde_json::to_value(&views[0]).unwrap().get("held").is_none());
        held.apply(&mut views, 1060, false);
        assert_eq!(views[0].held, None, "exactly a minute is not over a minute");
        // The minute passes with no file changing: the view differs, so the watcher sends it.
        let before = views.clone();
        held.apply(&mut views, 1061, false);
        assert_ne!(views, before);
        assert_eq!(views[0].held, Some(HeldView { count: 2, since: 1000, reason: "输入框里有草稿，或 Shifu 无法识别输入框".into() }));
        assert_eq!(views[1].held, None);
        // Later polls leave it as it is: no age ticks inside the view.
        let shown = views.clone();
        held.apply(&mut views, 1500, false);
        assert_eq!(views, shown);
        assert_eq!(serde_json::to_value(&views[0]).unwrap()["held"],
            serde_json::json!({"count": 2, "since": 1000, "reason": "输入框里有草稿，或 Shifu 无法识别输入框"}));
        held.apply(&mut views, 1500, true);
        assert_eq!(views[0].held.as_ref().unwrap().reason, "the input box has a draft or could not be recognized");
        // Delivered or cancelled: the pump no longer lists it.
        held.replace(&HashMap::new());
        held.apply(&mut views, 1500, false);
        assert_eq!(views[0].held, None);
    }

    #[test]
    fn pending_questions_keep_the_real_status_and_follow_only_the_current_codex_session() {
        let mut record = agent("a", Status::Running, Some("%1"));
        record.kind = Kind::Codex;
        record.session_id = Some("session-a".into());
        let pending = PendingQuestions::default();
        pending.replace(std::slice::from_ref(&record), HashMap::from([
            ("session-a".into(), vec![
                crate::search::PendingQuestion { id: "call-a:0".into(), title: "选择哪一项？".into() },
                crate::search::PendingQuestion { id: "call-a:1".into(), title: "选择哪一项？".into() },
            ]),
            ("unrelated".into(), vec![crate::search::PendingQuestion { id: "call-b:0".into(), title: "别的会话的问题".into() }]),
        ]));
        let view = build_view(&record, &panes(&[("%1", false)]), None, None);
        let mut views = vec![view.clone()];
        pending.apply(&mut views);
        assert_eq!(views[0].status, Status::Running);
        assert_eq!(views[0].pending_questions, vec!["选择哪一项？", "选择哪一项？"]);
        assert_eq!(views[0].pending_question_ids, vec!["call-a:0", "call-a:1"]);
        let json = serde_json::to_value(&views[0]).unwrap();
        assert_eq!(json["pending_question_ids"], serde_json::json!(["call-a:0", "call-a:1"]));

        let mut changed = view.clone();
        changed.session_id = Some("session-b".into());
        let mut other_name = view.clone();
        other_name.name = "other-agent".into();
        let mut exited = view.clone();
        exited.exited = true;
        let mut other_kind = view.clone();
        other_kind.kind = "claude".into();
        let mut views = vec![changed, other_name, exited, other_kind];
        pending.apply(&mut views);
        assert!(views.iter().all(|view| view.pending_questions.is_empty() && view.pending_question_ids.is_empty()));

        pending.replace(std::slice::from_ref(&record), HashMap::new());
        let mut answered = vec![view];
        answered[0].pending_questions.push("旧问题".into());
        answered[0].pending_question_ids.push("old-call:0".into());
        pending.apply(&mut answered);
        assert!(answered[0].pending_questions.is_empty());
        assert!(answered[0].pending_question_ids.is_empty());
    }

    #[test]
    fn pending_question_snapshot_drops_departed_agents_and_omits_empty_json_fields() {
        let mut record = agent("a", Status::Running, Some("%1"));
        record.kind = Kind::Codex;
        record.session_id = Some("session-a".into());
        let pending = PendingQuestions::default();
        pending.replace(std::slice::from_ref(&record), HashMap::from([("session-a".into(), vec![crate::search::PendingQuestion { id: "call-a:0".into(), title: "继续？".into() }])]));
        pending.replace(&[], HashMap::new());
        let mut views = vec![build_view(&record, &panes(&[("%1", false)]), None, None)];
        pending.apply(&mut views);
        assert!(views[0].pending_questions.is_empty());
        let json = serde_json::to_value(&views[0]).unwrap();
        assert!(json.get("pending_questions").is_none());
        assert!(json.get("pending_question_ids").is_none());
    }

    #[test]
    fn dead_pane_means_exited_whatever_the_file_says() {
        let v = build_view(&agent("a", Status::Running, Some("%1")), &panes(&[("%1", true)]), None, None);
        assert_eq!(v.status, Status::Exited);
        assert!(v.exited);
    }

    #[test]
    fn missing_pane_means_exited() {
        let v = build_view(&agent("a", Status::Idle, Some("%9")), &panes(&[("%1", false)]), None, None);
        assert!(v.exited);
    }

    #[test]
    fn live_pane_keeps_a_stale_session_end_from_showing_the_resume_banner() {
        let v = build_view(&agent("a", Status::Exited, Some("%1")), &panes(&[("%1", false)]), None, None);
        assert_eq!(v.status, Status::Running);
        assert!(!v.exited);
    }

    #[test]
    fn a_start_with_no_pane_and_no_launch_running_shows_as_exited() {
        // Since #195 such a record is abandoned (its launch died before its session existed), so the view offers
        // Resume. A start whose launch is still running stays Starting; the CLI's session_records tests hold a
        // real launch lock in a temporary home, which this crate's tests cannot do without touching ~/.shifu.
        let v = build_view(&agent("never-launched", Status::Starting, None), &panes(&[]), None, None);
        assert!(v.exited);
        assert_eq!(v.status, Status::Exited);
        let started = build_view(&agent("a", Status::Starting, Some("%1")), &panes(&[("%1", false)]), None, None);
        assert!(!started.exited);
    }

    #[test]
    fn json_uses_snake_case_status_names() {
        let v = build_view(&agent("a", Status::NeedsReply, Some("%1")), &panes(&[("%1", false)]), None, None);
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["status"], "needs_reply");
        assert_eq!(json["kind"], "claude");
    }

    #[test]
    fn window_title_counts_waiting_agents() {
        assert_eq!(window_title(0), "Shifu");
        assert_eq!(window_title(1), "Shifu — 1 个在等你");
        assert_eq!(window_title(3), "Shifu — 3 个在等你");
    }

    #[test]
    fn view_carries_the_cleaned_title() {
        let v = build_view(&agent("a", Status::NeedsReply, Some("%1")), &panes(&[("%1", false)]), None, Some("✳ 修仙模拟器"));
        assert_eq!(v.title.as_deref(), Some("修仙模拟器"));
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["title"], "修仙模拟器");
        let v = build_view(&agent("a", Status::NeedsReply, Some("%1")), &panes(&[("%1", false)]), None, Some("中文 proj"));
        assert_eq!(v.title, None);
    }

    fn listed(names: &[&str]) -> Vec<AgentView> {
        names.iter().map(|n| build_view(&agent(n, Status::Running, Some("%1")), &panes(&[("%1", false)]), None, None)).collect()
    }

    #[test]
    fn a_later_read_of_the_agent_list_always_has_the_higher_number() {
        let clock = Arc::new(SnapshotClock::default());
        let world = Arc::new(Mutex::new(vec!["a"]));
        let (reading, started) = mpsc::channel::<()>();
        let (release, held) = mpsc::channel::<()>();
        // The watcher is in the middle of its read (tmux is slow) and has already seen the old list...
        let watcher = {
            let (clock, world) = (Arc::clone(&clock), Arc::clone(&world));
            std::thread::spawn(move || clock.read_changed(|_| {
                let seen = listed(&world.lock().unwrap());
                reading.send(()).unwrap();
                held.recv().unwrap();
                ((), seen)
            }).1)
        };
        started.recv().unwrap();
        // ...when a conversation starts and the page asks for the list: that read waits its turn.
        world.lock().unwrap().push("b");
        let reply = {
            let (clock, world) = (Arc::clone(&clock), Arc::clone(&world));
            std::thread::spawn(move || clock.read(|_| listed(&world.lock().unwrap())))
        };
        std::thread::sleep(Duration::from_millis(30));
        assert!(!reply.is_finished());
        release.send(()).unwrap();
        let event = watcher.join().unwrap().expect("the first list is sent");
        let reply = reply.join().unwrap();
        assert_eq!(event.agents.len(), 1);
        assert_eq!(reply.agents.len(), 2);
        assert!(reply.seq > event.seq, "the list with the new conversation must win in the page");
    }

    #[test]
    fn the_numbered_list_carries_held_messages_and_a_message_becoming_held_is_sent() {
        use shifu::inbox::{QueueWait, Queued};
        let clock = SnapshotClock::default();
        let held = HeldMessages::default();
        held.replace(&HashMap::from([("a".to_string(), Queued { count: 1, oldest: 1000, reason: QueueWait::Composer })]));
        let read = |now: u64| clock.read_changed(|_| {
            let mut views = listed(&["a"]);
            held.apply(&mut views, now, true);
            ((), views)
        }).1;
        assert!(read(1010).expect("the first list is sent").agents[0].held.is_none());
        // Over a minute in the queue: the list differs, so it is sent, with the held message in what the page gets.
        let event = read(1100).expect("the held message makes a new list");
        assert_eq!(serde_json::to_value(&event).unwrap()["agents"][0]["held"]["count"], 1);
        assert!(read(1200).is_none());
    }

    #[test]
    fn the_watcher_sends_again_whenever_the_page_holds_another_list() {
        let clock = SnapshotClock::default();
        let read = |names: &[&str]| clock.read_changed(|_| ((), listed(names))).1;
        assert!(read(&["a"]).is_some());
        assert!(read(&["a"]).is_none(), "unchanged: nothing to send");
        // A command's reply gave the page a list with a new conversation, which is gone again at the next read.
        let reply = clock.read(|_| listed(&["a", "b"]));
        let event = read(&["a"]).expect("differs from the list the page was given last");
        assert!(event.seq > reply.seq);
        assert_eq!(serde_json::to_value(&event).unwrap()["seq"], event.seq);
    }
}
