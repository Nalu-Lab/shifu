//! The task record (#359): what a task's conversations told and asked each other, what was answered and what was
//! signed off, in time order. Read when asked from what Shifu already keeps (queued messages in `inbox/<agent>/`,
//! questions and answers in `asks/`, sign-offs in `signoffs/<task>.jsonl`); nothing is written for it.

use crate::agent::Res;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Told,
    Asked,
    Answered,
    /// A question to the person that the conversation which asked it took back (`shifu ask --you --withdraw`, #518).
    Withdrawn,
    /// A conversation's result going back, by itself, to the one that handed it the work (#366).
    Reported,
    Signed,
    /// A sign-off that asked for changes.
    SentBack,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    /// Unix seconds.
    pub at: u64,
    pub kind: Kind,
    /// A conversation's name, or the name an older message gave in its text; none when it does not say.
    pub from: Option<String>,
    /// The conversation it went to; none for a sign-off.
    pub to: Option<String>,
    /// Its first line, shortened.
    pub text: String,
    /// The commit a sign-off names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

/// How much of a message's first line the record keeps.
const SHOWN: usize = 160;

#[derive(Clone, Deserialize)]
struct Message {
    id: String,
    agent: String,
    created_at: u64,
    text: String,
    phase: crate::inbox::Phase,
    /// When the conversation it went to was made: tells it from an earlier one of the same name.
    #[serde(default)]
    agent_created_at: u64,
    #[serde(default)]
    from: Option<String>,
    /// A long message's whole text, which `text` only points at.
    #[serde(default)]
    full_text: Option<std::path::PathBuf>,
    /// What kind of message it is (#366): a report going back is told apart by this, not by its id.
    #[serde(default)]
    sent_as: Option<crate::inbox::SentAs>,
}

#[derive(Deserialize)]
struct AskFile {
    asker: Option<String>,
    #[serde(default)]
    target: Option<String>,
    target_title: String,
    #[serde(default)]
    question: String,
    /// Asked of the person (`shifu ask --you`): its question is in the record from this file, and its answer comes
    /// from the person (`from` none).
    #[serde(default)]
    you: bool,
    #[serde(default)]
    at: u64,
}

/// A task's conversations and when each was made. A conversation's name goes to the next new one in its folder once
/// it is gone (`agent::make_name`), and its messages stay behind; only what the current one sent or got belongs.
struct Members(Vec<(String, Option<u64>)>);

impl Members {
    fn read(home: &Path, names: &[String]) -> Self {
        #[derive(Deserialize)]
        struct Made { created_at: u64 }
        Members(names.iter().map(|name| {
            let made = std::fs::read_to_string(home.join("agents").join(format!("{name}.json"))).ok()
                .and_then(|t| serde_json::from_str::<Made>(&t).ok()).map(|m| m.created_at);
            (name.clone(), made)
        }).collect())
    }

    /// When member `name` was made: `Some(None)` when its record is gone, `None` when it is not a member.
    fn made(&self, name: &str) -> Option<Option<u64>> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, made)| *made)
    }

    /// `name` is one of the task's conversations and already existed at `at`.
    fn was(&self, name: Option<&str>, at: u64) -> bool {
        match name.and_then(|n| self.made(n)) {
            Some(Some(made)) => at >= made,
            Some(None) => true,
            None => false,
        }
    }

    /// A message went to the member that is there now, not to an earlier one of the same name.
    fn got(&self, name: &str, agent_created_at: u64) -> bool {
        match self.made(name) {
            Some(Some(made)) => agent_created_at == 0 || agent_created_at == made,
            Some(None) => true,
            None => false,
        }
    }
}

/// Every event of the task whose conversations are `names`, oldest first.
pub fn events(home: &Path, task_id: &str, names: &[String]) -> Res<Vec<Event>> {
    events_after(home, task_id, names, 0)
}

/// The task's events later than `after` (Unix seconds), oldest first. Files last written by then are not read: an
/// event is dated at or before its file's last write.
fn events_after(home: &Path, task_id: &str, names: &[String], after: u64) -> Res<Vec<Event>> {
    let members = Members::read(home, names);
    task_events_in(home, task_id, &members, after, &Shared::read(home, after, Some(&members))?)
}

/// What every task's record is drawn from in the inbox and the answers, read once for any number of tasks (#425).
/// Only files last written after `after` are read, so it serves every task whose mark is `after` or later. Read for
/// one task (`only`), it keeps just that task's messages.
struct Shared {
    sent: Vec<Sent>,
    answers: Vec<Event>,
}

/// One message file, read and parsed once; which tasks it belongs to is decided per task from these fields.
struct Sent {
    /// When its file was last written; none when that could not be read (it is then read for every task).
    written: Option<u64>,
    message: Message,
    sender: Option<String>,
    /// Its record event, made the first time a task claims it (a long message's whole text is read only then).
    event: std::cell::OnceCell<Option<Event>>,
}

