//! agent 文件：`<SHIFU_HOME>/agents/<name>.json`，原子写入；命名规则。

use crate::status::{Status, WaitKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub type Res<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Claude,
    Codex,
    /// Tencent's CodeBuddy Code CLI: Claude Code's flags and hook events, so it is driven the same way.
    CodeBuddy,
    /// Moonshot's Kimi Code CLI (`kimi`; agents from the old `kimi-cli` start it too): hooks come only from its config file.
    Kimi,
    Antigravity,
    StepFun,
    Qwen,
    /// opencode (`opencode-ai`): status through a plugin named in `OPENCODE_CONFIG_CONTENT`, the user's config untouched.
    OpenCode,
    /// Pi (`@mariozechner/pi-coding-agent`): the user's own `pi`, with Shifu's status extension added by `--extension`.
    Pi,
    Other,
}

impl Kind {
    /// The kind of the row in `agents_spec::AGENTS` that lists `command`; anything else is a plain command.
    pub fn of_command(command: &str) -> Kind {
        crate::agents_spec::of_command(command).map_or(Kind::Other, |spec| spec.kind)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::Codex => "codex",
            Kind::CodeBuddy => "codebuddy",
            Kind::Kimi => "kimi",
            Kind::Antigravity => "antigravity",
            Kind::StepFun => "stepfun",
            Kind::Qwen => "qwen",
            Kind::OpenCode => "opencode",
            Kind::Pi => "pi",
            Kind::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub name: String,
    pub kind: Kind,
    pub command: String,
    pub cwd: String,
    pub created_at: u64,
    pub status: Status,
    pub status_since: u64,
    pub window_id: Option<String>,
    pub pane_id: Option<String>,
    pub session_id: Option<String>,
    pub last_message: Option<String>,
    /// One line on what it waits for while it needs the user: the question it asked, the command it wants approved,
    /// or the closing line of its reply. `None` while it works, and in records written before this field existed. One that
    /// ended keeps a question, or has an empty line when its last turn finished and asked nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    /// Which tool call the pending approval is for (`hook::approval_key`: who asked, the tool, what it touches), so a
    /// parallel call or a sub-agent finishing does not clear it. Only while `NeedsApproval`; absent in older records,
    /// which fall back to the plain rules in `status::next_status`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<String>,
    /// Picked when the agent was created; `None` leaves it to the CLI's own default. Passed again on resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// A name the user gave the agent (right-click on its tab); shown instead of the conversation topic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Its last report was a finished turn (`Stop`), set only by a hook that knows this field: a question tool still
    /// open, an approval, a sub-agent's or any other later event clears it, and a record from an older Shifu never has
    /// it. Only such a conversation is offered for closing to free memory (#285).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_done: bool,
    /// `last_message` is from an earlier turn: the one that began since, or that it waits after, has said nothing. Set by
    /// the hooks as a turn begins and ends; a record from before this field never has it, and its words count as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
    /// Whether it was ever given a turn: `Some(false)` from its creation, `Some(true)` from the first hook that only
    /// a turn sends (a prompt, a tool call, an approval, a finished or stopped turn; `hook::TURN_EVENTS`), kept from
    /// then on through every status change, resume and lost tmux server. `None` in records written before it
    /// existed, which cannot tell (#313).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompted: Option<bool>,
    /// Shifu closed it to free memory while it waited on a reply (#285, #361): it is `Exited` but comes back exactly as
    /// it was, when it is opened or sent a message (`shifu tell`/`ask` wake it). Cleared by any save that is not Exited.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asleep: bool,
    /// Its own last Stop said more is coming (#529): background tasks still in flight or wakeups it scheduled
    /// (`hook::HookInput::pending_work`), all of which would end with its process. Set by the conversation's own Stop,
    /// cleared by its next Stop that reports none and by the start of a new turn. Read only by idle sleep, which leaves
    /// such a conversation running (`app_session::closable`, the app's `memory.ts`); `turn_done` is not changed by it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending_work: bool,
    /// Raised by every save of the record (`save`), so anyone holding an older copy can tell it changed since, even
    /// within the same second. A hook whose event changes nothing saves nothing and leaves it as it was (#516).
    /// Records from before it start at 0.
    #[serde(default)]
    pub rev: u64,
    /// The wait it is in now, with an id of its own, and the last id handed out (decision queue step 1). Set by the
    /// hooks (`hook::apply_event`); absent in records from before it, whose wait then has no id until its next prompt.
    #[serde(default, skip_serializing_if = "WaitRecord::is_empty")]
    pub wait: WaitRecord,
    /// The question to the person its last turns left behind, for its row to say once a turn that is not theirs has covered
    /// it. Set by the hooks; no wait, count, notice or sleep goes by it. Absent in records from before it, and lost, with
    /// nothing else, when an earlier version writes the record.
    #[serde(default, skip_serializing_if = "crate::earlier::Earlier::is_empty")]
    pub earlier: crate::earlier::Earlier,
}

/// Which wait a conversation is in, so an answer can be matched to exactly that wait later and refused once it is
/// stale (docs/design/decision-queue.md, step 1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitRecord {
    /// Random, drawn for this record at its first wait: a conversation started later under the same name (names are
    /// reused a day after a record is gone, `recently_ended`) gets another, so its wait ids never repeat this one's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub epoch: String,
    /// The last number handed out in this record. Numbers count up from 1 and are never reused, even within a second.
    #[serde(default)]
    pub seq: u64,
    /// The wait on now; `None` while it waits on nobody (any wait that ends clears it, an answer typed in the
    /// terminal included).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<Wait>,
    /// How many prompts the person wrote here (`hook::by_person`), whichever of its sessions they were in. A question they
    /// were asked is open while it is the same (`ask_you::still_open`, #563). Saved with the status such a prompt sets, so
    /// whoever sees that a turn began sees whose it is.
    #[serde(default)]
    pub person: u64,
    /// It was woken from sleep, and nothing has begun in it or come to it since: how its last turn stood as it slept, which
    /// the wake leaves nowhere else. Set by the wake (`Agent::restarting`) and cleared by the first event that is more than
    /// its own start, compaction or end (`hook::apply_event`). Only Past Tasks goes by it (`app_session::past`). A record
    /// that an earlier version woke does not have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slept: Option<Slept>,
}

/// How the last turn of a conversation that sleeps stood (`Agent::slept`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slept {
    /// It had asked the person nothing.
    Done,
    /// It had asked them something.
    Asking,
    /// Its record does not say, as an earlier version leaves it: its reply may.
    Untold,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    /// `w-<epoch>-<seq>`: unique to this wait of this conversation record.
    pub id: String,
    pub kind: WaitKind,
    /// The hook event that set it (`PermissionRequest`, `PreToolUse`, `Stop`, ...).
    pub event: String,
    /// A fingerprint of what the prompt is (the approval's call, the question, the reply that ended the turn): a
    /// repeated event for the same prompt keeps the id, a different one gets a new id.
    pub key: String,
    /// The tool call's own id, when its hook gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
}

impl WaitRecord {
    pub fn is_empty(&self) -> bool {
        *self == WaitRecord::default()
    }

    /// A new wait, with the next id.
    pub fn begin(&self, kind: WaitKind, event: &str, key: String, call: Option<String>) -> WaitRecord {
        let epoch = if self.epoch.is_empty() { new_epoch() } else { self.epoch.clone() };
        let seq = self.seq + 1;
        let id = format!("w-{epoch}-{seq}");
        WaitRecord { epoch, seq, current: Some(Wait { id, kind, event: event.to_string(), key, call }), person: self.person, slept: None }
    }

    /// No wait on now; the epoch and the counts stay.
    pub fn ended(&self) -> WaitRecord {
        WaitRecord { current: None, ..self.clone() }
    }
}

/// 64 random bits in hex, from the system's generator; should it fail, the process id and the time in nanoseconds.
fn new_epoch() -> String {
    use std::io::Read;
    let mut random = [0u8; 8];
    if fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut random)).is_ok() {
        return random.iter().map(|b| format!("{b:02x}")).collect();
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:x}{nanos:x}", std::process::id())
}

