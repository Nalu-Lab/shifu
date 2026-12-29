//! Whether a task may go to the app's local Past Tasks, and whether it still belongs there (docs/PAST-TASKS.md).
//! Read-only: nothing here wakes, sleeps or marks a conversation read.
//!
//! A task goes there only while every member is finished and at rest. It comes back when something in that task needs the
//! person or changes who is in it, and until then it stays. The task's `mark` holds who is in it and what has come to it:
//! the turns its members were given, their waits, their messages and the questions they asked or were asked. Another
//! task's events are not in it, and neither is what sleeping, waking, a lost pane or a restart changes in a record. So
//! while the mark is the one the task was moved with, nothing has begun in it, and a conversation found at rest then does
//! not have to be found at rest again.
use super::{Agent, Config, Owner, Path, PathBuf, Res, Status, Target, Tmux};
use super::{composer_blank, owns, pane_process, read_bounded_record, resumable_later, serves, stray_work};
use crate::agent::{self, Kind, now_secs};
use crate::status::WaitKind;
use crate::{inbox, taskfile};
use std::fs;
use std::io::ErrorKind;

const TOO_LARGE: usize = 4 << 20;

/// What a look at a task says. Only one with neither reasons nor doubts is moved, or stays.
#[derive(Debug, serde::Serialize)]
pub struct Check {
    /// The task's mark now, for the page to keep with its choice.
    pub fingerprint: String,
    /// What in this task needs the person.
    pub reasons: Vec<String>,
    /// What could not be told this time: the task shows, and its choice is kept for the next look.
    pub unclear: Vec<String>,
}

/// Why a member keeps its task in the Task List.
#[derive(Debug)]
enum Stop {
    Needs(String),
    Unclear(String),
}

/// What only the running system can say of a member. The tests stand in for it.
trait System {
    /// Unanswered question tools in a Codex session's transcript.
    fn questions(&self, session: &str) -> Res<usize>;
    /// A computer-use approval that waits for the person or is still live.
    fn approval(&self, name: &str) -> Option<&'static str>;
    /// The status its pane leaves it with (`Agent::effective_status`).
    fn status(&self, record: &Agent) -> Res<Status>;
    /// Its live pane is its own, its input box is empty and nothing it started still runs.
    fn at_rest(&self, record: &Agent) -> Result<(), Stop>;
    /// Its input box plainly holds text.
    fn drafted(&self, record: &Agent) -> bool;
}

/// Looks at task `id`. `kept`: the mark it was moved to Past Tasks with, to ask whether it stays; none to ask whether
/// it may be moved. `questions`: the unanswered question tools of a Codex session (the app reads its transcript).
pub fn check(cfg: &Config, id: &str, kept: Option<&str>, questions: &dyn Fn(&str) -> Res<usize>) -> Res<Check> {
    check_with(cfg, id, kept, &Mac { questions })
}

fn check_with(cfg: &Config, id: &str, kept: Option<&str>, system: &dyn System) -> Res<Check> {
    if id.is_empty() || id.len() > 128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("Task identity is invalid".into());
    }
    let (task, members) = task_now(cfg, id)?;
    let (fingerprint, found) = look(cfg, &task, &members)?;
    let moved_on = |now: &str| kept.is_some_and(|kept| kept != now).then(|| "Something came to this task since it was moved".to_string());
    if let Some(reason) = moved_on(&fingerprint) {
        return Ok(Check { fingerprint, reasons: found.into_iter().chain([reason]).collect(), unclear: vec![] });
    }
    let (mut reasons, mut unclear) = (Vec::new(), Vec::new());
    for member in &members {
        match standing(&cfg.home, member, kept.is_some(), system) {
            Ok(()) => {}
            Err(Stop::Needs(reason)) => reasons.push(reason),
            Err(Stop::Unclear(reason)) => unclear.push(reason),
        }
    }
    let looked_at = members;
    let (task, members) = task_now(cfg, id)?;
    // A move is of what was looked at, whatever changed in its records since: one that slept may be starting again.
    if kept.is_none() && members != looked_at { return Err("Task changed during the check".into()); }
    // What waits now, not what waited when the look began: a sign-off is in no mark.
    let (after, found) = look(cfg, &task, &members)?;
    reasons.splice(0..0, found);
    // Transcripts and terminals take a while to read, and not all that can come meanwhile is in the mark either.
    if reasons.is_empty() && unclear.is_empty() {
        for member in &members {
            match open(&cfg.home, member) {
                Ok(()) => {}
                Err(Stop::Needs(reason)) => reasons.push(reason),
                Err(Stop::Unclear(reason)) => unclear.push(reason),
            }
        }
    }
    if after != fingerprint {
        let Some(reason) = moved_on(&after) else { return Err("Task changed during the check".into()) };
        reasons.push(reason);
    }
    Ok(Check { fingerprint: after, reasons, unclear })
}