#[cfg(test)]
thread_local! {
    /// How many inbox message files have been read on this thread: a count reads each once, whatever the tasks.
    static INBOX_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Sent {
    /// It went to one of the task's conversations, or was sent by one.
    fn belongs(&self, members: &Members) -> bool {
        let m = &self.message;
        members.got(&m.agent, m.agent_created_at) || members.was(self.sender.as_deref(), m.created_at)
    }
}

impl Shared {
    fn read(home: &Path, after: u64, only: Option<&Members>) -> Res<Self> {
        Ok(Shared { sent: sent(home, after, only), answers: answers(home, after)? })
    }
}

/// The events of task `task_id`, whose conversations are `members`, later than `after`, from `shared` (read with a
/// time no later than `after`), oldest first.
fn task_events_in(home: &Path, task_id: &str, members: &Members, after: u64, shared: &Shared) -> Res<Vec<Event>> {
    let mut out = messages(members, after, &shared.sent);
    out.extend(shared.answers.iter().filter(|e| e.at > after && (members.was(e.from.as_deref(), e.at) || members.was(e.to.as_deref(), e.at))).cloned());
    // Sign-offs too: a history last written by then has nothing later (and is not read, nor checked, here).
    let signoffs = home.join("signoffs").join(format!("{task_id}.jsonl"));
    // Missing, or last written by then; any other failure to look is an error, so nothing unread is passed over.
    let stale = after > 0 && match std::fs::metadata(&signoffs) {
        Ok(meta) => written(&meta) <= after,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => return Err(e.to_string()),
    };
    for row in if stale { Vec::new() } else { crate::sign::signed(home, task_id)? } {
        out.push(Event {
            at: row.at,
            kind: if row.approved { Kind::Signed } else { Kind::SentBack },
            from: row.by,
            to: None,
            text: shorten(&row.checked),
            commit: row.commit,
        });
    }
    out.retain(|e| e.at > after);
    out.sort_by_key(|e| e.at);
    Ok(out)
}

/// `home`'s task list: each task's id and conversations.
fn task_list(home: &Path) -> Res<Vec<(String, Vec<String>)>> {
    #[derive(Deserialize)]
    struct Task { id: String, #[serde(default)] agents: Vec<String> }
    #[derive(Deserialize)]
    struct Tasks { #[serde(default)] tasks: Vec<Task> }
    let text = crate::app_session::read_optional_text(&home.join("tasks.json")).map_err(|e| e.to_string())?.unwrap_or_default();
    let tasks: Tasks = if text.trim().is_empty() { Tasks { tasks: Vec::new() } } else { serde_json::from_str(&text).map_err(|e| e.to_string())? };
    Ok(tasks.tasks.into_iter().map(|t| (t.id, t.agents)).collect())
}

/// `events` for the task `task_id` of `home`'s task list (the desktop app's way in): its conversations are read from
/// `tasks.json`. The last `limit` events.
pub fn task_events(home: &Path, task_id: &str, limit: usize) -> Res<Vec<Event>> {
    let (_, agents) = task_list(home)?.into_iter().find(|(id, _)| id == task_id)
        .ok_or_else(|| crate::lang::tr("没有这个任务", "No such task").to_string())?;
    let mut all = events(home, task_id, &agents)?;
    let cut = all.len().saturating_sub(limit);
    Ok(all.split_off(cut))
}

/// How many events each task in `since` has had after the time given for it (Unix seconds): what is new in it since
/// it was last looked at (#373). A task no longer in the list is left out.
pub fn new_counts(home: &Path, since: &BTreeMap<String, u64>) -> Res<BTreeMap<String, usize>> {
    let tasks: Vec<_> = task_list(home)?.into_iter().filter_map(|(id, agents)| since.get(&id).map(|&after| (id, agents, after))).collect();
    let mut out = BTreeMap::new();
    let Some(earliest) = tasks.iter().map(|(_, _, after)| *after).min() else { return Ok(out) };
    // The inbox and the answers are read once for all the tasks, from the earliest mark (#425): every file a task's
    // own count would read is in it, and each task then takes what is later than its own mark.
    let Ok(shared) = Shared::read(home, earliest, None) else { return Ok(out) };
    for (id, agents, after) in tasks {
        // One task whose record cannot be read is left out; the others are still counted.
        let Ok(events) = task_events_in(home, &id, &Members::read(home, &agents), after, &shared) else { continue };
        out.insert(id, events.len());
    }
    Ok(out)
}

/// What came into a task's record after a time: how many, and the first `shown` of them in the order the catch-up
/// line names them (#373).
#[derive(Debug, Serialize)]
pub struct Unread {
    pub total: usize,
    pub events: Vec<Event>,
}

/// Where a piece of work ended comes first: sent back, reported, signed, answered, withdrawn; then questions and the
/// rest.
fn weight(kind: Kind) -> u8 {
    match kind {
        Kind::SentBack => 0,
        Kind::Reported => 1,
        Kind::Signed => 2,
        Kind::Answered => 3,
        Kind::Withdrawn => 4,
        Kind::Asked => 5,
        Kind::Told => 6,
    }
}

/// The events of task `task_id` after `after` (Unix seconds): all of them counted, the first `shown` by `weight` and
/// newest first within a kind.
pub fn unread(home: &Path, task_id: &str, after: u64, shown: usize) -> Res<Unread> {
    let (_, agents) = task_list(home)?.into_iter().find(|(id, _)| id == task_id)
        .ok_or_else(|| crate::lang::tr("没有这个任务", "No such task").to_string())?;
    let mut events = events_after(home, task_id, &agents, after)?;
    let total = events.len();
    events.sort_by(|a, b| weight(a.kind).cmp(&weight(b.kind)).then(b.at.cmp(&a.at)));
    events.truncate(shown);
    Ok(Unread { total, events })
}

/// When `meta`'s file was last written, in whole Unix seconds.
fn written(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// The inbox's message files last written after `after` (all of them for 0), each read and parsed once; with
/// `only`, just those of that task.
fn sent(home: &Path, after: u64, only: Option<&Members>) -> Vec<Sent> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir(home.join("inbox")) else { return out };
    for dir in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(dir.path()) else { continue };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_none_or(|x| x != "json") { continue; }
            let written = file.metadata().ok().map(|m| written(&m));
            if after > 0 && written.is_some_and(|w| w <= after) { continue; }
            #[cfg(test)]
            INBOX_READS.with(|n| n.set(n.get() + 1));
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let Ok(message) = serde_json::from_str::<Message>(&text) else { continue };
            // Whether it is a task's is told from what was typed; an older long message keeps only a short start of
            // its text, and its sender is then read from the whole.
            let sender = message.from.clone()
                .or_else(|| said(&message.text).and_then(|s| s.from))
                .or_else(|| message.full_text.as_deref().and_then(read_start).and_then(|t| said(&t).and_then(|s| s.from)));
            let sent = Sent { written, message, sender, event: std::cell::OnceCell::new() };
            if only.is_none_or(|members| sent.belongs(members)) { out.push(sent); }
        }
    }
    out
}

/// The messages conversations sent each other. Shifu's own notes (a task's goal, its lead) and late answers (they
/// are in the record from their reply file) are left out, and so is a message cancelled before it went in.
fn messages(members: &Members, after: u64, sent: &[Sent]) -> Vec<Event> {
    let mut out = Vec::new();
    for s in sent {
        if after > 0 && s.written.is_some_and(|w| w <= after) { continue; }
        if !s.belongs(members) { continue; }
        if let Some(event) = s.event.get_or_init(|| message_event(s.message.clone())) { out.push(event.clone()); }
    }
    out
}

fn message_event(m: Message) -> Option<Event> {
    use crate::inbox::SentAs;
    if m.phase == crate::inbox::Phase::Cancelled { return None; }
    // A message that says what it is (#366) is read from that; only an older one is told from its id and text.
    if m.sent_as.is_none() && (m.id.starts_with("goal-") || m.id.starts_with("lead-")) { return None; }
    // The answer to a question asked of the person is in the record once, as answered, from its reply file.
    if m.sent_as.is_none() && m.id.starts_with(&format!("answer-{}", crate::ask_you::PREFIX)) { return None; }
    // A long message's typed text is cut short; its first line is read from the saved whole text when it is there.
    let whole = m.full_text.as_deref().and_then(read_start);
    let raw = whole.as_deref().unwrap_or(&m.text);
    let said = match (said(raw), m.sent_as) {
        (Some(said), _) => said,
        // A typed tell with its own id may carry no "(from …)" head: its sender is in the receipt.
        (None, Some(_)) if m.from.is_some() => Said { from: None, asked: false, text: raw.trim() },
        (None, _) => return None,
    };
    let kind = match m.sent_as {
        Some(SentAs::Report) => Kind::Reported,
        Some(SentAs::Ask) => Kind::Asked,
        Some(SentAs::Tell) => Kind::Told,
        None if said.asked => Kind::Asked,
        None => Kind::Told,
    };
    Some(Event {
        at: m.created_at,
        kind,
        from: m.from.or(said.from),
        to: Some(m.agent),
        // A report says what it is in its head (`report::text`); the record's head says it already.
        text: shorten(if kind == Kind::Reported {
            said.text.trim_start_matches("Done with what you handed over: ").trim_start_matches("做完了你交代的事：")
        } else { said.text }),
        commit: None,
    })
}

struct Said<'a> {
    from: Option<String>,
    asked: bool,
    text: &'a str,
}

