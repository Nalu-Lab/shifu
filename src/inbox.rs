//! Durable input for a desktop conversation. Native input stays on the same pane.
use crate::agent::{Agent, Kind, Res, now_secs};
use crate::app_session::{FileStamp, write_atomic};
use crate::status::Status;
use crate::tmux::Tmux;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Queued,
    Delivering,
    Written,
    Received,
    Unknown,
    Cancelled,
}

/// The last delivery check that held the first queued message. Only these labels reach status.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueWait {
    Approval,
    Starting,
    Exited,
    Composer,
    Scrolled,
    InputBusy,
    Welcome,
    Session,
    Target,
    Unavailable,
    #[serde(other)]
    Unchecked,
}

impl QueueWait {
    pub fn description(self) -> &'static str {
        self.description_in(crate::lang::english())
    }

    /// `description` in a given language: the desktop window has its own language choice.
    pub fn description_in(self, english: bool) -> &'static str {
        let (zh, en) = match self {
            Self::Approval => ("对话正在等待批准", "the conversation needs approval"),
            Self::Starting => ("对话正在启动", "the conversation is starting"),
            Self::Exited => ("对话已结束", "the conversation has ended"),
            Self::Composer => ("输入框里有草稿，或 Shifu 无法识别输入框", "the input box has a draft or could not be recognized"),
            Self::Scrolled => ("终端正停在往回翻看的位置，回到最新输出后送进去", "the terminal is scrolled back; it goes in once the terminal is back at the latest output"),
            Self::InputBusy => ("窗格正在接收其他输入", "the pane is busy receiving other input"),
            Self::Welcome => ("Codex 的欢迎输入框尚未就绪", "the Codex welcome prompt is not ready"),
            Self::Session => ("正在等待 Codex 确认上一条消息的会话", "Codex has yet to identify the session for the previous message"),
            Self::Target => ("目标窗格尚未就绪", "the target pane is not ready"),
            Self::Unavailable => ("上次投递检查未能完成", "the last delivery check could not finish"),
            Self::Unchecked => ("投递程序尚未记录原因", "the inbox worker has yet to report a reason"),
        };
        if english { en } else { zh }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Queued {
    pub count: usize,
    pub oldest: u64,
    pub reason: QueueWait,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Input {
    pub id: String,
    pub agent: String,
    pub session_id: Option<String>,
    /// Only explicit replies are bound to a particular wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_id: Option<String>,
    /// The Codex transcript whose question tools were checked before queuing this reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_log: Option<FileStamp>,
    /// The Codex process at the welcome prompt, before it has a native session ID. A respawn can reuse the pane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_pane_pid: Option<u32>,
    pub pane: String,
    pub cwd: String,
    pub agent_created_at: u64,
    pub created_at: u64,
    #[serde(default)]
    pub queued_at_ns: u64,
    pub text: String,
    pub phase: Phase,
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_wait: Option<QueueWait>,
    #[serde(default)]
    pub expires_at: Option<u64>,
    #[serde(default)]
    pub stop_file: Option<PathBuf>,
    #[serde(default)]
    pub transcript: Option<PathBuf>,
    #[serde(default)]
    pub transcript_offset: u64,
    #[serde(default)]
    pub transcript_scanned: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_receipt_end: Option<u64>,
    /// A long or multi-line message is saved here and `text` is a one-line pointer to it. Agents fold a long
    /// paste into a placeholder such as `[Pasted text #4]`, which can never match the composer check, so the
    /// message used to sit unsent in the input box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_text: Option<PathBuf>,
    /// The conversation that sent it (`shifu tell`/`ask` from inside Shifu, #359), for the task record. Older
    /// messages say it only in their text ("(from X)", "（X转来）").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// What kind of message it is, kept apart from its id (#366): a caller may pick any id for a queued tell, and
    /// only a `shifu tell` hands work over that reports back. None for an older message or a plain one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_as: Option<SentAs>,
    /// When `from` was made, read as the message was queued: a later conversation given the same name before this
    /// one is taken is not its sender (#366).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_created_at: Option<u64>,
    /// The prompt hook has matched this message to a turn already (`acknowledge`), so a later prompt with the same
    /// text is not it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hook_claimed: bool,
    /// How many turns of its session had ended when it was written into the conversation (`turns_ended`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns_ended: Option<u64>,
}

impl Input {
    /// Who wrote it. The person: a reply from its row or the Answer drawer, or a `shifu tell` or `shifu ask` from
    /// outside Shifu that names no sender. Any other message is another conversation's, or a note of Shifu's own. The
    /// answer to a question is the person's too, but it names that question and says nothing about a newer one.
    fn writer(&self) -> Writer {
        if crate::ask_you::question_of(&self.id, self.sent_as).is_some() { return Writer::Answer }
        if self.wait_id.is_some() || (self.from.is_none() && self.sent_as.is_some()) { return Writer::Person }
        if self.sent_as == Some(SentAs::Ask) { Writer::Asker } else { Writer::Other }
    }
}

/// Who wrote a queued message (`Input::writer`). Of several messages in the same words, the first of these (`writer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Writer {
    Person,
    /// The person, as the answer to a question of `shifu ask --you`.
    Answer,
    /// Another conversation, with `shifu ask`: it waits for the reply.
    Asker,
    /// Another conversation in any other way, or Shifu itself: it only tells something, and the reply goes to nobody.
    Other,
}

/// What a message from another conversation is (#366).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentAs {
    /// `shifu tell`: work handed over; the turn it starts reports back.
    Tell,
    /// `shifu ask`: answered with `shifu reply`, not reported.
    Ask,
    /// A report going back (`report::report_back`); it never starts one of its own.
    Report,
}

/// Longest message the queue takes; a longer one has to be saved elsewhere and pointed at.
pub const MAX_TEXT: usize = 16 * 1024;

/// Longest message typed into a composer as it is; anything longer, or with a line break, goes by file.
const TYPED_LIMIT: usize = 200;

fn pointer(text: &str, file: &Path) -> Res<String> {
    pointer_in(text, file, crate::lang::english())
}

/// The one-line pointer in either language. It stays under `TYPED_LIMIT` (it is typed into the composer and
/// matched there): the quoted start of the message gets what the note and the path leave, up to 60 characters.
/// A path too long even for the bare note gets a shorter note; one too long for that is refused, before anything
/// is stored, rather than typing an oversized line.
fn pointer_in(text: &str, file: &Path, english: bool) -> Res<String> {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let path = file.display();
    let notes = if english {
        [format!("… (full text: {path}; read it first)"), format!("… (full text: {path})")]
    } else {
        [format!("…（全文在 {path}，先读完再处理）"), format!("…（全文 {path}）")]
    };
    let Some(note) = notes.into_iter().find(|n| n.chars().count() + 1 < TYPED_LIMIT) else {
        return Err(crate::trf!("消息的存放路径太长，没法在输入框里指向它：{path}", "The path to the saved message is too long to point at from the input box: {path}"));
    };
    let room = (TYPED_LIMIT - 1 - note.chars().count()).min(60);
    let head: String = first.chars().take(room).collect();
    Ok(format!("{head}{note}"))
}

/// Where a long message is saved, relative to its conversation's inbox: `<id>.md` as before for an id of up to 24
/// characters; a longer id gets a short name (its first 16 characters and a hash of the whole) in `full/`, so the
/// path, and with it the pointer, stays short (`pointer_in`). Ids cannot contain `/`, so nothing in `full/` can be
/// another message's `<id>.md`. Read back through `Input::full_text`.
fn body_file(id: &str) -> PathBuf {
    if id.len() <= 24 {
        return PathBuf::from(format!("{id}.md"));
    }
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    Path::new("full").join(format!("{}-{hash:016x}.md", &id[..16]))
}

/// What the sender wrote, whether it was typed or saved to a file.
pub fn original_text(input: &Input) -> Res<String> {
    match &input.full_text {
        Some(file) => fs::read_to_string(file).map_err(|e| format!("message file {}: {e}", file.display())),
        None => Ok(input.text.clone()),
    }
}

fn directory(home: &Path, agent: &str) -> Res<PathBuf> {
    if !crate::agent::is_safe_name(agent) {
        return Err("invalid conversation name".into());
    }
    Ok(home.join("inbox").join(agent))
}
fn path(home: &Path, agent: &str, id: &str) -> Res<PathBuf> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Err("message id must contain 1-80 letters, digits, underscores or hyphens".into());
    }
    Ok(directory(home, agent)?.join(format!("{id}.json")))
}
fn lock(dir: &Path) -> Res<File> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    crate::agent::lock_in(dir)
}
fn read(path: &Path) -> Res<Input> {
    let data = crate::app_session::read_bounded_record(path, 64 * 1024, "input record too large").map_err(|e| e.to_string())?;
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}
fn save(path: &Path, input: &Input) -> Res<()> {
    write_atomic(
        path,
        &serde_json::to_string(input).map_err(|e| e.to_string())?,
    )
}
fn matches(input: &Input, agent: &Agent) -> bool {
    same_conversation(input, agent) && agent.pane_id.as_deref() == Some(input.pane.as_str())
}

fn pane_pid(tmux: &Tmux, pane: &str) -> Res<u32> {
    let out = tmux.run(["display-message", "-p", "-t", pane, "#{pane_pid}"])?;
    out.parse::<u32>().ok().filter(|&pid| pid > 0).ok_or_else(|| format!("tmux could not identify the process in pane {pane}"))
}

pub fn enqueue(
    home: &Path,
    agent: &Agent,
    id: &str,
    text: &str,
    expires_at: Option<u64>,
    stop_file: Option<&Path>,
) -> Res<Input> {
    enqueue_input(home, agent, id, text, expires_at, stop_file, None, None, None, None)
}

/// `enqueue`, recording the conversation that sends it (#359).
pub fn enqueue_from(home: &Path, agent: &Agent, id: &str, text: &str, from: Option<&str>, expires_at: Option<u64>,
                    stop_file: Option<&Path>) -> Res<Input> {
    enqueue_input(home, agent, id, text, expires_at, stop_file, None, from, None, None)
}

/// `enqueue_from`, saying what kind of message it is (#366).
#[allow(clippy::too_many_arguments)]
pub fn enqueue_sent(home: &Path, agent: &Agent, id: &str, text: &str, from: Option<&str>, sent_as: SentAs,
                    expires_at: Option<u64>, stop_file: Option<&Path>) -> Res<Input> {
    enqueue_input(home, agent, id, text, expires_at, stop_file, None, from, Some(sent_as), None)
}

/// A task introduction may already have a receipt even when the membership index was not saved.
/// Check matching historical IDs under the same inbox lock used to create a new receipt.
pub fn enqueue_introduction(home: &Path, agent: &Agent, task_id: &str, text: &str) -> Res<Input> {
    let prefix = format!("goal-{task_id}-");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let id = format!("{prefix}{}", stamp.as_nanos());
    enqueue_input(home, agent, &id, text, None, None, Some(&prefix), None, None, None)
}

fn previous_introduction(dir: &Path, prefix: &str, agent: &Agent, startup_pane_pid: Option<u32>, text: &str) -> Res<Option<Input>> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let p = entry.path();
        let Some(id) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")) else { continue };
        if !id.starts_with(prefix) { continue; }
        let old = read(&p)?;
        if old.wait_id.is_none() && old.id == id && same_conversation(&old, agent) && old.startup_pane_pid == startup_pane_pid
            && original_text(&old).is_ok_and(|t| t == text) && old.expires_at.is_none() && old.stop_file.is_none()
        {
            return Ok(Some(old));
        }
    }
    Ok(None)
}

pub fn active_reply(agent: &Agent, wait_id: &str) -> bool {
    use crate::status::WaitKind;
    matches!(agent.kind, Kind::Codex | Kind::Claude)
        && agent.status == Status::NeedsReply
        // A Stop without a current closing line can leave the previous turn's last_message on screen.
        && agent.waiting_for.as_deref().is_some_and(|line| !line.trim().is_empty())
        && agent.wait.current.as_ref().is_some_and(|wait| {
            wait.event == "Stop" && matches!(wait.kind, WaitKind::TurnQuestion | WaitKind::TurnDone) && wait.id == wait_id
        })
}

pub struct ReplyTarget<'a> {
    pub session_id: &'a str,
    pub pane: &'a str,
    pub wait_id: &'a str,
    pub codex_log: Option<(PathBuf, FileStamp)>,
}

/// The request id identifies a retry. A different request cannot claim the same wait.
pub fn enqueue_reply(home: &Path, agent: &Agent, id: &str, text: &str, target: ReplyTarget<'_>) -> Res<Input> {
    if target.session_id.trim().is_empty() || target.pane.trim().is_empty() || target.wait_id.trim().is_empty()
        || agent.session_id.as_deref() != Some(target.session_id) || agent.pane_id.as_deref() != Some(target.pane)
        || !matches!(agent.kind, Kind::Claude | Kind::Codex)
    {
        return Err("stale_wait".into());
    }
    enqueue_input(home, agent, id, text, None, None, None, None, None, Some(target))
}

#[allow(clippy::too_many_arguments)]
fn enqueue_input(home: &Path, agent: &Agent, id: &str, text: &str, expires_at: Option<u64>,
                 stop_file: Option<&Path>, introduction_prefix: Option<&str>, from: Option<&str>,
                 sent_as: Option<SentAs>, reply: Option<ReplyTarget<'_>>) -> Res<Input> {
    if !matches!(agent.kind, Kind::Codex | Kind::Claude) {
        return Err("queued input currently supports Codex and Claude conversations".into());
    }
    let answer = crate::ask_you::question_of(id, sent_as).is_some();
    // Being woken for its saved conversation: what `tell` and `ask` send is that conversation's, and held until it is proven
    // back. The proof may also have come since `agent` was read; the record says so before the wake is over. Nothing else
    // waits like this: a late answer finds the asker by its name only (#642).
    let waking = matches!(sent_as, Some(SentAs::Tell | SentAs::Ask)) && agent.status == Status::Starting && agent.named_session().is_some()
        && (crate::app_session::wake::pending(home, &agent.name) || current_conversation(home, &agent.name).is_ok_and(|now| {
            now.created_at == agent.created_at && now.session_id == agent.session_id
                && matches!(now.status, Status::Running | Status::Idle | Status::NeedsReply)
        }));
    if reply.is_none() && !matches!(
        agent.status,
        Status::Running | Status::Idle | Status::NeedsReply
    )
        // The answer to a question is taken here too, and held until the approval is over or the start is done.
        && !(answer && matches!(agent.status, Status::NeedsApproval | Status::Starting))
        && !waking
    {
        return Err("conversation cannot receive queued input in its current state".into());
    }
    if text.trim().is_empty()
        || text.len() > MAX_TEXT
        || text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(
            "message must be nonempty text, at most 16 KiB, without terminal control characters"
                .into(),
        );
    }
    let session_id = agent.session_id.as_ref().filter(|id| !id.is_empty()).cloned();
    let pane = agent.pane_id.clone().ok_or("conversation has no pane")?;
    let startup_pane_pid = if session_id.is_none() {
        let tmux = Tmux::from_env();
        if agent.kind != Kind::Codex || agent.status != Status::Idle || !crate::bridge::codex_welcome(&tmux, &pane) {
            return Err("conversation has no native session yet".into());
        }
        Some(pane_pid(&tmux, &pane)?)
    } else {
        None
    };
    if stop_file.is_some_and(|p| !p.is_absolute()) {
        return Err("stop file must be absolute".into());
    }
    let dest = path(home, &agent.name, id)?;
    let dir = dest.parent().unwrap();
    let _lock = lock(dir)?;
    if let Some(target) = &reply {
        let wait = target.wait_id;
        let current = current_conversation(home, &agent.name).map_err(|_| "stale_wait")?;
        if current.name != agent.name || current.created_at != agent.created_at || current.cwd != agent.cwd
            || current.kind != agent.kind || current.session_id != agent.session_id || current.pane_id != agent.pane_id
        {
            return Err("stale_wait".into());
        }
        // Acknowledgement can be lost after the agent has already moved on.
        if dest.try_exists().map_err(|e| e.to_string())? {
            let old = read(&dest)?;
            return if old.id == id && matches(&old, &current) && old.wait_id.as_deref() == Some(wait)
                && original_text(&old)? == text
            {
                Ok(old)
            } else {
                Err("message id already belongs to different input".into())
            };
        }
        if !active_reply(&current, wait) || (current.kind == Kind::Codex && !target.codex_log.as_ref()
            .is_some_and(|(path, stamp)| FileStamp::read(path).is_ok_and(|now| now == *stamp))) {
            return Err("stale_wait".into());
        }
        let mut claimed = false;
        scan_inputs(home, &agent.name, |_, row| {
            claimed |= same_conversation(&row, &current) && row.wait_id.as_deref() == Some(wait)
                && row.phase != Phase::Cancelled;
        })?;
        if claimed {
            return Err("already_answered".into());
        }
    }
    if let Some(prefix) = introduction_prefix
        && let Some(old) = previous_introduction(dir, prefix, agent, startup_pane_pid, text)?
    {
        return Ok(old);
    }
    if dest.exists() {
        let old = read(&dest)?;
        return if old.wait_id.is_none() && matches(&old, agent)
            && old.startup_pane_pid == startup_pane_pid
            && original_text(&old)? == text
            && old.expires_at == expires_at
            && old.stop_file.as_deref() == stop_file
        {
            Ok(old)
        } else {
            Err("message id already belongs to different input".into())
        };
    }
    let (typed, full_text) = if text.contains('\n') || text.chars().count() > TYPED_LIMIT {
        let file = dir.join(body_file(id));
        // The pointer first: a path too long to point at stores nothing.
        let pointer = pointer(text, &file)?;
        // Never replace a body another message points at (a hash collision, or a file left behind).
        if file.exists() && fs::read_to_string(&file).ok().as_deref() != Some(text) {
            return Err(format!("{} already holds another message; nothing was queued", file.display()));
        }
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create {} failed: {e}", parent.display()))?;
        }
        write_atomic(&file, text)?;
        (pointer, Some(file))
    } else {
        (text.to_string(), None)
    };
    let wait_id = reply.as_ref().map(|target| target.wait_id.to_owned());
    let (transcript, checked_log) = match reply.and_then(|target| target.codex_log) {
        Some((path, stamp)) => (Some(path), Some(stamp)),
        None => (session_id.as_deref().and_then(|id| delivery_transcript(home, agent, id)), None),
    };
    let transcript_offset = transcript
        .as_ref()
        .and_then(|p| p.metadata().ok())
        .map_or(0, |m| m.len());
    let input = Input {
        id: id.into(),
        agent: agent.name.clone(),
        session_id,
        wait_id,
        checked_log,
        startup_pane_pid,
        pane,
        cwd: agent.cwd.clone(),
        agent_created_at: agent.created_at,
        created_at: now_secs(),
        queued_at_ns: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64,
        text: typed,
        phase: Phase::Queued,
        reason: None,
        queue_wait: None,
        expires_at,
        stop_file: stop_file.map(Path::to_path_buf),
        transcript,
        transcript_offset,
        transcript_scanned: transcript_offset,
        native_receipt_end: None,
        full_text,
        from: from.map(str::to_string),
        sent_as,
        from_created_at: from.filter(|_| sent_as.is_some()).and_then(|from| crate::report::load(home, from)).map(|a| a.created_at),
        hook_claimed: false,
        turns_ended: None,
    };
    save(&dest, &input)?;
    Ok(input)
}

