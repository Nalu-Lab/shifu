//! A pane can exist before the agent has even looked up its saved conversation. One small
//! per-member guard covers that interval. On success the same file becomes proof for
//! messages that were queued for this session before its pane changed. An attempt nobody confirmed while its caller
//! waited stays, and the app's queue looks at it again (`recheck`) until it is settled one way or the other.
use super::{Agent, Config, Kind, Path, PathBuf, Res, Status, Target, Tmux, agent, now_secs};
use crate::sleep_log::{self, Event};
use std::fs;
use std::time::{Duration, Instant};

/// tmux uses the client's PATH for a new process, even when the server or -e names another.
/// Use the desktop lookup path when present. A CLI keeps its own precedence and picks up
/// missing login-shell directories without executing a shell or changing the caller.
pub(super) fn client_path(home: &Path) -> String {
    let inherited = std::env::var("PATH").unwrap_or_default();
    let desktop = crate::clis::agent_path();
    let cached = super::read_bounded_record(&home.join("shell-path"), 65536, "shell path too long").ok()
        .and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
    let absolute = cached.trim().split(':').filter(|p| p.starts_with('/') && !p.contains(['\r', '\n'])).collect::<Vec<_>>().join(":");
    let fallback = std::env::var("HOME").ok().map(|h| crate::clis::fallback_dirs(&h).join(":")).unwrap_or_default();
    crate::tmux::without_orca_bin(&crate::clis::merge_paths(&[desktop.as_deref().unwrap_or(""), &inherited, &absolute, &fallback]))
}

fn path(home: &Path, name: &str) -> PathBuf {
    home.join("agents").join(format!(".wake-{name}"))
}

fn verified_path(home: &Path, name: &str) -> PathBuf {
    home.join("agents").join(format!(".resumed-{name}"))
}

fn process(tmux: &Tmux, pane: &str) -> Option<Target> {
    let out = tmux.probe(&["display-message", "-p", "-t", pane, "#{pane_dead} #{pane_pid}"]).ok()?;
    Target::of(out.strip_prefix("0 ")?.parse().ok()?)
}