/// The task and its members' records as they are now.
fn task_now(cfg: &Config, id: &str) -> Res<(taskfile::Task, Vec<Agent>)> {
    let file = taskfile::read(cfg)?.ok_or("Task list is unavailable")?;
    let task = file.tasks.iter().find(|task| task.id == id).ok_or("Task no longer exists")?;
    if file.tasks.iter().any(|other| other.id != task.id && other.agents.iter().any(|name| task.agents.contains(name))) {
        return Err("Task membership conflicts with another task".into());
    }
    let members = task.agents.iter().map(|name| record(cfg, name)).collect::<Res<Vec<_>>>()?;
    Ok((task.clone(), members))
}

fn record(cfg: &Config, name: &str) -> Res<Agent> {
    agent::check_name(name)?;
    let unavailable = || format!("{name}: conversation record is unavailable");
    let data = read_own(&cfg.home.join("agents").join(format!("{name}.json")))?.ok_or_else(unavailable)?;
    serde_json::from_slice::<Agent>(&data).ok().filter(|record| record.name == name).ok_or_else(unavailable)
}

/// The file at `path`, which is Shifu's own: a link, a folder, a pipe or an oversized file there is an error, never no file.
pub fn read_own(path: &Path) -> Res<Option<Vec<u8>>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => read_bounded_record(path, TOO_LARGE, "Pending state cannot be verified").map(Some).map_err(|e| e.to_string()),
        Ok(_) => Err("Pending state cannot be verified".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The `.json` files in Shifu's own folder `path`, in the order of their names.
fn records(path: &Path) -> Res<Vec<(String, PathBuf)>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err("Pending state cannot be verified".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_some_and(|ext| ext == "json") && let Some(id) = path.file_stem().and_then(|id| id.to_str()) {
            found.push((id.to_string(), path));
        }
    }
    found.sort();
    Ok(found)
}

/// A fingerprint that is the same in every version of Shifu (64-bit FNV-1a; `DefaultHasher` may change with Rust's).
/// Each field goes in with its length, so that two lists of fields never read as one another.
struct Mark(u64);