/// Public list projection: never expose native transcript locations or full message bodies.
#[derive(Clone, Debug, Serialize)]
pub struct ReceiptSummary {
    pub id: String,
    pub summary: String,
    pub created_at: u64,
    pub phase: Phase,
}

impl From<Input> for ReceiptSummary {
    fn from(input: Input) -> Self {
        let text = original_text(&input).unwrap_or_else(|_| input.text.clone());
        let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut summary: String = compact.chars().take(120).collect();
        if compact.chars().count() > 120 { summary.push('…'); }
        Self { id: input.id, summary, created_at: input.created_at, phase: input.phase }
    }
}

fn current_conversation(home: &Path, name: &str) -> Res<Agent> {
    directory(home, name)?;
    let data = fs::read(home.join("agents").join(format!("{name}.json")))
        .map_err(|_| "conversation no longer exists".to_string())?;
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}

fn same_agent(input: &Input, agent: &Agent) -> bool {
    input.agent == agent.name && input.agent_created_at == agent.created_at && input.cwd == agent.cwd
}

// Agent deletion preserves inbox history. Resume preserves the native session but can change pane.
fn same_conversation(input: &Input, agent: &Agent) -> bool {
    same_agent(input, agent) && input.session_id == agent.session_id
}

/// An untouched message belongs to its saved session, even when waking it needs a new
/// pane. A reply bound to a wait or a welcome prompt remains tied to the original pane.
fn follows_wake(input: &Input, agent: &Agent) -> bool {
    input.phase == Phase::Queued && input.session_id.is_some() && input.wait_id.is_none()
        && input.startup_pane_pid.is_none() && same_conversation(input, agent)
}

fn visible_receipt(input: &Input, agent: &Agent) -> bool {
    visible_with_pid(input, agent, || pane_pid(&Tmux::from_env(), &input.pane).ok())
}

fn visible_with_pid(input: &Input, agent: &Agent, pid: impl FnOnce() -> Option<u32>) -> bool {
    same_conversation(input, agent) && (input.session_id.is_some()
        || (agent.pane_id.as_deref() == Some(input.pane.as_str())
            && input.startup_pane_pid.is_some_and(|expected| pid() == Some(expected))))
}

/// The delivery worker checks the front of the FIFO. A legacy FIFO can be in ID order,
/// so use the earliest creation time across the queue for the age of the warning.
pub fn queued(home: &Path, agent: &Agent, pane_pid: Option<i32>) -> Res<Option<Queued>> {
    let mut count = 0;
    let mut oldest = u64::MAX;
    let mut first: Option<Input> = None;
    scan_inputs(home, &agent.name, |_, input| {
        if input.phase == Phase::Queued
            && visible_with_pid(&input, agent, || pane_pid.and_then(|pid| u32::try_from(pid).ok()))
        {
            count += 1;
            oldest = oldest.min(input.created_at);
            if first.as_ref().is_none_or(|oldest| fifo_key(&input) < fifo_key(oldest)) {
                first = Some(input);
            }
        }
    })?;
    Ok(first.map(|input| Queued {
        count,
        oldest,
        reason: input.queue_wait.unwrap_or(QueueWait::Unchecked),
    }))
}

/// How many messages to `agent` have not reached it: queued, being delivered, or written into it with no receipt
/// and no turn known to have ended since. One queued before its session had an id counts too.
pub(crate) fn undelivered(home: &Path, agent: &Agent) -> Res<usize> {
    let mut count = 0;
    scan_inputs(home, &agent.name, |_, input| {
        let its_own = same_agent(&input, agent) && (input.session_id.is_none() || input.session_id == agent.session_id);
        count += usize::from(its_own && match input.phase {
            Phase::Queued | Phase::Delivering => true,
            Phase::Written => {
                let now = turns_ended(home, &agent.name, agent.session_id.as_deref());
                !matches!((input.turns_ended, now), (Some(then), Some(now)) if then < now)
            }
            _ => false,
        });
    })?;
    Ok(count)
}

fn note_wait(dest: &Path, input: &mut Input, why: QueueWait) -> Res<()> {
    if input.queue_wait != Some(why) {
        input.queue_wait = Some(why);
        save(dest, input)?;
    }
    Ok(())
}

/// Recent receipts for the current conversation, newest first; no transcript access.
pub fn recent(home: &Path, name: &str) -> Res<Vec<ReceiptSummary>> {
    let agent = current_conversation(home, name)?;
    let mut rows: Vec<Input> = inputs(home, name)?.into_iter().map(|(_, row)| row)
        .filter(|row| visible_receipt(row, &agent)).collect();
    rows.sort_by(|a, b| {
        let time = |row: &Input| if row.queued_at_ns == 0 {
            row.created_at.saturating_mul(1_000_000_000)
        } else { row.queued_at_ns };
        (time(b), &b.id).cmp(&(time(a), &a.id))
    });
    Ok(rows.into_iter().take(30).map(ReceiptSummary::from).collect())
}

/// Desktop cancellation is scoped to the currently visible conversation identity.
pub fn cancel_current(home: &Path, name: &str, id: &str) -> Res<ReceiptSummary> {
    cancel_checked(home, name, id, |input| {
        if visible_receipt(input, &current_conversation(home, name)?) {
            Ok(())
        } else {
            Err("message belongs to an earlier conversation".into())
        }
    }).map(ReceiptSummary::from)
}

/// Whether a message with this id was ever queued to `agent` (its receipt is on disk).
pub fn has_receipt(home: &Path, agent: &str, id: &str) -> bool {
    path(home, agent, id).is_ok_and(|p| p.exists())
}

pub fn receipt(home: &Path, agent: &str, id: &str) -> Res<Input> {
    read(&path(home, agent, id)?)
}

/// Called only when a wake failed before this request enqueued anything. A previous
/// attempt with a fixed id may still be waiting or may already have been written.
pub(crate) fn submission_status(home: &Path, agent: &str, id: &str) -> String {
    let existing = path(home, agent, id).and_then(|p| match p.try_exists() {
        Ok(false) => Ok(None),
        Ok(true) => read(&p).map(Some),
        Err(e) => Err(e.to_string()),
    });
    let input = match existing {
        Ok(None) => return crate::lang::tr("本次消息未入队。", "Not queued.").to_owned(),
        Ok(Some(input)) if input.agent == agent && input.id == id => input,
        _ => return crate::lang::tr("无法核对原消息编号，请先查看收件记录。", "Could not verify the previous message. Check its receipt first.").to_owned(),
    };
    let status = match input.phase {
        Phase::Queued => crate::lang::tr("已排队", "Queued"),
        Phase::Delivering | Phase::Written | Phase::Unknown => crate::lang::tr("送达未确认", "Delivery unconfirmed"),
        Phase::Received => crate::lang::tr("已收到", "Received"),
        Phase::Cancelled => crate::lang::tr("已取消", "Cancelled"),
    };
    crate::trf!("原消息编号 {id} 的状态为「{status}」。请先查看 shifu inbox {agent} {id}。", "Previous message {id} is marked “{status}”. Check shifu inbox {agent} {id} first.")
}

/// A deleted conversation leaves receipts behind, but the pump will never visit it again.
/// Settle only the original guarded reply, under the same lock as a concurrent delivery.
pub fn reply_status(home: &Path, name: &str, id: &str) -> Res<Phase> {
    let dest = path(home, name, id)?;
    let _lock = lock(dest.parent().unwrap())?;
    let mut input = read(&dest)?;
    let answer = crate::ask_you::question_of(&input.id, input.sent_as).is_some();
    if (input.wait_id.is_none() && !answer) || input.agent != name || input.id != id {
        return Err("invalid_reply".into());
    }
    if matches!(input.phase, Phase::Queued | Phase::Delivering | Phase::Written)
        && !current_conversation(home, name).is_ok_and(|agent| matches(&input, &agent))
    {
        input.phase = if input.phase == Phase::Queued { Phase::Cancelled } else { Phase::Unknown };
        input.reason = Some("conversation identity changed".into());
        input.queue_wait = None;
        save(&dest, &input)?;
    }
    Ok(input.phase)
}

pub fn cancel(home: &Path, agent: &str, id: &str) -> Res<Input> {
    cancel_checked(home, agent, id, |_| Ok(()))
}

fn cancel_checked(home: &Path, agent: &str, id: &str, check: impl FnOnce(&Input) -> Res<()>) -> Res<Input> {
    let dest = path(home, agent, id)?;
    let _lock = lock(dest.parent().unwrap())?;
    let mut input = read(&dest)?;
    check(&input)?;
    if input.phase != Phase::Queued {
        return Err("only an unsent queued message can be cancelled".into());
    }
    input.phase = Phase::Cancelled;
    input.queue_wait = None;
    save(&dest, &input)?;
    Ok(input)
}

/// A conservative adapter: unfamiliar screens and nonempty/multiline drafts remain queued.
/// It never clears the composer or types an approval response.
/// Where the agent's own footer starts under its input box: Codex's model line, the rule Claude draws under the box.
/// From there down the lines are the agent's status. They change between versions and wrap in a narrow pane, so
/// nothing below is read; a draft's further lines sit above it.
fn footer_starts(line: &str) -> bool {
    let s = line.trim();
    s.starts_with("GPT-")
        || s.starts_with("gpt-")
        || s.contains("? for shortcuts")
        || s.starts_with("enter/esc")
        || s.starts_with("⏵⏵")
        || (!s.is_empty() && s.chars().all(|c| c == '─'))
}

/// A screen line as text and, per character, whether it is drawn dim. `capture-pane -e` keeps the colour
/// sequences; a line captured without them comes back unchanged and never dim.
fn styled(line: &str) -> Vec<(char, bool)> {
    let mut out = Vec::new();
    let mut dim = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push((c, dim));
            continue;
        }
        match chars.next() {
            Some('[') => {}
            // An OSC sequence (`capture-pane -e` keeps OSC 8 links): nothing in it is on screen. It ends at BEL or
            // at ESC and a backslash; its payload read as text put a link's address into the line.
            Some(']') => {
                let mut previous = ' ';
                for c in chars.by_ref() {
                    if c == '\x07' || (previous == '\x1b' && c == '\\') {
                        break;
                    }
                    previous = c;
                }
                continue;
            }
            _ => continue,
        }
        let sequence: String = chars.by_ref().take_while(|c| !('@'..='~').contains(c)).collect();
        // Only `m` sequences reach here from capture-pane. 38/48 take a colour whose numbers are not attributes.
        let mut codes = sequence.split(';');
        while let Some(code) = codes.next() {
            match code {
                "" | "0" | "22" => dim = false,
                "2" => dim = true,
                "38" | "48" => {
                    let skip = if codes.next() == Some("2") { 3 } else { 1 };
                    codes.by_ref().take(skip).for_each(drop);
                }
                _ => (),
            }
        }
    }
    out
}

/// The input box's first line and the prompt mark it starts with: the last line on screen that starts with one.
/// Codex drew `›` and from its "← for agents" footer draws `»`; its earlier messages in the scrollback still start
/// with `›`, so knowing only `›` took an old message above for the box, read it as a draft, and every queued
/// message waited for good.
fn composer_line(kind: Kind, lines: &[&str]) -> Option<(usize, char)> {
    let marks: &[char] = match kind {
        Kind::Codex => &['›', '»'],
        Kind::Claude => &['❯'],
        _ => return None,
    };
    lines.iter().enumerate().rev().find_map(|(at, line)| {
        let first = line.trim_start().chars().next()?;
        marks.contains(&first).then_some((at, first))
    })
}

pub fn composer_empty(kind: Kind, screen: &str) -> bool {
    composer_empty_at(kind, screen, None)
}

/// `composer_empty`, for a Codex that nothing else shows to be back (`app_session::wake`): its box shows the words Codex
/// writes in an empty one, whichever its version has, since a lone mark can be the last line of a draft; and nothing below
/// the box waits for an answer.
pub(crate) fn codex_box_waits(screen: &str) -> bool {
    let plain: Vec<String> = screen.lines().map(|line| styled(line).iter().map(|(c, _)| c).collect()).collect();
    let lines: Vec<&str> = plain.iter().map(String::as_str).collect();
    composer_empty(Kind::Codex, screen) && composer_line(Kind::Codex, &lines).is_some_and(|(at, marker)|
        lines[at].trim() != marker.to_string() && !crate::bridge::codex_asks(&lines[at..].join("\n")))
}