/// Who a message's text says sent it and what it says, from the prefixes `bridge::message` and
/// `bridge::question_text` put in front, in either language. None for a late answer.
fn said(text: &str) -> Option<Said<'_>> {
    let text = text.trim_start();
    let head: String = text.chars().take(200).collect();
    if head.starts_with('(') && head.contains(" answers your question \"") || head.starts_with('（') && head.contains("回复你之前的提问「") {
        return None;
    }
    if let Some(rest) = text.strip_prefix("(from ") && let Some(end) = rest.find(") ") {
        return Some(Said { from: Some(rest[..end].to_string()), asked: false, text: &rest[end + 2..] });
    }
    if let Some(rest) = text.strip_prefix('（') && let Some(end) = rest.find('）') && let Some(who) = rest[..end].strip_suffix("转来") {
        return Some(Said { from: Some(who.to_string()), asked: false, text: &rest[end + '）'.len_utf8()..] });
    }
    // A question: the asker may be shown as "name（title）" and a title may hold brackets, so the marker is found
    // first (in the opening line, near the start) and then the closing bracket after it.
    for (open, marker, close) in [('(', " asks you, id ask-", ')'), ('（', "问你，编号 ask-", '）')] {
        if let Some(rest) = text.strip_prefix(open) && let Some(at) = rest.find(marker)
            && at < 600 && !rest[..at].contains('\n') && let Some(end) = rest[at..].find(close) {
            let body = &rest[at + end + close.len_utf8()..];
            return Some(Said { from: Some(name_of(&rest[..at])), asked: true, text: body.trim_start() });
        }
    }
    Some(Said { from: None, asked: false, text })
}

/// The start of a saved message body: enough for its first line.
fn read_start(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut start = Vec::new();
    std::fs::File::open(path).ok()?.take(4096).read_to_end(&mut start).ok()?;
    Some(String::from_utf8_lossy(&start).into_owned())
}

/// An asker shown as "name（title）" is its name.
fn name_of(asker: &str) -> String {
    asker.split('（').next().unwrap_or(asker).trim().to_string()
}