impl Mark {
    fn add(&mut self, field: &str) {
        for byte in (field.len() as u64).to_le_bytes().iter().chain(field.as_bytes()) {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// The task's mark, and what its local records say needs the person. An unreadable record is an error, never nothing
/// pending. Transcripts and message bodies are not in the mark.
fn look(cfg: &Config, task: &taskfile::Task, members: &[Agent]) -> Res<(String, Vec<String>)> {
    let mut mark = Mark(0xcbf2_9ce4_8422_2325);
    let mut reasons = Vec::new();
    for field in [&*cfg.home.to_string_lossy(), &cfg.socket, &task.id, &task.project, &task.created_at.to_string()] { mark.add(field); }
    // Who is in it, not the order they are shown in; the task's name and settings are not its people either.
    let mut members: Vec<&Agent> = members.iter().collect();
    members.sort_by(|a, b| a.name.cmp(&b.name));
    for member in &members {
        let wait = &member.wait;
        for field in [&*member.name, member.kind.as_str(), &member.cwd, &member.created_at.to_string(), member.session_id.as_deref().unwrap_or(""),
            // A turn that began and has not ended is in `person` or `silent`, also once a restart has cut it off.
            &wait.epoch, &format!("{} {} {}", wait.seq, wait.person, member.silent)] { mark.add(field); }
        let mut unresolved = false;
        // Each message by its id: its record is written again as it is delivered, and by a wake.
        for (id, path) in records(&cfg.home.join("inbox").join(&member.name))? {
            let Some(data) = read_own(&path)? else { continue };
            let value: serde_json::Value = serde_json::from_slice(&data).map_err(|_| "Message state cannot be verified")?;
            match value["phase"].as_str() {
                Some("received" | "cancelled") => {}
                Some("queued" | "delivering" | "written" | "unknown") => unresolved = true,
                _ => return Err("Message state cannot be verified".into()),
            }
            mark.add(&id);
        }
        if unresolved { reasons.push(format!("{}: messages are pending or delivery is unconfirmed", member.name)); }
        // Read where it counts (`open`), which takes a link that leads nowhere for no observation.
        read_own(&cfg.home.join("supervision").join(format!("{}.json", member.name)))?;
        if let Some(wait) = &wait.current && let Some(data) = read_own(&cfg.home.join("snoozes").join(format!("{}.json", wait.id)))? {
            serde_json::from_slice::<crate::snooze::Snooze>(&data).map_err(|_| "Reminder state cannot be verified")?;
        }
    }
    // The questions a member asked or was asked. One between other conversations is theirs, as is one from before the member
    // was made (names are used again, as in `record::Members::was`); one that cannot be read may be this task's, so it never
    // means no question.
    let asks = cfg.home.join("asks");
    for (id, path) in records(&asks)? {
        let Some(data) = read_own(&path)? else { continue };
        let ask: crate::bridge::Ask = serde_json::from_slice(&data).map_err(|_| "Question state cannot be verified")?;
        // Whether an answer counts is read for every question, whoever asked it (`ask_you::open_asks`), and waits on a pipe.
        read_own(&asks.join(format!("{id}.delivery")))?;
        let own = |name: &String| members.iter().any(|member| member.name == *name && (ask.at == 0 || ask.at >= member.created_at));
        if ![&ask.asker, &ask.target].into_iter().flatten().any(own) { continue; }
        mark.add(&id);
        for end in ["reply", "withdrawn"] {
            mark.add(if read_own(&asks.join(format!("{id}.{end}")))?.is_some() { end } else { "" });
        }
    }
    match crate::sign::task_state(&cfg.home, &task.id)? {
        Some(crate::sign::SignState::AwaitingMasterSignoff) => reasons.push("Awaiting your sign-off".into()),
        Some(crate::sign::SignState::ChangesRequested) => reasons.push("Changes requested at sign-off".into()),
        _ => {}
    }
    Ok((format!("{:016x}", mark.0), reasons))
}

/// Whether its last turn asked the person something that they have not answered. One put to sleep by an earlier version may
/// have lost that line at its own end (`hook::apply_event`): then its reply tells, when the record has all of it.
fn asks(record: &Agent) -> bool {
    let lost = record.asleep && !record.silent && record.wait.current.is_none() && record.waiting_for.is_none();
    let whole = record.last_message.as_deref().filter(|said| lost && said.chars().count() < crate::hook::LAST_MESSAGE_CHARS);
    record.asks_person() || whole.and_then(crate::hook::closing_line).is_some_and(|line| crate::status::ends_on_question(&line))
}

/// What Shifu's own files say is open in `record`'s conversation, however the conversation is now: a sleep, an end, a lost
/// pane or a restart answers nothing.
fn open(home: &Path, record: &Agent) -> Result<(), Stop> {
    let needs = |reason: &str| Err(Stop::Needs(format!("{}: {reason}", record.name)));
    let unclear = |reason: &str| Err(Stop::Unclear(format!("{}: {reason}", record.name)));
    if !resumable_later(record) { return unclear("original session identity is unavailable"); }
    if record.pending_work { return needs("background work or a scheduled wakeup is pending"); }
    if record.approval.is_some() || matches!(record.status, Status::NeedsApproval | Status::Running) { return needs("work or approval is pending"); }
    if asks(record) || record.wait.current.as_ref().is_some_and(|wait| wait.kind == WaitKind::Approval) {
        return needs("an answer or approval is pending");
    }
    match crate::supervision::read(home, record) {
        Ok(Some(progress)) if progress.phase == "observing" || progress.phase == "stalled" => return needs("an active observation is pending"),
        Ok(_) => {}
        Err(e) => return unclear(&e),
    }
    if crate::snooze::Snoozes::load(home).of(record, record.status, now_secs()).is_some() { return needs("a later reminder is pending"); }
    if crate::ask_you::unanswered(home, record).is_some() { return needs("an answer is pending"); }
    // Something came after its last turn had finished: a sub-agent's work, say.
    if record.status == Status::NeedsReply && !record.turn_done { return needs("the last turn is not confirmed finished"); }
    match inbox::undelivered(home, record) {
        Ok(0) => Ok(()),
        Ok(_) => needs("messages are pending"),
        Err(e) => unclear(&e),
    }
}

/// Whether `record` lets its task go to Past Tasks, or stay there (`kept`: with the mark it was moved with). Nothing may be
/// open for either. One that is moved is also asleep, or at rest after a turn that finished. One that is kept was, and
/// nothing has begun in it since, so whether that can be confirmed again now says nothing about its work; only a draft
/// seen in its box counts.
fn standing(home: &Path, record: &Agent, kept: bool, system: &dyn System) -> Result<(), Stop> {
    let needs = |reason: &str| Err(Stop::Needs(format!("{}: {reason}", record.name)));
    let unclear = |reason: &str| Err(Stop::Unclear(format!("{}: {reason}", record.name)));
    open(home, record)?;
    if let Some(reason) = system.approval(&record.name) { return needs(reason); }
    // No hook has to tell of a question tool, and a transcript keeps its question after the conversation ended.
    if record.kind == Kind::Codex {
        match system.questions(record.session_id.as_deref().unwrap_or_default()) {
            Ok(0) => {}
            Ok(_) => return needs("an answer is pending"),
            Err(_) => return unclear("unanswered questions cannot be verified"),
        }
    }
    if kept {
        let typed = record.status != Status::Exited && system.drafted(record);
        return if typed { unclear("the input box has a draft or cannot be read") } else { Ok(()) };
    }
    match system.status(record) {
        Ok(Status::Exited) if record.asleep => Ok(()),
        // Its record no longer says whether its last turn finished.
        Ok(Status::Exited) => unclear("it ended without going to sleep: open it again and let it finish a turn first"),
        _ if !record.asleep && !record.turn_done => unclear("the last turn is not confirmed finished"),
        Ok(Status::NeedsReply) => system.at_rest(record),
        Ok(_) => unclear("background state is not confirmed"),
        Err(e) => unclear(&e),
    }
}

/// This Mac: tmux, the processes in its panes and computer use.
struct Mac<'a> {
    questions: &'a dyn Fn(&str) -> Res<usize>,
}

impl System for Mac<'_> {
    fn questions(&self, session: &str) -> Res<usize> {
        (self.questions)(session)
    }

    fn approval(&self, name: &str) -> Option<&'static str> {
        if crate::computer::has_pending_request(name) { return Some("a computer-use approval is pending"); }
        crate::computer::holds_live_grant(name).then_some("a computer-use approval is still live")
    }