/// Stricter than `composer_empty` for closing a conversation (#361). Only a positively empty box is safe.
pub fn box_surely_empty(kind: Kind, screen: &str) -> bool {
    box_state(kind, screen) == BoxState::Empty
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BoxState {
    Empty,
    PossibleDraft,
    Unknown,
}

/// Keep an unrecognized layout distinct from visible text in a known box. Claude: the box's line holds
/// nothing but dim text (its suggestion; with colour off, nothing at all), with the box's rules on the lines right
/// above, which can carry a label, and below. They start at the screen's edge and a draft's further lines are
/// indented, so a draft that ends in the prompt mark, or holds a pasted rule, is not taken for an empty box. Codex: the
/// box's line holds only its dim placeholder, which it draws only while nothing is typed (on every Codex screen on
/// Eddie's Mac, 2026-12-06). A blank line follows, or matching rules frame the single line (#607). With colour
/// off nothing counts.
pub(crate) fn box_state(kind: Kind, screen: &str) -> BoxState {
    let styled: Vec<Vec<(char, bool)>> = screen.lines().map(styled).collect();
    let plain: Vec<String> = styled.iter().map(|line| line.iter().map(|(c, _)| c).collect()).collect();
    let lines: Vec<&str> = plain.iter().map(String::as_str).collect();
    let Some((at, marker)) = composer_line(kind, &lines) else { return BoxState::Unknown };
    let Some(below) = lines.get(at + 1) else { return BoxState::Unknown };
    let coloured = screen.contains("\x1b[");
    let after: Vec<(char, bool)> = styled[at].iter().copied().skip_while(|(c, _)| *c != marker).skip(1).collect();
    let only_dim = after.iter().all(|(c, dim)| c.is_whitespace() || (*dim && coloured));
    match kind {
        Kind::Claude => {
            let upper = at > 0 && lines[at - 1].starts_with('─');
            let lower = below.starts_with('─') && below.trim_end().chars().all(|c| c == '─');
            if !upper || !lower { return BoxState::Unknown }
            if only_dim { BoxState::Empty } else { BoxState::PossibleDraft }
        }
        // Codex draws its placeholder, dim, only while nothing is typed; typed words are not dim, and without colour
        // the two cannot be told apart. Older versions leave a blank line before the footer.
        Kind::Codex => {
            if !coloured { return BoxState::Unknown }
            // Codex 0.180.0 draws both rules from the left edge across the box. A pasted rule inside a
            // multiline draft is indented. Never accept a lone divider, a partial border or a continuation.
            let rule = below.trim_end();
            let bordered = at > 0 && lines[at].starts_with(marker) && lines[at - 1].trim_end() == rule
                && rule.chars().all(|c| c == '─') && rule.chars().count() >= lines[at].trim_end().chars().count();
            if !rule.is_empty() && !bordered { return BoxState::Unknown }
            if !only_dim {
                // Submitted messages can start with a dim ›. For the older box require both the
                // model line and the shortcut row below it, not a mention of shortcuts in a reply.
                let legacy = lines[at].starts_with(marker) && !styled[at][0].1
                    && lines.get(at + 2).is_some_and(|l| l.starts_with("  GPT-") || l.starts_with("  gpt-"))
                    && lines.iter().skip(at + 3).any(|l| l.starts_with("  ← for agents · ? for shortcuts") || l.starts_with("  ? for shortcuts"));
                return if bordered || legacy { BoxState::PossibleDraft } else { BoxState::Unknown };
            }
            let text: String = after.iter().filter(|(_, dim)| *dim).map(|(c, _)| c).collect();
            if text.trim() == "Ask Codex to do anything" { BoxState::Empty } else { BoxState::Unknown }
        }
        _ => BoxState::Unknown,
    }
}

/// The pane is in tmux's copy mode (the user scrolled back). `capture-pane`, the cursor and a paste still reach the
/// program there, but the Enter that submits goes to copy mode: the text would sit unsent in the box while its
/// receipt said it was written.
fn scrolled_back(tmux: &Tmux, pane: &str) -> bool {
    tmux.run(["display-message", "-p", "-t", pane, "#{pane_in_mode}"]).is_ok_and(|out| out.trim() == "1")
}

/// Where tmux has the pane's cursor: column and row of the visible screen.
pub fn cursor(tmux: &Tmux, pane: &str) -> Option<(usize, usize)> {
    let out = tmux.run(["display-message", "-p", "-t", pane, "#{cursor_x} #{cursor_y}"]).ok()?;
    let (x, y) = out.trim().split_once(' ')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

/// `composer_empty`, also given the pane's cursor. With colour turned off (`NO_COLOR=1`, seen on the Mac mini
/// 11-23) Claude's suggested next message is not drawn dim, so it looked like a draft and queued messages
/// waited forever. With an empty box Claude keeps the cursor at the start of the suggestion; typed text leaves it
/// after the text. That is only consulted when the screen carries no colour at all.
pub fn composer_empty_at(kind: Kind, screen: &str, cursor: Option<(usize, usize)>) -> bool {
    let styled: Vec<Vec<(char, bool)>> = screen.lines().map(styled).collect();
    let plain: Vec<String> = styled.iter().map(|line| line.iter().map(|(c, _)| c).collect()).collect();
    let lines: Vec<&str> = plain.iter().map(String::as_str).collect();
    let Some((at, marker)) = composer_line(kind, &lines) else {
        return false;
    };
    let prompt = lines[at].trim().strip_prefix(marker).unwrap().trim();
    // Dim text in the box is the agent's own: Codex's placeholder, or the next message Claude suggests.
    let typed = styled[at].iter().skip_while(|(c, _)| *c != marker).skip(1).any(|(c, dim)| !c.is_whitespace() && !dim);
    let start = lines[at].chars().take_while(|c| *c != marker).count() + 2;
    // Colour is off when no colour sequence is on screen. A link (OSC 8) is not one: Claude writes links with
    // colour off too, and one anywhere on screen (seen on the Mac mini 12-03, a URL in the last answer) made the
    // suggestion read as a draft, so every message waited until the next turn cleared the suggestion.
    let suggestion_without_colour = kind == Kind::Claude && !screen.contains("\x1b[") && cursor == Some((start, at));
    let blank = !typed || suggestion_without_colour || (kind == Kind::Codex && prompt == "Ask Codex to do anything");
    blank
        && lines[at + 1..]
            .iter()
            .take_while(|line| !footer_starts(line))
            .all(|line| line.trim().is_empty())
}

// Within a displayed line, preserve all visible word boundaries and runs of spaces.
// A terminal can expand a literal tab in the input to the next tab stop.
fn rendered_prefix<'a>(mut expected: &'a str, mut line: &str) -> Option<&'a str> {
    while !line.is_empty() {
        if let Some(rest) = expected.strip_prefix(line) {
            return Some(rest);
        }
        let (before_tab, _) = expected.split_once('\t')?;
        line = line.strip_prefix(before_tab)?;
        expected = &expected[before_tab.len()..];
        let next_text = expected.trim_start_matches([' ', '\t']);
        let gap = &expected[..expected.len() - next_text.len()];
        let next_display = line.trim_start_matches([' ', '\t']);
        let shown = &line[..line.len() - next_display.len()];
        let max_width: usize = gap.bytes().map(|b| if b == b'\t' { 8 } else { 1 }).sum();
        if shown != gap && !(shown.bytes().all(|b| b == b' ') && (gap.len()..=max_width).contains(&shown.len())) {
            return None;
        }
        expected = next_text;
        line = next_display;
    }
    Some(expected)
}

pub fn composer_contains(kind: Kind, screen: &str, expected: &str) -> bool {
    message_ends(kind, screen, expected).is_some()
}

/// The last row of the screen that shows `expected`, when that is what the input box holds. A draft's line that looks
/// like the agent's footer (`footer_starts`) ends the box here, so it and what follows it go unread.
fn message_ends(kind: Kind, screen: &str, expected: &str) -> Option<usize> {
    let lines: Vec<_> = screen.lines().collect();
    let (at, marker) = composer_line(kind, &lines)?;
    let mut rest = expected.trim();
    let mut last = at;
    for (n, line) in lines[at..].iter().take_while(|line| !footer_starts(line)).enumerate() {
        let text = if n == 0 { line.trim_start().strip_prefix(marker).unwrap() } else { line };
        // TUI layouts can insert a line break and a left margin even inside a word.
        let next = rendered_prefix(rest, text.trim())?;
        if !text.trim().is_empty() { last = at + n; }
        rest = next.trim_start();
    }
    rest.is_empty().then_some(last)
}

/// `composer_contains`, for a box someone had seconds to type in: the cursor is right behind the message too, where a
/// paste leaves it, and not in a line below that reads as the agent's footer. (Codex puts it on the next row when the
/// message fills its last one, which a new line someone began looks the same as: not taken.) `screen` is captured without
/// `-J`, so that its rows are the cursor's.
fn holds_only(kind: Kind, screen: &str, cursor: Option<(usize, usize)>, expected: &str) -> bool {
    message_ends(kind, screen, expected).is_some_and(|last| {
        let row = screen.lines().nth(last).unwrap_or_default().trim_end();
        cursor == Some((ratatui::text::Line::raw(row).width(), last))
    })
}
fn reply_changed(home: &Path, input: &Input) -> bool {
    input.wait_id.as_deref().is_some_and(|id| {
        !current_conversation(home, &input.agent).is_ok_and(|a| {
            // A transcript-only question need not change the hook record. A different or unavailable
            // transcript invalidates the earlier check, without rereading a full log on every pump tick.
            matches(input, &a) && active_reply(&a, id) && (a.kind != Kind::Codex ||
                input.transcript.as_deref().zip(input.checked_log.as_ref())
                    .is_some_and(|(path, stamp)| FileStamp::read(path).is_ok_and(|now| now == *stamp)))
        })
    })
}

/// A live pane number can be reused after a tmux restart. Check its owner before taking the
/// hook record lock, then keep that lock only through the actual paste or Enter.
fn reply_guard(home: &Path, input: &Input, tmux: &Tmux) -> Res<Option<crate::agent::RecordLock>> {
    // The answer to a question keeps this guard when it has no wait.
    if input.wait_id.is_none() && question_stands(home, input).is_none() { return Ok(None); }
    if crate::app_session::pane_owner(tmux, &input.pane).as_deref() != Some(input.agent.as_str()) {
        return Err("stale_wait".into());
    }
    let guard = crate::agent::lock()?;
    let on_its_wait = input.wait_id.is_some() && !reply_changed(home, input);
    if !on_its_wait && !goes_in_alone(home, input, |now| takes_typing(input, now, now.status)) { return Err("stale_wait".into()); }
    Ok(Some(guard))
}

/// Whether the question that `input` answers still stands in its conversation as it is now (`ask_you::stands`, #563).
/// None for any other message, and for the answer to a question from before the person's prompts were counted.
fn question_stands(home: &Path, input: &Input) -> Option<bool> {
    let question = crate::ask_you::question_of(&input.id, input.sent_as)?;
    crate::ask_you::stands(home, question, &current_conversation(home, &input.agent).ok()?)
}

/// Whether `input` goes in without a wait: it answers a question that still stands, in a conversation that `takes` it as
/// it is now, and the wait it was queued for, if any, is over there. It names its question, so it is not taken for the
/// answer to anything else. A wait that is still on, with a Codex transcript that changed, is as for any reply
/// (`reply_changed`).
fn goes_in_alone(home: &Path, input: &Input, takes: impl FnOnce(&Agent) -> bool) -> bool {
    question_stands(home, input) == Some(true) && current_conversation(home, &input.agent).is_ok_and(|now| {
        matches(input, &now) && takes(&now) && input.wait_id.as_deref().is_none_or(|wait| !active_reply(&now, wait))
    })
}

/// Whether `input` may be typed into `agent`, whose status shows as `status`. Not the answer to a question asked with
/// `shifu ask --you` while a question tool's menu is up by the record, whatever the screen shows (#563): the menu may be
/// about to be drawn, and it takes digits, which the answer's id is full of.
fn takes_typing(input: &Input, agent: &Agent, status: Status) -> bool {
    let menu = agent.wait_shown(status).0 == crate::status::WaitKind::QuestionTool;
    let answer = crate::ask_you::question_of(&input.id, input.sent_as).is_some();
    matches!(status, Status::Running | Status::Idle | Status::NeedsReply) && !(menu && answer)
}

/// The wait a reply was queued for is over, and nothing of it was typed yet: it is cancelled. Only an answer that goes
/// in without that wait (`goes_in_alone`) goes on, as an ordinary message, held as any is. Whether it goes on.
fn outlives_wait(home: &Path, dest: &Path, input: &mut Input) -> Res<bool> {
    if !goes_in_alone(home, input, |now| now.status != Status::Exited) {
        cancel_stale(dest, input)?;
        return Ok(false);
    }
    input.wait_id = None;
    input.checked_log = None;
    save(dest, input)?;
    Ok(true)
}

/// Whether wait `id` is still the one on in conversation `name`, read just now.
pub(crate) fn waits_on(home: &Path, name: &str, id: &str) -> bool {
    current_conversation(home, name).is_ok_and(|now| active_reply(&now, id))
}

fn cancel_stale(dest: &Path, input: &mut Input) -> Res<()> {
    input.phase = Phase::Cancelled;
    input.queue_wait = None;
    input.reason = Some("stale_wait".into());
    save(dest, input)
}

fn current_target(input: &Input, tmux: &Tmux) -> Res<bool> {
    if crate::app_session::wake::pending(&crate::agent::shifu_home(), &input.agent) { return Ok(false) }
    let Some(agent) = crate::agent::load(&input.agent)? else {
        return Ok(false);
    };
    if !matches(input, &agent) {
        return Ok(false);
    }
    let status = agent.effective_status(&tmux.known_panes()?);
    if let Some(pid) = input.startup_pane_pid {
        return Ok(agent.kind == Kind::Codex && matches!(status, Status::Starting | Status::Idle)
            && pane_pid(tmux, &input.pane)? == pid);
    }
    Ok(takes_typing(input, &agent, status))
}

fn fifo_key(input: &Input) -> (u64, &str) {
    (input.queued_at_ns, &input.id)
}

fn inputs(home: &Path, name: &str) -> Res<Vec<(PathBuf, Input)>> {
    let mut found = Vec::new();
    scan_inputs(home, name, |path, input| found.push((path, input)))?;
    found.sort_by(|a, b| fifo_key(&a.1).cmp(&fifo_key(&b.1)));
    Ok(found)
}

fn scan_inputs(home: &Path, name: &str, mut visit: impl FnMut(PathBuf, Input)) -> Res<()> {
    let dir = directory(home, name)?;
    if !dir.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let p = entry.path();
        if p.extension().is_some_and(|e| e == "json") {
            let input = read(&p)?;
            visit(p, input);
        }
    }
    Ok(())
}

/// Bind welcome-screen messages to the real native ID as soon as it appears in the same Codex process.
/// The pump needs this for the next message in line, and the submit hook can arrive before the next pump tick.
fn bind_startup_inputs(history: &mut [(PathBuf, Input)], agent: &Agent, tmux: &Tmux) -> Res<Option<u32>> {
    let Some(pane) = agent.pane_id.as_deref().filter(|_| agent.kind == Kind::Codex) else {
        return Ok(None);
    };
    let on_pane = |row: &Input| row.startup_pane_pid.is_some() && row.pane == pane && same_agent(row, agent);
    if !history.iter().any(|(_, row)| on_pane(row)) || !tmux.known_panes()?.get(pane).is_some_and(|info| !info.dead) {
        return Ok(None);
    }
    let pid = pane_pid(tmux, pane)?;
    if let Some(id) = agent.session_id.as_deref() {
        let transcript = transcript_path(agent.kind, id);
        for (dest, row) in history {
            if on_pane(row) && row.startup_pane_pid == Some(pid) {
                row.session_id = Some(id.to_string());
                row.startup_pane_pid = None;
                // This was a new native session. A submitted first prompt can be confirmed from the start of its log.
                row.transcript = transcript.clone();
                save(dest, row)?;
            }
        }
    }
    Ok(Some(pid))
}

/// Called with desktop keyboard writes serialized by the PTY owner. At most one message per tick.
pub fn pump_one(home: &Path, agents: &[Agent], tmux: &Tmux) -> Res<()> {
    let mut pump = InboxPump::default();
    let mut result = pump.tick(home, agents, tmux, |_| Some(()));
    // Only this pump knows of a message it typed that its box does not show yet: it stays until that one is settled.
    while !pump.typed.is_empty() {
        std::thread::sleep(Duration::from_millis(100));
        result = result.and(pump.look_at_typed(home, tmux).1);
    }
    result
}

// Shifu replaces receipt files atomically, changing the directory. A periodic scan also picks up in-place edits.
const QUIET_RECHECK: Duration = Duration::from_secs(60);

/// A desktop watcher remembers settled inboxes and rotates among conversations ready for delivery.
#[derive(Default)]
pub struct InboxPump {
    quiet: HashMap<PathBuf, (FileStamp, Instant)>,
    last_served: Option<String>,
    /// Per conversation, the queue its last scan left waiting and why. The scan is the one delivery already does.
    held: HashMap<String, Queued>,
    /// Per conversation, an inbox whose queue its last scan held only because the conversation has ended (#531).
    parked: HashMap<String, Parked>,
    /// How many inboxes have been scanned (read in full) so far.
    scans: u64,
    /// One fingerprint per current member, derived from the history already read by delivery.
    /// None means that scan failed; message bodies and receipt ID lists are not retained.
    pending_state: HashMap<String, Option<u64>>,
    /// Per conversation, the wake its record was last looked at for (`recheck_wake`).
    wakes: HashMap<String, WakeLook>,
    /// Per conversation, the message typed into its box that the box does not show yet.
    typed: HashMap<String, Typed>,
}

/// How long after a paste its box is looked at.
const FIRST_LOOK: Duration = Duration::from_millis(300);
/// How much longer a box that does not show the message by then is looked at. Claude and Codex draw a paste within 40 ms,
/// 140 ms on a contended processor, and one that stood still draws it as soon as it goes on (December 2026). Keys for the
/// pane wait all this time and are refused after five seconds (the app's `INPUT_WAIT`), so with the first look and two
/// ticks this stays below that.
const DRAWN_WITHIN: Duration = Duration::from_millis(2500);

/// A message typed into a conversation's box that did not show it at the first look. Each tick takes another look, and
/// between two of them only its pane is held: hooks of that conversation, which wait for the inbox lock (Codex gives
/// `Interrupt` one second), and messages to other conversations go on. Its record says `Delivering` all along, so it is
/// never typed again, by this pump or the next one.
struct Typed {
    dest: PathBuf,
    kind: Kind,
    since: Instant,
    /// Since when every look has found the message in the box and nothing else.
    shown: Option<Instant>,
    /// What `tick` was given for the pane: nobody types there through Shifu until this is dropped.
    _pane: Box<dyn Send>,
}

impl Typed {
    /// Another look; `true` once the message is submitted or given up.
    fn look(&mut self, home: &Path, tmux: &Tmux) -> Res<bool> {
        let _lock = lock(self.dest.parent().unwrap())?;
        let mut input = read(&self.dest)?;
        // Settled by someone else meanwhile (`reply_status`).
        if input.phase != Phase::Delivering { return Ok(true) }
        match submit(home, self.kind, &mut input, tmux, Some(self)) {
            Ok(false) => return Ok(false),
            Ok(true) => input.phase = Phase::Written,
            Err(reason) => {
                input.phase = Phase::Unknown;
                input.reason = Some(reason);
            }
        }
        save(&self.dest, &input)?;
        Ok(true)
    }
}