/// Answers given with `shifu reply`, dated when the answer was saved, and the questions asked of the person
/// (`shifu ask --you`), dated when asked, and withdrawn, dated when withdrawn. The person is neither a conversation nor
/// named: `to` of such a question and of its withdrawal, and `from` of its answer, are none. An answer to the person's
/// question whose delivery was cancelled does not count (`ask_you::answered`).
fn answers(home: &Path, after: u64) -> Res<Vec<Event>> {
    // Questions first: a question and its answer in the same second keep that order (the sort is stable).
    let (mut out, mut answers) = (Vec::new(), Vec::new());
    let dir = home.join("asks");
    let Ok(files) = std::fs::read_dir(&dir) else { return Ok(out) };
    for file in files.flatten() {
        let path = file.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let ext = path.extension().and_then(|x| x.to_str());
        if ext == Some("json") && id.starts_with(crate::ask_you::PREFIX) {
            if file.metadata().is_ok_and(|m| written(&m) <= after) { continue; }
            let Ok(ask) = std::fs::read_to_string(&path) else { continue };
            let Ok(ask) = serde_json::from_str::<AskFile>(&ask) else { continue };
            if !ask.you { continue; }
            out.push(Event { at: ask.at, kind: Kind::Asked, from: ask.asker, to: None, text: crate::ask_you::printable(&shorten(&ask.question)), commit: None });
            continue;
        }
        if ext == Some("withdrawn") && id.starts_with(crate::ask_you::PREFIX) {
            if file.metadata().is_ok_and(|m| written(&m) <= after) { continue; }
            let Some(withdrawal) = crate::ask_you::withdrawal(&dir, id) else { continue };
            let Ok(ask) = std::fs::read_to_string(path.with_extension("json")) else { continue };
            let Ok(ask) = serde_json::from_str::<AskFile>(&ask) else { continue };
            if !ask.you { continue; }
            // Why it was taken back, else which question it was.
            let text = withdrawal.reason.filter(|r| !r.trim().is_empty()).unwrap_or(ask.question);
            answers.push(Event { at: withdrawal.at, kind: Kind::Withdrawn, from: ask.asker, to: None, text: crate::ask_you::printable(&shorten(&text)), commit: None });
            continue;
        }
        if ext != Some("reply") { continue; }
        let Ok(meta) = file.metadata() else { continue };
        let at = written(&meta);
        if at <= after { continue; }
        let Some(answer) = read_start(&path) else { continue };
        let Ok(ask) = std::fs::read_to_string(path.with_extension("json")) else { continue };
        let Ok(ask) = serde_json::from_str::<AskFile>(&ask) else { continue };
        if ask.you && !crate::ask_you::answered(home, &dir, id) { continue; }
        answers.push(Event {
            at,
            kind: Kind::Answered,
            from: if ask.you { None } else { Some(ask.target.unwrap_or(ask.target_title)) },
            to: ask.asker,
            text: shorten(&answer),
            commit: None,
        });
    }
    out.append(&mut answers);
    Ok(out)
}

/// The first line that says something, without a pointer to where the full text is, at most `SHOWN` characters.
fn shorten(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line = ["… (full text: ", " (full text: ", "…（全文在 ", "（全文在 ", "…（全文 ", "（全文 "].iter()
        .find_map(|p| line.find(p).map(|at| &line[..at])).unwrap_or(line).trim_end();
    if line.chars().count() <= SHOWN { line.to_string() } else { format!("{}…", line.chars().take(SHOWN).collect::<String>()) }
}

/// One event as a line of `shifu record`.
fn line(e: &Event) -> String {
    let who = |n: &Option<String>| n.clone().unwrap_or_else(|| crate::lang::tr("（未注明）", "(unnamed)").to_string());
    let when = crate::find::local_time(e.at as i64);
    let (mut from, mut to) = (who(&e.from), who(&e.to));
    // Only a question to the person (and its withdrawal) has no one it went to, and only its answer has no one it came
    // from.
    let you = || crate::lang::tr("你", "you").to_string();
    match e.kind {
        Kind::Asked | Kind::Withdrawn if e.to.is_none() => to = you(),
        Kind::Answered if e.from.is_none() => from = you(),
        _ => {}
    }
    match e.kind {
        Kind::Told => crate::trf!("{when}  {from} → {to}：{}", "{when}  {from} → {to}: {}", e.text),
        Kind::Asked => crate::trf!("{when}  {from} 问 {to}：{}", "{when}  {from} asked {to}: {}", e.text),
        Kind::Answered => crate::trf!("{when}  {from} 回答 {to}：{}", "{when}  {from} answered {to}: {}", e.text),
        Kind::Withdrawn => crate::trf!("{when}  {from} 撤回问{to}的问题：{}", "{when}  {from} withdrew its question to {to}: {}", e.text),
        Kind::Reported => crate::trf!("{when}  {from} 向 {to} 汇报：{}", "{when}  {from} reported to {to}: {}", e.text),
        Kind::Signed | Kind::SentBack => {
            let commit = e.commit.as_deref().map(|c| format!(" @{c}")).unwrap_or_default();
            if e.kind == Kind::Signed {
                crate::trf!("{when}  ✓ {from} 签字：{}{commit}", "{when}  ✓ {from} signed: {}{commit}", e.text)
            } else {
                crate::trf!("{when}  ✗ {from} 打回：{}{commit}", "{when}  ✗ {from} sent back: {}{commit}", e.text)
            }
        }
    }
}

pub fn usage() -> &'static str {
    crate::lang::tr(
        "用法: shifu record [任务名或 ID] [--all] [--json]\n  看一个任务里各对话互相交代、提问、回答和签字的记录（默认是你所在的任务，最近 30 条）",
        "usage: shifu record [task name or id] [--all] [--json]\n  what a task's conversations told and asked each other, what was answered and signed (your own task by default, the last 30)",
    )
}