pub(crate) fn pending(home: &Path, name: &str) -> bool {
    path(home, name).try_exists().unwrap_or(true)
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Attempt {
    nonce: String,
    session: String,
    created: u64,
    cwd: String,
    kind: Kind,
    pub(super) was_asleep: bool,
    task: Option<String>,
    confirmed_pane: Option<String>,
    codex_home: Option<PathBuf>,
    owner: Option<Target>,
    conflicting_session: bool,
    /// Codex's process held this conversation's writer lock when it was proven back (`moved_on`).
    #[serde(default)]
    held_lock: bool,
}

impl Attempt {
    pub(super) fn begin(home: &Path, a: &Agent, task: Option<&str>) -> Res<Self> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let previous = pending(home, &a.name).then(|| Self::load(home, &a.name)).transpose()?;
        if previous.as_ref().is_some_and(|old| !old.matches(a)) { return Err(super::original_changed()) }
        let attempt = Self {
            nonce: format!("{}-{}-{now}", std::process::id(), a.rev),
            session: a.session_id.clone().ok_or_else(|| super::not_restartable(&a.name))?,
            created: a.created_at, cwd: a.cwd.clone(), kind: a.kind,
            was_asleep: a.asleep || previous.as_ref().is_some_and(|old| old.was_asleep),
            task: task.map(str::to_owned),
            confirmed_pane: None, codex_home: None, owner: None, conflicting_session: false, held_lock: false,
        };
        forget_verified(home, &a.name)?;
        attempt.save(home, &a.name)?;
        Ok(attempt)
    }

    fn save(&self, home: &Path, name: &str) -> Res<()> {
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        super::write_atomic_private(&path(home, name), &text)
    }

    pub(super) fn load(home: &Path, name: &str) -> Res<Self> {
        Self::read(&path(home, name))
    }

    fn read(path: &Path) -> Res<Self> {
        let bytes = super::read_bounded_record(path, 8192, "wake record too large").map_err(|e| e.to_string())?;
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    }

    /// A new explicit selection can adopt the same live attempt in a different task. A caller that names no task, such
    /// as a message, wants the conversation wherever it is filed.
    pub(super) fn for_member(home: &Path, a: &Agent, task: Option<&str>) -> Res<Self> {
        let _lock = agent::lock()?;
        let mut attempt = Self::load(home, &a.name)?;
        if !attempt.matches(a) { return Err(super::original_changed()) }
        let moved = task.is_some() && attempt.task.as_deref() != task;
        attempt.task = task.map(str::to_owned);
        if moved { attempt.save(home, &a.name)?; }
        Ok(attempt)
    }

    fn matches(&self, a: &Agent) -> bool {
        self.same_member(a) && a.session_id.as_deref() == Some(&self.session)
    }

    fn same_member(&self, a: &Agent) -> bool {
        self.created == a.created_at && self.cwd == a.cwd && self.kind == a.kind
    }

    fn check_task(&self, cfg: &Config, a: &Agent) -> Res<()> {
        if let Some(task_id) = self.task.as_deref() {
            super::Original { task_id, session_id: &self.session, cwd: &self.cwd, kind: self.kind.as_str() }.check(cfg, a)?;
        }
        Ok(())
    }

    pub(super) fn command(&self, launch: &str) -> String {
        format!("SHIFU_WAKE_ID={} {launch}", self.nonce)
    }

    /// The pane this attempt started its program in, found by its command: whoever started it can have been killed before
    /// writing the pane down, and even before tmux had opened it.
    fn opened(&self, tmux: &Tmux) -> Opened {
        let Ok(panes) = tmux.probe_panes() else { return Opened::Unknown };
        let command = format!("SHIFU_WAKE_ID={} ", self.nonce);
        let listed = if panes.is_empty() { String::new() } else {
            let Ok(listed) = tmux.probe(&["list-panes", "-a", "-F", "#{pane_dead} #{pane_id} #{window_id} #{pane_start_command}"]) else { return Opened::Unknown };
            listed
        };
        if let Some(found) = listed.lines().find(|line| line.contains(&command)) {
            return match found.split(' ').collect::<Vec<_>>()[..] {
                ["0", pane, window, ..] => Opened::Pane(pane.to_owned(), window.to_owned()),
                _ => Opened::Nothing,
            };
        }
        // The tmux command the killed caller had started outlives it, and may still be opening the pane.
        if self.age() < OPENING.as_nanos() { Opened::Unknown } else { Opened::Nothing }
    }

    /// How long ago it began, in nanoseconds.
    fn age(&self) -> u128 {
        let begun = self.nonce.rsplit('-').next().and_then(|n| n.parse::<u128>().ok()).unwrap_or_default();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        now.saturating_sub(begun)
    }
}

/// How long after an attempt began tmux may still be opening its pane.
const OPENING: Duration = Duration::from_secs(2);

enum Opened {
    /// Its program runs there: the pane and its window.
    Pane(String, String),
    /// It ended, or no pane was ever opened.
    Nothing,
    /// Not to be told now.
    Unknown,
}

/// For a record with an attempt and no live pane, before anything else is started for it: finds the program of a caller
/// that was killed, and writes its pane down. Another start would fail on the session's name, or open the conversation
/// twice. For a caller that holds this member's launch lock. Whether there is such a program.
pub(super) fn reclaim(cfg: &Config, tmux: &Tmux, a: &Agent) -> Res<bool> {
    let attempt = Attempt::load(&cfg.home, &a.name)?;
    if !attempt.matches(a) { return Err(super::original_changed()) }
    let wake = Wake { before: a.clone(), attempt };
    let until = Instant::now() + OPENING;
    loop {
        match wake.attempt.opened(tmux) {
            Opened::Pane(pane, window) => return wake.write_pane(cfg, pane, window).map(|_| true),
            Opened::Nothing => return Ok(false),
            Opened::Unknown if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            // Its program may well run: nothing else is started, and the attempt stays.
            Opened::Unknown => return Err(unconfirmed()),
        }
    }
}