/// What a relaunch of an existing record opens (#315): decided by `Agent::launch_intent` for every relaunch (the app's
/// Resume and Retry, reopening after a restart, the workbench's Resume).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchIntent {
    /// A new conversation: the old one's identity is not used, and is cleared (`relaunching`).
    Fresh,
    /// That exact conversation.
    ResumeById(String),
    /// "The latest conversation in this folder" (`--continue`, `--last`): for one with history but no recorded id.
    ResumeLatest,
}

impl Agent {
    /// The id of its conversation, when one is recorded (a blank one names nothing).
    pub fn named_session(&self) -> Option<&str> {
        self.session_id.as_deref().filter(|s| !s.trim().is_empty())
    }

    /// Signs of earlier work that a record from before `prompted` can carry: a reply on record, or a finished turn.
    pub fn shows_earlier_work(&self) -> bool {
        self.last_message.is_some() || self.turn_done
    }

    /// What a relaunch opens (#315). `retry`: the launch before ended right as it started.
    ///
    /// - Never given a turn (`prompted` false): a new conversation, even if a startup hook named one.
    /// - A recorded id: that conversation.
    /// - Given a turn but no id recorded: the folder's latest conversation.
    /// - A record from before `prompted`, with no id: the folder's latest, as it always did; except a Retry of one
    ///   that shows no earlier work at all, which starts fresh, since "the latest in this folder" could be another
    ///   conversation's. A Retry of one with a reply on record repeats the resume it attempted.
    pub fn launch_intent(&self, retry: bool) -> LaunchIntent {
        match (self.prompted, self.named_session()) {
            (Some(false), _) => LaunchIntent::Fresh,
            (_, Some(id)) => LaunchIntent::ResumeById(id.to_string()),
            (Some(true), None) => LaunchIntent::ResumeLatest,
            (None, None) if retry && !self.shows_earlier_work() => LaunchIntent::Fresh,
            (None, None) => LaunchIntent::ResumeLatest,
        }
    }

    /// The record after a relaunch whose replacement never started, field by field (#315). `self` is the record as
    /// it is now, `before` as it was when the relaunch began, `written` as the relaunch wrote it. A hook's newer
    /// session id stays; otherwise the id the relaunch would have replaced comes back, whatever an ID-less hook
    /// (a prompt, a session end) wrote meanwhile. A turn on record, from before or from a late hook, stays. Every
    /// other field is the current one; the caller marks it exited.
    pub fn after_failed_relaunch(&self, before: &Agent, written: &Agent) -> Agent {
        let newer_id = self.named_session().is_some() && self.session_id != written.session_id;
        let session_id = if newer_id { self.session_id.clone() } else { before.session_id.clone() };
        let prompted = if self.prompted == Some(true) || before.prompted == Some(true) { Some(true) } else { before.prompted };
        Agent { session_id, prompted, ..self.clone() }
    }

    /// It was never given a turn (`prompted`), so it has no conversation of its own to resume: it starts as new.
    /// Resuming it by "the latest conversation in this folder" (`--continue`, `--last`) would put another
    /// conversation's history, such as an earlier one of the 项目经理 in its folder, into what the user opened as a
    /// new one (#313). Its status says nothing here: a lost tmux server marks it exited, and a startup hook can make
    /// it idle without a prompt. A record from before `prompted` existed resumes as it always did, so no
    /// conversation it may have had is lost.
    pub fn never_began(&self) -> bool {
        self.prompted == Some(false)
    }

    /// Its record waits on the person's answer to a question. One from before waits had ids has only the line its turn
    /// ended on.
    pub fn asks_person(&self) -> bool {
        match &self.wait.current {
            Some(wait) => matches!(wait.kind, crate::status::WaitKind::QuestionTool | crate::status::WaitKind::TurnQuestion),
            None => self.waiting_for.as_deref().is_some_and(crate::status::ends_on_question),
        }
    }

    /// How the last turn of this record stood, which is asleep. The line it ended on says so, or an empty one.
    pub fn slept(&self) -> Slept {
        if self.asks_person() { return Slept::Asking }
        let told = self.silent || self.wait.current.is_some() || self.waiting_for.is_some();
        if told { Slept::Done } else { Slept::Untold }
    }

    /// This record as a resume writes it before relaunching: `status` from now, and no finished turn on record
    /// (`turn_done`) until the relaunched agent reports one. Both resumes (the app's and the workbench's) use it.
    /// Only one that is asleep takes with it how its last turn stood (`WaitRecord::slept`), from before a wake that failed
    /// when there was one: a conversation that ended in any other way may have been cut off in a turn.
    /// A record from before `prompted` whose only sign of earlier work is that finished turn would lose it here, and
    /// a Retry after this launch would then take it for untouched and start blank (#315): the evidence is folded
    /// into `prompted` first. An untouched one stays without the flag, as before.
    pub fn restarting(&self, status: Status) -> Agent {
        let prompted = if self.prompted.is_none() && self.shows_earlier_work() { Some(true) } else { self.prompted };
        let slept = self.asleep.then(|| self.wait.slept.unwrap_or_else(|| self.slept()));
        let wait = WaitRecord { slept, ..self.wait.ended() };
        Agent { status, status_since: now_secs(), turn_done: false, prompted, wait, ..self.clone() }
    }

    /// This record as a relaunch writes it: `restarting`, and for a `fresh` start (a new conversation, not a resume)
    /// without the old conversation's identity, so a later turn that names no session never resumes the old one
    /// (#313). Both relaunches (the app's and the workbench's) use it, on the record read under the record lock.
    pub fn relaunching(&self, status: Status, fresh: bool) -> Agent {
        let next = self.restarting(status);
        if fresh { Agent { session_id: None, prompted: Some(false), earlier: Default::default(), ..next } } else { next }
    }

    /// The wait it is in, given the status it shows (`effective_status`): its kind and id, or `WaitKind::None` and no
    /// id when it waits on nobody, or on a wait from before ids were recorded.
    pub fn wait_shown(&self, status: Status) -> (WaitKind, Option<String>) {
        match &self.wait.current {
            Some(wait) if status.is_waiting() && status == self.status => (wait.kind, Some(wait.id.clone())),
            _ => (WaitKind::None, None),
        }
    }

    /// 显示用状态：用 tmux 窗格校正（窗格没了或已死 → 已退出）。
    /// 「其他」类命令没有 hook，启动中就当运行中。
    pub fn effective_status(&self, panes: &HashMap<String, PaneInfo>) -> Status {
        // Left by a launch that died before its session existed: nothing runs, and Resume should be offered.
        if abandoned(self) {
            return Status::Exited;
        }
        if let Some(pane) = &self.pane_id {
            match panes.get(pane) {
                None => return Status::Exited,
                Some(info) if info.dead => return Status::Exited,
                // SessionEnd can arrive while the same terminal agent is still alive. Do not offer Resume over
                // an active process; subsequent hooks restore the more specific running/waiting state.
                Some(_) if self.status == Status::Exited => return Status::Running,
                // Old resumes already in memory/on disk can still say Starting. Apply the saved-session
                // idle state when reading them too, without restarting the pane or rewriting its record.
                Some(_) if self.kind == Kind::Codex && self.status == Status::Starting && self.session_id.is_some()
                    && !crate::app_session::wake::pending(&shifu_home(), &self.name) => return Status::Idle,
                Some(_) => {}
            }
        }
        if self.kind == Kind::Other && self.status == Status::Starting {
            return Status::Running;
        }
        // agy's SessionStart fires only after the first prompt, not when its input box opens.
        if self.kind == Kind::Antigravity && self.status == Status::Starting {
            return Status::Idle;
        }
        self.status
    }
}

/// 刚开或刚恢复时写到窗格 `@shifu_status` 上的状态（标签栏圆点用）。
/// 「其他」类命令没有 hook，之后不会再有人改它，所以直接标运行中，和侧栏的 `effective_status` 一致。
pub fn initial_tab_status(kind: Kind) -> Status {
    match kind {
        Kind::Other => Status::Running,
        Kind::Antigravity => Status::Idle,
        _ => Status::Starting,
    }
}