/// What follows the paste: Enter, once the box shows the whole message. `false` while it does not and nothing has ended
/// the delivery. `late`: a look after the first.
fn submit(home: &Path, kind: Kind, input: &mut Input, tmux: &Tmux, late: Option<&mut Typed>) -> Res<bool> {
    let changed = || Err("composer changed after paste; input not submitted, inspect original pane".into());
    let screen = match late {
        None => tmux.run(["capture-pane", "-J", "-p", "-t", &input.pane])?,
        Some(_) => tmux.run(["capture-pane", "-p", "-t", &input.pane])?,
    };
    if input.expires_at.is_some_and(|end| now_secs() >= end)
        || input.stop_file.as_ref().is_some_and(|p| p.exists())
        || !current_target(input, tmux)?
        // Another tmux client can enter copy mode during the pause; Enter would go to that mode.
        || scrolled_back(tmux, &input.pane)
    {
        return changed();
    }
    match late {
        None => if !composer_contains(kind, &screen, &input.text) { return Ok(false) },
        Some(typed) => {
            // A reply whose wait is over goes nowhere.
            drop(reply_guard(home, input, tmux)?);
            let shown = holds_only(kind, &screen, cursor(tmux, &input.pane), &input.text);
            let over = typed.since.elapsed() >= DRAWN_WITHIN;
            if !shown || (over && typed.shown.is_none()) {
                typed.shown = None;
                return if over { changed() } else { Ok(false) };
            }
            // Keys another tmux client sent meanwhile are drawn after the message (Codex shows it alone for some 10 ms first),
            // and Enter would submit them with it: it has to stay alone in the box for as long as the first look waits.
            if typed.shown.get_or_insert_with(Instant::now).elapsed() < FIRST_LOOK { return Ok(false) }
        }
    }
    // An identical prompt may have arrived while this one was queued.
    // Only native events after this submission can acknowledge it.
    if let Some(path) = &input.transcript {
        if let Ok(metadata) = path.metadata() {
            input.transcript_offset = metadata.len();
            input.transcript_scanned = metadata.len();
        } else {
            // Without a trustworthy cursor, wait for the submit hook.
            input.transcript = None;
        }
    }
    // Still under the inbox lock that `turn_ended` takes: no turn can end between this and Enter.
    input.turns_ended = turns_ended(home, &input.agent, input.session_id.as_deref());
    // Hooks write under the record lock and release it before taking the inbox lock.
    // Hold it only for the last check and key, never for the wait after paste.
    let _guard = reply_guard(home, input, tmux)?;
    if input.wait_id.is_some() && (scrolled_back(tmux, &input.pane)
        || !composer_contains(kind, &tmux.run(["capture-pane", "-J", "-p", "-t", &input.pane])?, &input.text))
    {
        return Err("composer changed before Enter; inspect original pane".into());
    }
    tmux.run(["send-keys", "-t", &input.pane, "Enter"])?;
    Ok(true)
}

/// What a conversation's record of revision `rev` said about a wake: nobody has confirmed one yet, since when this pump
/// knows of it, and when it last looked.
struct WakeLook {
    rev: u64,
    unconfirmed: Option<(Instant, Instant)>,
}

/// How long a wake nobody confirmed goes without another look, once it has lasted for `lasted`: an eighth of that, so a
/// message never waits much longer than the start itself took, and ten seconds at most, however long its program sits
/// at a menu. For the first four seconds that is less than the time between two ticks.
fn wake_gap(lasted: Duration) -> Duration {
    (lasted / 8).min(Duration::from_secs(10))
}

/// An inbox held because its conversation has ended (asleep included), as its last scan read it. Only a change to the
/// folder or to the record (the status shown included), the held message's deadline or its stop file can end that
/// hold, so the scan is not repeated before one of them comes, or the periodic recheck.
struct Parked {
    dir: PathBuf,
    /// The folder's stamp before that scan read it.
    folder: FileStamp,
    agent: Agent,
    expires_at: Option<u64>,
    stop_file: Option<PathBuf>,
    at: Instant,
}

impl Parked {
    /// Whether a scan now would find what the last one did.
    fn holds(&self, agent: &Agent) -> bool {
        self.at.elapsed() < QUIET_RECHECK
            && self.agent == *agent
            && self.expires_at.is_none_or(|end| now_secs() < end)
            && !self.stop_file.as_ref().is_some_and(|p| p.exists())
            && FileStamp::read(&self.dir).is_ok_and(|now| now == self.folder)
    }
}

/// The queue from `history[first]` on, held for `reason`: the rows this conversation would still receive. A row
/// queued at a welcome prompt counts only for the process now in the pane (`startup_pid`), as in the scan.
fn held_from(history: &[(PathBuf, Input)], first: usize, agent: &Agent, startup_pid: Option<u32>, reason: QueueWait) -> Queued {
    let waiting = history[first..].iter().map(|(_, row)| row).filter(|row| {
        row.phase == Phase::Queued && (matches(row, agent)
            || matches!(reason, QueueWait::Starting | QueueWait::Exited) && follows_wake(row, agent))
            && (row.session_id.is_some() || (row.startup_pane_pid.is_some() && row.startup_pane_pid == startup_pid))
    });
    let (count, oldest) = waiting.fold((0, history[first].1.created_at), |(count, oldest), row| (count + 1, oldest.min(row.created_at)));
    Queued { count: count.max(1), oldest, reason }
}

impl InboxPump {
    /// `hold` takes a pane for this pump alone, or not when it is busy; dropping what it returns lets the pane go. It is
    /// held from the last look at the box before the paste until the message is submitted or given up, which can be some
    /// ticks later (`Typed`), so a draft cannot race a paste. History and receipts are scanned without it.
    pub fn tick<G: Send + 'static>(
        &mut self,
        home: &Path,
        agents: &[Agent],
        tmux: &Tmux,
        mut hold: impl FnMut(&str) -> Option<G>,
    ) -> Res<()> {
        self.quiet.retain(|_, (_, checked)| checked.elapsed() < QUIET_RECHECK);
        self.held.retain(|name, _| agents.iter().any(|a| &a.name == name));
        self.pending_state.retain(|name, _| agents.iter().any(|a| &a.name == name));
        self.parked.retain(|name, _| agents.iter().any(|a| &a.name == name));
        self.wakes.retain(|name, _| agents.iter().any(|a| &a.name == name));
        let (looked_at, looks) = self.look_at_typed(home, tmux);
        let start = self.last_served.as_ref()
            .and_then(|name| agents.iter().position(|a| &a.name == name))
            .map_or(0, |index| index + 1);
        let mut first_error = looks.err();
        for agent in agents[start..].iter().chain(&agents[..start]).filter(|agent| !looked_at.contains(&agent.name)) {
            match self.visit(home, agent, tmux, &mut hold) {
                Ok(true) => {
                    self.last_served = Some(agent.name.clone());
                    break;
                }
                Ok(false) => {}
                Err(error) => {
                    first_error.get_or_insert_with(|| format!("{}: {error}", agent.name));
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// One look at every message typed on an earlier tick that its box did not show yet. Returns whose they are: nothing
    /// else is done for those conversations on this tick.
    fn look_at_typed(&mut self, home: &Path, tmux: &Tmux) -> (Vec<String>, Res<()>) {
        let (names, mut result) = (self.typed.keys().cloned().collect::<Vec<_>>(), Ok(()));
        for name in &names {
            let look = self.typed.get_mut(name).map_or(Ok(true), |typed| typed.look(home, tmux));
            // After a look that failed the record still says `Delivering`: the next scan calls it interrupted.
            if !matches!(look, Ok(false)) { self.typed.remove(name); }
            if let Err(error) = look { result = result.and(Err(format!("{name}: {error}"))); }
        }
        (names, result)
    }

    /// What the last scan of each conversation's inbox left waiting, by conversation name. A conversation is
    /// absent once its queue was delivered, cancelled or settled.
    pub fn held(&self) -> &HashMap<String, Queued> {
        &self.held
    }

    /// Pending-state observations from existing scans only, including delivery-unconfirmed phases.
    pub fn pending_state(&self) -> &HashMap<String, Option<u64>> {
        &self.pending_state
    }

    fn observe_pending(&mut self, name: &str, history: &[(PathBuf, Input)]) {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        for (_, row) in history {
            if !matches!(row.phase, Phase::Received | Phase::Cancelled) {
                row.id.hash(&mut hash);
                row.agent.hash(&mut hash);
                row.session_id.hash(&mut hash);
                std::mem::discriminant(&row.phase).hash(&mut hash);
            }
        }
        self.pending_state.insert(name.to_string(), Some(hash.finish()));
    }

    /// How many inboxes this pump has scanned (read in full) so far; a settled or parked one it only looks at.
    pub fn scans(&self) -> u64 {
        self.scans
    }

    fn visit<G: Send + 'static>(
        &mut self,
        home: &Path,
        agent: &Agent,
        tmux: &Tmux,
        hold: &mut impl FnMut(&str) -> Option<G>,
    ) -> Res<bool> {
        if self.recheck_wake(home, agent, tmux) {
            // Settled just now, which `agent` does not show yet: the next tick has the record as it is.
            return Ok(false);
        }
        if self.parked.get(&agent.name).is_some_and(|parked| parked.holds(agent)) {
            // Held as the last scan found it.
            return Ok(false);
        }
        self.parked.remove(&agent.name);
        let (mut held, mut park) = (None, None);
        let result = self.scan(home, agent, tmux, hold, &mut held, &mut park);
        if result.is_err() { self.pending_state.insert(agent.name.clone(), None); }
        match held {
            Some(held) => { self.held.insert(agent.name.clone(), held); }
            // A scan that failed before it reached the queue says nothing about it.
            None if result.is_err() => {}
            None => { self.held.remove(&agent.name); }
        }
        if let (Ok(false), Some(park)) = (&result, park) {
            self.parked.insert(agent.name.clone(), park);
        }
        result
    }

    /// A wake whose caller stopped waiting before the conversation was proven back is looked at again here, by the
    /// tick that visits every conversation anyway, so that its messages go in and it stops showing as starting with
    /// nobody doing anything (#637). `true` when that look settled it.
    ///
    /// A conversation with no such wake costs nothing: a wake is written down before the record that starts it, so its
    /// file is looked for once per saved record.
    fn recheck_wake(&mut self, home: &Path, agent: &Agent, tmux: &Tmux) -> bool {
        use crate::app_session::wake;
        if self.wakes.get(&agent.name).is_none_or(|look| look.rev != agent.rev) {
            let known = self.wakes.get(&agent.name).and_then(|look| look.unconfirmed);
            let now = Instant::now();
            let unconfirmed = wake::pending(home, &agent.name).then(|| known.unwrap_or((now, now)));
            self.wakes.insert(agent.name.clone(), WakeLook { rev: agent.rev, unconfirmed });
        }
        let Some((since, last)) = self.wakes.get_mut(&agent.name).and_then(|look| look.unconfirmed.as_mut()) else { return false };
        if last.elapsed() < wake_gap(*last - *since) { return false; }
        *last = Instant::now();
        let settled = wake::recheck(home, tmux, &agent.name);
        if settled { self.wakes.remove(&agent.name); }
        settled
    }

    /// One conversation's inbox. `held` is set when its first queued message stays queued, and `park` when nothing
    /// but the changes `Parked` looks at can end that.
    fn scan<G: Send + 'static>(
        &mut self,
        home: &Path,
        agent: &Agent,
        tmux: &Tmux,
        hold: &mut impl FnMut(&str) -> Option<G>,
        held: &mut Option<Queued>,
        park: &mut Option<Parked>,
    ) -> Res<bool> {
        let dir = directory(home, &agent.name)?;
        let current = match FileStamp::read(&dir) {
            Ok(stamp) => stamp,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.quiet.remove(&dir);
                self.observe_pending(&agent.name, &[]);
                return Ok(false);
            }
            Err(e) => return Err(e.to_string()),
        };
        if self.quiet.get(&dir).is_some_and(|(stamp, _)| *stamp == current) {
            return Ok(false);
        }
        self.quiet.remove(&dir);
        self.scans += 1;
        let _lock = lock(&dir)?;
        let before_scan = FileStamp::read(&dir).map_err(|e| e.to_string())?;
        let mut history = inputs(home, &agent.name)?;
        self.observe_pending(&agent.name, &history);
        if history.iter().all(|(_, row)| matches!(row.phase, Phase::Received | Phase::Cancelled | Phase::Unknown)) {
            // A folder changed moments ago may change again without a new stamp (a coarse file system clock); it is
            // scanned again next tick until its last change is old enough for the stamp to show the next one.
            if !before_scan.may_hide_changes(std::time::SystemTime::now()) {
                self.quiet.insert(dir, (before_scan, Instant::now()));
            }
            return Ok(false);
        }
        let startup_pid = bind_startup_inputs(&mut history, agent, tmux)?;
        let waiting_for_session = history.iter().any(|(_, row)| {
            row.startup_pane_pid.is_some() && row.startup_pane_pid == startup_pid && row.phase == Phase::Written && matches(row, agent)
        });
        let awaiting: std::collections::HashSet<String> = history.iter()
            .filter(|(_, row)| row.phase == Phase::Written && matches(row, agent))
            .map(|(_, row)| row.text.trim().to_owned()).collect();
        for index in 0..history.len() {
            let row = &history[index].1;
            let reconcile = row.phase == Phase::Received && row.native_receipt_end.is_none()
                && awaiting.contains(row.text.trim()) && matches(row, agent);
            if !matches!(row.phase, Phase::Written | Phase::Queued | Phase::Delivering) && !reconcile {
                continue;
            }
            let (dest, mut input) = history[index].clone();
            if (input.phase == Phase::Written || (input.phase == Phase::Received && input.native_receipt_end.is_none())) && matches(&input, agent) {
                let previous = input.transcript_scanned;
                match native_received(&mut input, &history) {
                    Ok(true) => {
                        input.phase = Phase::Received;
                        save(&dest, &input)?;
                    }
                    Ok(false) if previous != input.transcript_scanned => save(&dest, &input)?,
                    Ok(false) => (),
                    Err(_) if input.phase == Phase::Received => {
                        // A lost log cannot revoke a native hook receipt.
                    }
                    Err(error) => {
                        input.phase = Phase::Unknown;
                        input.reason = Some(error);
                        save(&dest, &input)?;
                    }
                }
            }
            history[index].1 = input.clone();
            if input.phase == Phase::Delivering {
                input.phase = Phase::Unknown;
                input.reason = Some(
                    "delivery interrupted; inspect the original conversation before retrying"
                        .into(),
                );
                save(&dest, &input)?;
            }
            if input.phase != Phase::Queued {
                continue;
            }
            if input.expires_at.is_some_and(|end| now_secs() >= end)
                || input.stop_file.as_ref().is_some_and(|p| p.exists())
            {
                input.phase = Phase::Cancelled;
                input.queue_wait = None;
                input.reason = Some("message stopped or deadline reached".into());
                save(&dest, &input)?;
                continue;
            }
            if crate::app_session::wake::pending(home, &input.agent) {
                *held = Some(held_from(&history, index, agent, startup_pid, QueueWait::Starting));
                note_wait(&dest, &mut input, QueueWait::Starting)?;
                break;
            }
            if reply_changed(home, &input) && !outlives_wait(home, &dest, &mut input)? {
                continue;
            }
            let startup = input.session_id.is_none();
            let same_startup = input.startup_pane_pid.is_some() && input.startup_pane_pid == startup_pid;
            let mut same_target = matches(&input, agent);
            let follows = !same_target && follows_wake(&input, agent);
            if !same_target && (agent.session_id.is_none() || follows) {
                let current = current_conversation(home, &input.agent)?;
                // A hook or a failed wake can change the record after the watcher's
                // snapshot. Wait for the next tick instead of cancelling its input.
                if current.pane_id != agent.pane_id || current.asleep != agent.asleep
                    || current.session_id != agent.session_id || current.created_at != agent.created_at
                {
                    break;
                }
                if follows && !current.asleep && current.status != Status::Exited
                    && crate::app_session::wake::verified(home, tmux, &current)? {
                    input.pane = current.pane_id.ok_or("original pane is unavailable")?;
                    input.queue_wait = None;
                    save(&dest, &input)?;
                    history[index].1 = input.clone();
                    same_target = true;
                }
            }
            let parked_for_wake = follows && agent.asleep && agent.status == Status::Exited;
            if (!same_target && !parked_for_wake) || (startup && !same_startup) {
                input.phase = Phase::Cancelled;
                input.queue_wait = None;
                input.reason = Some("conversation identity changed".into());
                save(&dest, &input)?;
                continue;
            }
            if startup && waiting_for_session {
                *held = Some(held_from(&history, index, agent, startup_pid, QueueWait::Session));
                note_wait(&dest, &mut input, QueueWait::Session)?;
                break;
            }
            let wait = match agent.status {
                Status::NeedsApproval => Some(QueueWait::Approval),
                Status::Exited => Some(QueueWait::Exited),
                Status::Starting if !startup => Some(QueueWait::Starting),
                _ => None,
            };
            if let Some(wait) = wait {
                *held = Some(held_from(&history, index, agent, startup_pid, wait));
                note_wait(&dest, &mut input, wait)?;
                // An ended conversation's queue is parked (#531), unless this scan read something outside the folder
                // and the record: a transcript for a message awaiting its receipt, or for a reply. A folder changed
                // moments ago may change again without a new stamp: it is scanned again.
                let reads_outside = input.wait_id.is_some() || history.iter().any(|(_, row)| {
                    row.phase == Phase::Delivering || (row.phase == Phase::Written && matches(row, agent))
                });
                if wait == QueueWait::Exited && !reads_outside && !before_scan.may_hide_changes(std::time::SystemTime::now()) {
                    *park = Some(Parked {
                        dir: dir.clone(), folder: before_scan.clone(), agent: agent.clone(),
                        expires_at: input.expires_at, stop_file: input.stop_file.clone(), at: Instant::now(),
                    });
                }
                break;
            }
            let pane = hold(&input.pane);
            let mut ran_out = false;
            let result = pane.as_ref().map_or(Ok(()), |_| {
                // Left as the user has it: they are reading, and showing the latest output ends the mode.
                if scrolled_back(tmux, &input.pane) {
                    return note_wait(&dest, &mut input, QueueWait::Scrolled);
                }
                let screen = tmux.run(["capture-pane", "-e", "-p", "-t", &input.pane])?;
                if !composer_empty_at(agent.kind, &screen, cursor(tmux, &input.pane)) {
                    return note_wait(&dest, &mut input, QueueWait::Composer);
                }
                if startup && !crate::bridge::codex_welcome(tmux, &input.pane) {
                    return note_wait(&dest, &mut input, QueueWait::Welcome);
                }
                align_wake_transcript(home, agent, &mut input);
                if !current_target(&input, tmux)? {
                    if input.wait_id.is_some() && !outlives_wait(home, &dest, &mut input)? {
                        return Ok(());
                    }
                    return note_wait(&dest, &mut input, QueueWait::Target);
                }
                // Persist before any bytes: a crash/ambiguous send can never cause an automatic retry.
                if input.expires_at.is_some_and(|end| now_secs() >= end)
                    || input.stop_file.as_ref().is_some_and(|p| p.exists())
                {
                    ran_out = true;
                    return Ok(());
                }
                input.phase = Phase::Delivering;
                input.queue_wait = None;
                save(&dest, &input)?;
                let buffer = format!("shifu-input-{}", input.id);
                let result = (|| {
                    tmux.run(["set-buffer", "-b", &buffer, "--", &input.text])?;
                    let Ok(guard) = reply_guard(home, &input, tmux) else {
                        let _ = tmux.run(["delete-buffer", "-b", &buffer]);
                        return Ok(Phase::Cancelled);
                    };
                    tmux.run(["paste-buffer", "-p", "-d", "-b", &buffer, "-t", &input.pane])?;
                    drop(guard);
                    std::thread::sleep(FIRST_LOOK);
                    Ok::<_, String>(if submit(home, agent.kind, &mut input, tmux, None)? { Phase::Written } else { Phase::Delivering })
                })();
                match result {
                    Ok(Phase::Cancelled) => return cancel_stale(&dest, &mut input),
                    Ok(phase) => {
                        input.phase = phase;
                        input.reason = None;
                    }
                    Err(reason) => {
                        input.phase = Phase::Unknown;
                        input.reason = Some(reason);
                    }
                }
                save(&dest, &input)?;
                Ok(())
            });
            if let Err(error) = result {
                if input.phase == Phase::Queued {
                    *held = Some(held_from(&history, index, agent, startup_pid, QueueWait::Unavailable));
                    note_wait(&dest, &mut input, QueueWait::Unavailable)?;
                }
                return Err(error);
            }
            if input.phase == Phase::Queued {
                if pane.is_none() {
                    note_wait(&dest, &mut input, QueueWait::InputBusy)?;
                }
                // A message that ran out between the checks is not held, whatever an earlier scan noted on it:
                // the next scan cancels it.
                *held = input.queue_wait.filter(|_| !ran_out).map(|why| held_from(&history, index, agent, startup_pid, why));
                // This pane has a draft or is no longer ready. Leave its messages in order
                // and let another conversation receive a message on this tick.
                break;
            }
            if input.phase == Phase::Delivering && let Some(pane) = pane {
                self.typed.insert(agent.name.clone(), Typed { dest, kind: agent.kind, since: Instant::now(), shown: None, _pane: Box::new(pane) });
            }
            return Ok(true);
        }
        Ok(false)
    }
}