/// Under the record lock, filter stale events *before* they can replace the saved id.
/// A hook may run before new-session returns its pane, so verify the pane again later.
pub(crate) enum Hook {
    Ignore, Apply, Confirmed,
    /// Apply, and then end the attempt (`went_on`).
    WentOn,
}

pub(crate) fn check_hook(a: &Agent, kind: &str, event: &str, input: &crate::hook::HookInput) -> Res<Hook> {
    let home = agent::shifu_home();
    if !pending(&home, &a.name) { return Ok(Hook::Apply) }
    let mut attempt = Attempt::load(&home, &a.name)?;
    if !attempt.matches(a) || std::env::var("SHIFU_WAKE_ID").as_deref() != Ok(attempt.nonce.as_str())
        || kind != a.kind.as_str()
    {
        return Ok(Hook::Ignore);
    }
    // Only a turn the user started sends these, so one that names a conversation is in it, also when the hook that
    // should have come first was lost.
    let turn = crate::hook::TURN_EVENTS.contains(&event);
    if !input.from_sub_agent && input.session_id.as_ref().is_some_and(|s| s != &attempt.session) {
        let said_new = event == "SessionStart" && matches!(input.source.as_deref(), Some("clear" | "new" | "fork"));
        if (turn || said_new) && in_started_process(a, &attempt) {
            // The person went on to another conversation in the program this wake started (/new, say). The record
            // follows them, as it does without an attempt (#637); a message queued for the old conversation is
            // cancelled by its session id (`inbox`), never typed into this one.
            return Ok(Hook::WentOn);
        }
        // A program that names another conversation by itself, before anyone used it, proves nothing and moves nothing.
        if matches!(event, "SessionStart" | "UserPromptSubmit") {
            attempt.confirmed_pane = None;
            attempt.conflicting_session = true;
            attempt.save(&home, &a.name)?;
        }
        return Ok(Hook::Ignore);
    }
    if input.from_sub_agent || input.session_id != a.session_id
        || !(turn || event == "SessionStart" && input.source.as_deref() == Some("resume"))
    {
        return Ok(Hook::Apply);
    }
    let Ok(pane) = std::env::var("TMUX_PANE") else { return Ok(Hook::Ignore) };
    let Some(owner) = process(&Tmux::from_env(), &pane) else { return Ok(Hook::Apply) };
    if attempt.owner.is_some_and(|first| first != owner) { return Ok(Hook::Ignore) }
    attempt.confirmed_pane = Some(pane);
    attempt.owner = Some(owner);
    attempt.conflicting_session = false;
    attempt.save(&home, &a.name)?;
    Ok(Hook::Confirmed)
}

/// The record follows the person to another conversation, and the attempt for the old one is over. In this order, under
/// one hold of the record lock: the queue is not under it, and takes an attempt that is over as leave to deliver.
pub(crate) fn went_on(name: &str) -> Res<()> {
    let home = agent::shifu_home();
    let was_asleep = Attempt::load(&home, name)?.was_asleep;
    clear(&home, name)?;
    if was_asleep {
        sleep_log::record(Event::Woke, name, crate::lang::tr("随后在里面换成了另一个对话", "then went on to another conversation there"));
    }
    Ok(())
}

/// Whether this hook runs in the member's own pane, under the process this attempt started there.
fn in_started_process(a: &Agent, attempt: &Attempt) -> bool {
    let Some(pane) = std::env::var("TMUX_PANE").ok().filter(|pane| a.pane_id.as_ref() == Some(pane)) else { return false };
    process(&Tmux::from_env(), &pane).is_some_and(|now| attempt.owner.is_none_or(|first| first == now))
}

/// If the initiating caller timed out or was interrupted, a late matching hook may
/// finish this one attempt. Never wait behind a launch from inside its own hook.
pub(crate) fn finish_late(a: &Agent) -> Res<()> {
    let Some(_launch) = agent::Launch::try_begin(&a.name)? else { return Ok(()) };
    let cfg = super::cli_config();
    if !pending(&cfg.home, &a.name) { return Ok(()) }
    let attempt = Attempt::load(&cfg.home, &a.name)?;
    if std::env::var("SHIFU_WAKE_ID").as_deref() != Ok(attempt.nonce.as_str())
        || attempt.confirmed_pane != a.pane_id || !attempt.matches(a) { return Ok(()) }
    Wake { before: a.clone(), attempt }.look(&cfg, &Tmux::from_env()).map(|_| ())
}