/// tmux 里一个窗格现在的样子。agent 在哪一页，永远以这里的 `window_id` 为准，不看 agent 文件里存的。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneInfo {
    pub dead: bool,
    pub window_id: String,
    pub index: u32,
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn shifu_home() -> PathBuf {
    match std::env::var_os("SHIFU_HOME") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".shifu"),
    }
}

fn agents_dir() -> PathBuf {
    shifu_home().join("agents")
}

/// 名字只留 `[A-Za-z0-9._-]`，其他换成 `-`；连续的 `-` 合并，开头的 `-`、`.` 和结尾的 `-` 去掉，空了用 `agent`。
/// The result always passes `is_safe_name`.
pub fn sanitize_name(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        let c = if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '-' };
        if c == '-' && out.ends_with('-') {
            continue;
        }
        out.push(c);
    }
    let trimmed = out.trim_start_matches(['-', '.']).trim_end_matches('-');
    if trimmed.is_empty() { "agent".to_string() } else { trimmed.to_string() }
}

/// `<agent>-<目录名>`，与已有名字重名就加 `-2`、`-3`……
/// A name also counts as taken when its tmux session name (`app_session::session_name`, which turns `.` into `_`) is
/// another name's: `claude-my.proj` and `claude-my_proj` would share one session.
pub fn make_name(command: &str, cwd: &Path, taken: &[String]) -> String {
    let program = Path::new(command).file_name().and_then(|s| s.to_str()).unwrap_or(command);
    let dir = cwd.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let base = sanitize_name(&format!("{program}-{dir}"));
    let sessions: Vec<String> = taken.iter().map(|t| crate::app_session::session_name(t)).collect();
    let free = |candidate: &String| !taken.contains(candidate) && !sessions.contains(&crate::app_session::session_name(candidate));
    if free(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(free)
        .expect("无限序列一定有空位")
}

/// The one rule for an agent name, wherever it comes from (a hook's `SHIFU_ID`, the app, the command line, a record
/// on disk): letters, digits, `.`, `_` and `-`, not starting with `.` or `-`. So it is a plain file name in
/// `agents/` and `inbox/` (never `.`, `..`, a path or a hidden file) and never read as an option by tmux.
pub fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

/// `is_safe_name` as an error for the caller to pass on.
pub fn check_name(name: &str) -> Res<()> {
    if is_safe_name(name) {
        Ok(())
    } else {
        Err(crate::trf!(
            "{name:?} 不是合法的对话名：只能用字母、数字、.、_、-，且不能以 . 或 - 开头",
            "{name:?} is not a valid conversation name: only letters, digits, ., _ and -, not starting with . or -"
        ))
    }
}

fn agent_path(name: &str) -> Res<PathBuf> {
    check_name(name)?;
    Ok(agents_dir().join(format!("{name}.json")))
}

/// An exclusive lock on `<dir>/.lock`, released when the file is dropped (or its process dies).
pub(crate) fn lock_in(dir: &Path) -> Res<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".lock"))
        .map_err(|e| crate::trf!("打开 {} 的锁失败: {e}", "Opening the lock of {} failed: {e}", dir.display()))?;
    file.lock().map_err(|e| crate::trf!("锁 {} 失败: {e}", "Locking {} failed: {e}", dir.display()))?;
    Ok(file)
}

/// Hold this from `load` to `save` when changing a record that a live agent's hooks may be changing too. Hooks
/// are separate processes and several fire at once (parallel tool calls); the app writes the same file. Each
/// writes the whole record back, so unlocked the later save undoes the earlier one's change. Keep nothing slow
/// between the two: every hook of every agent waits here.
///
/// Re-entrant within a thread: `save` takes it too, so a caller already holding it nests instead of waiting on
/// itself. Other threads and processes wait (an OS file lock on its own open file each time).
pub fn lock() -> Res<RecordLock> {
    lock_dir(&agents_dir())
}

/// The record lock for records in `dir`: one OS lock per thread at a time, nested holds counted.
fn lock_dir(dir: &Path) -> Res<RecordLock> {
    if HELD.with(|held| held.get()) > 0 {
        HELD.with(|held| held.set(held.get() + 1));
        return Ok(RecordLock { _file: None });
    }
    fs::create_dir_all(dir).map_err(|e| crate::trf!("创建 {} 失败: {e}", "Creating {} failed: {e}", dir.display()))?;
    let file = lock_in(dir)?;
    HELD.with(|held| held.set(1));
    Ok(RecordLock { _file: Some(file) })
}

thread_local! {
    /// How many holds of the record lock this thread has open.
    static HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A hold of the record lock (`lock`); the outermost one releases it when dropped.
pub struct RecordLock {
    _file: Option<fs::File>,
}

impl Drop for RecordLock {
    fn drop(&mut self) {
        HELD.with(|held| held.set(held.get().saturating_sub(1)));
    }
}

/// 先写临时文件再 rename，读的人不会读到半个文件。Under the record lock (taken here when the caller does not hold
/// it), so the revision it allocates is read, raised and written by one writer at a time.
pub fn save(agent: &Agent) -> Res<()> {
    check_name(&agent.name)?;
    save_in(&agents_dir(), agent)
}

fn save_in(dir: &Path, agent: &Agent) -> Res<()> {
    let dest = dir.join(format!("{}.json", agent.name));
    let _lock = lock_dir(dir)?;
    // One past both the copy being saved and what is on disk, so the revision only ever moves forward.
    let on_disk = fs::read_to_string(&dest).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v["rev"].as_u64()).unwrap_or(0);
    // Asleep only while it has ended: a resume, a hook or any other status ends the sleep (#361).
    let agent = &Agent { rev: agent.rev.max(on_disk) + 1, asleep: agent.asleep && agent.status == Status::Exited, ..agent.clone() };
    let text = serde_json::to_string_pretty(agent).map_err(|e| crate::trf!("序列化失败: {e}", "Serializing failed: {e}"))?;
    // A temporary file of its own per save: two threads of one process saving the same record once shared
    // `.<name>.<pid>.tmp`, so one could rename the other's half-written file into place.
    crate::app_session::write_atomic(&dest, &text).map_err(|e| crate::trf!("写 {} 失败: {e}", "Writing {} failed: {e}", dest.display()))
}

/// Like `save`, but only when no record of that name exists yet; `Ok(false)` when one does. The whole file
/// appears at once (written aside, then hard-linked into place, which fails if the name is taken).
pub fn save_new(agent: &Agent) -> Res<bool> {
    let dest = agent_path(&agent.name)?;
    let dir = agents_dir();
    fs::create_dir_all(&dir).map_err(|e| crate::trf!("创建 {} 失败: {e}", "Creating {} failed: {e}", dir.display()))?;
    let text = serde_json::to_string_pretty(agent).map_err(|e| crate::trf!("序列化失败: {e}", "Serializing failed: {e}"))?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".{}.{}.{seq}.new.tmp", agent.name, std::process::id()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e| crate::trf!("写 {} 失败: {e}", "Writing {} failed: {e}", tmp.display()))?;
    let linked = std::io::Write::write_all(&mut file, text.as_bytes()).and_then(|()| fs::hard_link(&tmp, &dest));
    let _ = fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(crate::trf!("建 {} 失败: {e}", "Creating {} failed: {e}", dest.display())),
    }
}

/// Picks a free name and writes its record in one step under the agents lock, so two launches at the same moment
/// (two app windows, the app and `shifu new`) cannot both take it: the second sees the first's file. The file
/// itself is created exclusively, in case a writer that does not take the lock got there first. `also_taken`:
/// names that are not free though no record has them. Nor is that of a conversation that `recently_ended`.
///
/// The returned `Launch` marks the launch as in progress until it is dropped, or its process dies (see
/// `launching`): keep it until the new pane is on the record, or the record is released.
pub fn reserve(also_taken: &[String], command: &str, cwd: &Path, build: impl Fn(String) -> Agent) -> Res<(Agent, Launch)> {
    let _lock = lock()?;
    let mut taken: Vec<String> = list().0.into_iter().map(|a| a.name).collect();
    taken.extend_from_slice(also_taken);
    loop {
        let record = build(make_name(command, cwd, &taken));
        // Taken before the record exists, so nobody sees the record without its launch marked. Only tried: the
        // agents lock is held here, and a Resume holding this launch takes the agents lock next.
        if !recently_ended(&record.name)
            && let Some(launch) = Launch::try_begin(&record.name)?
            && save_new(&record)?
        {
            return Ok((record, launch));
        }
        taken.push(record.name);
    }
}