    fn status(&self, record: &Agent) -> Res<Status> {
        Ok(record.effective_status(&Tmux::from_env().known_panes()?))
    }

    fn at_rest(&self, record: &Agent) -> Result<(), Stop> {
        let tmux = Tmux::from_env();
        let unclear = |reason: &str| Err(Stop::Unclear(format!("{}: {reason}", record.name)));
        let Some(pane) = record.pane_id.as_deref() else { return unclear("pane identity is unavailable") };
        if !matches!(owns(&tmux, pane, record), Owner::Yes) { return unclear("pane ownership is not confirmed"); }
        let Some(target) = pane_process(&tmux, pane).and_then(Target::of) else { return unclear("process identity is unavailable") };
        if !composer_blank(&tmux, pane, record.kind) { return unclear("the input box has a draft or cannot be read"); }
        if serves(target.pid) != Some(false) { return unclear("a listening program exists or cannot be ruled out"); }
        if stray_work(target.pid) != Some(false) { return unclear("background programs exist or cannot be ruled out"); }
        if !target.current(&tmux, pane) || agent::load(&record.name).ok().flatten().as_ref() != Some(record) {
            return unclear("the conversation changed during the check");
        }
        Ok(())
    }

    fn drafted(&self, record: &Agent) -> bool {
        let tmux = Tmux::from_env();
        let Some(pane) = record.pane_id.as_deref() else { return false };
        tmux.run(["capture-pane", "-e", "-p", "-t", pane]).is_ok_and(|screen| holds_text(record.kind, &screen, inbox::cursor(&tmux, pane)))
    }
}

/// Whether the agent's input box is on `screen` with text typed into it. False while no box is seen: a conversation
/// that just woke draws its history first, whose prompts start with the same mark.
fn holds_text(kind: Kind, screen: &str, cursor: Option<(usize, usize)>) -> bool {
    let marks: &[char] = match kind {
        Kind::Claude => &['❯'],
        Kind::Codex => &['›', '»'],
        _ => return false,
    };
    let lines: Vec<String> = screen.lines().map(uncoloured).collect();
    let rule = |line: &String| { let line = line.trim_end(); line.chars().count() > 2 && line.chars().all(|c| c == '─') };
    let Some(at) = lines.iter().rposition(|line| line.starts_with(marks)) else { return false };
    // Both agents draw the box between two rules; the upper one can carry a label.
    let boxed = at > 0 && lines[at - 1].starts_with('─') && lines[at + 1..].iter().any(rule);
    boxed && !inbox::composer_empty_at(kind, screen, cursor)
}

/// A captured line without its colour sequences.
fn uncoloured(line: &str) -> String {
    let mut text = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' { text.push(c); continue; }
        if chars.next() == Some('[') { chars.by_ref().find(|c| ('@'..='~').contains(c)); }
    }
    text
}

#[cfg(test)]
#[path = "past_tests.rs"]
mod tests;