/// The app's queue looks again at a wake nobody confirmed in time (#637), with the proof its caller asked for: the same
/// attempt, the same process, and what `look` wants to see. One look, which never waits for a launch in progress: that
/// one settles the attempt itself. `true` once nothing is pending any more (it is back, or its program has ended and it
/// is asleep again), and the record has changed.
pub(crate) fn recheck(home: &Path, tmux: &Tmux, name: &str) -> bool {
    let settle = || -> Res<()> {
        let Some(_launch) = agent::Launch::try_begin(name)? else { return Ok(()) };
        let Some(before) = agent::load(name)?.filter(|_| pending(home, name)) else { return Ok(()) };
        // Whoever selected it in a task has had their answer. A message is for the conversation, wherever it is filed.
        let attempt = Attempt { task: None, ..Attempt::load(home, name)? };
        Wake { before, attempt }.look(&super::cli_config(), tmux).map(|_| ())
    };
    // Not proven, or not readable: it stays guarded, and is looked at again later.
    let _ = settle();
    !pending(home, name)
}

pub(super) fn forget_verified(home: &Path, name: &str) -> Res<()> {
    remove_if_present(&verified_path(home, name))
}

pub(crate) fn clear(home: &Path, name: &str) -> Res<()> {
    forget_verified(home, name)?;
    remove_if_present(&path(home, name))
}

fn remove_if_present(path: &Path) -> Res<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

pub(super) fn unconfirmed() -> String {
    crate::lang::tr("尚未确认接回原对话。请先查看原对话，系统不会自动重发消息。",
        "Resume is unconfirmed. Check the original conversation before sending again.").to_owned()
}

/// How long a caller waits for the conversation to be proven back. `proof`: a message, or an exact resume, which goes no
/// further without it, and gets the 30 seconds `shifu tell` gave a sleeping conversation before (0.4.40). Opening one by
/// a click delivers nothing: it only has to hear of a start that failed.
pub(super) fn patience(proof: bool) -> Duration {
    let wait = Duration::from_secs(if proof { 30 } else { 10 });
    // Debug builds only (integration tests run the real binary, and must not wait this long): never honoured by a
    // release build.
    #[cfg(debug_assertions)]
    if let Some(times) = std::env::var("SHIFU_TEST_WAKE_FASTER").ok().and_then(|n| n.parse::<u32>().ok()).filter(|n| *n > 0) {
        return wait / times;
    }
    wait
}

/// The background caller can have a different copy of the very same session.
/// The two paths are told apart by the tab between them, which `Tmux::probe` asks for whatever the caller's locale.
fn codex_home(tmux: &Tmux, pane: &str) -> Option<PathBuf> {
    let paths = tmux.probe(&["display-message", "-p", "-t", pane, "#{CODEX_HOME}\t#{HOME}"]).ok()?;
    let (custom, user) = paths.split_once('\t')?;
    let home = if custom.is_empty() { Path::new(user).join(".codex") } else { PathBuf::from(custom) };
    home.is_absolute().then_some(home)
}

/// Prefer the home verified at launch, even if tmux's environment has changed since.
/// If the proof is unreadable, leave confirmation to a native hook.
pub(crate) fn receipt_home(home: &Path, a: &Agent) -> Res<Option<PathBuf>> {
    let ready = verified_path(home, &a.name);
    if !ready.try_exists().map_err(|e| e.to_string())? { return Ok(None) }
    let proof = Attempt::read(&ready)?;
    if !proof.matches(a) || proof.confirmed_pane != a.pane_id { return Ok(None) }
    if proof.conflicting_session || proof.owner.is_none_or(|t| Target::of(t.pid) != Some(t)) {
        return Err(unconfirmed());
    }
    proof.codex_home.filter(|p| p.is_absolute()).map(Some).ok_or_else(unconfirmed)
}