/// A launch of the named agent in progress: an exclusive lock on `agents/.launch-<name>.lock`, held by the
/// launching process until dropped. A record still `Starting` with no pane and no launch holding this is left
/// from a launch that died before its session existed.
///
/// The file stays: only the lock says a launch runs. Removed on release, a launch already waiting on it would
/// get the old, unlinked file, invisible to `launching`, while a third launch locked a new one at the same path.
/// Its time says when the last conversation of the name ended (`recently_ended`).
pub struct Launch {
    _file: fs::File,
}

/// Locks, in the order every launch takes them: the agent's `Launch`, then the socket's `Tmux::start_lock`,
/// then, briefly, the agents `lock`. `reserve` holds the agents lock and only tries a `Launch`.
impl Launch {
    /// Waits for any other launch of this agent (a create or a Resume) to finish first.
    pub fn begin(name: &str) -> Res<Launch> {
        let (path, file) = Self::open(name)?;
        file.lock().map_err(|e| crate::trf!("锁 {} 失败: {e}", "Locking {} failed: {e}", path.display()))?;
        Ok(Launch { _file: file })
    }

    /// `None` when another launch of this agent is in progress.
    pub(crate) fn try_begin(name: &str) -> Res<Option<Launch>> {
        let (path, file) = Self::open(name)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Launch { _file: file })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(crate::trf!("锁 {} 失败: {e}", "Locking {} failed: {e}", path.display())),
        }
    }

    fn open(name: &str) -> Res<(PathBuf, fs::File)> {
        check_name(name)?;
        let dir = agents_dir();
        fs::create_dir_all(&dir).map_err(|e| crate::trf!("创建 {} 失败: {e}", "Creating {} failed: {e}", dir.display()))?;
        let path = launch_lock_path(name);
        let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path)
            .map_err(|e| crate::trf!("打开 {} 失败: {e}", "Opening {} failed: {e}", path.display()))?;
        Ok((path, file))
    }
}

fn launch_lock_path(name: &str) -> PathBuf {
    agents_dir().join(format!(".launch-{name}.lock"))
}

/// How long after its conversation ended a name may be given to a new one.
const NAME_FREE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether the last conversation named `name` ended less than a day ago, by the date `remove` puts on its launch lock.
/// Its name is not given out yet: whatever still goes by it (End while it can be undone, an open menu or question, a
/// view on another Mac) finds no conversation, never a new one (#548). A date ahead of the clock counts as recent.
fn recently_ended(name: &str) -> bool {
    let ended = fs::metadata(launch_lock_path(name)).and_then(|file| file.modified());
    ended.is_ok_and(|at| at.elapsed().unwrap_or_default() < NAME_FREE_AFTER)
}

/// Whether some process is launching the named agent right now (holds its `Launch`).
pub fn launching(name: &str) -> bool {
    if !is_safe_name(name) {
        return false;
    }
    let Ok(file) = fs::OpenOptions::new().write(true).open(launch_lock_path(name)) else { return false };
    matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock))
}

/// A record left `Starting` with no pane by a launch that is no longer running: it never got a session.
pub fn abandoned(agent: &Agent) -> bool {
    agent.pane_id.is_none() && agent.status == Status::Starting && !launching(&agent.name)
}

/// Undoes `reserve` after a failed start, only while the file is still that launch's: same creation, command and
/// folder, and no pane recorded (a pane means some other start succeeded under the name).
pub fn release(reserved: &Agent) -> Res<()> {
    let _lock = lock()?;
    match load(&reserved.name) {
        Ok(Some(current))
            if current.pane_id.is_none()
                && current.created_at == reserved.created_at
                && current.command == reserved.command
                && current.cwd == reserved.cwd =>
        {
            remove(&reserved.name)
        }
        _ => Ok(()),
    }
}

/// The record of the conversation `name`: `Ok(None)` when there is no such file, `Err` when the file is not its record
/// (`parse_record`), so that nothing done to `name` is done to the conversation a copy speaks of.
pub fn load(name: &str) -> Res<Option<Agent>> {
    let path = agent_path(name)?;
    match fs::read_to_string(&path) {
        Ok(text) => parse_record(&path, &text).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(crate::trf!("读 {} 失败: {e}", "Reading {} failed: {e}", path.display())),
    }
}

/// Deletes the record. Its launch lock is dated first (`recently_ended`): when that fails, the record stays, and with
/// it the name.
pub fn remove(name: &str) -> Res<()> {
    let (path, lock) = Launch::open(name)?;
    lock.set_modified(SystemTime::now()).map_err(|e| crate::trf!("更新 {} 失败: {e}", "Updating {} failed: {e}", path.display()))?;
    match fs::remove_file(agent_path(name)?) {
        Ok(()) => { crate::computer::forget_launch(name); crate::app_session::wake::clear(&shifu_home(), name) }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(crate::trf!("删 {name} 失败: {e}", "Deleting {name} failed: {e}")),
    }
}

/// 读全部 agent。坏文件不让整个列表失败，单独返回问题描述。
pub fn list() -> (Vec<Agent>, Vec<String>) {
    list_with(&agents_dir(), read_record)
}

/// The records in `dir`, in the folder's order, each read by `read`: the record, or why it is left out.
fn list_with(dir: &Path, mut read: impl FnMut(&Path) -> Result<Agent, String>) -> (Vec<Agent>, Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return (Vec::new(), Vec::new());
    };
    let mut agents = Vec::new();
    let mut problems = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_agent_file = path.extension().is_some_and(|e| e == "json")
            && !path.file_name().and_then(|n| n.to_str()).unwrap_or(".").starts_with('.');
        if !is_agent_file {
            continue;
        }
        match read(&path) {
            Ok(agent) => agents.push(agent),
            Err(problem) => problems.push(problem),
        }
    }
    (agents, problems)
}

fn read_record(path: &Path) -> Result<Agent, String> {
    parse_record(path, &read_text(path)?)
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| crate::trf!("读 {} 失败: {e}", "Reading {} failed: {e}", path.display()))
}

/// Whether `path` is where the record of `name` is saved. A disk may spell the file's name another way (case, accents).
fn is_record_of(path: &Path, name: &str) -> bool {
    let own = path.with_file_name(format!("{name}.json"));
    let same = |a: fs::Metadata, b: fs::Metadata| (a.dev(), a.ino()) == (b.dev(), b.ino());
    own == path || path.symlink_metadata().ok().zip(own.symlink_metadata().ok()).is_some_and(|(a, b)| same(a, b))
}

/// The record `text` (read from `path`) holds, or why it is left out.
fn parse_record(path: &Path, text: &str) -> Result<Agent, String> {
    match serde_json::from_str::<Agent>(text) {
        // A record whose name is not one Shifu makes would be joined into paths and tmux commands: left out.
        Ok(agent) if !is_safe_name(&agent.name) => Err(crate::trf!(
            "{} 里的名字 {:?} 不合法，已跳过",
            "{} names the conversation {:?}, which is not a valid name; skipped",
            path.display(),
            agent.name
        )),
        // A copy someone kept (`build-backup.json`, saying `build`) is not that conversation a second time.
        Ok(agent) if !is_record_of(path, &agent.name) => Err(crate::trf!(
            "{} 里写的是对话 {:?}，跟文件名不一致，已跳过",
            "{} names the conversation {:?}, not the one its file name says; skipped",
            path.display(),
            agent.name
        )),
        Ok(agent) => Ok(agent),
        Err(e) => Err(crate::trf!("{} 格式不对: {e}", "{} is malformed: {e}", path.display())),
    }
}

