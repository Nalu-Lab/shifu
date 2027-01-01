//! What the sidebar shows: every agent record, corrected against the live tmux panes, plus a watcher
//! that pushes the whole list to the frontend whenever it changes.

use serde::Serialize;
use shifu::agent::{self, Agent, PaneInfo, Res};
use shifu::app_session::FileStamp;
use shifu::topic::{clean_title, hostname};
use shifu::status::Status;
use shifu::tmux::{PaneSnapshot, Tmux};
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const POLL: Duration = Duration::from_millis(500);
const BRANCH_TTL: Duration = Duration::from_secs(5);
/// How long the watcher goes on with the pane table it has when nothing says the panes changed (`PaneWatch`).
const PANES_EVERY: Duration = Duration::from_secs(2);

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
    /// What it waits on the person for, as `shifu status --json` says it (`Agent::wait_shown`). A Codex question tool
    /// read from the transcript (`pending_questions`) counts as `question_tool` when the hooks recorded no wait; its
    /// ids are `pending_question_ids`.
    pub wait_kind: shifu::status::WaitKind,
    /// The id of the wait the hooks recorded (`Agent::wait`); absent when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_id: Option<String>,
    /// "Not now": that wait is put aside until then (Unix seconds; `shifu::snooze`), and is left out of Waiting for you,
    /// the Dock badge and ⌘J while it is ahead (the page compares it with its clock). Once passed it stays for a while
    /// (`snooze::KEEP_SECS`): the wait came back then, and its idle time for sleep counts from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<u64>,
    /// "Done, let it rest": the person ended the wait of its finished turn (`shifu::rest`): it is left out of Waiting
    /// for you, the Dock badge and ⌘J. `status`, `turn_done` and the wait stay as recorded: sleep and closing go by them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rested: bool,
    /// Claude's session id as the hooks recorded it; Jev's log names turns by it. `None` before the first hook.
    pub session_id: Option<String>,
    /// The pane shown when a reply was composed. A resume may reuse the session on a different pane.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    /// Its last report was a finished turn (`Agent::turn_done`); only such a conversation is offered for closing.
    pub turn_done: bool,
    /// `last_message` is from an earlier turn than the last (`Agent::silent`): a row or a notification does not show it as
    /// that turn's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
    /// Its own last Stop said background tasks or scheduled wakeups are still coming (`Agent::pending_work`, #529):
    /// not offered for sleep or closing, which would end them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending_work: bool,
    /// The record's revision (`Agent::rev`): a close goes ahead only while it is still this one. Current on a
    /// conversation the page may close; elsewhere it can lag until the next list is sent (`same_for_page`).
    pub rev: u64,
    pub exited: bool,
    /// Ended because Shifu put it to sleep to free memory (#361); opening it or a message wakes it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asleep: bool,
    /// A relaunch reopens its saved conversation by id (`app_session::restartable`): Restart is offered for it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restartable: bool,
    pub progress: Option<shifu::supervision::Progress>,
    pub progress_error: Option<String>,
    /// Messages from other conversations queued for it for over a minute (`HeldMessages`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<HeldView>,
    /// The question it asked the person with `shifu ask --you` and has no answer to yet, as `shifu status` shows it:
    /// also while it works on something else or waits for an approval (#563). A plain one-tap answer would not answer
    /// it, so the page offers none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<shifu::ask_you::Pending>,
    /// The question it ended an earlier reply with and the person has not settled, though something else has begun a turn
    /// since (`shifu::earlier`), also while the conversation waits on something else: the page says that first. Only its
    /// rows say it: no list, count or notification goes by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked_earlier: Option<shifu::earlier::Question>,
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
    let (wait_kind, wait_id) = agent.wait_shown(status);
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
        pane_id: agent.pane_id.clone().filter(|_| wait_id.as_deref().is_some_and(|id| shifu::inbox::active_reply(agent, id))),
        wait_kind,
        wait_id,
        snoozed_until: None,
        rested: false,
        session_id: agent.session_id.clone(),
        turn_done: agent.turn_done,
        silent: agent.silent,
        pending_work: agent.pending_work,
        rev: agent.rev,
        exited: status == Status::Exited,
        asleep: agent.asleep && status == Status::Exited,
        restartable: shifu::app_session::restartable(agent),
        held: None,
        ask: None,
        asked_earlier: agent.earlier.shown().cloned(),
    }
}

/// Fills `snoozed_until` on the views of `agents` (whose `status` is already the effective one) and removes the snoozes
/// that are stale: their wait ended or was replaced, or their time came (`shifu::snooze::prune`).
/// `complete` says every record could be read: only then is a snooze whose wait no record is in stale, as a record that
/// could not be read this time may still be in it.
fn apply_snoozes(views: &mut [AgentView], agents: &[Agent], complete: bool, home: &Path, now: u64) {
    let snoozes = shifu::snooze::Snoozes::load(home);
    if snoozes.is_empty() { return; }
    for view in views.iter_mut() {
        let Some(agent) = agents.iter().find(|a| a.name == view.name) else { continue };
        view.snoozed_until = snoozes.time_of(agent, agent.status);
    }
    if complete && !agents.is_empty() {
        shifu::snooze::prune(home, &snoozes, agents, now);
    } else {
        shifu::snooze::prune_expired(home, &snoozes, now);
    }
}

/// Fills `rested` on the views of `agents` (after `attach_asks`: one with an open question to the person does not
/// rest) and removes the files of waits that are over. A snooze still ahead on a rested wait counts for nothing, so it
/// does not keep the conversation from sleep. `complete` as for `apply_snoozes`.
fn apply_rests(views: &mut [AgentView], agents: &[Agent], complete: bool, home: &Path, now: u64) {
    for view in views.iter_mut().filter(|v| v.wait_kind == shifu::status::WaitKind::TurnDone && v.ask.is_none()) {
        let Some(agent) = agents.iter().find(|a| a.name == view.name) else { continue };
        view.rested = shifu::rest::marked(home, agent, agent.status);
        if view.rested { view.snoozed_until = view.snoozed_until.filter(|&until| until <= now); }
    }
    if complete && !agents.is_empty() { shifu::rest::prune(home, agents); }
}

/// Whether wait `wait_id` of `record` was let rest: a reply typed for it before is not sent, and says so.
fn let_rest(home: &Path, record: &Agent, wait_id: &str) -> bool {
    record.wait_shown(record.status).1.as_deref() == Some(wait_id) && shifu::rest::Rests::of(home).has(record, record.status)
}

/// Fills `ask` on the views of conversations that have a question for the person, whatever they do meanwhile; `open`
/// reads the asks folder, and only when some conversation has not ended (asleep is not ended).
fn attach_asks(views: &mut [AgentView], agents: &[Agent], open: impl FnOnce() -> shifu::ask_you::OpenAsks) {
    let mut open = Some(open);
    let mut asks = None;
    for view in views.iter_mut().filter(|v| v.status != Status::Exited || v.asleep) {
        let Some(agent) = agents.iter().find(|a| a.name == view.name) else { continue };
        let asks = asks.get_or_insert_with(|| (open.take().expect("read once"))());
        view.ask = asks.of(agent, view.status);
    }
}

/// A desktop reply is a short, literal line. Never turn it into a file pointer or a terminal key sequence.
pub fn queue_reply(home: &Path, record: &Agent, session_id: &str, pane_id: &str, wait_id: &str,
                   request_id: &str, text: &str) -> Result<shifu::inbox::Phase, String> {
    if request_id.is_empty() || text.chars().count() > 200
        || text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err("invalid_reply".into());
    }
    if let_rest(home, record, wait_id) { return Err("stale_wait".into()); }
    // A Codex question tool may only be visible in the transcript. Do not rely on the sidebar's cached copy.
    // A retry for an earlier wait can only get its existing receipt, even if a new question is pending.
    let codex_log = if record.kind == agent::Kind::Codex && record.session_id.as_deref() == Some(session_id)
        && record.wait_shown(record.status).1.as_deref() == Some(wait_id) {
        crate::search::SearchCache::reply_log(session_id)
    } else { None };
    let id = format!("reply-{request_id}");
    let target = shifu::inbox::ReplyTarget { session_id, pane: pane_id, wait_id, codex_log };
    shifu::inbox::enqueue_reply(home, record, &id, text, target).map(|input| input.phase)
}

/// What a button answer to a `shifu ask --you` question came to: its phase, and the inbox message that carries it
/// (`ask_answer_status` follows it).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AskAnswer {
    pub phase: shifu::inbox::Phase,
    pub input: String,
}

/// Answers question `ask_id` from a button or the free-text field (decision queue step 4), through `shifu reply`'s
/// path, bound to the row as it was when the press began (`shifu::ask_you::answer_shown`). One literal line, as a typed
/// reply.
pub fn answer_ask(home: &Path, record: &Agent, ask_id: &str, session_id: &str, pane_id: &str, wait_id: &str,
                  text: &str) -> Result<AskAnswer, String> {
    if !ask_id.starts_with(shifu::ask_you::PREFIX) || text.trim().is_empty() || text.chars().count() > 200
        || text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err("invalid_reply".into());
    }
    // As for a typed reply: a Codex question tool may only be visible in the transcript.
    let codex_log = if record.kind == agent::Kind::Codex && record.session_id.as_deref() == Some(session_id)
        && record.wait_shown(record.status).1.as_deref() == Some(wait_id) {
        crate::search::SearchCache::reply_log(session_id)
    } else { None };
    let shown = shifu::ask_you::ShownWait { session_id, pane: pane_id, wait_id };
    shifu::ask_you::answer_shown(home, ask_id, text.trim(), record, shown, codex_log)
        .map(|input| AskAnswer { phase: input.phase, input: input.id })
}

/// Where a button answer's message stands; only an answer's own message (`answer-<ask id>-...`) is read.
pub fn ask_answer_status(home: &Path, name: &str, input: &str) -> Result<shifu::inbox::Phase, String> {
    if !input.strip_prefix("answer-").is_some_and(|rest| rest.starts_with(shifu::ask_you::PREFIX)) {
        return Err("invalid_reply".into());
    }
    shifu::inbox::reply_status(home, name, input)
}

#[derive(Default)]
struct Lookup {
    at: Option<Instant>,
    branch: Option<String>,
    running: bool,
}

/// Git branch per directory, refreshed at most once per `BRANCH_TTL`.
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
    /// Held while `poll` reads and publishes, so that what an earlier read found never replaces what a later one did.
    polling: Mutex<()>,
}

impl PendingQuestions {
    pub fn watches(a: &Agent) -> bool {
        a.kind == agent::Kind::Codex && a.status != Status::Exited
    }