/// Codex can resume without a SessionStart hook. Accept only the expected local writer in
/// the live pane and a rendered prompt. A prompt also appears *while* loading the session.
///
/// This relies on the pane's own process holding the writer lock, which is so for a Codex started with the
/// `-c hooks…` flags Shifu passes (`launch`; seen with 0.180.0-alpha.5.1). Started without them, Codex leaves the lock
/// to its background app-server daemon, and then only a hook can confirm the session.
fn codex_ready(tmux: &Tmux, pane: &str, pid: i32, id: &str, home: &Path) -> bool {
    let Ok(screen) = tmux.probe(&["capture-pane", "-e", "-p", "-t", pane]) else { return false };
    !screen.contains("Resuming session") && crate::inbox::box_surely_empty(Kind::Codex, &screen) && holds_writer(pid, id, home)
}

/// Whether process `pid` has the writer lock of conversation `id` open.
fn holds_writer(pid: i32, id: &str, home: &Path) -> bool {
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') { return false }
    let writer = home.join("thread-writer-locks").join(format!("{id}.lock"));
    if !writer.is_file() { return false }
    let mut cmd = std::process::Command::new("/usr/sbin/lsof");
    cmd.args(["-nP", "-a", "-p", &pid.to_string(), "-t", "--"]).arg(&writer);
    let limits = crate::subprocess::Limits { timeout: Duration::from_secs(1), max_bytes: 256, own_group: true };
    crate::subprocess::run(&mut cmd, &limits).is_ok_and(|o| !o.timed_out() && o.status.is_some_and(|s| s.success())
        && String::from_utf8_lossy(&o.stdout).trim() == pid.to_string())
}

/// Whether the person has gone on to another conversation in a woken Codex that has not said so: its hook for that can
/// come only with the first prompt there, and a message for the saved conversation must not be that prompt (#637). Asked
/// right before one is typed.
///
/// Its process then has another conversation's writer lock open and no longer this one's. Or none at all: that counts only
/// when it held this one's as it was proven back and nothing has happened in the conversation since, for nobody promises
/// that an idle Codex keeps the lock for good. What cannot be told is no sign that it moved, as on Linux without `lsof`.
pub(crate) fn moved_on(home: &Path, a: &Agent) -> bool {
    if a.kind != Kind::Codex { return false }
    let ready = verified_path(home, &a.name);
    let Ok(proof) = Attempt::read(&ready) else { return false };
    if !proof.matches(a) || proof.confirmed_pane != a.pane_id { return false }
    let (Some(owner), Some(locks)) = (proof.owner, proof.codex_home.map(|h| h.join("thread-writer-locks"))) else { return false };
    // As `lsof` names the files, with every link followed.
    let Ok(locks) = locks.canonicalize() else { return false };
    let mut cmd = std::process::Command::new("/usr/sbin/lsof");
    cmd.args(["-nP", "-a", "-p", &owner.pid.to_string(), "-Fn"]);
    let limits = crate::subprocess::Limits { timeout: Duration::from_secs(1), max_bytes: 1024 * 1024, own_group: true };
    let Ok(out) = crate::subprocess::run(&mut cmd, &limits) else { return false };
    if out.timed_out() || !out.status.is_some_and(|s| s.success()) { return false }
    let files = String::from_utf8_lossy(&out.stdout);
    let held: Vec<&Path> = files.lines().filter_map(|line| line.strip_prefix('n')).map(Path::new).filter(|file| file.parent() == Some(&locks)).collect();
    if held.contains(&locks.join(format!("{}.lock", proof.session)).as_path()) { return false }
    let untouched = || fs::metadata(&ready).and_then(|file| file.modified()).ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|at| a.status_since <= at.as_secs());
    !held.is_empty() || proof.held_lock && untouched()
}

/// The current member's last successful wake is the only proof retained. Replace it
/// on the next wake. Reading an old receipt is never a prerequisite for opening a tab.
pub(crate) fn verified(home: &Path, tmux: &Tmux, a: &Agent) -> Res<bool> {
    let Some(pane) = a.pane_id.as_deref() else { return Ok(false) };
    let ready = verified_path(home, &a.name);
    if !ready.try_exists().map_err(|e| e.to_string())? { return Ok(false) }
    let attempt = Attempt::read(&ready)?;
    if !attempt.matches(a) || attempt.confirmed_pane != a.pane_id || attempt.conflicting_session {
        return Ok(false);
    }
    let owner = process(tmux, pane).ok_or_else(unconfirmed)?;
    Ok(Some(owner) == attempt.owner && !pending(home, &a.name))
}