/// `list` for a caller that reads the records again and again (the desktop watcher, every half second, #531): a file
/// is parsed again only when its stamp (`FileStamp`: inode, size, modification and change times) moved, or while its
/// last change is too recent for the stamp to show the next one (`FileStamp::may_hide_changes`). Every save replaces
/// the file (`save`, `save_new`), so a saved record is read on the next call whatever the clock. A file that could not
/// be read (out of file descriptors, say) is tried again on the next call; one that could, malformed or not, is kept.
#[derive(Default)]
pub struct Records {
    seen: HashMap<PathBuf, (crate::app_session::FileStamp, Result<Agent, String>)>,
    parsed: u64,
}

impl Records {
    /// What `list` returns now, in the same order.
    pub fn list(&mut self) -> (Vec<Agent>, Vec<String>) {
        self.list_in(&agents_dir())
    }

    fn list_in(&mut self, dir: &Path) -> (Vec<Agent>, Vec<String>) {
        let now = SystemTime::now();
        let mut before = std::mem::take(&mut self.seen);
        let (seen, parsed) = (&mut self.seen, &mut self.parsed);
        list_with(dir, |path| {
            // Stamped before the read: a write in between leaves a stamp that differs next time.
            let stamp = crate::app_session::FileStamp::read(path).ok();
            let kept = before.remove(path)
                .filter(|(was, _)| stamp.as_ref().is_some_and(|stamp| stamp == was && !stamp.may_hide_changes(now)));
            let read = match kept {
                Some((_, read)) => read,
                None => {
                    let text = read_text(path)?;
                    *parsed += 1;
                    parse_record(path, &text)
                }
            };
            if let Some(stamp) = stamp {
                seen.insert(path.to_path_buf(), (stamp, read.clone()));
            }
            read
        })
    }

    /// How many record files have been read and parsed so far.
    pub fn parsed(&self) -> u64 {
        self.parsed
    }
}

/// 排序用的一行：agent + 校正后的状态 + 它的窗格此刻所在的窗口（窗格没了就是 None）。
#[derive(Clone, Debug)]
pub struct Entry {
    pub agent: Agent,
    pub status: Status,
    pub window: Option<String>,
}

/// Within 等你回复, a question to the user comes before a finished turn, as in the app's 在等你: a question tool's, or a
/// closing line (`waiting_for`) that ends on a question mark.
fn asks_question(agent: &Agent, status: Status) -> bool {
    status == Status::NeedsReply && (agent.wait_shown(status).0 == crate::status::WaitKind::QuestionTool
        || agent.waiting_for.as_deref().is_some_and(crate::status::ends_on_question))
}