fn find_transcript(dir: &Path, suffix: &str, depth: usize) -> Option<PathBuf> {
    if depth == 0 {
        return None;
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        if entry.file_type().ok()?.is_dir() {
            if let Some(found) = find_transcript(&entry.path(), suffix, depth - 1) {
                return Some(found);
            }
        } else if entry.file_name().to_string_lossy().ends_with(suffix) {
            return Some(entry.path());
        }
    }
    None
}
/// A Codex session's transcript and how it stands now, for `ReplyTarget::codex_log`: the guard cancels the reply if
/// the file changes before it is typed in.
pub fn codex_reply_log(session: &str) -> Option<(PathBuf, FileStamp)> {
    let path = transcript_path(Kind::Codex, session)?;
    let stamp = FileStamp::read(&path).ok()?;
    Some((path, stamp))
}

/// A queued message may predate a wake, even in the same pane. Only an untouched
/// ordinary message may follow its writer. Leave a guarded reply's log alone.
fn align_wake_transcript(home: &Path, agent: &Agent, input: &mut Input) {
    if agent.kind != Kind::Codex || input.wait_id.is_some() { return }
    let Some(id) = input.session_id.as_deref() else { return };
    match crate::app_session::wake::receipt_home(home, agent) {
        Ok(Some(provider)) if !input.transcript.as_ref().is_some_and(|p| p.starts_with(provider.join("sessions"))) => {
            input.transcript = codex_transcript(&provider, id);
        }
        Err(_) => input.transcript = None,
        _ => {}
    }
}

fn delivery_transcript(home: &Path, agent: &Agent, session: &str) -> Option<PathBuf> {
    if agent.kind == Kind::Codex && let Some(provider) = crate::app_session::wake::receipt_home(home, agent).ok()? {
        return codex_transcript(&provider, session);
    }
    transcript_path(agent.kind, session)
}

fn codex_transcript(provider: &Path, session: &str) -> Option<PathBuf> {
    find_transcript(&provider.join("sessions"), &format!("-{session}.jsonl"), 6)
}

fn transcript_path(kind: Kind, session: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    match kind {
        Kind::Codex => codex_transcript(
            &std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".codex")),
            session,
        ),
        Kind::Claude => find_transcript(
            &home.join(".claude/projects"),
            &format!("{session}.jsonl"),
            3,
        ),
        _ => None,
    }
}

/// Confirm only this message in this native log, after its submission offset. No whole-history scan.
fn native_received(input: &mut Input, history: &[(PathBuf, Input)]) -> Res<bool> {
    let Some(path) = &input.transcript else {
        return Ok(false);
    };
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    // Hooks and transcript rows describe the same submissions. Reserve one transcript
    // row for every attempted identical send, including hook-confirmed and ambiguous
    // sends, rather than letting each Written record consume the same native row.
    let mut attempts: Vec<&Input> = history.iter().map(|(_, row)| row)
        .filter(|row| row.agent == input.agent
            && row.session_id == input.session_id
            && row.cwd == input.cwd
            && row.agent_created_at == input.agent_created_at
            && row.text.trim() == input.text.trim()
            && matches!(row.phase, Phase::Delivering | Phase::Written | Phase::Received | Phase::Unknown)
            && !(row.id != input.id && row.phase == Phase::Received
                && row.native_receipt_end.is_some_and(|end| end <= input.transcript_offset)))
        .collect();
    attempts.sort_by(|a, b| (a.transcript_offset, &a.id).cmp(&(b.transcript_offset, &b.id)));
    let earliest = attempts.first().map_or(input.transcript_offset, |row| row.transcript_offset);
    if len < input.transcript_offset { return Ok(false); }
    // Recover a legacy hook receipt only from its own non-overlapping historical
    // window. A USER after the next identical submission cannot identify the old
    // hook, and must not be silently spent on it. The fixed end also makes a
    // failed bounded recovery a one-time read while the live log keeps growing.
    let recovery_end = if input.phase == Phase::Received {
        if attempts.iter().any(|row| row.id != input.id && row.transcript_offset == input.transcript_offset) {
            return Ok(false);
        }
        attempts.iter().filter(|row| row.transcript_offset > input.transcript_offset)
            .map(|row| row.transcript_offset).min()
            .map(|next| next.min(input.transcript_offset.saturating_add(2 * 1024 * 1024)))
    } else { None };
    let end = recovery_end.unwrap_or(len).min(len);
    if end == input.transcript_scanned { return Ok(false); }
    let start = if recovery_end.is_some() { input.transcript_offset }
        else { earliest.max(end.saturating_sub(2 * 1024 * 1024)) };
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(end.saturating_sub(start))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    input.transcript_scanned = end;
    let mut position = start;
    let mut events = Vec::new();
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        let event_start = position;
        position += line.len() as u64;
        // An incomplete JSONL row may still be extended by the native writer.
        if !line.ends_with(b"\n") || (event_start == start && start > earliest) { continue; }
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        let message = if value["type"] == "response_item" && value["payload"]["type"] == "message" {
            &value["payload"]
        } else if value["type"] == "user" {
            &value["message"]
        } else {
            continue;
        };
        if message["role"] != "user" {
            continue;
        }
        let content = &message["content"];
        let plain = content.as_str().map(str::to_string).unwrap_or_else(|| {
            content
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["type"] == "input_text" || p["type"] == "text")
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        });
        if plain.trim() == input.text.trim()
            && attempts.get(events.len()).is_some_and(|row| event_start >= row.transcript_offset)
        {
            events.push(position);
        }
    }
    let rank = attempts.iter().position(|row| row.id == input.id);
    if let Some(end) = rank.and_then(|rank| events.get(rank)).copied()
        && (input.phase == Phase::Received || events.len() == attempts.len())
    {
        input.native_receipt_end = Some(end);
        return Ok(true);
    }
    Ok(false)
}

/// A native UserPromptSubmit hook confirms receipt; writing bytes alone does not. Returns the message it confirmed.
pub fn acknowledge(home: &Path, agent: &Agent, prompt: &str) -> Res<Option<Input>> {
    let dir = directory(home, &agent.name)?;
    if !dir.exists() {
        return Ok(None);
    }
    let _lock = lock(&dir)?;
    let mut history = inputs(home, &agent.name)?;
    bind_startup_inputs(&mut history, agent, &Tmux::from_env())?;
    let mut written = history.iter().enumerate().filter(|(_, (_, row))| {
        matches(row, agent) && row.phase == Phase::Written && row.text.trim() == prompt.trim()
    });
    let Some((index, _)) = written.next() else {
        return claim_seen(home, &mut history, agent, prompt);
    };
    if written.next().is_some() { return Ok(None); }

    // A hook and its transcript row are two observations of the same submission.
    // Resolve earlier hook receipts before giving this text to the pending input.
    for i in 0..history.len() {
        let (dest, old) = &history[i];
        if !same_conversation(old, agent) || old.text.trim() != prompt.trim()
            || old.phase != Phase::Received || old.native_receipt_end.is_some() {
            continue;
        }
        let mut reconciled = old.clone();
        if native_received(&mut reconciled, &history).unwrap_or(false) {
            save(dest, &reconciled)?;
            history[i].1 = reconciled;
        }
    }
    let candidate = &history[index].1;
    if history.iter().any(|(_, row)| row.id != candidate.id
        && same_conversation(row, agent) && row.text.trim() == prompt.trim()
        && matches!(row.phase, Phase::Delivering | Phase::Written | Phase::Received | Phase::Unknown)
        && !(row.phase == Phase::Received && row.native_receipt_end.is_some_and(|end| end <= candidate.transcript_offset))) {
        return Ok(None);
    }
    // Confirmed either way; but it may begin this turn's handover only when it was written after the session's last
    // turn ended (#366). One written before could be that earlier turn's, even when the transcript cannot show it.
    let reports = written_this_turn(home, agent, candidate);
    let (dest, input) = &mut history[index];
    input.phase = Phase::Received;
    input.reason = None;
    input.hook_claimed = true;
    save(dest, input)?;
    Ok(reports.then(|| input.clone()))
}

/// Whether `candidate` was written into the conversation after its session's last turn ended: as many turns of that
/// session had ended when it was delivered as have now. False whenever that cannot be shown (no count kept at
/// delivery, or none readable now).
fn written_this_turn(home: &Path, agent: &Agent, candidate: &Input) -> bool {
    let session = candidate.session_id.as_deref().or(agent.session_id.as_deref());
    candidate.turns_ended.is_some() && candidate.turns_ended == turns_ended(home, &agent.name, session)
}

/// Per session id, how many of its turns have ended (`turn_ended`).
type Stopped = std::collections::BTreeMap<String, Ended>;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Ended {
    turns: u64,
    /// How many of its turns have started (`turn_started`); 0 in records written before it was kept.
    #[serde(default)]
    started: u64,
}

/// How many turns of `session` have ended, read under the inbox lock as a message is delivered (#366): a turn that
/// ends after that makes the message an earlier turn's, even when the transcript did not grow. None: unreadable.
pub fn turns_ended(home: &Path, name: &str, session: Option<&str>) -> Option<u64> {
    let session = session.filter(|s| !s.is_empty())?;
    let stopped = read_stopped(&stopped_file(home, name).ok()?).ok()?;
    Some(stopped.get(session).map_or(0, |ended| ended.turns))
}

/// How many turns of `session` have started (`turn_started`), as `turns_ended` reads the ended ones. None: unreadable.
pub fn turns_started(home: &Path, name: &str, session: Option<&str>) -> Option<u64> {
    let session = session.filter(|s| !s.is_empty())?;
    let stopped = read_stopped(&stopped_file(home, name).ok()?).ok()?;
    Some(stopped.get(session).map_or(0, |ended| ended.started))
}

fn stopped_file(home: &Path, name: &str) -> Res<PathBuf> {
    Ok(directory(home, name)?.join(".stopped"))
}

fn read_stopped(path: &Path) -> Res<Stopped> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Stopped::new()),
        Err(e) => Err(e.to_string()),
        Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
    }
}

/// A turn of `agent` ended: count it for its session, so a message delivered before it is never taken for a later
/// prompt (`written_this_turn`).
pub fn turn_ended(home: &Path, agent: &Agent) -> Res<()> {
    count_turn(home, agent, |ended| ended.turns += 1)
}

/// A turn of `agent` started (its own prompt): count it for its session, so a question to the person asked in an
/// earlier turn is never taken for this one's, even when that turn never reported its end (`ask_you::asked_this_turn`).
pub fn turn_started(home: &Path, agent: &Agent) -> Res<()> {
    count_turn(home, agent, |ended| ended.started += 1)
}

/// Who wrote `prompt`, which begins a turn of `agent`, by the queued message it is (`Input::writer`). Asked before
/// `acknowledge` marks that message as received. The person when it cannot be told: no such message, the same text from the
/// person too, or an inbox that cannot be read.
pub fn writer(home: &Path, agent: &Agent, prompt: &str) -> Writer {
    let mut found: Option<Writer> = None;
    let read = scan_inputs(home, &agent.name, |_, row| {
        if same_conversation(&row, agent) && !row.hook_claimed && row.text.trim() == prompt.trim()
            && matches!(row.phase, Phase::Delivering | Phase::Written | Phase::Received | Phase::Unknown) {
            found = Some(found.map_or(row.writer(), |other| other.min(row.writer())));
        }
    });
    found.filter(|_| read.is_ok()).unwrap_or(Writer::Person)
}

fn count_turn(home: &Path, agent: &Agent, count: impl FnOnce(&mut Ended)) -> Res<()> {
    let Some(session) = agent.session_id.as_deref().filter(|s| !s.is_empty()) else { return Ok(()) };
    let path = stopped_file(home, &agent.name)?;
    let dir = directory(home, &agent.name)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let _lock = lock(&dir)?;
    // An unreadable record is not overwritten: no message is then given to a turn until it is fixed or removed.
    let mut stopped = read_stopped(&path)?;
    count(stopped.entry(session.to_string()).or_default());
    write_atomic(&path, &serde_json::to_string(&stopped).map_err(|e| e.to_string())?)
}