pub(super) fn live_member(home: &Path, tmux: &Tmux, pane: &str, a: &Agent) -> bool {
    if a.kind != Kind::Codex || verified(home, tmux, a) == Ok(true) { return true }
    let Some(owner) = process(tmux, pane) else { return false };
    a.session_id.as_ref().zip(codex_home(tmux, pane)).is_some_and(|(id, home)| codex_ready(tmux, pane, owner.pid, id, &home))
        && process(tmux, pane) == Some(owner)
}

pub(super) struct Wake {
    pub before: Agent,
    pub attempt: Attempt,
}

/// What a look at a started program found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// The saved conversation is back in it, and the attempt is finished.
    Back,
    /// It runs, and nothing proves the conversation back yet: still loading, at a menu, or with words typed in its box.
    NotYet,
    /// The person went on to another conversation in it, which the record follows (`check_hook`).
    Elsewhere,
}

impl Wake {
    /// Whether this start was under way before `at`.
    pub(super) fn began_before(&self, at: Instant) -> bool {
        self.attempt.age() > at.elapsed().as_nanos()
    }

    /// Looks until the conversation is proven back, or until `until`: once at least. Only the launch lock for this member
    /// remains held. The socket, task file, record and inbox are all available during this bounded wait.
    pub(super) fn verify(&self, cfg: &Config, tmux: &Tmux, until: Instant) -> Res<Seen> {
        let mut delay = Duration::from_millis(20);
        loop {
            let seen = self.look(cfg, tmux)?;
            if seen != Seen::NotYet { return Ok(seen) }
            if Instant::now() >= until {
                // Left as it is, guarded, only while the very process that was started still runs.
                let Some((_, attempt)) = self.current(cfg)? else { return Ok(Seen::Elsewhere) };
                return if attempt.owner.is_some_and(|t| Target::of(t.pid) == Some(t)) { Ok(Seen::NotYet) } else { Err(unconfirmed()) };
            }
            std::thread::sleep(delay.min(until.saturating_duration_since(Instant::now())));
            delay = (delay * 2).min(Duration::from_millis(400));
        }
    }

