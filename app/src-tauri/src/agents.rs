//! What the sidebar shows: every agent record, corrected against the live tmux panes, plus a watcher
//! that pushes the whole list to the frontend whenever it changes.

use serde::Serialize;
use shifu::agent::{self, Agent, PaneInfo};
use shifu::topic::{clean_title, hostname};
use shifu::status::Status;
use shifu::tmux::Tmux;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const POLL: Duration = Duration::from_millis(500);
const BRANCH_TTL: Duration = Duration::from_secs(5);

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

/// Git branch per directory, refreshed at most once per `BRANCH_TTL`.
///
/// Asking never waits for git: the answer is what the last lookup found (nothing before the first one returns),
/// and a stale directory is looked up on its own thread, one lookup per directory at a time. `git` can sit for as
/// long as a macOS folder-access prompt stays open; when the lookup ran under the lock, on the caller's thread,
/// that froze the whole window.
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

fn git_branch(cwd: &str) -> Option<String> {
    let out = Command::new("git").args(["-C", cwd, "branch", "--show-current"]).output().ok();
    out.filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|b| !b.is_empty())
}

impl Branches {
    fn of(&self, cwd: &str) -> Option<String> {
        self.of_with(cwd, git_branch)
    }

    fn of_with(&self, cwd: &str, look_up: impl FnOnce(&str) -> Option<String> + Send + 'static) -> Option<String> {
        let mut seen = self.seen.lock().unwrap();
        let entry = seen.entry(cwd.to_string()).or_default();
        let fresh = entry.at.is_some_and(|at| at.elapsed() < BRANCH_TTL);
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

/// Orders the agent lists sent to the page. The watcher's `agents` events and the `agents_list` replies travel
/// separately, so a reply read before an event can arrive after it; the page keeps the list with the highest `seq`
/// (store.ts `receiveAgents`, #317). Reading and numbering are one step under the lock, so a higher number is
/// always a later read. `sent` is the newest list handed to the page by either path: the watcher sends again
/// whenever what it reads differs from that, so the page ends up on the current list.
#[derive(Default)]
pub struct SnapshotClock(Mutex<Sent>);

#[derive(Default)]
struct Sent {
    seq: u64,
    agents: Option<Vec<AgentView>>,
}

/// A list of all agents with its place in the order of reads.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stamped {
    pub seq: u64,
    pub agents: Vec<AgentView>,
}

impl SnapshotClock {
    /// Reads the list and numbers it; the page is always given it (a command's reply).
    pub fn read(&self, read: impl FnOnce() -> Vec<AgentView>) -> Stamped {
        let mut sent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let agents = read();
        sent.seq += 1;
        sent.agents = Some(agents.clone());
        Stamped { seq: sent.seq, agents }
    }

    /// The watcher's read: numbered like any other, and `Some` only when it differs from the newest list the page
    /// was given (`extra` is whatever else the read produced).
    fn read_changed<T>(&self, read: impl FnOnce() -> (T, Vec<AgentView>)) -> (T, Option<Stamped>) {
        let mut sent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (extra, agents) = read();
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
    clock.read(|| collect(branches, pending, held, &Tmux::from_env()).1)
}

fn collect(branches: &Branches, pending: &PendingQuestions, held: &HeldMessages, tmux: &Tmux) -> (Vec<Agent>, Vec<AgentView>) {
    let (mut agents, _) = agent::list();
    let table = tmux.pane_snapshot(&agents);
    let mut views = Vec::with_capacity(agents.len());
    for agent in &mut agents {
        let status = agent.effective_status(&table.panes);
        let branch = if status == Status::Exited { None } else { branches.of(&agent.cwd) };
        let title = agent.pane_id.as_ref().and_then(|id| table.titles.get(id)).map(String::as_str);
        views.push(build_view(agent, &table.panes, branch, title));
        agent.status = status;
    }
    views.sort_by(|a, b| a.name.cmp(&b.name));
    pending.apply(&mut views);
    held.apply(&mut views, agent::now_secs(), !crate::ui_chinese());
    (agents, views)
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
/// the newest list the page was given.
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
            let (records, changed) = clock.read_changed(|| collect(&branches, &pending, &held, &tmux));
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
            std::thread::sleep(POLL);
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
        assert_eq!(branches.of_with("/stuck", stuck), None);
        starts.recv().unwrap();
        assert_eq!(branches.of_with("/stuck", |_| panic!("a second lookup while the first one runs")), None);
        assert_eq!(branches.of_with("/other", |_| Some("dev".to_string())), None);
        assert!(eventually(|| branches.of_with("/other", |_| Some("dev".to_string())).as_deref() == Some("dev")));
        // Once git returns, the next ask has the branch.
        release.send(()).unwrap();
        assert!(eventually(|| branches.of_with("/stuck", |_| Some("main".to_string())).as_deref() == Some("main")));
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
            std::thread::spawn(move || clock.read_changed(|| {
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
            std::thread::spawn(move || clock.read(|| listed(&world.lock().unwrap())))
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
        let read = |now: u64| clock.read_changed(|| {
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
        let read = |names: &[&str]| clock.read_changed(|| ((), listed(names))).1;
        assert!(read(&["a"]).is_some());
        assert!(read(&["a"]).is_none(), "unchanged: nothing to send");
        // A command's reply gave the page a list with a new conversation, which is gone again at the next read.
        let reply = clock.read(|| listed(&["a", "b"]));
        let event = read(&["a"]).expect("differs from the list the page was given last");
        assert!(event.seq > reply.seq);
        assert_eq!(serde_json::to_value(&event).unwrap()["seq"], event.seq);
    }
}