    /// Read the live Codex questions even when an agent's record is unchanged. A tool or its
    /// answer can appear in the transcript without a hook writing that record.
    pub fn poll(&self, records: &mut agent::Records, cache: &crate::search::SearchCache) -> Vec<Agent> {
        let _polling = self.polling.lock().unwrap_or_else(|e| e.into_inner());
        let agents = records.list().0;
        cache.keep_only(&crate::search_sessions(&agents));
        let live: Vec<_> = agents.iter().filter(|a| Self::watches(a)).filter_map(|a| {
            Some(crate::search::Session { agent: &a.name, kind: "codex", session_id: a.session_id.as_deref()? })
        }).collect();
        self.replace(&agents, cache.pending_questions(&live));
        agents
    }

    pub fn replace(&self, agents: &[Agent], pending: HashMap<String, Vec<crate::search::PendingQuestion>>) {
        let next = agents.iter().filter_map(|agent| {
            if !Self::watches(agent) { return None; }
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
            if view.wait_id.is_none() { view.wait_kind = shifu::status::WaitKind::None; }
            if view.kind != "codex" || view.exited { continue; }
            if let Some((session, questions)) = pending.get(&view.name)
                && view.session_id.as_ref() == Some(session)
            {
                for question in questions {
                    view.pending_questions.push(question.title.clone());
                    view.pending_question_ids.push(question.id.clone());
                }
                if !view.pending_questions.is_empty() && view.wait_id.is_none() {
                    view.wait_kind = shifu::status::WaitKind::QuestionTool;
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
    fn of(&self, cwd: &str) -> Option<String> {
        self.of_with(cwd, |cwd| crate::githead::current_branch(Path::new(cwd)).unwrap_or_else(|| git_branch(cwd)))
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
/// whenever what it reads differs from that for the page (`same_for_page`), so the page ends up on the current list.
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
    /// was given (`same_for_page`; `extra` is whatever else the read produced).
    fn read_changed<T>(&self, read: impl FnOnce() -> (T, Vec<AgentView>)) -> (T, Option<Stamped>) {
        let mut sent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (extra, agents) = read();
        sent.seq += 1;
        if sent.agents.as_deref().is_some_and(|before| same_for_page(before, &agents)) {
            return (extra, None);
        }
        sent.agents = Some(agents.clone());
        (extra, Some(Stamped { seq: sent.seq, agents }))
    }
}

/// Whether `next` shows the page nothing new after `sent`: the same views, field for field, but for a revision
/// (`rev`) that moved on its own. The page reads `rev` only to close, or put to sleep, a conversation that waits on a
/// reply to a finished turn (memory.ts `finished`): for such a view a new revision is sent as it comes, and any other
/// view carries its revision as it then is in the next list that is sent (#516).
fn same_for_page(sent: &[AgentView], next: &[AgentView]) -> bool {
    let closed_by_rev = |view: &AgentView| view.status == Status::NeedsReply && view.turn_done && !view.exited;
    sent.len() == next.len()
        && sent.iter().zip(next).all(|(was, now)| {
            if was.rev == now.rev || closed_by_rev(was) || closed_by_rev(now) {
                was == now
            } else {
                *was == AgentView { rev: was.rev, ..now.clone() }
            }
        })
}

/// All agents ordered by name, numbered for the page; the frontend decides the display order.
pub fn snapshot(clock: &SnapshotClock, branches: &Branches, pending: &PendingQuestions, held: &HeldMessages) -> Stamped {
    clock.read(|| {
        let listed = agent::list();
        let table = Tmux::from_env().pane_snapshot(&listed.0);
        collect(branches, pending, held, listed, &table).1
    })
}

/// What the watcher keeps from one poll to the next, so that a poll in which nothing changed parses no record and
/// starts no tmux (#531): the records as last parsed (`agent::Records`) and the pane table (`PaneWatch`).
#[derive(Default)]
struct Watch {
    records: agent::Records,
    panes: PaneWatch,
}

impl Watch {
    /// The records, with the status shown, and their views: what `snapshot` reads, as of now.
    fn read(&mut self, branches: &Branches, pending: &PendingQuestions, held: &HeldMessages, tmux: &Tmux) -> (Vec<Agent>, Vec<AgentView>) {
        let listed = self.records.list();
        let table = self.panes.table(tmux, &listed.0);
        collect(branches, pending, held, listed, table)
    }
}

/// The pane table the watcher shows (#531). tmux is asked again when something may have changed it: the record list
/// differs from the one it was read for (a launch, a resume, a close, any hook), and on every poll for `PANES_EVERY`
/// after that, since what a save announces can follow in tmux a moment later (a relaunch saves its record, then
/// respawns the pane); the server's socket is another; the process in a live conversation pane has ended (its pane
/// died with it; looking starts no process); or the last query failed. Otherwise every `PANES_EVERY`, for what none of
/// these shows: a terminal title, or a pane closed while its process lives on.
#[derive(Default)]
struct PaneWatch {
    table: PaneSnapshot,
    /// `None` until a query worked.
    read: Option<PanesRead>,
}

/// What the pane table was read for.
struct PanesRead {
    at: Instant,
    records: Vec<Agent>,
    socket: Option<FileStamp>,
    /// When the record list last differed from the one before.
    changed: Instant,
}

impl PaneWatch {
    fn table(&mut self, tmux: &Tmux, agents: &[Agent]) -> &PaneSnapshot {
        self.table_with(agents, tmux.socket_stamp(), || tmux.known_pane_snapshot(agents))
    }

    fn table_with(&mut self, agents: &[Agent], socket: Option<FileStamp>, ask: impl FnOnce() -> Res<PaneSnapshot>) -> &PaneSnapshot {
        let current = self.read.as_ref().is_some_and(|read| {
            read.at.elapsed() < PANES_EVERY && read.changed.elapsed() >= PANES_EVERY
                && read.records.as_slice() == agents && read.socket == socket
        }) && !self.a_pane_ended(agents);
        if !current {
            let changed = match &self.read {
                Some(read) if read.records.as_slice() == agents => read.changed,
                _ => Instant::now(),
            };
            match ask() {
                Ok(table) => {
                    self.table = table;
                    self.read = Some(PanesRead { at: Instant::now(), records: agents.to_vec(), socket, changed });
                }
                // Shown as no panes, as before, and asked again on the next poll.
                Err(_) => {
                    self.table = PaneSnapshot::default();
                    self.read = None;
                }
            }
        }
        &self.table
    }

    /// As if the record list had last changed `PANES_EVERY` ago.
    #[cfg(test)]
    fn settle(&mut self) {
        if let Some(read) = &mut self.read {
            read.changed -= PANES_EVERY;
        }
    }

    /// As if the table had been read `PANES_EVERY` ago.
    #[cfg(test)]
    fn age(&mut self) {
        if let Some(read) = &mut self.read {
            read.at -= PANES_EVERY;
        }
    }

    /// Whether the process of a conversation's pane that the table has alive is gone.
    fn a_pane_ended(&self, agents: &[Agent]) -> bool {
        agents.iter().filter_map(|agent| agent.pane_id.as_ref())
            .filter(|pane| self.table.panes.get(*pane).is_some_and(|info| !info.dead))
            .filter_map(|pane| self.table.pids.get(pane))
            .any(|&pid| process_ended(pid))
    }
}

/// No process `pid` runs any more (tmux reaps a pane's process as it ends). Sends no signal.
fn process_ended(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists; a pid of 0 or below would name a group.
    pid > 0 && unsafe { libc::kill(pid, 0) } != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

fn collect(branches: &Branches, pending: &PendingQuestions, held: &HeldMessages, (mut agents, problems): (Vec<Agent>, Vec<String>),
           table: &PaneSnapshot) -> (Vec<Agent>, Vec<AgentView>) {
    let mut views = Vec::with_capacity(agents.len());
    for agent in &mut agents {
        let status = agent.effective_status(&table.panes);
        let branch = if status == Status::Exited { None } else { branches.of(&agent.cwd) };
        let title = agent.pane_id.as_ref().and_then(|id| table.titles.get(id)).map(String::as_str);
        views.push(build_view(agent, &table.panes, branch, title));
        agent.status = status;
    }
    views.sort_by(|a, b| a.name.cmp(&b.name));
    apply_snoozes(&mut views, &agents, problems.is_empty(), &agent::shifu_home(), agent::now_secs());
    attach_asks(&mut views, &agents, || shifu::ask_you::OpenAsks::load(&agent::shifu_home()));
    apply_rests(&mut views, &agents, problems.is_empty(), &agent::shifu_home(), agent::now_secs());
    pending.apply(&mut views);
    held.apply(&mut views, agent::now_secs(), !crate::ui_chinese());
    (agents, views)
}

/// Which tasks' sign-off history changed since the last look, by the name, size and time of each file in `signoffs/`
/// (each sign-off appends a line to its task's file). The first look only takes note.
#[derive(Default)]
struct SignoffsWatch(Option<HashMap<String, (u64, std::time::SystemTime)>>);

impl SignoffsWatch {
    fn changed(&mut self, home: &Path) -> Vec<String> {
        // Not followed through a link, as `shifu::sign` refuses one.
        let dir = home.join("signoffs");
        let real = dir.symlink_metadata().is_ok_and(|m| m.is_dir());
        let listed = if real { std::fs::read_dir(&dir).ok() } else { None };
        let now: HashMap<_, _> = listed.into_iter().flatten().flatten().filter_map(|e| {
            let (meta, id) = (e.metadata().ok()?, e.path().file_stem()?.to_str()?.to_string());
            Some((id, (meta.len(), meta.modified().unwrap_or(std::time::UNIX_EPOCH))))
        }).collect();
        let before = self.0.replace(now.clone());
        before.map(|before| differing(&before, &now)).unwrap_or_default()
    }
}

/// Whose questions were asked, answered or withdrawn since the last look. Each adds a file to `asks/`, which moves the
/// folder's stamp: only then is it listed, and only the questions with a new file are read. An answer can come to a
/// conversation that has ended and takes no message, so neither its record nor its inbox tells of it (#636). A new
/// question that cannot be read may be anyone's: that is told as well, and again once it can be read or is gone. The
/// first look only takes note.
#[derive(Default)]
struct AsksWatch {
    stamp: Option<Option<FileStamp>>,
    files: std::collections::HashSet<String>,
    /// New files whose question could not be told yet, each tried again at the next look. With its record's stamp when
    /// that was read and made no sense: it is read again only once it is another.
    untold: HashMap<String, Option<FileStamp>>,
}

impl AsksWatch {
    /// Whose they were, and whether some question began or ceased to be of nobody known.
    fn changed(&mut self, home: &Path) -> (Vec<String>, bool) {
        let unowned = |untold: &HashMap<String, Option<FileStamp>>| -> std::collections::BTreeSet<String> {
            untold.keys().filter(|name| name.ends_with(".json")).cloned().collect()
        };
        let before = unowned(&self.untold);
        let dir = home.join("asks");
        let real = dir.symlink_metadata().is_ok_and(|m| m.is_dir());
        let stamp = if real { FileStamp::read(&dir).ok() } else { None };
        let settled = stamp.as_ref().is_none_or(|stamp| !stamp.may_hide_changes(std::time::SystemTime::now()));
        if !settled || self.stamp.as_ref() != Some(&stamp) {
            let listed = if stamp.is_some() { std::fs::read_dir(&dir).and_then(|all| all.collect::<Result<Vec<_>, _>>()) } else { Ok(vec![]) };
            // One that cannot be listed now is listed at the next look.
            let Ok(listed) = listed else { return (Vec::new(), false) };
            let files = listed.into_iter().filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| [".json", ".reply", ".withdrawn"].iter().any(|end| name.ends_with(end))).collect();
            let had = std::mem::replace(&mut self.files, files);
            if self.stamp.replace(stamp).is_some() {
                self.untold.extend(self.files.difference(&had).map(|name| (name.clone(), None)));
            }
        }
        let mut whose = Vec::new();
        for (name, tried) in std::mem::take(&mut self.untold) {
            // Gone again, and with it the question.
            if !self.files.contains(&name) { continue; }
            let Some((id, _)) = name.rsplit_once('.') else { continue };
            let record = dir.join(format!("{id}.json"));
            let stamp = FileStamp::read(&record).ok();
            if tried.is_some() && tried == stamp {
                self.untold.insert(name, tried);
                continue;
            }
            match shifu::app_session::past::read_own(&record) {
                Ok(Some(text)) => match serde_json::from_slice::<serde_json::Value>(&text) {
                    Ok(ask) => whose.extend(["asker", "target"].iter().filter_map(|who| ask[who].as_str().map(str::to_string))),
                    Err(_) => { self.untold.insert(name, stamp); }
                },
                Ok(None) | Err(_) => { self.untold.insert(name, None); }
            }
        }
        whose.sort();
        whose.dedup();
        (whose, before != unowned(&self.untold))
    }
}

/// The names whose value is not the same in both, sorted: one that came or went included.
fn differing<T: PartialEq>(before: &HashMap<String, T>, now: &HashMap<String, T>) -> Vec<String> {
    let mut names: Vec<String> = before.keys().chain(now.keys()).filter(|name| before.get(*name) != now.get(*name)).cloned().collect();
    names.sort();
    names.dedup();
    names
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
/// the newest list the page was given (a revision that moved alone does not count, `same_for_page`). The same pace whether the window shows or not: the page's needs-you
/// notifications come from this list, and the pane table decides when a conversation has exited. A poll reads only
/// what may have changed since the last (`Watch`, #531): a record file that changed, tmux when `PaneWatch` says so,
/// and no inbox the pump has parked (`InboxPump`).
pub fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let branches = app.state::<Branches>();
        let pending = app.state::<PendingQuestions>();
        let held = app.state::<HeldMessages>();
        let clock = app.state::<SnapshotClock>();
        let mut input_error = None;
        let mut pending_state = HashMap::new();
        let mut watch = Watch::default();
        let mut inbox = shifu::inbox::InboxPump::default();
        let mut newcomers = crate::taskgoals::NewcomerWatcher::default();
        let mut task_list = crate::tasks::FileWatch::default();
        let mut signoffs = SignoffsWatch::default();
        let mut asks = AsksWatch::default();
        loop {
            // A sign-off was recorded (`shifu sign`): the page reads the tasks awaiting the master's again.
            let signed = signoffs.changed(&agent::shifu_home());
            if !signed.is_empty()
                && let Err(e) = app.emit("signoffs-changed", signed)
            {
                eprintln!("shifu-app: emit signoffs-changed failed: {e}");
            }
            // The task list changed on disk, by the app or from outside it (#415): the page reads it again.
            if task_list.changed(&crate::tasks::file_path(&app.state::<crate::config::Config>()))
                && let Err(e) = app.emit("tasks-changed", ())
            {
                eprintln!("shifu-app: emit tasks-changed failed: {e}");
            }
            let tmux = Tmux::from_env();
            let (records, changed) = clock.read_changed(|| watch.read(&branches, &pending, &held, &tmux));
            if let Some(stamped) = changed
                && let Err(e) = app.emit("agents", &stamped)
            {
                eprintln!("shifu-app: emit agents failed: {e}");
            }
            let result = inbox.tick(&agent::shifu_home(), &records, &tmux, |pane| {
                // A pane whose gate is held (a keystroke still being written) keeps its message queued for a later
                // tick; the other conversations are served meanwhile.
                app.state::<crate::pty::Ptys>().try_hold(pane)
            });
            // This consumes the inbox pump's existing observation: no extra directory scan or timer.
            // Unlike the minute-old held-message hint, a newly pending or unknown input restores Past Tasks now: the
            // event names whose inbox or question it is, so that only their own task is looked at.
            let mut whose = differing(&pending_state, inbox.pending_state());
            if !whose.is_empty() { pending_state.clone_from(inbox.pending_state()); }
            let (asked, unowned) = asks.changed(&agent::shifu_home());
            whose.extend(asked);
            if unowned { whose.extend(records.iter().map(|record| record.name.clone())); }
            if !whose.is_empty() {
                if let Err(e) = app.emit("pasttasks-state-changed", whose) {
                    eprintln!("shifu-app: emit pasttasks-state-changed failed: {e}");
                }
            }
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
        let branches = Branches::default();
        for (dir, branch) in &expected {
            branches.of(dir);
            assert!(eventually(|| branches.seen.lock().unwrap().get(dir).is_some_and(|l| l.at.is_some())), "{dir}");
            assert_eq!(branches.of(dir).as_deref(), *branch, "{dir}");
        }
        assert_eq!(started_here(), 0, "the watcher started git for an ordinary repository");
        // A layout the files do not settle still gets git's answer.
        let (branches, bare) = (Branches::default(), path(&bare));
        branches.of(&bare);
        assert!(eventually(|| branches.of(&bare).as_deref() == Some("trunk")));
        assert_eq!(started_here(), 1);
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
            let token = format!("{}-{:?}", std::process::id(), std::time::SystemTime::now());
            std::fs::write(root.join("measure-token"), &token).unwrap();
            let which = |name: &str| String::from_utf8(Cmd::new("/usr/bin/which").arg(name).output().unwrap().stdout).unwrap().trim().to_string();
            // tmux as the app finds it (an installed one first, then PATH without Orca's stand-in), not just `which`.
            let real_tmux = shifu::tmux::choose_tmux(None, &[Path::new("/opt/homebrew/bin/tmux"), Path::new("/usr/local/bin/tmux")],
                &std::env::var("PATH").unwrap_or_default(), None).to_string_lossy().into_owned();
            let real_git = which("git");
            assert!(Path::new(&real_tmux).is_absolute() && Path::new(&real_git).is_absolute(), "no installed tmux or git to measure with");
            let bin = root.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let log = root.join("spawns.log");
            for (name, real) in [("tmux", &real_tmux), ("git", &real_git)] {
                let shim = bin.join(name);
                std::fs::write(&shim, format!("#!/bin/sh\necho \"{name} $1 $2 $3 $4 $5 $6\" >> '{}'\nexec '{real}' \"$@\"\n", log.display())).unwrap();
                Cmd::new("/bin/chmod").arg("+x").arg(&shim).status().unwrap();
            }
            // tmux puts its socket under TMUX_TMPDIR, Shifu's default name in a folder of its own; kept short, a socket
        // path has a length limit.
            let sockets = crate::test_dir::root().join(format!("sc{}", std::process::id()));
            // Made here or not used: cleanup below only ever kills and removes a folder this run created.
            std::fs::create_dir(&sockets).expect("the tmux folder for the measurement exists already");
            let mut child = Cmd::new(std::env::current_exe().unwrap());
            child.args(["--exact", "agents::tests::spawns_per_minute", "--ignored", "--nocapture", "--test-threads=1"]);
            for (key, _) in std::env::vars_os() {
                let key_text = key.to_string_lossy();
                if key_text.starts_with("GIT_") || key_text.starts_with("TMUX") || key_text.starts_with("SHIFU_") { child.env_remove(&key); }
            }
            let status = child
                .env("SHIFU_SPAWN_MEASURE", &root)
                .env("SHIFU_SPAWN_TOKEN", &token)
                .env("SHIFU_HOME", root.join("home"))
                .env("SHIFU_TMUX", bin.join("tmux"))
                .env("TMUX_TMPDIR", &sockets)
                .env("REAL_TMUX", &real_tmux)
                .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()))
                .status().unwrap();
            let _ = Cmd::new(&real_tmux).env("TMUX_TMPDIR", &sockets).args(["-L", "shifu", "kill-server"]).output();
            let _ = std::fs::remove_dir_all(&sockets);
            assert!(status.success());
            return;
        };
        // The child. Its home is the measurement folder's, and nothing is written unless the records really go there.
        let seconds: u64 = std::env::var("SPAWN_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let (home, log, real_tmux) = (root.join("home"), root.join("spawns.log"), std::env::var("REAL_TMUX").unwrap());
        assert!(root.starts_with(crate::test_dir::parent()) && root.file_name().unwrap().to_string_lossy().starts_with("shifu-githead-spawns-"),
            "not a measurement folder: {}", root.display());
        // The folder is this parent's: it wrote the token there, and only the child it started was told it. Only
        // then does anything under it get written or removed.
        let token = std::env::var("SHIFU_SPAWN_TOKEN").expect("started without a token");
        assert_eq!(std::fs::read_to_string(root.join("measure-token")).ok().as_deref(), Some(token.as_str()), "not this measurement's folder");
        assert_eq!(agent::shifu_home(), home, "the records would not go to the measurement's own home");
        assert!(std::env::var_os("TMUX_TMPDIR").is_some() && std::env::var_os("SHIFU_SOCKET").is_none(), "no private tmux");
        std::fs::create_dir_all(home.join("agents")).unwrap();
        let tmux = |args: &[&str]| {
            let out = Cmd::new(&real_tmux).args(["-L", "shifu", "-f", "/dev/null"]).args(args).output().unwrap();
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
    /// inbox), every `POLL`, for `length`, with the window flag set to `hidden`; returns how many polls ran.
    fn measure_scene(hidden: bool, length: Duration) -> usize {
        // The watcher does not read the flag; set as the page would, to show it changes nothing.
        crate::hidden::WINDOW.set(hidden);
        let (clock, branches, pending, held) = (SnapshotClock::default(), Branches::default(), PendingQuestions::default(), HeldMessages::default());
        let mut watch = Watch::default();
        let mut inbox = shifu::inbox::InboxPump::default();
        let started = Instant::now();
        let mut polls = 0;
        while started.elapsed() < length {
            let tmux = Tmux::from_env();
            let (records, _) = clock.read_changed(|| watch.read(&branches, &pending, &held, &tmux));
            inbox.tick(&agent::shifu_home(), &records, &tmux, |_| Some(())).unwrap();
            polls += 1;
            std::thread::sleep(POLL);
        }
        polls
    }

    /// Measures what the watcher does in a minute in which nothing changes (#531): 20 conversations, 8 working in
    /// panes of a real tmux server (each `sleep 900`), 8 ended and 4 asleep, three of those with a message queued for
    /// them, every inbox with 30 messages of history, all last changed a minute ago. Polls as `spawn_watcher` does for
    /// `MEASURE_SECONDS` (60) in a child test process with a home and a server issued to it, tmux behind a stand-in
    /// that counts what is started, and reports per minute the tmux processes started, the record files parsed, the
    /// inbox folders scanned (the pump's count, and how many folders the scans touched), and the CPU time of the
    /// watcher and of the processes it started:
    /// `scripts/dev/isolated-test.sh cargo test --locked --manifest-path app/src-tauri/Cargo.toml
    /// idle_watcher_costs_per_minute -- --ignored --nocapture`.
    #[test]
    #[ignore = "measurement; runs for a minute"]
    fn idle_watcher_costs_per_minute() {
        const CHILD: &str = "SHIFU_WATCH_COSTS";
        const TEST: &str = "agents::tests::idle_watcher_costs_per_minute";
        if std::env::var_os(CHILD).is_none() {
            let real = shifu::tmux::find_tmux_bin();
            assert!(real.is_absolute(), "no installed tmux to measure with");
            let (home, server) = {
                let name = format!("shifu-watch-costs-{}", std::process::id());
                let server = crate::test_dir::TmuxServer::new(real.clone(), name.clone());
                (crate::test_dir::issue(&name, &server).unwrap(), server)
            };
            let shim = home.join("tmux");
            std::fs::write(&shim, format!("#!/bin/sh\necho \"$5\" >> \"$SHIFU_HOME/started\"\nexec '{}' \"$@\"\n", real.display())).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            let status = server.env(&mut command)
                .args(["--exact", TEST, "--ignored", "--nocapture"])
                .env(CHILD, "1")
                .env("SHIFU_HOME", &*home)
                .env("SHIFU_SOCKET", server.name())
                .env("SHIFU_TMUX", &shim)
                .env("REAL_TMUX", &real)
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        // SAFETY: getppid has no preconditions.
        let (socket, home) = crate::test_dir::issued(unsafe { libc::getppid() }).unwrap_or_else(|why| panic!("refusing to run: {why}"));
        let seconds: u64 = std::env::var("MEASURE_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let real = std::env::var("REAL_TMUX").unwrap();
        let tmux = |args: &[&str]| {
            let out = std::process::Command::new(&real).args(["-L", &socket, "-f", "/dev/null"]).args(args).output().unwrap();
            assert!(out.status.success(), "tmux {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let mut panes = vec![tmux(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "s", "-x", "120", "-y", "40", "sleep 900"])];
        for _ in 1..8 {
            panes.push(tmux(&["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "s", "sleep 900"]));
        }
        let past = std::time::SystemTime::now() - Duration::from_secs(60);
        let age = |path: &Path| std::fs::File::open(path).unwrap().set_modified(past).unwrap();
        let mut names = Vec::new();
        for i in 0..20 {
            // An ended or asleep conversation keeps the pane it was in, which is gone.
            let gone = format!("%{}", 900 + i);
            let record = match i {
                0..8 => agent(&format!("w{i}"), if i % 2 == 0 { Status::Running } else { Status::NeedsReply }, Some(&panes[i])),
                8..16 => agent(&format!("e{i}"), Status::Exited, Some(&gone)),
                _ => Agent { asleep: true, ..agent(&format!("s{i}"), Status::Exited, Some(&gone)) },
            };
            let record = Agent { session_id: Some(format!("session-{i}")), ..record };
            agent::save(&record).unwrap();
            age(&home.join("agents").join(format!("{}.json", record.name)));
            let dir = home.join("inbox").join(&record.name);
            std::fs::create_dir_all(&dir).unwrap();
            let queued = matches!(i, 9 | 13 | 17);
            for n in 0..30 + usize::from(queued) {
                let phase = if n == 30 { "queued" } else { "received" };
                let row = serde_json::json!({
                    "id": format!("m{n}"), "agent": record.name, "session_id": record.session_id, "pane": record.pane_id,
                    "cwd": record.cwd, "agent_created_at": record.created_at, "created_at": 1000 + n, "queued_at_ns": n,
                    "text": "A message of an ordinary length, as one conversation tells another.", "phase": phase,
                    "native_receipt_end": 0
                });
                std::fs::write(dir.join(format!("m{n}.json")), row.to_string()).unwrap();
            }
            age(&dir);
            names.push(record.name);
        }
        let folders = |names: &[String]| -> Vec<(i64, i64)> {
            use std::os::unix::fs::MetadataExt;
            names.iter().map(|n| std::fs::metadata(home.join("inbox").join(n)).map(|m| (m.ctime(), m.ctime_nsec())).unwrap()).collect()
        };
        let cpu = || {
            let used = |who| {
                // SAFETY: getrusage fills the struct it is given.
                let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
                unsafe { libc::getrusage(who, &mut usage) };
                let ms = |t: libc::timeval| t.tv_sec as f64 * 1000.0 + t.tv_usec as f64 / 1000.0;
                ms(usage.ru_utime) + ms(usage.ru_stime)
            };
            (used(libc::RUSAGE_SELF), used(libc::RUSAGE_CHILDREN))
        };

        let (branches, pending, held) = (Branches::default(), PendingQuestions::default(), HeldMessages::default());
        let (clock, mut watch, mut inbox) = (SnapshotClock::default(), Watch::default(), shifu::inbox::InboxPump::default());
        // The polls of a watcher that has run for a while: its first scans add each inbox's lock file and note why a
        // message waits, and a folder changed moments ago is scanned again until the change is a clock tick old.
        let poll = |watch: &mut Watch, inbox: &mut shifu::inbox::InboxPump| {
            let tmux = Tmux::from_env();
            let (records, _) = clock.read_changed(|| watch.read(&branches, &pending, &held, &tmux));
            inbox.tick(&home, &records, &tmux, |_| Some(())).unwrap();
            held.replace(inbox.held());
            std::thread::sleep(POLL);
        };
        let warm = Instant::now();
        while warm.elapsed() < Duration::from_secs(3) {
            poll(&mut watch, &mut inbox);
        }
        let _ = std::fs::remove_file(home.join("started"));
        let (parsed_before, scans_before) = (watch.records.parsed(), inbox.scans());
        let (mut polls, mut touched, mut seen) = (0, 0, folders(&names));
        let (self_before, children_before) = cpu();
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(seconds) {
            poll(&mut watch, &mut inbox);
            polls += 1;
            let now = folders(&names);
            touched += now.iter().zip(&seen).filter(|(a, b)| a != b).count();
            seen = now;
        }
        let (self_after, children_after) = cpu();
        let per_minute = |n: f64| n * 60.0 / seconds as f64;
        let started_lines = std::fs::read_to_string(home.join("started")).unwrap_or_default();
        println!("\n{polls} polls in {seconds} s, 20 conversations (8 in panes, 8 ended, 4 asleep, 3 with a queued message, 30 messages of history each):");
        println!("  tmux started:      {:>8.1} /min ({})", per_minute(started_lines.lines().count() as f64),
            started_lines.lines().fold(HashMap::<&str, usize>::new(), |mut n, l| { *n.entry(l).or_default() += 1; n })
                .into_iter().map(|(c, n)| format!("{c} {n}")).collect::<Vec<_>>().join(", "));
        println!("  records parsed:    {:>8.1} /min", per_minute((watch.records.parsed() - parsed_before) as f64));
        println!("  inbox scans:       {:>8.1} /min (folders touched {:.1} /min)", per_minute((inbox.scans() - scans_before) as f64), per_minute(touched as f64));
        println!("  CPU, watcher:      {:>8.1} ms/min", per_minute(self_after - self_before));
        println!("  CPU, tmux started: {:>8.1} ms/min", per_minute(children_after - children_before));
    }

    /// Measures what one turn of tool calls costs (#516): 30 conversations in a home of the test's own, one of them
    /// running a turn of 20 tool calls (UserPromptSubmit, 20 × PreToolUse and PostToolUse, Stop) through the real
    /// `shifu hook` (`SHIFU_BIN`, built from the same commit), with no tmux. Counts how often its record is saved (its
    /// revision) and how often the watcher's comparison sends the list to the page, and the bytes sent:
    /// `cargo build --locked --bin shifu && scripts/dev/isolated-test.sh env SHIFU_BIN=$PWD/target/debug/shifu cargo test
    /// --locked --manifest-path app/src-tauri/Cargo.toml idle_cpu_turn_of_tool_calls -- --ignored --nocapture`
    #[test]
    #[ignore = "measurement; needs SHIFU_BIN"]
    fn idle_cpu_turn_of_tool_calls() {
        use std::io::Write;
        let bin = std::env::var_os("SHIFU_BIN").expect("SHIFU_BIN: a shifu binary built from this commit");
        let home = own_temp_dir("idle-cpu-turn");
        std::fs::create_dir(home.join("agents")).unwrap();
        let names: Vec<String> = (0..30).map(|i| format!("c{i:02}")).collect();
        let mut live = HashMap::new();
        for (i, name) in names.iter().enumerate() {
            let pane = format!("%{i}");
            live.insert(pane.clone(), PaneInfo { dead: false, window_id: "@1".to_string(), index: 0 });
            let record = agent(name, if i == 0 { Status::Idle } else { Status::NeedsReply }, Some(&pane));
            std::fs::write(home.join("agents").join(format!("{name}.json")), serde_json::to_string_pretty(&record).unwrap()).unwrap();
        }
        let read = |name: &str| -> Agent { serde_json::from_str(&std::fs::read_to_string(home.join("agents").join(format!("{name}.json"))).unwrap()).unwrap() };
        let views = || names.iter().map(|n| build_view(&read(n), &live, None, None)).collect::<Vec<_>>();
        let clock = SnapshotClock::default();
        assert!(clock.read_changed(|| ((), views())).1.is_some(), "the page is given the list first");
        let tool = r#"{"session_id":"s-0","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
        let mut events = vec![("UserPromptSubmit", r#"{"session_id":"s-0","prompt":"go"}"#)];
        for _ in 0..20 { events.extend([("PreToolUse", tool), ("PostToolUse", tool)]); }
        events.push(("Stop", r#"{"session_id":"s-0","last_assistant_message":"Done."}"#));
        let first = read("c00").rev;
        let (mut sends, mut bytes) = (0, 0);
        for (event, input) in &events {
            let mut child = std::process::Command::new(&bin)
                .args(["hook", "claude", event])
                .env("SHIFU_HOME", &home).env("SHIFU_ID", "c00")
                .env_remove("TMUX").env_remove("TMUX_PANE").env_remove("SHIFU_SOCKET")
                .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                .spawn().unwrap();
            child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
            assert!(child.wait().unwrap().success(), "{event}");
            if let Some(sent) = clock.read_changed(|| ((), views())).1 {
                sends += 1;
                bytes += serde_json::to_vec(&sent).unwrap().len();
            }
        }
        let last = read("c00");
        assert_eq!(last.status, Status::NeedsReply, "the turn ended");
        std::fs::remove_dir_all(&home).unwrap();
        println!("\n{} hook events: {} record saves, {} lists sent to the page ({} bytes)", events.len(), last.rev - first, sends, bytes);
    }

    /// A process standing in for an agent in its pane, until `end` or the test's end (a test that fails leaves none).
    struct Sleeper(std::process::Child);

    impl Sleeper {
        fn start() -> Sleeper {
            let null = std::process::Stdio::null;
            Sleeper(std::process::Command::new("/bin/sleep").arg("60").stdin(null()).stdout(null()).stderr(null()).spawn().unwrap())
        }

        fn pid(&self) -> i32 {
            self.0.id() as i32
        }

        fn end(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Drop for Sleeper {
        fn drop(&mut self) {
            self.end();
        }
    }

    /// #531: the watcher asks tmux for the panes again only when something may have changed them, and when something
    /// did, on that poll.
    #[test]
    fn the_pane_table_is_asked_again_only_when_something_may_have_changed_it() {
        let mut process = Sleeper::start();
        let pid = process.pid();
        let table = |rows: &[(&str, bool, i32)]| PaneSnapshot {
            panes: rows.iter().map(|(id, dead, _)| (id.to_string(), PaneInfo { dead: *dead, window_id: "@1".into(), index: 1 })).collect(),
            titles: HashMap::new(),
            pids: rows.iter().map(|(id, _, pid)| (id.to_string(), *pid)).collect(),
        };
        let poll = |watch: &mut PaneWatch, records: &[Agent], socket: Option<FileStamp>, answer: Res<PaneSnapshot>| {
            let mut asked = false;
            let shown = watch.table_with(records, socket, || { asked = true; answer }).clone();
            (asked, records[0].effective_status(&shown.panes))
        };
        // SessionEnd came, and the process in its pane has not ended yet: shown as running.
        let mut records = vec![agent("a", Status::Exited, Some("%1"))];
        let live = table(&[("%1", false, pid)]);
        let mut watch = PaneWatch::default();
        assert_eq!(poll(&mut watch, &records, None, Ok(live.clone())), (true, Status::Running));
        // Asked on every poll for a while after the records changed (here: were first read)...
        assert!(poll(&mut watch, &records, None, Ok(live.clone())).0);
        // ...and then not, while nothing changes.
        watch.settle();
        for _ in 0..10 {
            assert_eq!(poll(&mut watch, &records, None, Ok(live.clone())), (false, Status::Running), "nothing changed");
        }
        // A record saved again (any hook): asked on that poll and for a while after.
        records[0].rev += 1;
        assert!(poll(&mut watch, &records, None, Ok(live.clone())).0);
        assert!(poll(&mut watch, &records, None, Ok(live.clone())).0);
        watch.settle();
        assert!(!poll(&mut watch, &records, None, Ok(live.clone())).0);
        // Another socket (a new server): asked on that poll.
        let socket = FileStamp::read(&std::env::current_exe().unwrap()).ok();
        assert!(poll(&mut watch, &records, socket.clone(), Ok(live.clone())).0);
        assert!(!poll(&mut watch, &records, socket.clone(), Ok(live.clone())).0);
        // A query that failed shows no panes, as before, and is made again on the next poll.
        watch.age();
        assert_eq!(poll(&mut watch, &records, socket.clone(), Err("busy".into())), (true, Status::Exited));
        assert_eq!(poll(&mut watch, &records, socket.clone(), Ok(live.clone())), (true, Status::Running));
        watch.settle();
        // The process in its pane ends (the pane dies with it): asked on the next poll, and shown as ended.
        process.end();
        let dead = table(&[("%1", true, pid)]);
        assert_eq!(poll(&mut watch, &records, socket.clone(), Ok(dead.clone())), (true, Status::Exited));
        // A dead pane's process stays ended, and a pane no conversation is in is not looked at.
        let others = table(&[("%1", true, pid), ("%9", false, pid)]);
        watch.age();
        assert!(poll(&mut watch, &records, socket.clone(), Ok(others.clone())).0);
        assert_eq!(poll(&mut watch, &records, socket.clone(), Ok(others.clone())), (false, Status::Exited));
        // A relaunch saves its record, then respawns the pane: a poll between the two sees the pane still dead, the
        // next one the pane alive, though no hook writes again (a Codex resume need not).
        records[0] = Agent { kind: Kind::Codex, status: Status::Idle, rev: records[0].rev + 1, ..records[0].clone() };
        assert_eq!(poll(&mut watch, &records, socket.clone(), Ok(dead.clone())), (true, Status::Exited));
        let respawned = Sleeper::start();
        assert_eq!(poll(&mut watch, &records, socket.clone(), Ok(table(&[("%1", false, respawned.pid())]))), (true, Status::Idle));
        // And whatever happens, tmux is asked again every PANES_EVERY (a title, a pane closed with its process alive).
        watch.settle();
        assert!(!poll(&mut watch, &records, socket.clone(), Ok(table(&[("%1", false, respawned.pid())]))).0);
        watch.age();
        assert!(poll(&mut watch, &records, socket, Ok(others)).0);
    }

    /// #531: polls as `spawn_watcher` makes them (`Watch::read`, then the inbox pump), in a child test process with a
    /// home issued to it and tmux a script that notes each command and lists the panes from a file. A poll in which
    /// nothing changed parses no record, starts no tmux and opens no inbox; each change shows on the next poll.
    #[test]
    fn an_idle_poll_reads_nothing_again_and_a_change_shows_on_the_next_poll() {
        const CHILD: &str = "SHIFU_WATCH_POLL_TEST";
        const TEST: &str = "agents::tests::an_idle_poll_reads_nothing_again_and_a_change_shows_on_the_next_poll";
        if std::env::var_os(CHILD).is_none() {
            let (home, server) = {
                let name = format!("shifu-watch-poll-{}", std::process::id());
                let server = crate::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), name.clone());
                (crate::test_dir::issue(&name, &server).unwrap(), server)
            };
            let fake = home.join("tmux");
            std::fs::write(&fake, "#!/bin/sh\necho \"$5\" >> \"$SHIFU_HOME/commands\"\n[ \"$5\" = list-panes ] && cat \"$SHIFU_HOME/panes\"\nexit 0\n").unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            let out = server.env(&mut command)
                .args(["--exact", TEST, "--nocapture"])
                .env(CHILD, "1")
                .env("SHIFU_HOME", &*home)
                .env("SHIFU_SOCKET", server.name())
                .env("SHIFU_TMUX", &fake)
                .output()
                .unwrap();
            assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        // SAFETY: getppid has no preconditions.
        let (_, home) = crate::test_dir::issued(unsafe { libc::getppid() }).unwrap_or_else(|why| panic!("refusing to run: {why}"));
        assert_eq!(agent::shifu_home(), home);
        let past = std::time::SystemTime::now() - Duration::from_secs(60);
        let age = |path: &Path| std::fs::File::open(path).unwrap().set_modified(past).unwrap();
        let save = |record: &Agent| {
            agent::save(record).unwrap();
            age(&home.join("agents").join(format!("{}.json", record.name)));
        };
        let own = std::process::id() as i32;
        let mut ending = Sleeper::start();
        let list = |rows: &[(&str, bool, i32)]| {
            let rows: Vec<String> = rows.iter().map(|(id, dead, pid)| format!("{id} {} @1 1 {pid}\tTopic", u8::from(*dead))).collect();
            std::fs::write(home.join("panes"), rows.join("\n")).unwrap();
        };
        list(&[("%1", false, own), ("%2", false, ending.pid()), ("%3", true, own)]);
        // Working; ended by SessionEnd while its process still runs; ended with a message queued for it.
        save(&agent("live", Status::Running, Some("%1")));
        save(&agent("ending", Status::Exited, Some("%2")));
        let ended = Agent { session_id: Some("s".into()), ..agent("ended", Status::Idle, Some("%3")) };
        save(&ended);
        let inbox_dir = home.join("inbox").join("ended");
        std::fs::create_dir_all(&inbox_dir).unwrap();
        for (id, phase, at) in [("old-1", "received", 0), ("old-2", "received", 1), ("one", "queued", 2)] {
            let row = serde_json::json!({
                "id": id, "agent": "ended", "session_id": "s", "pane": "%3", "cwd": ended.cwd, "agent_created_at": 1,
                "created_at": 100, "queued_at_ns": at, "text": "fixture", "phase": phase, "native_receipt_end": 0
            });
            std::fs::write(inbox_dir.join(format!("{id}.json")), row.to_string()).unwrap();
        }

        let (branches, pending, held) = (Branches::default(), PendingQuestions::default(), HeldMessages::default());
        let (mut watch, mut inbox) = (Watch::default(), shifu::inbox::InboxPump::default());
        let offered = std::cell::RefCell::new(Vec::<String>::new());
        let poll = |watch: &mut Watch, inbox: &mut shifu::inbox::InboxPump| {
            let tmux = Tmux::from_env();
            let (records, views) = watch.read(&branches, &pending, &held, &tmux);
            inbox.tick(&home, &records, &tmux, |pane| { offered.borrow_mut().push(pane.to_string()); None::<()> }).unwrap();
            held.replace(inbox.held());
            let shown: HashMap<String, Status> = views.into_iter().map(|v| (v.name, v.status)).collect();
            (shown, watch.records.parsed(), inbox.scans())
        };
        let commands = || std::fs::read_to_string(home.join("commands")).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>();
        let status = |shown: &HashMap<String, Status>, name: &str| shown[name];

        let (shown, parsed, scans) = poll(&mut watch, &mut inbox);
        assert_eq!([status(&shown, "live"), status(&shown, "ending"), status(&shown, "ended")], [Status::Running, Status::Running, Status::Exited]);
        assert_eq!((commands().len(), parsed, scans), (1, 3, 1));
        // Its hold was noted moments ago: scanned once more after that note is a clock tick old, then parked. And the
        // records were first read moments ago: tmux is asked on every poll for a while after.
        age(&inbox_dir);
        watch.panes.settle();
        assert_eq!(poll(&mut watch, &mut inbox).2, 2);
        for _ in 0..20 {
            let (shown, parsed, scans) = poll(&mut watch, &mut inbox);
            assert_eq!(status(&shown, "ending"), Status::Running);
            assert_eq!((parsed, scans), (3, 2), "nothing changed: no record parsed, no inbox opened");
        }
        assert_eq!(commands(), ["list-panes"], "nothing changed: tmux not started again");
        assert_eq!(held.queues.lock().unwrap()["ended"].reason, shifu::inbox::QueueWait::Exited, "the hold is still shown");

        // A hook saves a record: read, and tmux asked, on the next poll.
        save(&agent("live", Status::NeedsReply, Some("%1")));
        let (shown, parsed, _) = poll(&mut watch, &mut inbox);
        assert_eq!((status(&shown, "live"), parsed, commands().len()), (Status::NeedsReply, 4, 2));
        watch.panes.settle();
        // The process in a pane ends: tmux asked on the next poll, and the conversation shown as ended.
        ending.end();
        list(&[("%1", false, own), ("%2", true, ending.pid()), ("%3", true, own)]);
        let (shown, parsed, _) = poll(&mut watch, &mut inbox);
        assert_eq!((status(&shown, "ending"), parsed, commands().len()), (Status::Exited, 4, 3));
        watch.panes.settle();
        assert_eq!(poll(&mut watch, &mut inbox).1, 4);
        assert_eq!(commands().len(), 3);
        // Resumed in its pane: the relaunch saves its record, then respawns the pane. A poll in between sees the pane
        // dead; the next one shows the conversation, and offers its queued message to the pane.
        save(&ended);
        let (shown, parsed, scans) = poll(&mut watch, &mut inbox);
        assert_eq!((status(&shown, "ended"), parsed, scans, commands().len()), (Status::Exited, 5, 3, 4));
        list(&[("%1", false, own), ("%2", true, ending.pid()), ("%3", false, own)]);
        assert!(offered.borrow().is_empty());
        let (shown, parsed, scans) = poll(&mut watch, &mut inbox);
        assert_eq!((status(&shown, "ended"), parsed, scans, commands().len()), (Status::Idle, 5, 4, 5));
        assert_eq!(*offered.borrow(), ["%3"]);
        // Whatever happens, tmux is asked every PANES_EVERY.
        watch.panes.settle();
        poll(&mut watch, &mut inbox);
        assert_eq!(commands().len(), 5);
        watch.panes.age();
        poll(&mut watch, &mut inbox);
        assert_eq!(commands().len(), 6);
    }

    /// Use the same issued-home guard as the pane watcher. Only the question thread reads these records.
    #[test]
    fn the_question_poll_reuses_stable_records_but_still_sees_new_answers() {
        const CHILD: &str = "SHIFU_QUESTION_POLL_TEST";
        if std::env::var_os(CHILD).is_none() {
            let name = format!("shifu-question-poll-{}", std::process::id());
            let server = crate::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), name.clone());
            let home = crate::test_dir::issue(&name, &server).unwrap();
            let mut command = Command::new(std::env::current_exe().unwrap());
            let result = server.env(&mut command)
                .args(["--exact", "agents::tests::the_question_poll_reuses_stable_records_but_still_sees_new_answers", "--nocapture"])
                .env(CHILD, "1")
                .env("SHIFU_HOME", &*home)
                .env("SHIFU_SOCKET", server.name())
                .env("HOME", &*home)
                .env_remove("CODEX_HOME")
                .status().unwrap();
            assert!(result.success());
            return;
        }
        // SAFETY: getppid has no preconditions.
        let (_, home) = crate::test_dir::issued(unsafe { libc::getppid() }).unwrap();
        let logs = home.join(".codex/sessions");
        assert_eq!(crate::limits::codex_sessions_dir(), logs);
        std::fs::create_dir_all(&logs).unwrap();
        let past = std::time::SystemTime::now() - Duration::from_secs(60);
        let save = |name: &str, status| {
            let record = Agent { kind: Kind::Codex, session_id: Some(name.to_string()), ..agent(name, status, Some("%1")) };
            agent::save(&record).unwrap();
            std::fs::File::open(home.join("agents").join(format!("{name}.json"))).unwrap().set_modified(past).unwrap();
        };
        let live = logs.join("rollout-live.jsonl");
        let question = r#"{"type":"response_item","payload":{"type":"function_call","name":"request_user_input","call_id":"q","arguments":"{\"questions\":[{\"title\":\"Ready?\"}]}"}}"#;
        std::fs::write(&live, format!("{question}\n")).unwrap();
        let history = r#"{"type":"message","role":"assistant","content":"an old reply"}"#;
        std::fs::write(logs.join("rollout-ended.jsonl"), format!("{history}\n{question}\n")).unwrap();
        save("live", Status::Running);
        save("ended", Status::Exited);
        let mut records = agent::Records::default();
        let cache = crate::search::SearchCache::default();
        let pending = PendingQuestions::default();
        let waiting = |name: &str| pending.sessions.lock().unwrap().contains_key(name);
        let mut first = pending.poll(&mut records, &cache);
        assert!(waiting("live") && !waiting("ended"));
        assert_eq!(cache.indexed_files(), 1, "the first question check need not read ended history");
        first.retain(|a| !PendingQuestions::watches(a));
        cache.warm(&crate::search_sessions(&first));
        assert_eq!(cache.indexed_files(), 2, "history stays ready for the first search");
        for _ in 0..30 { pending.poll(&mut records, &cache); }
        assert_eq!(records.parsed(), 2);
        use std::io::Write;
        let answer = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"q","output":"done"}}"#;
        writeln!(std::fs::OpenOptions::new().append(true).open(&live).unwrap(), "{answer}").unwrap();
        pending.poll(&mut records, &cache);
        assert!(!waiting("live"));
        assert_eq!(records.parsed(), 2, "the answer arrived without a record change");
        let hits = cache.search(&crate::search_sessions(&records.list().0), "old reply");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].agent, "ended");
        pending.poll(&mut records, &cache);
        assert_eq!(cache.indexed_files(), 2, "the search index of a saved conversation stays useful");
        save("ended", Status::Running);
        pending.poll(&mut records, &cache);
        assert!(waiting("ended"));
        assert_eq!(records.parsed(), 3);
        std::fs::remove_file(home.join("agents/ended.json")).unwrap();
        pending.poll(&mut records, &cache);
        assert!(!waiting("ended"));
        assert_eq!(cache.indexed_files(), 1);
        // Two looks at once (`agents_list`): the later one reads once the earlier has published, so what it found stays.
        writeln!(std::fs::OpenOptions::new().append(true).open(&live).unwrap(), "{}", question.replace(r#""q""#, r#""r""#)).unwrap();
        std::thread::scope(|threads| {
            let earlier = pending.polling.lock().unwrap();
            let later = threads.spawn(|| { pending.poll(&mut agent::Records::default(), &cache); });
            std::thread::sleep(Duration::from_millis(100));
            assert!(!later.is_finished() && !waiting("live"));
            drop(earlier);
        });
        assert!(waiting("live"));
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
            turn_done: false, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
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

    /// The page reads it off the view, so a view that differs in nothing else is sent.
    #[test]
    fn the_question_asked_earlier_reaches_the_page_while_a_later_turn_covers_it() {
        let view = |earlier: serde_json::Value| {
            let mut record = agent("a", Status::Running, Some("%1"));
            record.earlier = serde_json::from_value(earlier).unwrap();
            build_view(&record, &panes(&[("%1", false)]), None, None)
        };
        let question = |covered: bool| serde_json::json!({"question": {"id": "w-1", "text": "Merge it?", "at": 40, "covered": covered}});
        let (none, waits, covered) = (view(serde_json::json!({})), view(question(false)), view(question(true)));
        assert_eq!(covered.asked_earlier.as_ref().map(|q| (q.id.as_str(), q.text.as_str(), q.at)), Some(("w-1", "Merge it?", 40)));
        assert!(same_for_page(&[none], std::slice::from_ref(&waits)), "one it still waits on is said by the wait");
        assert!(!serde_json::to_string(&waits).unwrap().contains("asked_earlier"));
        assert!(!same_for_page(&[waits], &[covered]));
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
        // A Codex question from the transcript is a question tool wait; its ids are the questions' own.
        assert_eq!((json["wait_kind"].as_str(), json.get("wait_id")), (Some("question_tool"), None));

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
        answered[0].wait_kind = shifu::status::WaitKind::QuestionTool;
        pending.apply(&mut answered);
        assert!(answered[0].pending_questions.is_empty());
        assert!(answered[0].pending_question_ids.is_empty());
        assert_eq!(answered[0].wait_kind, shifu::status::WaitKind::None, "answered: no wait left");
    }

    #[test]
    fn a_shifu_ask_you_question_reaches_the_page_and_the_asks_folder_is_read_once_and_only_when_someone_could_ask() {
        let records = [agent("a", Status::NeedsReply, Some("%1")), agent("b", Status::Running, Some("%2")), agent("c", Status::Exited, Some("%3"))];
        let table = panes(&[("%1", false), ("%2", false)]);
        let mut views: Vec<AgentView> = records.iter().map(|r| build_view(r, &table, None, None)).collect();
        // Everyone has ended: the folder is not read.
        let mut ended = vec![views[2].clone()];
        attach_asks(&mut ended, &records, || panic!("read with every conversation ended"));
        // Someone has not: read once for the whole list. This empty folder holds no question, so none is shown.
        let home = crate::test_dir::root().join(format!("dq2-view-ask-{}-{}", std::process::id(), agent::now_secs()));
        std::fs::create_dir(&home).unwrap();
        let mut reads = 0;
        attach_asks(&mut views, &records, || { reads += 1; shifu::ask_you::OpenAsks::load(&home) });
        std::fs::remove_dir(&home).unwrap();
        assert_eq!((reads, views[0].ask.is_none()), (1, true));
        assert!(serde_json::to_value(&views[0]).unwrap().get("ask").is_none());
        // A question it waits on is sent to the page as `shifu status --json` shows it.
        views[0].ask = Some(shifu::ask_you::Pending { id: "ask-you-1".into(), question: "Merge?".into(), options: vec!["Yes".into()], at: 900 });
        assert_eq!(serde_json::to_value(&views[0]).unwrap()["ask"],
            serde_json::json!({"id": "ask-you-1", "question": "Merge?", "options": ["Yes"], "at": 900}));
    }

    /// #563: the question of a conversation that goes on working stays on its row, and can be answered there.
    #[test]
    fn a_question_stays_on_the_row_of_a_conversation_at_work_and_is_answered_there() {
        let home = own_temp_dir("stays-view");
        std::fs::create_dir(home.join("agents")).unwrap();
        std::fs::create_dir(home.join("asks")).unwrap();
        std::fs::create_dir_all(home.join("inbox/a")).unwrap();
        // As `shifu ask --you` leaves it, and the turn counts as the hooks do once the asking turn and one the person did
        // not begin have ended and another has begun.
        let id = "ask-you-7-1790000000000000000";
        std::fs::write(home.join("asks").join(format!("{id}.json")), serde_json::json!({"id": id, "asker": "a", "asker_title": "A",
            "target_title": "you", "question": "Merge?", "pid": 7, "you": true, "options": ["Yes"], "session": "s", "turns": 0,
            "started": 1, "person": 1, "at": 1790000000u64}).to_string()).unwrap();
        std::fs::write(home.join("inbox/a/.stopped"), r#"{"s":{"turns":2,"started":3}}"#).unwrap();
        let mut a = Agent { session_id: Some("s".into()), ..agent("a", Status::Running, Some("%1")) };
        a.wait = a.wait.begin(shifu::status::WaitKind::TurnDone, "Stop", "k".into(), None).ended();
        a.wait.person = 1;
        std::fs::write(home.join("agents/a.json"), serde_json::to_vec(&a).unwrap()).unwrap();
        let view = |a: &Agent| {
            let mut views = vec![build_view(a, &panes(&[("%1", false)]), None, None)];
            attach_asks(&mut views, std::slice::from_ref(a), || shifu::ask_you::OpenAsks::load(&home));
            views.remove(0)
        };
        let seen = view(&a);
        assert_eq!((seen.status, seen.ask.map(|ask| ask.id)), (Status::Running, Some(id.to_string())));
        // Answered from the row, which shows no pane and no wait: queued, and the page can follow it.
        let sent = answer_ask(&home, &a, id, "s", "", "", "Yes").unwrap();
        assert_eq!(sent.phase, shifu::inbox::Phase::Queued);
        assert_eq!(ask_answer_status(&home, "a", &sent.input), Ok(shifu::inbox::Phase::Queued));
        assert!(view(&a).ask.is_none());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_button_answer_is_one_line_to_a_question_id_and_only_its_own_message_is_read() {
        let home = crate::test_dir::root().join(format!("dq4-view-answer-{}-{}", std::process::id(), agent::now_secs()));
        std::fs::create_dir(&home).unwrap();
        let mut record = agent("waiting", Status::NeedsReply, Some("%1"));
        record.session_id = Some("s".into());
        record.wait = record.wait.begin(shifu::status::WaitKind::TurnQuestion, "Stop", "a".into(), None);
        let wait = record.wait.current.as_ref().unwrap().id.clone();
        let answer = |ask: &str, text: &str| answer_ask(&home, &record, ask, "s", "%1", &wait, text);
        for (ask, text) in [("ask-you-1", "a\nb"), ("ask-you-1", " "), ("ask-you-1", &*"好".repeat(201)), ("ask-1", "Yes"), ("reply-1", "Yes")] {
            assert_eq!(answer(ask, text).unwrap_err(), "invalid_reply", "{ask} {text:?}");
        }
        // A question this conversation does not wait on: nothing is claimed, nothing queued.
        assert_eq!(answer("ask-you-1", "Yes").unwrap_err(), "stale_wait");
        assert!(shifu::inbox::recent(&home, "waiting").unwrap_or_default().is_empty());
        assert_eq!(ask_answer_status(&home, "waiting", "reply-r1").unwrap_err(), "invalid_reply");
        assert_eq!(ask_answer_status(&home, "waiting", "answer-ask-1-2").unwrap_err(), "invalid_reply");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_view_carries_the_recorded_wait_only_while_it_waits() {
        let mut record = agent("a", Status::NeedsReply, Some("%1"));
        record.wait = shifu::agent::WaitRecord::default().begin(shifu::status::WaitKind::TurnQuestion, "Stop", "k".into(), None);
        let id = record.wait.current.as_ref().unwrap().id.clone();
        let json = serde_json::to_value(build_view(&record, &panes(&[("%1", false)]), None, None)).unwrap();
        assert_eq!(json["pane_id"], "%1");
        assert_eq!((json["wait_kind"].as_str(), json["wait_id"].as_str()), (Some("turn_question"), Some(id.as_str())));
        record.wait.current.as_mut().unwrap().event = "Interrupt".into();
        assert!(build_view(&record, &panes(&[("%1", false)]), None, None).pane_id.is_none());
        record.wait.current.as_mut().unwrap().event = "Stop".into();
        record.waiting_for = None;
        assert!(build_view(&record, &panes(&[("%1", false)]), None, None).pane_id.is_none());
        // Its pane is gone: it waits on nobody now, whatever the record still says.
        let json = serde_json::to_value(build_view(&record, &panes(&[]), None, None)).unwrap();
        assert_eq!((json["wait_kind"].as_str(), json.get("wait_id")), (Some("none"), None));
    }

    /// A new, empty folder made here (`create_dir` refuses one already there), so the test removes only what it made.
    fn own_temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        (0..1000)
            .map(|n| crate::test_dir::root().join(format!("{tag}-{}-{nanos}-{n}", std::process::id())))
            .find(|dir| std::fs::create_dir(dir).is_ok())
            .expect("a free folder name")
    }

    #[test]
    fn a_snoozed_wait_carries_its_time_to_the_page_until_it_comes_and_stale_snoozes_are_pruned() {
        let home = own_temp_dir("dq5-view-snooze");
        let mut a = agent("a", Status::NeedsReply, Some("%1"));
        a.wait = a.wait.begin(shifu::status::WaitKind::TurnQuestion, "Stop", "k".into(), None);
        let mut b = agent("b", Status::NeedsReply, Some("%2"));
        b.wait = b.wait.begin(shifu::status::WaitKind::TurnDone, "Stop", "k".into(), None);
        let id = |x: &Agent| x.wait.current.as_ref().unwrap().id.clone();
        shifu::snooze::set(&home, &a, &id(&a), 5000, 1000).unwrap();
        shifu::snooze::set(&home, &b, &id(&b), 5000, 1000).unwrap();
        let live = panes(&[("%1", false), ("%2", false)]);
        let views = |agents: &[Agent], now: u64| {
            let mut views: Vec<AgentView> = agents.iter().map(|x| build_view(x, &live, None, None)).collect();
            apply_snoozes(&mut views, agents, true, &home, now);
            views.iter().map(|v| v.snoozed_until).collect::<Vec<_>>()
        };
        assert_eq!(views(&[a.clone(), b.clone()], 1000), [Some(5000), Some(5000)]);
        // b's agent answered in its terminal and asked again: a new wait, shown at once; its old snooze goes.
        b.wait = b.wait.ended().begin(shifu::status::WaitKind::TurnDone, "Stop", "k2".into(), None);
        assert_eq!(views(&[a.clone(), b.clone()], 1000), [Some(5000), None]);
        assert_eq!(std::fs::read_dir(home.join("snoozes")).unwrap().count(), 1);
        // A record that could not be read this time (b's is missing from the list): its snooze stays.
        let mut c = agent("c", Status::NeedsReply, Some("%1"));
        c.wait = c.wait.begin(shifu::status::WaitKind::TurnDone, "Stop", "k".into(), None);
        shifu::snooze::set(&home, &c, &id(&c), 5000, 1000).unwrap();
        let mut views_c: Vec<AgentView> = vec![build_view(&a, &live, None, None)];
        apply_snoozes(&mut views_c, std::slice::from_ref(&a), false, &home, 1000);
        assert_eq!(std::fs::read_dir(home.join("snoozes")).unwrap().count(), 2);
        std::fs::remove_file(home.join("snoozes").join(format!("{}.json", id(&c)))).unwrap();
        // a's time comes: the page still learns when it came back; the snooze goes once that is long past.
        assert_eq!(views(&[a.clone(), b.clone()], 5000), [Some(5000), None]);
        assert_eq!(std::fs::read_dir(home.join("snoozes")).unwrap().count(), 1);
        assert_eq!(views(&[a.clone(), b.clone()], 5000 + shifu::snooze::KEEP_SECS), [Some(5000), None], "read before the prune");
        assert_eq!(std::fs::read_dir(home.join("snoozes")).unwrap().count(), 0);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_rested_wait_is_marked_for_the_page_and_the_rest_of_the_view_stays_a_finished_turn() {
        let home = own_temp_dir("rest-view");
        let finished = |name: &str, pane: &str| {
            let mut a = Agent { turn_done: true, session_id: Some("s".into()), ..agent(name, Status::NeedsReply, Some(pane)) };
            a.wait = a.wait.begin(shifu::status::WaitKind::TurnDone, "Stop", "k".into(), None);
            a
        };
        let (mut a, b) = (finished("a", "%1"), finished("b", "%2"));
        let wait = |x: &Agent| x.wait.current.as_ref().unwrap().id.clone();
        // The very reply that is refused once the wait rests is taken before (in a home of its own: a wait takes one).
        let before = own_temp_dir("rest-before");
        for home in [&before, &home] {
            std::fs::create_dir(home.join("agents")).unwrap();
            std::fs::write(home.join("agents/a.json"), serde_json::to_vec(&a).unwrap()).unwrap();
        }
        let reply = |home: &Path| queue_reply(home, &a, "s", "%1", &wait(&a), "r1", "Yes");
        assert_eq!(reply(&before).unwrap(), shifu::inbox::Phase::Queued);
        std::fs::remove_dir_all(before).unwrap();
        std::fs::create_dir(home.join("rested")).unwrap();
        std::fs::write(home.join("rested").join(format!("{}.json", wait(&a))),
            serde_json::json!({ "format": "shifu-rest-1", "agent": "a", "wait_id": wait(&a), "at": 1 }).to_string()).unwrap();
        assert_eq!(reply(&home).unwrap_err(), "stale_wait");
        assert!(!home.join("inbox").exists());
        // Snoozed too, from a list drawn before: the rest wins, or the snooze would keep it from sleep.
        shifu::snooze::set(&home, &a, &wait(&a), 5000, 1000).unwrap();
        let live = panes(&[("%1", false), ("%2", false)]);
        let views = |agents: &[Agent], ask: bool, complete: bool, now: u64| {
            let mut views: Vec<AgentView> = agents.iter().map(|x| build_view(x, &live, None, None)).collect();
            apply_snoozes(&mut views, agents, complete, &home, now);
            if ask { views[0].ask = Some(shifu::ask_you::Pending { id: "ask-you-1".into(), question: "Merge it".into(), options: vec![], at: 900 }); }
            apply_rests(&mut views, agents, complete, &home, now);
            views
        };
        let seen = views(&[a.clone(), b.clone()], false, true, 1000);
        assert_eq!((seen[0].rested, seen[1].rested), (true, false));
        // What sleep and closing go by (memory.ts `finished`) is untouched.
        assert_eq!((seen[0].status, seen[0].turn_done, seen[0].snoozed_until), (Status::NeedsReply, true, None));
        assert_eq!(serde_json::to_value(&seen[0]).unwrap()["rested"], true);
        assert_eq!(serde_json::to_value(&seen[1]).unwrap().get("rested"), None);
        assert_eq!(views(&[a.clone()], false, true, 6000)[0].snoozed_until, Some(5000), "sleep counts from when it came back");
        assert!(!views(&[a.clone()], true, true, 1000)[0].rested, "an open question to the person still shows");
        let rested = wait(&a);
        // A new turn ends: shown, and the old file goes, but only once every record could be read.
        a.wait = a.wait.ended().begin(shifu::status::WaitKind::TurnDone, "Stop", "k2".into(), None);
        assert!(!views(&[a.clone()], false, false, 1000)[0].rested);
        assert_eq!(std::fs::read_dir(home.join("rested")).unwrap().count(), 1);
        // Nor while it is new: another window's list may be older than the wait.
        views(&[a.clone()], false, true, 1000);
        assert_eq!(std::fs::read_dir(home.join("rested")).unwrap().count(), 1);
        let file = std::fs::File::options().write(true).open(home.join("rested").join(format!("{rested}.json"))).unwrap();
        file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600)).unwrap();
        views(&[a.clone()], false, false, 1000);
        assert_eq!(std::fs::read_dir(home.join("rested")).unwrap().count(), 1);
        views(&[a], false, true, 1000);
        assert_eq!(std::fs::read_dir(home.join("rested")).unwrap().count(), 0);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_watcher_notices_a_new_sign_off_line() {
        let home = own_temp_dir("dq5-signoffs-watch");
        let mut watch = SignoffsWatch::default();
        assert!(watch.changed(&home).is_empty(), "the first look only takes note");
        std::fs::create_dir(home.join("signoffs")).unwrap();
        std::fs::write(home.join("signoffs/t-1.jsonl"), "one\n").unwrap();
        std::fs::write(home.join("signoffs/t-2.jsonl"), "one\n").unwrap();
        assert_eq!(watch.changed(&home), ["t-1", "t-2"]);
        assert!(watch.changed(&home).is_empty());
        std::fs::write(home.join("signoffs/t-1.jsonl"), "one\ntwo\n").unwrap();
        assert_eq!(watch.changed(&home), ["t-1"], "the other task's is as it was");
        std::fs::remove_file(home.join("signoffs/t-2.jsonl")).unwrap();
        assert_eq!(watch.changed(&home), ["t-2"]);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_watcher_names_whose_question_was_asked_answered_or_withdrawn() {
        let names = |names: &[&str]| -> Vec<String> { names.iter().map(|name| name.to_string()).collect() };
        let none = Vec::<String>::new;
        let home = own_temp_dir("past-asks-watch");
        let asks = home.join("asks");
        let mut watch = AsksWatch::default();
        assert_eq!(watch.changed(&home), (none(), false), "no folder yet");
        std::fs::create_dir(&asks).unwrap();
        std::fs::write(asks.join("ask-1.json"), r#"{"id":"ask-1","asker":"a","target":"b"}"#).unwrap();
        assert_eq!(watch.changed(&home), (names(&["a", "b"]), false));
        assert_eq!(watch.changed(&home), (none(), false), "named once, also while the stamp could hide a change");
        std::fs::write(asks.join("ask-you-2.json"), r#"{"id":"ask-you-2","asker":"c","target":null}"#).unwrap();
        std::fs::write(asks.join("ask-1.wait"), "").unwrap();
        assert_eq!(watch.changed(&home), (names(&["c"]), false));
        std::fs::write(asks.join("ask-1.reply"), "Yes").unwrap();
        assert_eq!(watch.changed(&home), (names(&["a", "b"]), false));
        std::fs::write(asks.join("ask-you-2.withdrawn"), "{}").unwrap();
        std::fs::write(asks.join("ask-bad.json"), "{").unwrap();
        assert_eq!(watch.changed(&home), (names(&["c"]), true), "a question of nobody known");
        // One that could not be told is not lost: its question is read again when its record is another.
        assert_eq!(watch.changed(&home), (none(), false));
        std::fs::write(asks.join("ask-bad.json"), r#"{"id":"ask-bad","asker":"d"}"#).unwrap();
        assert_eq!(watch.changed(&home), (names(&["d"]), true), "known now");
        assert_eq!(watch.changed(&home), (none(), false), "once");
        // An answer whose question's record is away for a moment, though the folder has long been still.
        std::fs::rename(asks.join("ask-1.json"), home.join("away.json")).unwrap();
        std::fs::write(asks.join("ask-1.withdrawn"), "{}").unwrap();
        assert_eq!(watch.changed(&home), (none(), false));
        std::fs::rename(home.join("away.json"), asks.join("ask-1.json")).unwrap();
        assert_eq!(watch.changed(&home), (names(&["a", "b"]), false));
        // Nothing but a file of its own is read: not what a link points to, not a pipe nobody writes to, not too much.
        std::os::unix::fs::symlink(asks.join("ask-1.json"), asks.join("ask-link.json")).unwrap();
        let pipe = std::ffi::CString::new(asks.join("ask-pipe.json").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        std::fs::write(asks.join("ask-long.json"), format!(r#"{{"asker":"e","question":"{}"}}"#, "x".repeat(4 << 20))).unwrap();
        assert_eq!(watch.changed(&home), (none(), true));
        assert_eq!(watch.changed(&home), (none(), false), "told once");
        std::fs::remove_file(asks.join("ask-pipe.json")).unwrap();
        std::fs::write(asks.join("ask-pipe.json"), r#"{"asker":"f"}"#).unwrap();
        assert_eq!(watch.changed(&home), (names(&["f"]), true));
        for gone in ["ask-link.json", "ask-long.json"] { std::fs::remove_file(asks.join(gone)).unwrap(); }
        assert_eq!(watch.changed(&home), (none(), true), "gone, and the doubt with them");
        // What was there when the app opened is seen by the first look at each task.
        assert_eq!(AsksWatch::default().changed(&home), (none(), false));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn desktop_reply_keeps_the_viewed_target_and_reuses_its_receipt() {
        let home = crate::test_dir::root().join(format!("shifu-view-reply-{}", std::process::id()));
        let mut record = agent("waiting", Status::NeedsReply, Some("%1"));
        record.session_id = Some("session-a".into());
        record.wait = record.wait.begin(shifu::status::WaitKind::TurnQuestion, "Stop", "a".into(), None);
        let view = build_view(&record, &panes(&[("%1", false)]), None, None);
        let wait_id = view.wait_id.unwrap();
        let session = view.session_id.unwrap();
        let pane = view.pane_id.unwrap();
        let reply = |record: &Agent, id: &str, text: &str| queue_reply(&home, record, &session, &pane, &wait_id, id, text);
        std::fs::create_dir_all(home.join("agents")).unwrap();
        let save = |a: &Agent| std::fs::write(home.join("agents/waiting.json"), serde_json::to_vec(a).unwrap()).unwrap();
        save(&record);
        for invalid in ["a\nb", "a\tb", &"好".repeat(201)] {
            assert_eq!(reply(&record, "r1", invalid).unwrap_err(), "invalid_reply");
        }
        assert_eq!(reply(&record, "r1", "继续"), Ok(shifu::inbox::Phase::Queued));
        let receipt = shifu::inbox::receipt(&home, &record.name, "reply-r1").unwrap();
        assert_eq!(receipt.text, "继续");
        assert_eq!(receipt.wait_id.as_deref(), Some(wait_id.as_str()));
        record.wait = record.wait.begin(shifu::status::WaitKind::TurnQuestion, "Stop", "b".into(), None);
        save(&record);
        assert_eq!(reply(&record, "r2", "继续").unwrap_err(), "stale_wait");
        assert_eq!(reply(&record, "r1", "继续"), Ok(receipt.phase));
        std::fs::remove_dir_all(home).unwrap();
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

    /// #516: a record saved again with nothing the page shows changed sends no list, except where the page closes by
    /// the revision (a conversation waiting on a reply to a finished turn).
    #[test]
    fn a_revision_that_moved_alone_is_sent_only_for_a_conversation_the_page_can_close() {
        let clock = SnapshotClock::default();
        let table = panes(&[("%1", false), ("%2", false), ("%3", true)]);
        let read = |records: &[Agent]| clock.read_changed(|| ((), records.iter().map(|r| build_view(r, &table, None, None)).collect())).1;
        let running = agent("a", Status::Running, Some("%1"));
        let finished = Agent { turn_done: true, ..agent("b", Status::NeedsReply, Some("%2")) };
        // Its pane is dead: it shows as ended, and the page closes no ended conversation.
        let ended = Agent { turn_done: true, ..agent("c", Status::NeedsReply, Some("%3")) };
        assert!(read(&[running.clone(), finished.clone(), ended.clone()]).is_some(), "the first list is sent");
        // Saved again for something the page does not show (its window moved, a new revision): nothing to send.
        let moved = Agent { rev: running.rev + 1, window_id: Some("@2".into()), ..running.clone() };
        let ended_again = Agent { rev: ended.rev + 1, ..ended.clone() };
        assert!(read(&[moved.clone(), finished.clone(), ended_again.clone()]).is_none());
        // The finished one's revision is what a close or a sleep checks: sent as it comes, with every current revision.
        let resaved = Agent { rev: finished.rev + 1, ..finished.clone() };
        let sent = read(&[moved.clone(), resaved.clone(), ended_again.clone()]).expect("the page closes by this revision");
        assert_eq!(sent.agents.iter().map(|v| v.rev).collect::<Vec<_>>(), [moved.rev, resaved.rev, ended_again.rev]);
        // Anything the page shows is sent as before, whether the revision moved with it or not.
        let working = Agent { rev: moved.rev + 1, last_message: Some("halfway".into()), ..moved.clone() };
        assert!(read(&[working.clone(), resaved.clone(), ended_again.clone()]).is_some());
        let renamed = Agent { label: Some("Review".into()), ..working.clone() };
        assert!(read(&[renamed, resaved, ended_again]).is_some());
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