    /// One look, which settles the attempt when it can: with the proof, or with the program's end (an error then). For
    /// a caller that holds this member's launch lock.
    fn look(&self, cfg: &Config, tmux: &Tmux) -> Res<Seen> {
        let name = &self.before.name;
        let Some((current, mut attempt)) = self.current(cfg)? else { return Ok(Seen::Elsewhere) };
        // A tmux that does not answer now says nothing about the program.
        let Ok(panes) = tmux.probe_panes() else { return Ok(Seen::NotYet) };
        let live = current.pane_id.as_deref().and_then(|pane| Some((pane, panes.get(pane).filter(|i| !i.dead)?)));
        let Some((pane, info)) = live else {
            // No launch is running (this caller holds the lock), so its program has ended, or its caller was killed.
            return match attempt.opened(tmux) {
                Opened::Pane(pane, window) => self.write_pane(cfg, pane, window),
                Opened::Nothing => self.failed(cfg, current.pane_id.as_deref()),
                Opened::Unknown => Ok(Seen::NotYet),
            };
        };
        if current.window_id.as_ref().is_some_and(|w| w != &info.window_id) { return Err(unconfirmed()) }
        let Some(target) = process(tmux, pane) else { return Ok(Seen::NotYet) };
        if attempt.owner.is_none() {
            let _lock = agent::lock()?;
            let Some((_, now)) = self.current(cfg)? else { return Ok(Seen::Elsewhere) };
            attempt = now;
            if attempt.owner.is_none() {
                attempt.owner = Some(target);
                attempt.save(&cfg.home, name)?;
            }
        }
        if attempt.owner != Some(target) { return Err(unconfirmed()) }
        let ack = attempt.confirmed_pane.as_deref() == Some(pane);
        let provider = (current.kind == Kind::Codex).then(|| codex_home(tmux, pane)).flatten();
        let proven = !attempt.conflicting_session
            && (ack || provider.as_deref().is_some_and(|p| codex_ready(tmux, pane, target.pid, &attempt.session, p)));
        if !proven || process(tmux, pane) != Some(target) { return Ok(Seen::NotYet) }
        let held_lock = provider.as_deref().is_some_and(|p| !ack || holds_writer(target.pid, &attempt.session, p));

        let _lock = agent::lock()?;
        let Some((now, mut proof)) = self.current(cfg)? else { return Ok(Seen::Elsewhere) };
        if now.pane_id.as_deref() != Some(pane) || proof.owner != Some(target) { return Err(unconfirmed()) }
        // A hook, or the program's end, came in between: the next look sees what it left.
        if proof.conflicting_session || (ack && proof.confirmed_pane.as_deref() != Some(pane))
            || now.status == Status::Exited || Target::of(target.pid) != Some(target) { return Ok(Seen::NotYet) }
        self.attempt.check_task(cfg, &now)?;
        // Not after the time of the proof's file, or it would look as if something had happened since (`moved_on`).
        let at = now_secs();
        if !ack || provider.is_some() {
            proof.confirmed_pane = Some(pane.to_owned());
            proof.codex_home = provider;
            proof.held_lock = held_lock;
            proof.save(&cfg.home, name)?;
        }
        if now.status == Status::Starting && now.kind == Kind::Codex {
            agent::save(&Agent { status: Status::Idle, status_since: at, ..now })?;
        }
        fs::rename(path(&cfg.home, name), verified_path(&cfg.home, name)).map_err(|e| e.to_string())?;
        drop(_lock);
        if proof.was_asleep { sleep_log::record(Event::Woke, name, ""); }
        Ok(Seen::Back)
    }

    fn write_pane(&self, cfg: &Config, pane: String, window: String) -> Res<Seen> {
        let _lock = agent::lock()?;
        let Some((now, _)) = self.current(cfg)? else { return Ok(Seen::Elsewhere) };
        if now.pane_id.as_deref() != Some(&pane) { agent::save(&Agent { pane_id: Some(pane), window_id: Some(window), ..now })? }
        Ok(Seen::NotYet)
    }

    /// The record and this attempt as they are now; `None` once the record follows another conversation. Read together:
    /// the hook that follows it ends the attempt and writes the record in one hold of this lock.
    fn current(&self, cfg: &Config) -> Res<Option<(Agent, Attempt)>> {
        let _lock = agent::lock()?;
        let now = agent::load(&self.before.name)?.ok_or_else(unconfirmed)?;
        if !self.attempt.same_member(&now) { return Err(super::original_changed()) }
        if !self.attempt.matches(&now) {
            // Usually gone already; still there when that hook was killed in between.
            clear(&cfg.home, &now.name)?;
            return Ok(None);
        }
        let attempt = Attempt::load(&cfg.home, &now.name)?;
        if attempt.nonce == self.attempt.nonce { Ok(Some((now, attempt))) } else { Err(unconfirmed()) }
    }

    /// The program ended, or never came up in `pane`: the conversation is as it was before this attempt.
    fn failed(&self, cfg: &Config, pane: Option<&str>) -> Res<Seen> {
        let _lock = agent::lock()?;
        let Some((now, _)) = self.current(cfg)? else { return Ok(Seen::Elsewhere) };
        if now.pane_id.as_deref() != pane { return Err(unconfirmed()) }
        let name = now.name.clone();
        let reason = crate::lang::tr("程序在接回原对话前已退出，可重试。", "The program exited before resuming the original conversation. You can retry.");
        agent::save(&Agent { status: Status::Exited, status_since: now_secs(), asleep: self.attempt.was_asleep, ..now })?;
        clear(&cfg.home, &name)?;
        if self.attempt.was_asleep { sleep_log::record(Event::WakeFailed, &name, reason); }
        Err(reason.to_owned())
    }
}