/// `shifu record`: the record of a task, newest last.
pub fn cmd_record(args: &[String]) -> Res<()> {
    let (mut all, mut json, mut wanted) = (false, false, None);
    for a in args {
        match a.as_str() {
            "--all" => all = true,
            "--json" => json = true,
            other if other.starts_with("--") => return Err(usage().into()),
            other if wanted.is_none() => wanted = Some(other.to_string()),
            _ => return Err(usage().into()),
        }
    }
    let home = crate::agent::shifu_home();
    let caller = std::env::var("SHIFU_ID").ok().filter(|n| !n.is_empty());
    if wanted.is_none() && caller.is_none() {
        return Err(usage().into());
    }
    let task = crate::sign::find_task(&home, wanted.as_deref(), caller.as_deref())?;
    let events = events(&home, &task.id, &task.agents)?;
    let shown = if all { &events[..] } else { &events[events.len().saturating_sub(30)..] };
    let report = if json {
        serde_json::to_string_pretty(shown).map_err(|e| e.to_string())?
    } else if events.is_empty() {
        crate::trf!("任务「{}」还没有记录。", "Task \"{}\" has no record yet.", task.name)
    } else {
        let head = if shown.len() < events.len() {
            crate::trf!("任务「{}」最近 {} 条（共 {} 条，--all 看全部）", "Task \"{}\": the last {} of {} (--all for every one)", task.name, shown.len(), events.len())
        } else {
            crate::trf!("任务「{}」共 {} 条", "Task \"{}\": {}", task.name, events.len())
        };
        std::iter::once(head).chain(shown.iter().map(line)).collect::<Vec<_>>().join("\n")
    };
    crate::commands::write_report(|out| { use std::io::Write; writeln!(out, "{report}") })
}

#[cfg(test)]
mod tests {
    use super::*;