/// The transcript scan can confirm a message before its prompt hook runs (#366): then the hook takes the one
/// message the scan confirmed with this text, delivered in this same turn (`written_this_turn`), that no hook took
/// yet, once. None when there is not exactly one.
fn claim_seen(home: &Path, history: &mut [(PathBuf, Input)], agent: &Agent, prompt: &str) -> Res<Option<Input>> {
    let mut seen = history.iter().enumerate().filter(|(_, (_, row))| {
        matches(row, agent) && row.phase == Phase::Received && row.native_receipt_end.is_some() && !row.hook_claimed
            && row.sent_as.is_some() && row.text.trim() == prompt.trim() && written_this_turn(home, agent, row)
    });
    let Some((index, _)) = seen.next() else { return Ok(None) };
    if seen.next().is_some() { return Ok(None); }
    let (dest, input) = &mut history[index];
    input.hook_claimed = true;
    save(dest, input)?;
    Ok(Some(input.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inbox_is_always_a_folder_inside_inbox() {
        let home = Path::new("/home/someone/.shifu");
        assert_eq!(directory(home, "claude-x.y").unwrap(), home.join("inbox/claude-x.y"));
        // `..` would be <SHIFU_HOME> itself, `.` the inbox folder that holds every conversation's.
        for bad in [".", "..", "../agents", ".hidden", "a/b", ""] {
            assert!(directory(home, bad).is_err(), "{bad:?}");
            assert!(path(home, bad, "receipt-1").is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_pointer_fits_the_typed_limit_in_both_languages() {
        let long = format!("Please review the release notes for 0.4.12 and check every link. {}", "detail ".repeat(100));
        let file = Path::new("/Users/someone/.shifu/app/inbox/codex-nalu-dev/full/tell-13549-1796106239871254000.md");
        for english in [false, true] {
            let p = pointer_in(&long, file, english).unwrap();
            assert!(p.chars().count() < TYPED_LIMIT, "{} characters: {p}", p.chars().count());
            assert!(p.starts_with("Please review") && p.contains(&*file.to_string_lossy()), "{p}");
        }
        assert!(pointer_in(&long, file, true).unwrap().ends_with("; read it first)"));
        // The reviewer's case: a 178-character path. Both languages still fit, with the shorter note if needed.
        let deep = PathBuf::from(format!("/Users/someone/{}/inbox/codex-nalu-dev/{}.md", "x".repeat(78), "y".repeat(60)));
        assert_eq!(deep.to_string_lossy().chars().count(), 178);
        for english in [false, true] {
            let p = pointer_in(&long, &deep, english).unwrap();
            assert!(p.chars().count() < TYPED_LIMIT && p.contains(&*deep.to_string_lossy()), "{} characters: {p}", p.chars().count());
        }
        // A path no note can fit is refused rather than stored oversized.
        let too_deep = PathBuf::from(format!("/{}.md", "z".repeat(200)));
        assert!(pointer_in(&long, &too_deep, true).is_err() && pointer_in(&long, &too_deep, false).is_err());
    }

    #[test]
    fn long_ids_get_short_body_files_of_their_own() {
        assert_eq!(body_file("long"), PathBuf::from("long.md"));
        let id = format!("tell-{}", "9".repeat(75));
        let file = body_file(&id);
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        assert!(file.starts_with("full") && name.len() <= 37 && name.starts_with(&id[..16]), "{}", file.display());
        assert_ne!(file, body_file(&format!("tell-{}8", "9".repeat(74))), "ids sharing a start get different files");
        // A shortened name is itself a valid id; its own body is `<that>.md` beside `full/`, never inside it.
        let as_id = name.trim_end_matches(".md");
        assert_ne!(body_file(as_id), file);
    }

    /// Moves a folder's last change into the past, as if nothing had touched it for a while.
    fn settle(dir: &Path) {
        File::open(dir).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(60)).unwrap();
    }

    #[test]
    fn a_stamp_is_trusted_only_once_its_last_change_is_a_clock_tick_old() {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-stamp-age-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.json"), "{}").unwrap();
        // Measured from the folder's own time, not this process's clock: a coarse file system (FAT's two seconds)
        // or a paused runner can make the stamp already old when the test reads the clock.
        let fresh = FileStamp::read(&dir).unwrap();
        let changed = fs::metadata(&dir).unwrap().modified().unwrap();
        assert!(fresh.may_hide_changes(changed));
        assert!(fresh.may_hide_changes(changed + Duration::from_secs(1)));
        assert!(!fresh.may_hide_changes(changed + Duration::from_secs(5)));
        assert!(!fresh.may_hide_changes(changed - Duration::from_secs(5)), "stamped well ahead of the clock");
        settle(&dir);
        assert!(!FileStamp::read(&dir).unwrap().may_hide_changes(std::time::SystemTime::now()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_receipt_written_in_the_same_clock_tick_as_the_scan_is_not_missed() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-pump-same-tick-{}", std::process::id()));
        let dir = home.join("inbox/demo");
        fs::create_dir_all(&dir).unwrap();
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"codex", "command":"codex", "status":"idle", "status_since":1,
            "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
        })).unwrap();
        let mut row: Input = serde_json::from_value(serde_json::json!({
            "id":"one", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work",
            "agent_created_at":1, "created_at":1, "text":"fixture", "phase":"received"
        })).unwrap();
        save(&dir.join("one.json"), &row).unwrap();
        let mut pump = InboxPump::default();
        let tmux = Tmux::from_env();
        pump.tick(&home, std::slice::from_ref(&agent), &tmux, |_| -> Option<()> { panic!("expired input reached a pane") }).unwrap();
        row.id = "two".into();
        row.phase = Phase::Queued;
        row.expires_at = Some(1);
        save(&dir.join("two.json"), &row).unwrap();
        // What a coarse clock does to a write right after the scan: the folder's stamp is the one already seen.
        if let Some((stamp, _)) = pump.quiet.get_mut(&dir) {
            *stamp = FileStamp::read(&dir).unwrap();
        }
        pump.tick(&home, std::slice::from_ref(&agent), &tmux, |_| -> Option<()> { panic!("expired input reached a pane") }).unwrap();
        assert_eq!(receipt(&home, "demo", "two").unwrap().phase, Phase::Cancelled);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn quiet_history_wakes_for_changed_receipts_and_a_bad_inbox_is_isolated() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-pump-wakeup-{}", std::process::id()));
        let dir = home.join("inbox/demo");
        fs::create_dir_all(&dir).unwrap();
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"codex", "command":"codex", "status":"idle", "status_since":1,
            "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
        })).unwrap();
        let mut row: Input = serde_json::from_value(serde_json::json!({
            "id":"one", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work",
            "agent_created_at":1, "created_at":1, "text":"fixture", "phase":"received"
        })).unwrap();
        let dest = dir.join("one.json");
        save(&dest, &row).unwrap();
        // Sidecars on macOS volumes without extended attributes, and other hidden files, are not receipts.
        fs::write(dir.join("._one.json"), [0, 5, 22, 7, 0xff]).unwrap();
        fs::write(dir.join(".draft.json"), "unfinished").unwrap();
        drop(lock(&dir).unwrap()); // The pump's lock file, which its first look at the folder would add.
        settle(&dir);
        let mut pump = InboxPump::default();
        let tmux = Tmux::from_env();
        let tick = |pump: &mut InboxPump, agents: &[Agent]| pump.tick(&home, agents, &tmux, |_| -> Option<()> { panic!("expired input reached a pane") });
        tick(&mut pump, std::slice::from_ref(&agent)).unwrap();
        let checked = pump.quiet[&dir].1;
        tick(&mut pump, std::slice::from_ref(&agent)).unwrap();
        assert_eq!(pump.quiet[&dir].1, checked);

        let broken = Agent { name: "broken".into(), ..agent.clone() };
        let other_dir = home.join("inbox/broken");
        fs::create_dir_all(&other_dir).unwrap();
        fs::write(other_dir.join("bad.json"), "[").unwrap();
        row.id = "two".into();
        row.phase = Phase::Queued;
        row.expires_at = Some(1);
        save(&dir.join("two.json"), &row).unwrap();
        let error = tick(&mut pump, &[broken, agent.clone()]).unwrap_err();
        assert!(error.contains("broken"));
        assert_eq!(receipt(&home, "demo", "two").unwrap().phase, Phase::Cancelled);

        settle(&dir);
        tick(&mut pump, std::slice::from_ref(&agent)).unwrap();
        let mut interrupted = read(&dest).unwrap();
        interrupted.phase = Phase::Delivering;
        fs::write(&dest, serde_json::to_vec(&interrupted).unwrap()).unwrap();
        pump.quiet.get_mut(&dir).unwrap().1 = Instant::now() - QUIET_RECHECK;
        tick(&mut pump, &[agent]).unwrap();
        assert_eq!(read(&dest).unwrap().phase, Phase::Unknown);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn pending_state_uses_existing_history_and_keeps_only_one_fingerprint_per_member() {
        let mut pump = InboxPump::default();
        let mut row: Input = serde_json::from_value(serde_json::json!({
            "id":"one", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work",
            "agent_created_at":1, "created_at":200, "text":"private body", "phase":"queued"
        })).unwrap();
        let path = PathBuf::from("fixture-only.json");
        pump.observe_pending("demo", &[(path.clone(), row.clone())]);
        let queued = pump.pending_state().clone();
        row.text = "another body".into();
        pump.observe_pending("demo", &[(path.clone(), row.clone())]);
        assert_eq!(pump.pending_state(), &queued, "bodies are not retained or hashed");
        row.phase = Phase::Unknown;
        pump.observe_pending("demo", &[(path.clone(), row.clone())]);
        assert_ne!(pump.pending_state(), &queued, "delivery unconfirmed is a pending-state change");
        let unknown = pump.pending_state().clone();
        row.phase = Phase::Received;
        pump.observe_pending("demo", &[(path.clone(), row.clone())]);
        assert_ne!(pump.pending_state(), &unknown);
        let empty = pump.pending_state().clone();
        let receipts: Vec<_> = (0..1000).map(|n| {
            let mut receipt = row.clone(); receipt.id = format!("received-{n}"); (path.clone(), receipt)
        }).collect();
        pump.observe_pending("demo", &receipts);
        assert_eq!(pump.pending_state(), &empty, "previous receipt IDs do not accumulate");
        assert_eq!(pump.pending_state().len(), 1);
        assert_eq!(pump.scans(), 0, "observing the loaded history performs no new scan");
    }

    #[test]
    fn the_pump_remembers_a_held_queue_until_it_is_delivered_or_cancelled() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-pump-held-{}", std::process::id()));
        let dir = home.join("inbox/demo");
        fs::create_dir_all(&dir).unwrap();
        // Waiting for an approval holds the queue before the pane is looked at, so no tmux is needed.
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"claude", "command":"claude", "status":"needs_approval", "status_since":1,
            "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
        })).unwrap();
        let mut row: Input = serde_json::from_value(serde_json::json!({
            "id":"one", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work",
            "agent_created_at":1, "created_at":200, "queued_at_ns":1, "text":"first", "phase":"queued"
        })).unwrap();
        save(&dir.join("one.json"), &row).unwrap();
        row.id = "two".into();
        row.created_at = 150;
        row.queued_at_ns = 2;
        save(&dir.join("two.json"), &row).unwrap();
        // One for an earlier conversation of the same name, at the front of the queue, and one already received:
        // neither is waiting.
        row.id = "earlier".into();
        row.session_id = Some("previous".into());
        row.created_at = 5;
        row.queued_at_ns = 0;
        save(&dir.join("earlier.json"), &row).unwrap();
        row.id = "done".into();
        row.session_id = Some("s".into());
        row.phase = Phase::Received;
        row.native_receipt_end = Some(0);
        save(&dir.join("done.json"), &row).unwrap();
        let mut pump = InboxPump::default();
        let tmux = Tmux::from_env();
        let tick = |pump: &mut InboxPump, agents: &[Agent]| pump.tick(&home, agents, &tmux, |_| -> Option<()> { panic!("a held message reached a pane") });
        assert!(pump.held().is_empty());
        tick(&mut pump, std::slice::from_ref(&agent)).unwrap();
        assert_eq!(pump.held().get("demo"), Some(&Queued { count: 2, oldest: 150, reason: QueueWait::Approval }));
        assert_eq!(receipt(&home, "demo", "one").unwrap().queue_wait, Some(QueueWait::Approval));
        assert_eq!(receipt(&home, "demo", "earlier").unwrap().phase, Phase::Cancelled);

        cancel(&home, "demo", "one").unwrap();
        tick(&mut pump, std::slice::from_ref(&agent)).unwrap();
        assert_eq!(pump.held().get("demo"), Some(&Queued { count: 1, oldest: 150, reason: QueueWait::Approval }));

        // Delivered and confirmed: nothing is held any more.
        let mut two = receipt(&home, "demo", "two").unwrap();
        two.phase = Phase::Received;
        two.native_receipt_end = Some(0);
        save(&dir.join("two.json"), &two).unwrap();
        tick(&mut pump, std::slice::from_ref(&agent)).unwrap();
        assert!(pump.held().is_empty());

        // A conversation that is gone takes its record with it.
        two.phase = Phase::Queued;
        save(&dir.join("two.json"), &two).unwrap();
        tick(&mut pump, std::slice::from_ref(&agent)).unwrap();
        assert!(pump.held().contains_key("demo"));
        tick(&mut pump, &[]).unwrap();
        assert!(pump.held().is_empty());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_wake_that_lasts_is_looked_at_less_often_but_never_forgotten() {
        let gap = |seconds| wake_gap(Duration::from_secs(seconds)).as_millis();
        assert_eq!([0, 4, 40, 80, 3600].map(gap), [0, 500, 5000, 10_000, 10_000]);
    }

    /// #531: a queue held because its conversation has ended is scanned again only once something can end the hold:
    /// its record (a sleep, a resume), its folder (a new or changed message) or the periodic recheck. Until then the
    /// folder is not even opened, and the hold stays shown.
    #[test]
    fn an_ended_conversations_queue_is_scanned_again_only_once_something_can_end_its_hold() {
        use std::os::unix::fs::MetadataExt;
        let home = crate::test_common::test_dir::root().join(format!("shifu-pump-parked-{}", std::process::id()));
        let dir = home.join("inbox/demo");
        fs::create_dir_all(&dir).unwrap();
        // Ended: the hold comes before the pane is looked at, so no tmux is needed.
        let ended: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"claude", "command":"claude", "status":"exited", "status_since":1,
            "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
        })).unwrap();
        let mut row: Input = serde_json::from_value(serde_json::json!({
            "id":"old", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work",
            "agent_created_at":1, "created_at":100, "text":"fixture", "phase":"received", "native_receipt_end":0
        })).unwrap();
        // The history an inbox keeps, every message it was given, then one queued.
        for n in 0..20 {
            row.id = format!("old-{n}");
            save(&dir.join(format!("{}.json", row.id)), &row).unwrap();
        }
        row.id = "one".into();
        (row.phase, row.native_receipt_end, row.created_at, row.queued_at_ns) = (Phase::Queued, None, 200, 1);
        save(&dir.join("one.json"), &row).unwrap();
        drop(lock(&dir).unwrap());
        settle(&dir);
        let mut pump = InboxPump::default();
        let tmux = Tmux::from_env();
        let offered = std::cell::Cell::new(0);
        let tick = |pump: &mut InboxPump, agent: &Agent| {
            pump.tick(&home, std::slice::from_ref(agent), &tmux, |_| { offered.set(offered.get() + 1); None::<()> }).unwrap()
        };
        let held = |pump: &InboxPump| pump.held().get("demo").map(|q| (q.count, q.reason));
        let touched = || fs::metadata(&dir).map(|m| (m.ctime(), m.ctime_nsec())).unwrap();
        tick(&mut pump, &ended);
        assert_eq!((held(&pump), pump.scans()), (Some((1, QueueWait::Exited)), 1));
        // Noting why it waits changed the folder moments ago: scanned again until that change is a clock tick old.
        tick(&mut pump, &ended);
        assert_eq!(pump.scans(), 2);
        settle(&dir);
        tick(&mut pump, &ended);
        assert_eq!(pump.scans(), 3);
        let parked = touched();
        for _ in 0..10 {
            tick(&mut pump, &ended);
        }
        assert_eq!((pump.scans(), touched()), (3, parked), "nothing changed: the folder is not even opened");
        assert_eq!(held(&pump), Some((1, QueueWait::Exited)), "its hold is still shown");

        // Put to sleep, its record changed: scanned again, then parked again.
        let asleep = Agent { asleep: true, ..ended.clone() };
        tick(&mut pump, &asleep);
        tick(&mut pump, &asleep);
        assert_eq!(pump.scans(), 4);
        // A second message, the folder changed: scanned, and shown with it.
        row.id = "two".into();
        (row.created_at, row.queued_at_ns) = (150, 2);
        save(&dir.join("two.json"), &row).unwrap();
        tick(&mut pump, &asleep);
        assert_eq!((held(&pump), pump.scans()), (Some((2, QueueWait::Exited)), 5));
        settle(&dir);
        tick(&mut pump, &asleep);
        tick(&mut pump, &asleep);
        assert_eq!(pump.scans(), 6);
        // The periodic recheck still comes.
        pump.parked.get_mut("demo").unwrap().at = Instant::now() - QUIET_RECHECK;
        tick(&mut pump, &asleep);
        assert_eq!(pump.scans(), 7);
        // Resumed with its pane alive: scanned on the next tick, and its first message offered to the pane at once.
        assert_eq!(offered.get(), 0);
        tick(&mut pump, &Agent { status: Status::Idle, ..ended.clone() });
        assert_eq!((pump.scans(), offered.get()), (8, 1));
        fs::remove_dir_all(home).unwrap();
    }

    /// #531: a parked message still ends on the tick after its stop file appears, or its deadline comes.
    #[test]
    fn a_parked_message_still_ends_at_its_stop_file_or_its_deadline() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-pump-parked-ends-{}", std::process::id()));
        let dir = home.join("inbox/demo");
        fs::create_dir_all(&dir).unwrap();
        let ended: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"claude", "command":"claude", "status":"exited", "status_since":1,
            "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
        })).unwrap();
        let stop = home.join("stop");
        let mut row: Input = serde_json::from_value(serde_json::json!({
            "id":"one", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work", "agent_created_at":1,
            "created_at":200, "queued_at_ns":1, "text":"first", "phase":"queued", "stop_file":stop
        })).unwrap();
        save(&dir.join("one.json"), &row).unwrap();
        let deadline = now_secs() + 3;
        (row.id, row.queued_at_ns, row.stop_file, row.expires_at) = ("two".into(), 2, None, Some(deadline));
        save(&dir.join("two.json"), &row).unwrap();
        drop(lock(&dir).unwrap());
        let mut pump = InboxPump::default();
        let tmux = Tmux::from_env();
        let tick = |pump: &mut InboxPump| {
            pump.tick(&home, std::slice::from_ref(&ended), &tmux, |_| -> Option<()> { panic!("a held message reached a pane") }).unwrap()
        };
        // Held and noted, then parked once that note is a clock tick old.
        let park = |pump: &mut InboxPump| {
            tick(pump);
            settle(&dir);
            tick(pump);
            let scans = pump.scans();
            tick(pump);
            assert_eq!(pump.scans(), scans, "parked");
        };
        park(&mut pump);
        fs::write(&stop, "").unwrap();
        tick(&mut pump);
        assert_eq!(receipt(&home, "demo", "one").unwrap().phase, Phase::Cancelled);
        assert_eq!(pump.held().get("demo").map(|q| q.count), Some(1), "the next message is held");
        park(&mut pump);
        while now_secs() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        tick(&mut pump);
        assert_eq!(receipt(&home, "demo", "two").unwrap().phase, Phase::Cancelled);
        assert!(pump.held().is_empty());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_held_queue_leaves_out_messages_left_at_an_earlier_welcome_prompt() {
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"codex", "command":"codex", "status":"idle", "status_since":1,
            "cwd":"/work", "created_at":1, "pane_id":"%1"
        })).unwrap();
        let row = |id: &str, pid: u32, created_at: u64| -> (PathBuf, Input) {
            (PathBuf::from(format!("{id}.json")), serde_json::from_value(serde_json::json!({
                "id":id, "agent":"demo", "session_id":null, "startup_pane_pid":pid, "pane":"%1", "cwd":"/work",
                "agent_created_at":1, "created_at":created_at, "text":"fixture", "phase":"queued"
            })).unwrap())
        };
        // The pane was respawned: process 7 is at the welcome prompt now, and 3's message will be cancelled.
        let history = vec![row("now", 7, 200), row("stale", 3, 50), row("also-now", 7, 150)];
        assert_eq!(held_from(&history, 0, &agent, Some(7), QueueWait::Welcome), Queued { count: 2, oldest: 150, reason: QueueWait::Welcome });
    }

    #[test]
    fn a_wait_reason_reads_in_either_language() {
        assert_eq!(QueueWait::Composer.description_in(true), "the input box has a draft or could not be recognized");
        assert_eq!(QueueWait::Composer.description_in(false), "输入框里有草稿，或 Shifu 无法识别输入框");
        assert_eq!(QueueWait::Composer.description(), QueueWait::Composer.description_in(false));
    }

    #[test]
    fn native_receipts_reserve_old_attempts_and_require_complete_bounded_evidence() {
        let root = crate::test_common::test_dir::root().join(format!("shifu-native-receipts-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let log = root.join("native.jsonl");
        // Legacy records lack queued_at_ns and scan cursor; defaults remain readable.
        let mut old: Input = serde_json::from_value(serde_json::json!({
            "id":"old", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work",
            "agent_created_at":1, "created_at":1, "text":"again", "phase":"received",
            "reason":null, "transcript":log, "transcript_offset":0
        })).unwrap();
        let event = "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"again\"}}\n";
        fs::write(&log, event).unwrap();
        let mut next = old.clone();
        next.id = "next".into();
        next.phase = Phase::Written;
        next.transcript_offset = event.len() as u64;
        // A previous hook-confirmed attempt still reserves its delayed native row.
        fs::write(&log, format!("{event}{event}")).unwrap();
        let history = vec![(PathBuf::new(), old.clone()), (PathBuf::new(), next.clone())];
        assert!(native_received(&mut next, &history).unwrap());
        let mut uncertain = old.clone();
        uncertain.phase = Phase::Unknown;
        fs::write(&log, event).unwrap();
        next.transcript_scanned = 0;
        let uncertain_history = vec![(PathBuf::new(), uncertain), (PathBuf::new(), next.clone())];
        assert!(!native_received(&mut next, &uncertain_history).unwrap());
        fs::write(&log, format!("{event}{event}")).unwrap();
        // A foreign session and different text never reserve this conversation's evidence.
        let mut foreign = old.clone();
        foreign.session_id = Some("other".into());
        let mut different = old.clone();
        different.text = "different".into();
        let history = vec![(PathBuf::new(), next.clone()), (PathBuf::new(), foreign), (PathBuf::new(), different)];
        next.transcript_scanned = 0;
        assert!(native_received(&mut next, &history).unwrap());
        // Partial rows are not receipts; completing the same row is observed later.
        fs::write(&log, event.trim_end()).unwrap();
        old.transcript_scanned = 0;
        let history = vec![(PathBuf::new(), old.clone())];
        assert!(!native_received(&mut old, &history).unwrap());
        fs::write(&log, event).unwrap();
        assert!(native_received(&mut old, &history).unwrap());
        // Rotation/truncation cannot move an old submission's cursor backwards.
        next.transcript_scanned = u64::MAX;
        fs::write(&log, "").unwrap();
        assert!(!native_received(&mut next, &history).unwrap());
        // An empty oversized suffix cannot masquerade as receipt evidence.
        let file = File::create(&log).unwrap();
        file.set_len(2 * 1024 * 1024 + 1).unwrap();
        old.transcript_scanned = 0;
        assert!(!native_received(&mut old, &history).unwrap());
        // A unique submission still finds its row in the bounded tail of a huge log.
        use std::io::Write;
        writeln!(fs::OpenOptions::new().append(true).open(&log).unwrap()).unwrap();
        write!(fs::OpenOptions::new().append(true).open(&log).unwrap(), "{event}").unwrap();
        old.transcript_scanned = 0;
        old.phase = Phase::Written;
        let history = vec![(PathBuf::new(), old.clone())];
        assert!(native_received(&mut old, &history).unwrap());
        assert_eq!(old.native_receipt_end, Some(log.metadata().unwrap().len()));
        // A known consumed event, however old, does not reserve new evidence.
        old.phase = Phase::Received;
        next.transcript_offset = log.metadata().unwrap().len();
        next.transcript_scanned = 0;
        write!(fs::OpenOptions::new().append(true).open(&log).unwrap(), "{event}").unwrap();
        let history = vec![(PathBuf::new(), old), (PathBuf::new(), next.clone())];
        assert!(native_received(&mut next, &history).unwrap());
        // A bounded tail can start inside a Chinese UTF-8 code point. Receipt
        // positions must still use original bytes, not replacement-character text.
        let mut unicode_log = format!("{}\n{event}", serde_json::json!({
            "type":"assistant", "content":"汉".repeat(800_000)
        }));
        let start = unicode_log.len() - 2 * 1024 * 1024;
        if std::str::from_utf8(&unicode_log.as_bytes()[start..]).is_ok() {
            unicode_log.insert(unicode_log.len() - 1, ' ');
        }
        let start = unicode_log.len() - 2 * 1024 * 1024;
        assert!(std::str::from_utf8(&unicode_log.as_bytes()[start..]).is_err());
        fs::write(&log, &unicode_log).unwrap();
        next.transcript_offset = 0;
        next.transcript_scanned = 0;
        next.native_receipt_end = None;
        let history = vec![(PathBuf::new(), next.clone())];
        assert!(native_received(&mut next, &history).unwrap());
        assert_eq!(next.native_receipt_end, Some(unicode_log.len() as u64));
        fs::remove_file(&log).unwrap();
        assert!(native_received(&mut next, &history).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn legacy_hook_recovery_uses_its_own_bounded_history_before_new_submission() {
        use std::io::Write;
        let root = crate::test_common::test_dir::root().join(format!("shifu-legacy-recovery-{}", std::process::id()));
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"codex", "command":"codex", "status":"idle", "status_since":1,
            "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
        })).unwrap();
        let event = "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"again\"}}\n";
        for has_old_user in [false, true] {
            let home = root.join(if has_old_user { "with-old" } else { "without-old" });
            fs::create_dir_all(home.join("inbox/demo")).unwrap();
            let log = home.join("native.jsonl");
            fs::write(&log, if has_old_user { event } else { "" }).unwrap();
            let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
            writeln!(file, "{}", serde_json::json!({"type":"assistant","content":"x".repeat(2 * 1024 * 1024 + 100)})).unwrap();
            let new_offset = log.metadata().unwrap().len();
            write!(file, "{event}").unwrap();
            let old: Input = serde_json::from_value(serde_json::json!({
                "id":"old", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work",
                "agent_created_at":1, "created_at":1, "text":"again", "phase":"received",
                "reason":null, "transcript":log, "transcript_offset":0
            })).unwrap();
            let mut new = old.clone();
            new.id = "new".into();
            new.phase = Phase::Written;
            new.queued_at_ns = 2;
            new.transcript_offset = new_offset;
            new.transcript_scanned = new_offset;
            save(&path(&home, "demo", "old").unwrap(), &old).unwrap();
            save(&path(&home, "demo", "new").unwrap(), &new).unwrap();
            pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
            let old = receipt(&home, "demo", "old").unwrap();
            let new = receipt(&home, "demo", "new").unwrap();
            assert_eq!(old.phase, Phase::Received);
            assert_eq!(old.native_receipt_end, has_old_user.then_some(event.len() as u64));
            assert_eq!(new.phase, if has_old_user { Phase::Received } else { Phase::Written });
            let old_bytes = fs::read(path(&home, "demo", "old").unwrap()).unwrap();
            // Growing unrelated live output does not repeat recovery of a fixed old window.
            writeln!(file, "{{\"type\":\"assistant\"}}").unwrap();
            pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
            acknowledge(&home, &agent, "again").unwrap();
            assert_eq!(fs::read(path(&home, "demo", "old").unwrap()).unwrap(), old_bytes);
            assert_eq!(receipt(&home, "demo", "new").unwrap().phase, new.phase);
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn completed_legacy_history_is_not_reconciled_without_pending_input() {
        let root = crate::test_common::test_dir::root().join(format!("shifu-completed-history-{}", std::process::id()));
        let dir = root.join("inbox/demo");
        fs::create_dir_all(&dir).unwrap();
        let log = root.join("native.jsonl");
        fs::write(&log, "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"old prompt\"}}\n").unwrap();
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"codex", "command":"codex", "status":"idle", "status_since":1,
            "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
        })).unwrap();
        let legacy = serde_json::json!({
            "id":"old", "agent":"demo", "session_id":"s", "pane":"%1", "cwd":"/work",
            "agent_created_at":1, "created_at":1, "text":"old prompt", "phase":"received",
            "reason":null, "transcript":log, "transcript_offset":0, "legacy_extra":"preserve bytes"
        }).to_string();
        let rows: Vec<String> = (0..71).map(|n| {
            let mut row: serde_json::Value = serde_json::from_str(&legacy).unwrap();
            row["id"] = serde_json::json!(format!("old{n}"));
            row.to_string()
        }).collect();
        for (n, row) in rows.iter().enumerate() { fs::write(dir.join(format!("old{n}.json")), row).unwrap(); }
        pump_one(&root, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
        acknowledge(&root, &agent, "old prompt").unwrap();
        for (n, row) in rows.iter().enumerate() {
            assert_eq!(&fs::read_to_string(dir.join(format!("old{n}.json"))).unwrap(), row);
        }
        // Corrupt queue data propagates as an error instead of inventing a receipt.
        fs::write(dir.join("broken.json"), "{").unwrap();
        assert!(acknowledge(&root, &agent, "old prompt").is_err());
        assert!(pump_one(&root, std::slice::from_ref(&agent), &Tmux::from_env()).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn recent_is_bounded_private_and_scoped_to_current_identity() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-recent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("agents")).unwrap();
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"codex", "command":"codex", "status":"idle", "status_since":10, "cwd":"/work", "created_at":10,
            "session_id":"session", "pane_id":"%1"
        })).unwrap();
        fs::write(home.join("agents/demo.json"), serde_json::to_vec(&agent).unwrap()).unwrap();
        for n in 0..35 {
            let mut row = enqueue(&home, &agent, &format!("m{n:02}"), &"中文 long\n".repeat(100), None, None).unwrap();
            row.created_at = 100 + n;
            row.queued_at_ns = if n % 2 == 0 { 0 } else { (100 + n) * 1_000_000_000 };
            save(&path(&home, "demo", &row.id).unwrap(), &row).unwrap();
        }
        let rows = recent(&home, "demo").unwrap();
        assert_eq!(rows.len(), 30);
        assert_eq!(rows[0].id, "m34");
        assert_eq!(rows[29].id, "m05");
        assert_eq!(rows[0].summary.chars().count(), 121);
        let json = serde_json::to_value(&rows[0]).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 4);
        assert!(json.get("text").is_none() && json.get("transcript").is_none());
        assert_eq!(cancel_current(&home, "demo", "m34").unwrap().phase, Phase::Cancelled);
        assert!(cancel_current(&home, "demo", "m34").is_err());
        let mut resumed = agent.clone();
        resumed.pane_id = Some("%2".into());
        fs::write(home.join("agents/demo.json"), serde_json::to_vec(&resumed).unwrap()).unwrap();
        assert_eq!(recent(&home, "demo").unwrap().len(), 30);
        resumed.session_id = Some("new-native-session".into());
        fs::write(home.join("agents/demo.json"), serde_json::to_vec(&resumed).unwrap()).unwrap();
        assert!(recent(&home, "demo").unwrap().is_empty());
        assert!(cancel_current(&home, "demo", "m33").is_err());
        // The CLI single-message lookup remains available for explicit history inspection.
        assert_eq!(original_text(&receipt(&home, "demo", "m33").unwrap()).unwrap(), "中文 long\n".repeat(100));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_long_message_is_typed_as_one_short_line_pointing_at_its_file() {
        // 11-23: a project lead's long message showed up as `❯ [Pasted text #4]` and was never submitted.
        let home = crate::test_common::test_dir::root().join(format!("shifu-long-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "name":"demo", "kind":"claude", "command":"claude", "status":"idle", "status_since":10, "cwd":"/work", "created_at":10,
            "session_id":"session", "pane_id":"%1"
        })).unwrap();
        let long = format!("（组长转来）第一行要点\n{}", "细节".repeat(300));
        let row = enqueue(&home, &agent, "long", &long, None, None).unwrap();
        assert!(!row.text.contains('\n') && row.text.chars().count() < 200, "{}", row.text);
        assert!(row.text.starts_with("（组长转来）第一行要点…") && row.text.contains("long.md"), "{}", row.text);
        assert_eq!(original_text(&row).unwrap(), long);
        // Re-sending the same id and text is the same message, not a conflict.
        assert_eq!(enqueue(&home, &agent, "long", &long, None, None).unwrap().text, row.text);
        assert!(enqueue(&home, &agent, "long", "别的话", None, None).is_err());
        let screen = format!("❯ {}\n───\n  ⏵⏵ bypass permissions on", row.text);
        assert!(composer_contains(Kind::Claude, &screen, &row.text));
        let short = enqueue(&home, &agent, "short", "（组长转来）测完告诉我", None, None).unwrap();
        assert_eq!((short.text.as_str(), short.full_text.is_none()), ("（组长转来）测完告诉我", true));
        // The sender is kept with the message (#359), and only when there is one.
        let sent = enqueue_from(&home, &agent, "sent", "测完了", Some("codex-a"), None, None).unwrap();
        assert_eq!(read(&path(&home, "demo", "sent").unwrap()).unwrap().from.as_deref(), Some("codex-a"));
        assert_eq!(sent.from.as_deref(), Some("codex-a"));
        assert!(!fs::read_to_string(path(&home, "demo", "short").unwrap()).unwrap().contains("\"from\""));
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn closing_takes_only_a_box_that_is_surely_empty() {
        let rule = "─".repeat(20);
        let claude = |inside: &str| format!("{rule}\n❯ {inside}\n{rule}\n  ⏵⏵ bypass permissions on");
        assert!(box_surely_empty(Kind::Claude, &claude("")));
        // A suggestion is drawn dim; with colour off the same words are a draft.
        assert!(box_surely_empty(Kind::Claude, &format!("\x1b[0m{}", claude("\x1b[2mrun the tests\x1b[0m"))));
        assert!(!box_surely_empty(Kind::Claude, &claude("run the tests")));
        // A draft that starts on a second line, even one reading like Codex's model footer (review, 2026-12-06).
        assert!(!box_surely_empty(Kind::Claude, &claude("\n  GPT-5 migration plan\n  Preserve the customer notes.")));
        assert!(!box_surely_empty(Kind::Claude, "❯ \n? for shortcuts"));
        // The box as captured with its colours, and with a label in its upper rule.
        for upper in [rule.clone(), format!("\x1b[38;5;244m{rule}\x1b[39m"), format!("{rule} high ──")] {
            let screen = format!("⏺ Done.\n{upper}\n\x1b[39m❯\u{a0}\x1b[2m确认\x1b[0m\n{rule}\n  ⏵⏵ bypass permissions on");
            assert!(box_surely_empty(Kind::Claude, &screen), "{screen}");
        }
        // A draft whose last line is the prompt mark alone, as in a pasted shell example (review of #549), under words,
        // an empty first line, or a pasted rule; and one that goes on with a rule, or holds a whole pasted box.
        for draft in ["Explain this output\n  ❯", "\n  ❯", &format!("What is this?\n  {rule}\n  ❯"), &format!("\n  {rule}\n  What is this?"),
            &format!("What is this?\n  {rule}\n  ❯\n  {rule}")] {
            assert!(!box_surely_empty(Kind::Claude, &claude(draft)), "{draft}");
        }
        let codex = "\x1b[1m»\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m\n\n  \x1b[2mGPT-6.2-Sol xhigh · Main\x1b[0m\n  \x1b[2m← for agents · ? for shortcuts\x1b[0m";
        assert!(box_surely_empty(Kind::Codex, codex));
        assert!(!box_surely_empty(Kind::Codex, &codex.replace("\x1b[2mAsk Codex to do anything\x1b[0m", "half a reply")));
        // As captured from a real Codex (2026-12-06): plain model line, wrapped, bold marks in the footer.
        let real = "\x1b[1m›\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m\n\n  GPT-6.2-Astra medium · ~/Desktop/Workspace/nalu-dev · Review Shifu\n  code\n  \x1b[1m←\x1b[0m for agents · \x1b[1m?\x1b[0m for shortcuts";
        assert!(box_surely_empty(Kind::Codex, real));
        assert_eq!(box_state(Kind::Codex, &real.replace("\x1b[2mAsk Codex to do anything\x1b[0m", "draft")), BoxState::PossibleDraft);
        // Without colour the placeholder and the same words typed look alike (review, 2026-12-06): awake.
        assert!(!box_surely_empty(Kind::Codex, "» Ask Codex to do anything\n\n  GPT-6.2-Sol xhigh\n  ← for agents · ? for shortcuts"));
        assert!(!box_surely_empty(Kind::Codex, "\x1b[0m» Ask Codex to do anything\n    the second line of a draft\n\n  GPT-6.2-Sol xhigh"));
        assert!(!box_surely_empty(Kind::Codex, "» \n  GPT-5 migration plan\n\n  GPT-6.2-Sol xhigh\n  ← for agents · ? for shortcuts"));
        assert!(!box_surely_empty(Kind::Codex, "» \n\n  GPT-5 migration plan\n  Preserve the customer notes."));
    }
    #[test]
    fn codex_bordered_box_needs_two_matching_rules_and_the_dim_placeholder() {
        // capture-pane -e from an isolated Codex 0.180.0 at 67 columns, with and without typed text (#607).
        let rule = format!("\x1b[38;5;244m{}", "─".repeat(67));
        let prompt = "\x1b[1m\x1b[39m›\x1b[0m ";
        let hint = "\x1b[2mAsk Codex to do anything\x1b[0m";
        let captured = format!("{rule}\n{prompt}{hint}\n{rule}\n\x1b[39m  \x1b[1m?\x1b[0m for shortcuts");
        let empty = |screen: &str| box_surely_empty(Kind::Codex, screen);
        assert!(empty(&captured));
        assert!(empty(&captured.replace('›', "»")));
        assert!(!empty(&captured.replace("Ask Codex to do anything", "Ask Codex to do")));
        for draft in [
            "unsent words", "Ask Codex to do anything", "\x1b[2mAsk Codex to do anything\x1b[0m draft",
            "Ask Codex to do anything This is a deliberately long unsent\n  draft to test line wrapping.",
            "\n  second line", "\x1b[2mAsk Codex to do anything\x1b[0m\n  more", "",
        ] {
            assert!(!empty(&captured.replace(hint, draft)), "{draft:?}");
        }
        let line = format!("{prompt}{hint}");
        for other in ["text", "─", "─────────────── padded ──", &format!("  {rule}"), &"─".repeat(66)] {
            assert!(!empty(&format!("{other}\n{line}\n{rule}")));
            assert!(!empty(&format!("{rule}\n{line}\n{other}")));
        }
        assert!(!empty(&format!("{line}\n{rule}")));
        assert!(!empty(&format!("{rule}\n{line}")));
        assert!(!empty(&format!("{rule}\n  {line}\n{rule}")));
        assert!(!empty(&format!("─\n{line}\n─")));
        assert!(!empty(&format!("  {rule}\n{line}\n  {rule}")));
        assert!(!empty(&format!("{rule}\n› Ask Codex to do anything\n{rule}")));
    }

    #[test]
    fn ambiguous_screens_do_not_diagnose_a_draft() {
        for screen in [
            "", "› old message", "› Ask Codex to do anything\n\n  footer",
            "\x1b[1;2m› \x1b[0mhelp\n\n• Press ? for shortcuts.",
            "\x1b[1m›\x1b[0m submitted\n\n  • Press ? for shortcuts.",
            "\x1b[1m›\x1b[0m submitted\n\n  GPT-6.2-Sol high",
            "\x1b[1m›\x1b[0m submitted\n\n  unrelated line\n  ? for shortcuts",
            "\x1b[1;2m› \x1b[0msubmitted\n\n  GPT-5 migration plan",
            "\x1b[1;2m› \x1b[0msubmitted\n\n  GPT-5 migration plan\n  ? for shortcuts",
            "\x1b[1m›\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m\n────────────────────────────",
            "\x1b[1m»\x1b[0m draft\n  continuation\n\n  footer",
        ] {
            assert_eq!(box_state(Kind::Codex, screen), BoxState::Unknown, "{screen:?}");
        }
        assert_eq!(box_state(Kind::Claude, "❯ old message\n\n  footer"), BoxState::Unknown);
    }

    #[test]
    fn codex_with_the_agents_footer_marks_its_box_with_a_double_angle() {
        // Captured with `capture-pane -e` from Codex with the "← for agents" footer (2026-11-29): an earlier
        // message in the scrollback starts with `›`, the empty box with `»` and a dim placeholder.
        let screen = "\x1b[1;2m› \x1b[0mreview these fixes for the other session\n\n\x1b[2m• \x1b[0mSent all 11 findings.\n\n\
            \x1b[1m»\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m\n\n\
            \x20 GPT-6.2-Sol ultra · ~/Desktop/Workspace/nalu-dev · Review code · Main [default]\n\
            \x20 \x1b[1m←\x1b[0m for agents · \x1b[1m?\x1b[0m for shortcuts      ⚠ 1 warning · \x1b[1mf2\x1b[0m to view\n";
        assert!(composer_empty(Kind::Codex, screen));
        let (history, _) = screen.split_once("\x1b[1m»").unwrap();
        assert_eq!(box_state(Kind::Codex, history), BoxState::Unknown);
        let drafted = screen.replace("\x1b[2mAsk Codex to do anything\x1b[0m", "half-written reply");
        assert!(!composer_empty(Kind::Codex, &drafted));
        assert_eq!(box_state(Kind::Codex, &drafted), BoxState::PossibleDraft);
        let pasted = "› review these fixes\n\n» Please recheck the two PRs\n\n  GPT-6.2-Sol ultra · Main\n  ← for agents · ? for shortcuts\n";
        assert!(composer_contains(Kind::Codex, pasted, "Please recheck the two PRs"));
        assert!(!composer_contains(Kind::Codex, pasted, "review these fixes"));
        // Claude does not take Codex's marks.
        assert!(!composer_empty(Kind::Claude, "» \n? for shortcuts"));
    }

    #[test]
    fn only_recognized_empty_composers_are_writable() {
        assert!(composer_empty(
            Kind::Codex,
            "Working\n› Ask Codex to do anything\n\nGPT-6\n? for shortcuts"
        ));
        assert!(composer_empty(
            Kind::Claude,
            "Working\n❯\n⏵⏵ bypass permissions on"
        ));
        // What the agents draw today (2026-11): Claude puts a rule under its input box, Codex a second footer line,
        // and a long model line wraps in a narrow pane.
        let rule = "─".repeat(40);
        assert!(composer_empty(
            Kind::Claude,
            &format!("⏺ 每分钟最多 60 次。\n{rule}\n❯ \n{rule}\n  ⏵⏵ bypass permissions on (shift+tab to cycle) · ← 1 agent")
        ));
        assert!(composer_empty(
            Kind::Codex,
            "› Ask Codex to do anything\n\n  GPT-6.2-Sol xhigh · ~/work/a-long-folder-name-that-\n  wraps · 标题\n  ← for agents · ? for shortcuts      ⚠ 3 warnings · f2 to view"
        ));
        assert!(!composer_empty(Kind::Claude, &format!("{rule}\n❯ \n  第二行草稿\n{rule}\n  ⏵⏵ bypass permissions on")));
        assert!(!composer_empty(Kind::Claude, &format!("{rule}\n❯ 写到一半\n{rule}\n  ⏵⏵ bypass permissions on")));
        assert!(composer_contains(
            Kind::Claude,
            &format!("{rule}\n❯ 这个任务的终点、重点和清单在 /h/goals/t-1.md。动手前\n  先读它\n{rule}\n  ⏵⏵ bypass permissions on"),
            "这个任务的终点、重点和清单在 /h/goals/t-1.md。动手前先读它"
        ));
        assert!(!composer_contains(Kind::Claude, &format!("{rule}\n❯ 别的话\n{rule}\n  ⏵⏵ bypass"), "要送的话"));
        // Captured with colours: a suggested next message (Claude) and the placeholder (Codex) are drawn dim and
        // are not input; typed text is not dim, whatever colour it has.
        assert!(composer_empty(Kind::Claude, &format!("{rule}\n\x1b[39m❯\u{a0}\x1b[2m确认\x1b[0m\n{rule}\n  ⏵⏵ bypass permissions on")));
        assert!(composer_empty(Kind::Codex, "\x1b[1m›\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m\n\n  \x1b[2mGPT-6.2-Sol xhigh\x1b[0m"));
        assert!(!composer_empty(Kind::Claude, &format!("{rule}\n\x1b[39m❯\u{a0}确认\x1b[0m\n{rule}\n  ⏵⏵ bypass permissions on")));
        assert!(!composer_empty(Kind::Claude, &format!("{rule}\n❯\u{a0}\x1b[38;2;200;200;200m写到一半\x1b[0m\n{rule}")));
        assert!(!composer_empty(Kind::Claude, &format!("{rule}\n❯\u{a0}\x1b[2m建议\x1b[22m又打了字\x1b[0m\n{rule}")));
        // NO_COLOR=1: the suggestion is plain text; the cursor at its start tells it from a draft.
        let plain = format!("{rule}\n❯\u{a0}continue\n{rule}\n  ⏵⏵ bypass permissions on");
        assert!(composer_empty_at(Kind::Claude, &plain, Some((2, 1))));
        assert!(!composer_empty_at(Kind::Claude, &plain, Some((10, 1))), "cursor after the text: a draft");
        assert!(!composer_empty_at(Kind::Claude, &plain, None));
        assert!(!composer_empty_at(Kind::Claude, &format!("{rule}\n❯\u{a0}continue\n  second line\n{rule}"), Some((2, 1))));
        // With colour on, a normal-coloured word stays a draft wherever the cursor is.
        assert!(!composer_empty_at(Kind::Claude, &format!("{rule}\n\x1b[39m❯\u{a0}确认\x1b[0m\n{rule}"), Some((2, 1))));
        for screen in [
            "› my unfinished draft",
            "›\n  second line draft\nGPT-6",
            "permission required\n1. approve\n2. deny",
            "› Ask Codex to do anything\n  pasted second line",
        ] {
            assert!(!composer_empty(Kind::Codex, screen), "{screen}");
        }
    }

    #[test]
    fn a_link_on_a_colourless_screen_does_not_turn_a_suggestion_into_a_draft() {
        let rule = "─".repeat(40);
        let plain = format!("⏺ done\n{rule}\n❯\u{a0}keep going\n{rule}\n  ⏵⏵ bypass permissions on");
        assert!(composer_empty_at(Kind::Claude, &plain, Some((2, 2))), "the 11-23 case still passes");
        // As captured on the Mac mini 12-03: a link in the answer above the box, both terminators.
        for end in ["\x1b\\", "\x07"] {
            let linked = format!("⏺ (\x1b]8;id=15j27ao;https://example.com/issues/330{end}https://example.com/issues/330\x1b]8;;{end}).\n{rule}\n❯\u{a0}keep going\n{rule}\n  ⏵⏵ bypass permissions on");
            assert!(composer_empty_at(Kind::Claude, &linked, Some((2, 2))), "a link above the box made the suggestion a draft");
            // Typed text leaves the cursor after it: still a draft, link or not.
            assert!(!composer_empty_at(Kind::Claude, &linked, Some((12, 2))));
        }
        // With colour on, the cursor is not consulted: undimmed text is a draft wherever the cursor is.
        let coloured = format!("\x1b[32m⏺\x1b[0m done\n{rule}\n❯\u{a0}keep going\n{rule}\n  ⏵⏵ bypass permissions on");
        assert!(!composer_empty_at(Kind::Claude, &coloured, Some((2, 2))));
    }

    #[test]
    fn a_link_in_the_input_line_is_read_as_its_text_only() {
        let line = "❯ see \x1b]8;;https://example.com/a\x1b\\the page\x1b]8;;\x1b\\ now";
        let text: String = styled(line).iter().map(|(c, _)| c).collect();
        assert_eq!(text, "❯ see the page now");
        let bell: String = styled("a\x1b]8;;https://example.com\x07b\x1b]8;;\x07c").iter().map(|(c, _)| c).collect();
        assert_eq!(bell, "abc");
    }

    #[test]
    fn pasted_text_keeps_visible_spacing_while_accepting_real_line_wraps() {
        let same = |visible: &str, expected: &str| composer_contains(Kind::Codex, &format!("› {visible}\nGPT-6"), expected);
        assert!(!same("Review the bluefile.", "Review the blue file."));
        assert!(!same("Review the blue file.", "Review the bluefile."));
        assert!(!same("two spaces", "two  spaces"));
        assert!(same("two  spaces", "two  spaces"));
        assert!(same("跨行的消息\n  也可核实", "跨行的消息也可核实"));
        assert!(same("first line\n  second line", "first line\nsecond line"));
        assert!(same("first    second", "first\tsecond"));
        assert!(!same("firstsecond", "first\tsecond"));
        assert!(!same("first    secondword", "first\tsecond word"));
    }

    #[test]
    fn a_box_looked_at_late_holds_the_message_and_nothing_else() {
        // As Codex 0.180.0 and Claude Code 2.1.358 draw them; the cursor `column` columns into row `row` of the box.
        let codex = |inside: &str, column: usize, row: usize| holds_only(Kind::Codex, &format!("› an older message\n\n────\n› {inside}\n────\n  GPT-6"), Some((column, 3 + row)), "读 the blue file");
        let claude = |inside: &str, column: usize, row: usize| holds_only(Kind::Claude, &format!("────\n❯\u{a0}{inside}\n────\n  ⏵⏵ auto mode on"), Some((column, 1 + row)), "读 the blue file");
        for holds in [&codex as &dyn Fn(&str, usize, usize) -> bool, &claude] {
            assert!(holds("读 the blue file", 18, 0) && holds("读 the blue\n  file", 6, 1));
            for (other, end) in [("", 2), ("读 the", 8), ("读 the blue file, and", 23), ("so 读 the blue file", 21)] { assert!(!holds(other, end, 0), "{other:?}"); }
            assert!(!holds("读 the blue file\n  and the red one", 17, 1) && !holds("读 the blue file\n", 2, 1));
            // What `composer_contains` takes for the agent's footer, as someone typed it, here or after an empty line; and
            // with the cursor moved up from there.
            for (footer, end) in [("gpt-5 is the one", 18), ("GPT-5", 7), ("say ? for shortcuts", 21), ("enter/esc", 11), ("⏵⏵", 4), ("────", 6)] {
                assert!(!holds(&format!("读 the blue file\n  {footer}"), end, 1), "{footer}");
                assert!(!holds(&format!("读 the blue file\n\n  {footer}"), end, 2), "{footer}");
            }
            assert!(!holds("读 the blue file\n  gpt-5", 7, 0));
        }
        assert!(composer_contains(Kind::Codex, "› read the blue file\n  gpt-5 is the one\n\n  GPT-6", "read the blue file"));
        assert!(!holds_only(Kind::Codex, "› read the blue file\n  GPT-6", None, "read the blue file"));
    }
}

#[cfg(test)]
mod reply_tests;