/// 等你批准 → 等你回复（先问题、后做完的）→ 运行中 → 启动中/空闲 → 已退出；同组内等得最久的在上。
pub fn sorted_entries(agents: Vec<Agent>, panes: &HashMap<String, PaneInfo>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = agents
        .into_iter()
        .map(|agent| {
            let status = agent.effective_status(panes);
            let window = agent.pane_id.as_ref().and_then(|p| panes.get(p)).map(|info| info.window_id.clone());
            Entry { agent, status, window }
        })
        .collect();
    entries.sort_by(|a, b| {
        let key = |e: &Entry| (e.status.rank(), !asks_question(&e.agent, e.status), e.agent.status_since);
        key(a).cmp(&key(b)).then_with(|| a.agent.name.cmp(&b.agent.name))
    });
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resume_forgets_the_finished_turn() {
        let done = Agent { turn_done: true, ..sample("done", Status::Exited, 5, "%1") };
        let restarted = done.restarting(Status::Starting);
        assert_eq!((restarted.status, restarted.turn_done), (Status::Starting, false));
        assert!(restarted.status_since > done.status_since);
        assert_eq!(restarted.session_id, done.session_id);
    }

    /// Past Tasks goes by it (#645): how the last turn stood is written down as a sleep ends, and by nothing else.
    #[test]
    fn only_a_wake_from_sleep_writes_down_how_the_last_turn_stood() {
        let asleep = |line: Option<&str>, silent: bool| Agent {
            asleep: true, silent, waiting_for: line.map(Into::into), last_message: Some("Done.".into()), ..sample("slept", Status::Exited, 5, "%1")
        };
        for (before, stood) in [(asleep(Some(""), false), Slept::Done), (asleep(Some("All set."), false), Slept::Done), (asleep(Some("Merge?"), false), Slept::Asking),
            (asleep(None, false), Slept::Untold), (asleep(None, true), Slept::Done)] {
            let woken = before.restarting(Status::Starting);
            // Kept in the file also when no wait of this record ever had an id.
            let read: Agent = serde_json::from_str(&serde_json::to_string(&woken).unwrap()).unwrap();
            assert_eq!(read.wait.slept, Some(stood));
            // That wake failed, and its start had cleared the line: the next one has no other way to know.
            let failed = Agent { asleep: true, status: Status::Exited, waiting_for: None, ..read };
            assert_eq!(failed.restarting(Status::Starting).wait.slept, Some(stood));
            // It ended, awake, or had never slept.
            assert_eq!(Agent { asleep: false, status: Status::Exited, ..woken }.restarting(Status::Starting).wait.slept, None);
            assert_eq!(Agent { asleep: false, ..before }.restarting(Status::Starting).wait.slept, None);
        }
        assert!(!serde_json::to_string(&sample("awake", Status::Idle, 5, "%1")).unwrap().contains("slept"));
    }

    #[test]
    fn a_restart_folds_earlier_work_into_prompted_before_clearing_it() {
        // From before `prompted`: a finished turn (or a reply) is the only sign of work, and the restart clears
        // `turn_done`. It is kept as a turn on record, so a Retry after this launch resumes again (#315).
        let legacy = |turn_done: bool, reply: Option<&str>| Agent {
            prompted: None, turn_done, last_message: reply.map(Into::into), session_id: None, ..sample("legacy", Status::Exited, 5, "%1")
        };
        for before in [legacy(true, None), legacy(false, Some("Done."))] {
            let restarted = before.restarting(Status::Starting);
            assert_eq!((restarted.prompted, restarted.turn_done), (Some(true), false));
            assert_eq!(restarted.launch_intent(true), LaunchIntent::ResumeLatest);
            assert_eq!(before.relaunching(Status::Starting, false).prompted, Some(true));
        }
        // Untouched stays without the flag: a Retry of it still starts fresh.
        let untouched = legacy(false, None).restarting(Status::Starting);
        assert_eq!(untouched.prompted, None);
        assert_eq!(untouched.launch_intent(true), LaunchIntent::Fresh);
        // A known answer is not changed, and a fresh relaunch still forgets.
        for prompted in [Some(false), Some(true)] {
            let r = Agent { prompted, turn_done: true, ..legacy(true, None) }.restarting(Status::Starting);
            assert_eq!(r.prompted, prompted);
        }
        assert_eq!(legacy(true, None).relaunching(Status::Starting, true).prompted, Some(false));
    }

    #[test]
    fn concurrent_saves_get_distinct_increasing_revisions() {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-rev-race-{}", std::process::id()));
        for trial in 0..60 {
            let a = sample("race", Status::NeedsReply, trial, "%1");
            save_in(&dir, &a).unwrap();
            let start: u64 = read_rev(&dir);
            // Two writers holding the same old copy, as a hook and the app would, saving at the same moment.
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let writers: Vec<_> = (0..2).map(|_| {
                let (dir, a, barrier) = (dir.clone(), a.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    save_in(&dir, &a).unwrap();
                })
            }).collect();
            writers.into_iter().for_each(|w| w.join().unwrap());
            assert_eq!(read_rev(&dir), start + 2, "trial {trial}: two saves, two revisions");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_of_a_record_is_not_a_second_conversation() {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-record-copy-{}", std::process::id()));
        save_in(&dir, &sample("build", Status::Idle, 5, "%1")).unwrap();
        fs::copy(dir.join("build.json"), dir.join("build-backup.json")).unwrap();
        let (agents, problems) = list_with(&dir, read_record);
        assert_eq!(agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["build"]);
        assert!(problems.len() == 1 && problems[0].contains("build-backup.json") && problems[0].contains("\"build\""), "{problems:?}");
        // Where the disk finds the record by its name, it is that record, however the disk spells it.
        fs::remove_file(dir.join("build-backup.json")).unwrap();
        fs::rename(dir.join("build.json"), dir.join("Build.json")).unwrap();
        let found = usize::from(dir.join("build.json").exists());
        assert_eq!(list_with(&dir, read_record).0.len(), found);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// #531: the watcher's list parses a record again only when its file changed, and reads every save at once.
    #[test]
    fn the_watchers_list_parses_a_record_again_only_when_its_file_changed() {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-records-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Every file gets the same modification time, well in the past, so only what else changed can tell.
        let past = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let age = |name: &str| fs::File::open(dir.join(name)).unwrap().set_modified(past).unwrap();
        for name in ["a", "b"] {
            save_in(&dir, &sample(name, Status::Idle, 5, "%1")).unwrap();
            age(&format!("{name}.json"));
        }
        fs::write(dir.join("bad.json"), "{").unwrap();
        age("bad.json");
        let names = |listed: &(Vec<Agent>, Vec<String>)| {
            let mut names: Vec<String> = listed.0.iter().map(|a| a.name.clone()).collect();
            names.sort();
            names
        };
        let mut records = Records::default();
        let first = records.list_in(&dir);
        assert_eq!(first, list_with(&dir, read_record), "the same list as a plain read");
        assert_eq!((names(&first), first.1.len(), records.parsed()), (vec!["a".to_string(), "b".to_string()], 1, 3));
        for _ in 0..5 {
            assert_eq!(records.list_in(&dir), first);
        }
        assert_eq!(records.parsed(), 3, "nothing changed, nothing parsed again");

        // A save replaces the file: read on the next call, with its old modification time put back too.
        save_in(&dir, &sample("a", Status::NeedsReply, 5, "%1")).unwrap();
        age("a.json");
        let status = |listed: &(Vec<Agent>, Vec<String>), name: &str| listed.0.iter().find(|r| r.name == name).unwrap().status;
        assert_eq!(status(&records.list_in(&dir), "a"), Status::NeedsReply);
        assert_eq!(records.parsed(), 4);
        // Rewritten in place to the same size, its modification time put back: its change time still moved (once the
        // clock that stamps it has: Linux stamps with one that moves every few milliseconds).
        std::thread::sleep(std::time::Duration::from_millis(50));
        let text = fs::read_to_string(dir.join("a.json")).unwrap();
        let edited = text.replace("\"status_since\": 5", "\"status_since\": 7");
        assert!(edited.len() == text.len() && edited != text);
        fs::write(dir.join("a.json"), &edited).unwrap();
        age("a.json");
        assert_eq!(records.list_in(&dir).0.iter().find(|r| r.name == "a").unwrap().status_since, 7);
        assert_eq!(records.parsed(), 5);
        // A file changed moments ago is read again on each call, until the change is older than a clock tick.
        save_in(&dir, &sample("b", Status::Running, 5, "%1")).unwrap();
        assert_eq!(status(&records.list_in(&dir), "b"), Status::Running);
        records.list_in(&dir);
        assert_eq!(records.parsed(), 7);
        // A file that could not be read (here a folder, which cannot be read as one) is a problem, as in `list`, but
        // is not kept: it is read again on the next call, for the error may pass (out of file descriptors, say).
        fs::create_dir(dir.join("d.json")).unwrap();
        age("d.json");
        assert!(records.list_in(&dir).1.iter().any(|problem| problem.contains("d.json")));
        assert!(!records.seen.contains_key(&dir.join("d.json")) && records.seen.contains_key(&dir.join("bad.json")));
        fs::remove_dir(dir.join("d.json")).unwrap();
        // A removed record leaves the list, a new one joins it.
        fs::remove_file(dir.join("b.json")).unwrap();
        save_in(&dir, &sample("c", Status::Idle, 5, "%1")).unwrap();
        assert_eq!(names(&records.list_in(&dir)), ["a", "c"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn read_rev(dir: &Path) -> u64 {
        serde_json::from_str::<Agent>(&fs::read_to_string(dir.join("race.json")).unwrap()).unwrap().rev
    }

    #[test]
    fn the_record_lock_nests_within_a_thread() {
        let outer = lock().unwrap();
        // A save under a held lock must not wait on itself.
        let (tx, rx) = std::sync::mpsc::channel();
        let inner = lock().unwrap();
        drop(inner);
        tx.send(()).unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        drop(outer);
        HELD.with(|held| assert_eq!(held.get(), 0));
    }

    #[test]
    fn every_save_raises_the_revision() {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-rev-{}", std::process::id()));
        let a = sample("rev-test", Status::NeedsReply, 5, "%1");
        save_in(&dir, &a).unwrap();
        let read = |dir: &Path| -> Agent { serde_json::from_str(&fs::read_to_string(dir.join("rev-test.json")).unwrap()).unwrap() };
        let first = read(&dir);
        assert_eq!(first.rev, a.rev + 1);
        // Same second, same status: still a new revision.
        save_in(&dir, &first).unwrap();
        assert_eq!(read(&dir).rev, first.rev + 1);
        // A writer holding an older copy still moves the revision forward, never back.
        save_in(&dir, &a).unwrap();
        assert_eq!(read(&dir).rev, first.rev + 2);
        // A record from before the field reads as revision 0.
        let mut old = serde_json::to_value(&a).unwrap();
        old.as_object_mut().unwrap().remove("rev");
        assert_eq!(serde_json::from_value::<Agent>(old).unwrap().rev, 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn sample(name: &str, status: Status, since: u64, pane: &str) -> Agent {
        Agent {
            name: name.to_string(),
            kind: Kind::Claude,
            command: "claude".to_string(),
            cwd: "/tmp".to_string(),
            created_at: 1,
            status,
            status_since: since,
            window_id: Some("@1".to_string()),
            pane_id: Some(pane.to_string()),
            session_id: None,
            last_message: None, waiting_for: None, approval: None,
            model: None,
            effort: None,
            label: None, turn_done: false, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
        }
    }

    fn live(panes: &[&str]) -> HashMap<String, PaneInfo> {
        panes
            .iter()
            .map(|p| (p.to_string(), PaneInfo { dead: false, window_id: "@1".to_string(), index: 1 }))
            .collect()
    }

    #[test]
    fn name_basic() {
        assert_eq!(make_name("claude", Path::new("/work/myproj"), &[]), "claude-myproj");
    }

    #[test]
    fn name_collision_gets_suffix() {
        let taken = vec!["claude-myproj".to_string()];
        assert_eq!(make_name("claude", Path::new("/a/myproj"), &taken), "claude-myproj-2");
        let taken = vec!["claude-myproj".to_string(), "claude-myproj-2".to_string()];
        assert_eq!(make_name("claude", Path::new("/b/myproj"), &taken), "claude-myproj-3");
    }

    #[test]
    fn name_chinese_dir_is_replaced() {
        assert_eq!(make_name("codex", Path::new("/tmp/x/中文 目录"), &[]), "codex");
        assert_eq!(make_name("codex", Path::new("/tmp/中文 proj 2"), &[]), "codex-proj-2");
    }

    #[test]
    fn name_all_replaced_falls_back() {
        assert_eq!(sanitize_name("中文"), "agent");
        assert_eq!(sanitize_name(""), "agent");
        assert_eq!(sanitize_name("a b/c"), "a-b-c");
        assert_eq!(sanitize_name("v1.2_x"), "v1.2_x");
    }

    #[test]
    fn name_uses_program_basename() {
        assert_eq!(make_name("/usr/bin/gemini", Path::new("/w/p"), &[]), "gemini-p");
    }

    #[test]
    fn safe_names() {
        assert!(is_safe_name("claude-a.b_c"));
        assert!(is_safe_name("claude-my_proj-2"));
        for bad in ["", ".", "..", "../x", "..x", ".hidden", "-t", "a/b", "a b", "a\\b", "x:y", "名字"] {
            assert!(!is_safe_name(bad), "{bad:?}");
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn sanitized_names_are_always_safe() {
        assert_eq!(sanitize_name(".."), "agent");
        assert_eq!(sanitize_name("."), "agent");
        assert_eq!(sanitize_name("../etc"), "etc");
        assert_eq!(sanitize_name(".config"), "config");
        assert_eq!(sanitize_name("-.-x"), "x");
        for raw in ["", ".", "..", "../..", "-.", ".-.", "a/../b", "中文", "x.", "_x"] {
            assert!(is_safe_name(&sanitize_name(raw)), "{raw:?} -> {:?}", sanitize_name(raw));
        }
    }

    #[test]
    fn load_save_remove_and_launch_refuse_unsafe_names() {
        // Refused before any path is built: nothing under SHIFU_HOME is read, written or deleted.
        for bad in [".", "..", "../x", "../agents/x", ".x", "a/b"] {
            assert!(load(bad).is_err(), "load {bad:?}");
            assert!(remove(bad).is_err(), "remove {bad:?}");
            assert!(Launch::begin(bad).is_err(), "launch {bad:?}");
            assert!(!launching(bad), "launching {bad:?}");
            let record = sample(bad, Status::Idle, 1, "%1");
            assert!(save(&record).is_err(), "save {bad:?}");
            assert!(save_new(&record).is_err(), "save_new {bad:?}");
        }
    }

    #[test]
    fn threads_saving_one_record_never_publish_a_partial_file() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = crate::test_common::test_dir::root().join(format!("shifu-agent-saves-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("claude-x.json");
        let done = AtomicBool::new(false);
        let broken = std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut broken = Vec::new();
                while !done.load(Ordering::SeqCst) {
                    if let Ok(text) = fs::read_to_string(&path)
                        && serde_json::from_str::<Agent>(&text).is_err()
                    {
                        broken.push(text.len());
                    }
                }
                broken
            });
            let writers: Vec<_> = (0..8).map(|n| {
                let dir = &dir;
                scope.spawn(move || {
                    let mut record = sample("claude-x", Status::Idle, n, "%1");
                    record.last_message = Some(format!("{n}").repeat(64 * 1024 * (n as usize + 1)));
                    (0..20).filter_map(|_| save_in(dir, &record).err()).collect::<Vec<_>>()
                })
            }).collect();
            let failed: Vec<_> = writers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect();
            done.store(true, Ordering::SeqCst);
            (reader.join().unwrap(), failed)
        });
        let (broken, failed) = broken;
        // The record and the record lock's file (saves take it now), nothing half-written.
        let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.file_name()).filter(|n| n != ".lock").collect();
        fs::remove_dir_all(&dir).unwrap();
        assert!(broken.is_empty(), "partial records seen, lengths {broken:?}");
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(leftovers.len(), 1, "{leftovers:?}");
    }

    #[test]
    fn names_that_share_a_tmux_session_are_kept_apart() {
        // tmux turns `.` into `_`: claude-my.proj and claude-my_proj would both be session claude-my_proj.
        let taken = vec!["claude-my.proj".to_string()];
        assert_eq!(make_name("claude", Path::new("/w/my_proj"), &taken), "claude-my_proj-2");
        let taken = vec!["claude-my_proj".to_string()];
        assert_eq!(make_name("claude", Path::new("/w/my.proj"), &taken), "claude-my.proj-2");
        let taken = vec!["claude-my_proj".to_string(), "claude-my.proj-2".to_string()];
        assert_eq!(make_name("claude", Path::new("/w/my.proj"), &taken), "claude-my.proj-3");
        // Unrelated names are unaffected.
        assert_eq!(make_name("claude", Path::new("/w/my.proj"), &["claude-other".to_string()]), "claude-my.proj");
    }

    #[test]
    fn sort_groups_then_oldest_first() {
        let agents = vec![
            sample("exited", Status::Exited, 1, "%1"),
            sample("idle", Status::Idle, 5, "%2"),
            sample("run-new", Status::Running, 50, "%3"),
            sample("reply-old", Status::NeedsReply, 10, "%4"),
            sample("approve", Status::NeedsApproval, 99, "%5"),
            sample("run-old", Status::Running, 20, "%6"),
            sample("reply-new", Status::NeedsReply, 30, "%7"),
        ];
        let panes = live(&["%2", "%3", "%4", "%5", "%6", "%7"]);
        let order: Vec<String> = sorted_entries(agents, &panes).into_iter().map(|e| e.agent.name).collect();
        assert_eq!(order, ["approve", "reply-old", "reply-new", "run-old", "run-new", "idle", "exited"]);
    }

    #[test]
    fn a_question_comes_before_an_older_finished_turn() {
        // `shifu jump` goes to the first one: the question blocks on the user, the result can wait.
        let mut asking = sample("asking", Status::NeedsReply, 50, "%1");
        asking.waiting_for = Some("**要我现在合并吗？**".into());
        let mut done = sample("done", Status::NeedsReply, 10, "%2");
        done.waiting_for = Some("改好了。".into());
        let mut quoted = sample("example", Status::NeedsReply, 20, "%3");
        quoted.waiting_for = Some("Which option do you prefer?".into());
        let approve = sample("approve", Status::NeedsApproval, 99, "%4");
        // A question tool's question is one without a question mark too.
        let mut menu = sample("menu", Status::NeedsReply, 60, "%5");
        menu.waiting_for = Some("Pick a branch:".into());
        menu.wait.current = Some(Wait { id: "M".into(), kind: crate::status::WaitKind::QuestionTool, key: "menu".into(), event: "PreToolUse".into(), call: None });
        let order: Vec<String> = sorted_entries(vec![done, menu, asking, approve, quoted], &live(&["%1", "%2", "%3", "%4", "%5"]))
            .into_iter().map(|e| e.agent.name).collect();
        assert_eq!(order, ["approve", "example", "asking", "menu", "done"]);
    }

    #[test]
    fn launch_intent_for_every_kind_of_record() {
        use LaunchIntent::*;
        let base = sample("r", Status::Exited, 1, "%1");
        let case = |id: Option<&str>, prompted: Option<bool>, work: bool| Agent {
            session_id: id.map(Into::into), prompted, last_message: work.then(|| "Done.".to_string()), ..base.clone()
        };
        let id = || ResumeById("s-1".into());
        // (session id, prompted, earlier work) -> (Resume, Retry)
        let table: [(Option<&str>, Option<bool>, bool, LaunchIntent, LaunchIntent); 12] = [
            (Some("s-1"), Some(true), false, id(), id()),
            (Some("s-1"), Some(true), true, id(), id()),
            (Some("s-1"), Some(false), false, Fresh, Fresh),
            (Some("s-1"), Some(false), true, Fresh, Fresh),
            (Some("s-1"), None, false, id(), id()),
            (Some("s-1"), None, true, id(), id()),
            (None, Some(true), false, ResumeLatest, ResumeLatest),
            (None, Some(true), true, ResumeLatest, ResumeLatest),
            (None, Some(false), false, Fresh, Fresh),
            (None, Some(false), true, Fresh, Fresh),
            (None, None, false, ResumeLatest, Fresh),
            (None, None, true, ResumeLatest, ResumeLatest),
        ];
        for (session, prompted, work, resume, retry) in table {
            let record = case(session, prompted, work);
            assert_eq!(record.launch_intent(false), resume, "resume {session:?} {prompted:?} {work}");
            assert_eq!(record.launch_intent(true), retry, "retry {session:?} {prompted:?} {work}");
        }
        // A blank id names nothing; a finished turn is earlier work too.
        assert_eq!(case(Some("  "), None, false).launch_intent(true), Fresh);
        assert_eq!(Agent { turn_done: true, ..case(None, None, false) }.launch_intent(true), ResumeLatest);
    }

    #[test]
    fn a_failed_relaunch_keeps_identity_field_by_field() {
        let before = Agent { session_id: Some("A".into()), prompted: Some(false), ..sample("r", Status::Exited, 1, "%1") };
        // Fresh relaunch wrote no id and no turn.
        let written = before.relaunching(Status::Starting, true);
        // Nothing wrote since: A comes back.
        let back = written.after_failed_relaunch(&before, &written);
        assert_eq!((back.session_id.as_deref(), back.prompted), (Some("A"), Some(false)));
        // An ID-less prompt landed: its turn stays, and A still comes back.
        let prompt = Agent { prompted: Some(true), status: Status::Running, rev: written.rev + 1, ..written.clone() };
        let back = prompt.after_failed_relaunch(&before, &written);
        assert_eq!((back.session_id.as_deref(), back.prompted, back.status), (Some("A"), Some(true), Status::Running));
        // An ID-less session end: A comes back.
        let ended = Agent { status: Status::Exited, rev: written.rev + 1, ..written.clone() };
        assert_eq!(ended.after_failed_relaunch(&before, &written).session_id.as_deref(), Some("A"));
        // A hook named a newer conversation: it stays.
        let named = Agent { session_id: Some("B".into()), prompted: Some(true), ..written.clone() };
        let back = named.after_failed_relaunch(&before, &written);
        assert_eq!((back.session_id.as_deref(), back.prompted), (Some("B"), Some(true)));
        // A resume by id: a hook repeating that id is not newer, and the turn from before stays.
        let prompted = Agent { prompted: Some(true), ..before.clone() };
        let resumed = prompted.relaunching(Status::Starting, false);
        let back = resumed.after_failed_relaunch(&prompted, &resumed);
        assert_eq!((back.session_id.as_deref(), back.prompted), (Some("A"), Some(true)));
        // A record from before `prompted` stays without it.
        let legacy = Agent { session_id: None, prompted: None, ..before.clone() };
        let fresh = legacy.relaunching(Status::Starting, true);
        assert_eq!(fresh.after_failed_relaunch(&legacy, &fresh).prompted, None);
    }

    #[test]
    fn only_an_agent_never_given_a_turn_never_began_whatever_its_status() {
        let mut a = sample("new", Status::Starting, 1, "%1");
        a.prompted = Some(false);
        for status in [Status::Starting, Status::Idle, Status::Exited] {
            a.status = status;
            assert!(a.never_began(), "{status:?}: no turn, so nothing to resume");
        }
        a.session_id = Some("startup-id".into());
        assert!(a.never_began(), "a startup hook's id names an empty conversation");
        a.prompted = Some(true);
        assert!(!a.never_began());
        // A record from before `prompted`: resumed as before, even when it looks untouched.
        a.prompted = None;
        a.session_id = None;
        a.status = Status::Starting;
        assert!(!a.never_began());
        // Kept by a resume; a fresh start forgets the old conversation, so a later ID-less turn cannot reopen it.
        let prompted = Agent { prompted: Some(true), session_id: Some("A".into()), ..sample("p", Status::Exited, 1, "%1") };
        assert_eq!(prompted.restarting(Status::Starting).prompted, Some(true));
        let resumed = prompted.relaunching(Status::Starting, false);
        assert_eq!((resumed.session_id.as_deref(), resumed.prompted), (Some("A"), Some(true)));
        let fresh = prompted.relaunching(Status::Starting, true);
        assert_eq!((fresh.session_id, fresh.prompted, fresh.status), (None, Some(false), Status::Starting));
        // Read back from a record written before the field existed.
        let mut old = serde_json::to_value(sample("old", Status::Exited, 1, "%1")).unwrap();
        old.as_object_mut().unwrap().remove("prompted");
        assert_eq!(serde_json::from_value::<Agent>(old).unwrap().prompted, None);
    }

    #[test]
    fn live_pane_overrides_a_stale_session_end() {
        let a = sample("alive", Status::Exited, 100, "%7");
        assert_eq!(a.effective_status(&live(&["%7"])), Status::Running);
        assert_eq!(a.effective_status(&live(&[])), Status::Exited);
    }

    #[test]
    fn legacy_resumed_codex_is_idle_without_restarting_its_live_pane() {
        let mut a = sample("legacy-codex", Status::Starting, 100, "%7");
        a.kind = Kind::Codex;
        a.session_id = Some("saved-conversation".to_string());
        assert_eq!(a.effective_status(&live(&["%7"])), Status::Idle);
        // Reading the display state must not rewrite the record or require a new hook.
        assert_eq!(a.status, Status::Starting);
        assert_eq!(a.status_since, 100);
        assert_eq!(a.pane_id.as_deref(), Some("%7"));
        assert_eq!(a.session_id.as_deref(), Some("saved-conversation"));
        assert_eq!(a.effective_status(&HashMap::new()), Status::Exited);
        let dead = HashMap::from([("%7".to_string(), PaneInfo { dead: true, window_id: "@1".to_string(), index: 0 })]);
        assert_eq!(a.effective_status(&dead), Status::Exited);
        // Starting with no pane and no launch holding it (`abandoned`): left by a launch that died. A launch
        // still running keeps it Starting; tests/session_records.rs covers that with a real reservation.
        a.pane_id = None;
        a.name = format!("no-launch-holds-this-{}", std::process::id());
        assert_eq!(a.effective_status(&live(&["%7"])), Status::Exited);
    }

    #[test]
    fn legacy_startup_projection_preserves_activity_and_other_providers() {
        let mut a = sample("codex", Status::Starting, 100, "%7");
        a.kind = Kind::Codex;
        assert_eq!(a.effective_status(&live(&["%7"])), Status::Starting);
        a.session_id = Some("saved-conversation".to_string());
        for status in [Status::Running, Status::NeedsApproval, Status::NeedsReply, Status::Idle] {
            a.status = status;
            assert_eq!(a.effective_status(&live(&["%7"])), status);
        }
        a.status = Status::Starting;
        for kind in [Kind::Claude, Kind::CodeBuddy, Kind::Kimi] {
            a.kind = kind;
            assert_eq!(a.effective_status(&live(&["%7"])), Status::Starting);
        }
    }

    #[test]
    fn missing_or_dead_pane_sorts_as_exited() {
        let agents = vec![
            sample("gone", Status::NeedsApproval, 1, "%9"),
            sample("dead", Status::Running, 1, "%8"),
            sample("alive", Status::Idle, 100, "%7"),
        ];
        let mut panes = live(&["%7"]);
        panes.insert("%8".to_string(), PaneInfo { dead: true, window_id: "@2".to_string(), index: 1 });
        let entries = sorted_entries(agents, &panes);
        assert_eq!(entries[0].agent.name, "alive");
        assert_eq!(entries[1].status, Status::Exited);
        assert_eq!(entries[2].status, Status::Exited);
    }

    #[test]
    fn entry_window_comes_from_tmux_not_from_the_stored_id() {
        // 文件里存的是 @1（开窗时的页），但窗格已经被并排到 @7 了
        let a = sample("moved", Status::Running, 1, "%1");
        assert_eq!(a.window_id.as_deref(), Some("@1"));
        let mut panes = live(&["%1"]);
        panes.insert("%1".to_string(), PaneInfo { dead: false, window_id: "@7".to_string(), index: 2 });
        let entries = sorted_entries(vec![a, sample("gone", Status::Running, 1, "%9")], &panes);
        assert_eq!(entries[0].window.as_deref(), Some("@7"));
        assert_eq!(entries[1].window, None);
    }

    #[test]
    fn other_kind_starting_shows_running() {
        let mut a = sample("sh-x", Status::Starting, 1, "%1");
        a.kind = Kind::Other;
        assert_eq!(a.effective_status(&live(&["%1"])), Status::Running);
        assert_eq!(a.effective_status(&HashMap::new()), Status::Exited);
        a.kind = Kind::Claude;
        assert_eq!(a.effective_status(&live(&["%1"])), Status::Starting);
    }

    #[test]
    fn json_roundtrip_has_spec_fields() {
        let a = sample("claude-p", Status::NeedsReply, 7, "%1");
        let v: serde_json::Value = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(v["kind"], "claude");
        assert_eq!(v["status"], "needs_reply");
        assert!(v["session_id"].is_null());
        assert_eq!(v["pane_id"], "%1");
    }
}

#[cfg(test)]
mod initial_tab_status_tests {
    use super::*;

    #[test]
    fn hookless_commands_show_running_on_tabs() {
        assert_eq!(initial_tab_status(Kind::Other), Status::Running);
        assert_eq!(initial_tab_status(Kind::Claude), Status::Starting);
        assert_eq!(initial_tab_status(Kind::Codex), Status::Starting);
    }
}