    /// A folder this test makes itself: `create_dir` refuses one already there, so a test's cleanup can only remove
    /// what it created, never a folder someone else left under the same name.
    fn fresh_home(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        (0..1000)
            .map(|n| crate::test_common::test_dir::root().join(format!("shifu-record-{tag}-{}-{nanos}-{n}", std::process::id())))
            .find(|dir| match std::fs::create_dir(dir) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
                Err(e) => panic!("cannot make {}: {e}", dir.display()),
            })
            .expect("a free folder name")
    }
    #[test]
    fn a_message_says_who_sent_it_in_either_language_or_in_its_from_field() {
        let said = |t: &str| said(t).map(|s| (s.from, s.asked, s.text.to_string()));
        assert_eq!(said("(from codex-a) reviewed #12"), Some((Some("codex-a".into()), false, "reviewed #12".into())));
        assert_eq!(said("（codex-a转来）审完了"), Some((Some("codex-a".into()), false, "审完了".into())));
        assert_eq!(said("(claude-b（Docs） asks you, id ask-1-2) which branch?\n\nWhen you have…"),
            Some((Some("claude-b".into()), true, "which branch?\n\nWhen you have…".into())));
        assert_eq!(said("（claude-b问你，编号 ask-1-2）哪个分支？"), Some((Some("claude-b".into()), true, "哪个分支？".into())));
        // An asker with a title, in either language, even one with brackets of its own.
        assert_eq!(said("（codex-a（Docs）问你，编号 ask-1-2）哪个分支？"), Some((Some("codex-a".into()), true, "哪个分支？".into())));
        assert_eq!(said("(codex-a（Fix login (OAuth)） asks you, id ask-1-2) which branch?"), Some((Some("codex-a".into()), true, "which branch?".into())));
        // A forwarded message that mentions a question id later on is still a forwarded message.
        assert_eq!(said("（codex-a转来）上次（问你，编号 ask-1）的事"), Some((Some("codex-a".into()), false, "上次（问你，编号 ask-1）的事".into())));
        assert_eq!(said("plain note"), Some((None, false, "plain note".into())));
        // A late answer is in the record from its reply file instead.
        assert!(said("(Docs answers your question \"which branch?\") main").is_none());
        assert!(said("（Docs回复你之前的提问「哪个分支」）main").is_none());
        let m = Message { id: "tell-1".into(), agent: "claude-b".into(), created_at: 5, text: "(from Code-reviewer2) ok".into(),
            phase: crate::inbox::Phase::Received, agent_created_at: 1, from: Some("codex-a".into()), full_text: None, sent_as: None };
        assert_eq!(message_event(m).unwrap().from.as_deref(), Some("codex-a"));
    }

    #[test]
    fn the_first_line_is_kept_without_its_pointer_to_the_full_text() {
        assert_eq!(shorten("\n  first line\nsecond"), "first line");
        assert_eq!(shorten("Re-review on #195… (full text: /h/inbox/x.md; read it first)"), "Re-review on #195");
        assert_eq!(shorten("复审 #195…（全文在 /h/inbox/x.md，先读完再处理）"), "复审 #195");
        assert_eq!(shorten("复审 #195…（全文 /h/inbox/x.md）"), "复审 #195");
        assert_eq!(shorten(&"字".repeat(200)).chars().count(), SHOWN + 1);
    }

    #[test]
    fn a_task_s_record_has_its_messages_answers_and_sign_offs_in_time_order_and_nothing_else() {
        let home = fresh_home("record");
        let write = |rel: &str, text: &str| {
            let p = home.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let msg = |id: &str, to: &str, at: u64, text: &str, phase: &str, from: Option<&str>| serde_json::json!({
            "id": id, "agent": to, "session_id": null, "pane": "%1", "cwd": "/w", "agent_created_at": 1, "created_at": at,
            "text": text, "phase": phase, "reason": null, "from": from }).to_string();
        write("inbox/claude-b/tell-1.json", &msg("tell-1", "claude-b", 30, "(from codex-a) reviewed #12: 2 issues", "received", None));
        let long = serde_json::json!({"id": "tell-2", "agent": "codex-a", "session_id": null, "pane": "%1", "cwd": "/w",
            "agent_created_at": 1, "created_at": 40, "text": "fixed b… (full text: /x; read it first)", "phase": "received",
            "reason": null, "from": "claude-b", "full_text": home.join("inbox/codex-a/full/tell-2.md")}).to_string();
        write("inbox/codex-a/full/tell-2.md", "fixed both\nand more detail");
        write("inbox/codex-a/tell-2.json", &long);
        write("inbox/claude-b/goal-t-1-9.json", &msg("goal-t-1-9", "claude-b", 10, "task note", "received", None));
        write("inbox/claude-b/tell-3.json", &msg("tell-3", "claude-b", 50, "(from codex-a) never mind", "cancelled", None));
        write("inbox/other/tell-4.json", &msg("tell-4", "other", 60, "(from stranger) unrelated", "received", None));
        write("asks/ask-1.json", r#"{"id":"ask-1","asker":"claude-b","asker_title":"claude-b","target":"codex-a","target_title":"Review","question":"q","pid":1}"#);
        write("asks/ask-1.reply", "yes, main\nmore");
        write("signoffs/t-1.jsonl", "{\"at\":20,\"by\":\"claude-b\",\"task_id\":\"t-1\",\"task\":\"T\",\"verdict\":\"approved\",\"checked\":\"tests pass\",\"commit\":\"abcdef1\"}\n");
        let members = vec!["claude-b".to_string(), "codex-a".to_string()];
        let got = events(&home, "t-1", &members).unwrap();
        let brief: Vec<(Kind, Option<&str>, Option<&str>, &str)> = got.iter()
            .map(|e| (e.kind, e.from.as_deref(), e.to.as_deref(), e.text.as_str())).collect();
        assert_eq!(&brief[..3], &[
            (Kind::Signed, Some("claude-b"), None, "tests pass"),
            (Kind::Told, Some("codex-a"), Some("claude-b"), "reviewed #12: 2 issues"),
            (Kind::Told, Some("claude-b"), Some("codex-a"), "fixed both"),
        ]);
        // The answer is dated by its reply file, so it comes last here.
        assert_eq!(brief[3], (Kind::Answered, Some("codex-a"), Some("claude-b"), "yes, main"));
        assert_eq!(got.len(), 4);
        assert_eq!(got[0].commit.as_deref(), Some("abcdef1"));

        // A report going back by itself (#366) is its own kind, without the head that says what it is.
        // It is the kind that says so, not the id: a message whose id only looks like one is told.
        let report = msg("any-id", "claude-b", 32, "(from codex-a) Done with what you handed over: merged #12", "received", Some("codex-a"));
        let looks_like = msg("report-9-9", "claude-b", 31, "(from codex-a) a report-looking id", "received", Some("codex-a"));
        let report = report.replacen('{', r#"{"sent_as":"report","#, 1);
        write("inbox/claude-b/report-1-2.json", &report);
        write("inbox/claude-b/report-9-9.json", &looks_like);
        let all = events(&home, "t-1", &members).unwrap();
        assert_eq!(all.iter().filter(|e| e.kind == Kind::Reported).count(), 1);
        assert!(all.iter().any(|e| e.kind == Kind::Told && e.text == "a report-looking id"));
        std::fs::remove_file(home.join("inbox/claude-b/report-9-9.json")).unwrap();
        // A typed tell with its own id and no "(from …)" head still counts: its sender is in the receipt.
        let bare = msg("fixed-id", "claude-b", 33, "please rebase", "received", Some("codex-a")).replacen('{', r#"{"sent_as":"tell","#, 1);
        write("inbox/claude-b/fixed-id.json", &bare);
        assert!(events(&home, "t-1", &members).unwrap().iter().any(|e| e.kind == Kind::Told && e.text == "please rebase" && e.from.as_deref() == Some("codex-a")));
        std::fs::remove_file(home.join("inbox/claude-b/fixed-id.json")).unwrap();
        let reported = events(&home, "t-1", &members).unwrap().into_iter().find(|e| e.kind == Kind::Reported).unwrap();
        assert_eq!((reported.from.as_deref(), reported.to.as_deref(), reported.text.as_str()), (Some("codex-a"), Some("claude-b"), "merged #12"));
        std::fs::remove_file(home.join("inbox/claude-b/report-1-2.json")).unwrap();

        // codex-a's name was reused by a conversation made at 35. What an outsider told the earlier codex-a (made at
        // 1) is not this task's; what passed between the earlier one and claude-b stays, as claude-b's.
        write("inbox/codex-a/tell-5.json", &msg("tell-5", "codex-a", 25, "(from stranger) old work", "received", None));
        assert_eq!(events(&home, "t-1", &members).unwrap().len(), 5);
        write("agents/codex-a.json", r#"{"created_at":35}"#);
        let got = events(&home, "t-1", &members).unwrap();
        assert_eq!(got.len(), 4);
        assert!(!got.iter().any(|e| e.from.as_deref() == Some("stranger")));
        // A question from the earlier codex-a to an outsider, answered before 35, is not this task's either.
        write("asks/ask-2.json", r#"{"id":"ask-2","asker":"codex-a","asker_title":"codex-a","target":"outsider","target_title":"O","question":"q","pid":1}"#);
        write("asks/ask-2.reply", "old answer");
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(30);
        std::fs::File::options().write(true).open(home.join("asks/ask-2.reply")).unwrap().set_modified(old).unwrap();
        assert_eq!(events(&home, "t-1", &members).unwrap().len(), 4);
        // An older question from claude-b to an outsider whose stored text was cut before the asker's marker: its
        // sender is read from the whole text.
        let cut = serde_json::json!({"id": "tell-6", "agent": "outsider", "session_id": null, "pane": "%1", "cwd": "/w",
            "agent_created_at": 1, "created_at": 50, "text": "(claude-b（A very long title that goes on… (full text: /x)", "phase": "received",
            "reason": null, "full_text": home.join("inbox/outsider/full/tell-6.md")}).to_string();
        write("inbox/outsider/full/tell-6.md", "(claude-b（A very long title that goes on and on） asks you, id ask-9-9) which build?\n\nWhen…");
        write("inbox/outsider/tell-6.json", &cut);
        let got = events(&home, "t-1", &members).unwrap();
        let asked = got.iter().find(|e| e.kind == Kind::Asked).map(|e| (e.from.as_deref(), e.to.as_deref(), e.text.as_str()));
        assert_eq!((got.len(), asked), (5, Some((Some("claude-b"), Some("outsider"), "which build?"))));
        let _ = std::fs::remove_dir_all(&home);
    }
    #[test]
    fn what_is_new_in_each_task_is_counted_from_its_own_time_and_old_files_are_not_read() {
        let home = fresh_home("new");
        let write = |rel: &str, text: &str| {
            let p = home.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let msg = |id: &str, to: &str, at: u64, from: &str| serde_json::json!({
            "id": id, "agent": to, "session_id": null, "pane": "%1", "cwd": "/w", "agent_created_at": 1, "created_at": at,
            "text": format!("(from {from}) note {id}"), "phase": "received", "reason": null, "from": from }).to_string();
        write("tasks.json", r#"{"tasks":[{"id":"t-1","agents":["claude-b","codex-a"]},{"id":"t-2","agents":["other"]},{"id":"t-3","agents":["third"]}]}"#);
        write("inbox/claude-b/tell-1.json", &msg("tell-1", "claude-b", 30, "codex-a"));
        write("inbox/codex-a/tell-2.json", &msg("tell-2", "codex-a", 40, "claude-b"));
        write("inbox/other/tell-3.json", &msg("tell-3", "other", 60, "stranger"));
        write("signoffs/t-1.jsonl", "{\"at\":50,\"by\":\"claude-b\",\"task_id\":\"t-1\",\"task\":\"T\",\"verdict\":\"approved\",\"checked\":\"ok\"}\n");
        let since = |pairs: &[(&str, u64)]| pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect::<BTreeMap<_, _>>();
        let counts = new_counts(&home, &since(&[("t-1", 35), ("t-2", 0), ("gone", 0)])).unwrap();
        // t-1: the tell at 40 and the sign-off at 50; t-2: everything; t-3 was not asked; a task no longer listed is left out.
        assert_eq!(counts, [("t-1".to_string(), 2), ("t-2".to_string(), 1)].into_iter().collect());
        assert_eq!(new_counts(&home, &since(&[("t-1", 50)])).unwrap()["t-1"], 0);
        // A file last written at or before the mark is not read at all.
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(36);
        std::fs::File::options().write(true).open(home.join("inbox/codex-a/tell-2.json")).unwrap().set_modified(old).unwrap();
        assert_eq!(new_counts(&home, &since(&[("t-1", 36)])).unwrap()["t-1"], 1);
        assert_eq!(events(&home, "t-1", &["claude-b".into(), "codex-a".into()]).unwrap().len(), 3, "the whole record still reads every file");
        // A sign-off history last written before a task's mark is not read: a broken old line does not stop the count,
        // and one task that cannot be read leaves the others counted.
        write("signoffs/t-2.jsonl", "{broken\n");
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(55);
        std::fs::File::options().write(true).open(home.join("signoffs/t-2.jsonl")).unwrap().set_modified(old).unwrap();
        assert_eq!(new_counts(&home, &since(&[("t-1", 35), ("t-2", 56)])).unwrap(), [("t-1".to_string(), 2), ("t-2".to_string(), 1)].into_iter().collect());
        assert_eq!(new_counts(&home, &since(&[("t-1", 35), ("t-2", 50)])).unwrap(), [("t-1".to_string(), 2)].into_iter().collect());
        assert!(events(&home, "t-2", &["other".into()]).is_err(), "the whole record still checks it");
        // A history that cannot be looked at is an error, not "nothing new": t-2 is left out, t-1 still counted.
        use std::os::unix::fs::PermissionsExt;
        let dir = home.join("signoffs");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o600)).unwrap();
        let blocked = std::fs::metadata(dir.join("t-2.jsonl")).is_err();
        if blocked {
            assert!(unread(&home, "t-2", 56, 3).is_err());
            assert_eq!(new_counts(&home, &since(&[("t-1", 35), ("t-2", 56)])).unwrap().get("t-2"), None);
        }
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn one_count_reads_the_inbox_once_for_every_task_and_counts_as_each_task_alone_would() {
        let home = fresh_home("once");
        let write = |rel: &str, text: &str, at: u64| {
            let p = home.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(at)).unwrap();
        };
        // Eight tasks of two conversations each; every message goes from one task's conversation to the next task's,
        // so it belongs to two tasks. Files are last written at 100..=339, each a second after it was sent.
        let tasks = 8u64;
        let list: Vec<_> = (0..tasks).map(|t| serde_json::json!({"id": format!("t-{t}"), "agents": [format!("a{t}"), format!("b{t}")]})).collect();
        write("tasks.json", &serde_json::json!({"tasks": list}).to_string(), 1);
        let files = 240u64;
        for i in 0..files {
            let (t, u) = (i % tasks, (i + 1) % tasks);
            let (to, from) = (format!("a{u}"), format!("b{t}"));
            let kind = ["tell", "report", "ask"][(i % 3) as usize];
            let phase = if i % 17 == 0 { "cancelled" } else { "received" };
            write(&format!("inbox/{to}/m-{i}.json"), &serde_json::json!({"id": format!("m-{i}"), "agent": to, "session_id": null,
                "pane": "%1", "cwd": "/w", "agent_created_at": 0, "created_at": 99 + i, "text": format!("(from {from}) note {i}"),
                "phase": phase, "reason": null, "from": from, "sent_as": kind}).to_string(), 100 + i);
        }
        // Answers, between two tasks' conversations, saved at 150 and 300.
        for (n, at) in [(1u64, 150u64), (2, 300)] {
            write(&format!("asks/ask-{n}.json"), &format!(r#"{{"id":"ask-{n}","asker":"a{n}","asker_title":"a{n}","target":"b{}","target_title":"T","question":"q","pid":1}}"#, n + 3), 1);
            write(&format!("asks/ask-{n}.reply"), "an answer", at);
        }
        write("signoffs/t-2.jsonl", "{\"at\":250,\"by\":\"a2\",\"task_id\":\"t-2\",\"task\":\"T\",\"verdict\":\"approved\",\"checked\":\"ok\"}\n", 250);
        // Each task its own mark, the earliest at 160: 61 files were last written by then (100..=160) and are not read at all.
        let since: BTreeMap<String, u64> = (0..tasks).map(|t| (format!("t-{t}"), 160 + 20 * t)).collect();
        INBOX_READS.with(|n| n.set(0));
        let counts = new_counts(&home, &since).unwrap();
        assert_eq!(INBOX_READS.with(|n| n.get()), (files - 61) as usize, "each inbox file newer than the earliest mark is read once, not once per task");
        // The same counts as each task's own record gives from its own mark.
        for t in 0..tasks {
            let id = format!("t-{t}");
            let alone = events_after(&home, &id, &[format!("a{t}"), format!("b{t}")], since[&id]).unwrap().len();
            assert_eq!(counts[&id], alone, "{id}");
        }
        // And the counts the per-task walk before #425 gave on this home, so the shared read changes no number.
        let expect = |n: [usize; 8]| n.iter().enumerate().map(|(t, &n)| (format!("t-{t}"), n)).collect::<BTreeMap<_, _>>();
        assert_eq!(counts, expect([43, 36, 34, 28, 22, 19, 13, 9]));
        // A file that arrives, one that changes and one that is removed are seen by the next count.
        let before = counts["t-0"];
        write("inbox/a0/late.json", &serde_json::json!({"id": "late", "agent": "a0", "session_id": null, "pane": "%1", "cwd": "/w",
            "agent_created_at": 0, "created_at": 400, "text": "(from b7) late", "phase": "received", "reason": null, "from": "b7"}).to_string(), 400);
        assert_eq!(new_counts(&home, &since).unwrap()["t-0"], before + 1);
        write("inbox/a0/late.json", &serde_json::json!({"id": "late", "agent": "a0", "session_id": null, "pane": "%1", "cwd": "/w",
            "agent_created_at": 0, "created_at": 400, "text": "(from b7) late", "phase": "cancelled", "reason": null, "from": "b7"}).to_string(), 401);
        assert_eq!(new_counts(&home, &since).unwrap()["t-0"], before);
        std::fs::remove_file(home.join("inbox/a1/m-232.json")).unwrap();
        let after = new_counts(&home, &since).unwrap();
        assert_eq!(after, expect([42, 35, 34, 28, 22, 19, 13, 9]));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_withdrawn_question_reads_as_taken_back_from_the_person() {
        let e = Event { at: 0, kind: Kind::Withdrawn, from: Some("claude-b".into()), to: None, text: "Settled in #510".into(), commit: None };
        let shown = line(&e);
        assert!(shown.contains("claude-b") && shown.contains("Settled in #510")
            && (shown.contains("withdrew its question to you") || shown.contains("撤回问你的问题")), "{shown}");
        assert!(weight(Kind::Answered) < weight(Kind::Withdrawn) && weight(Kind::Withdrawn) < weight(Kind::Asked));
    }

    #[test]
    fn the_catch_up_line_counts_everything_unread_and_names_where_work_ended_first() {
        let home = fresh_home("unread");
        let write = |rel: &str, text: &str| {
            let p = home.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write("tasks.json", r#"{"tasks":[{"id":"t-1","agents":["claude-b","codex-a"]}]}"#);
        // More than the record popover's 200: the line still counts them all and finds the one send-back.
        for i in 0..250u64 {
            let at = 100 + i;
            write(&format!("inbox/claude-b/tell-{i}.json"), &serde_json::json!({
                "id": format!("tell-{i}"), "agent": "claude-b", "session_id": null, "pane": "%1", "cwd": "/w", "agent_created_at": 1,
                "created_at": at, "text": format!("(from codex-a) note {i}"), "phase": "received", "reason": null, "from": "codex-a",
                "sent_as": if i == 7 { "report" } else { "tell" } }).to_string());
        }
        write("signoffs/t-1.jsonl", "{\"at\":90,\"by\":\"codex-a\",\"task_id\":\"t-1\",\"task\":\"T\",\"verdict\":\"changes\",\"checked\":\"two issues\"}\n{\"at\":101,\"by\":\"codex-a\",\"task_id\":\"t-1\",\"task\":\"T\",\"verdict\":\"changes\",\"checked\":\"one more\"}\n");
        let got = unread(&home, "t-1", 95, 3).unwrap();
        assert_eq!(got.total, 251);
        let shown: Vec<_> = got.events.iter().map(|e| (e.kind, e.text.as_str())).collect();
        assert_eq!(shown, vec![(Kind::SentBack, "one more"), (Kind::Reported, "note 7"), (Kind::Told, "note 249")]);
        assert_eq!(unread(&home, "t-1", 400, 3).unwrap().total, 0);
        let _ = std::fs::remove_dir_all(&home);
    }

}
