//! One agent = one tmux session on the app's own socket. Creating, resuming and ending them.

use crate::app_statusline as statusline;
use crate::agent::{self, Agent, Kind, Res, now_secs};
use crate::commands::write_claude_hooks;
use crate::launch::{agent_command, agent_command_with, model_flags, resume_command};
use crate::menu::record_recent;
use crate::status::Status;
use crate::tmux::{Tmux, run_command};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) mod wake;

#[derive(Clone, Debug)]
pub struct Config {
    /// Holds agents/, tasks.json, layouts/, recent.json, tmux.conf, claude-hooks.json, statusline.sh, claude-statusline.json.
    pub home: PathBuf,
    pub socket: String,
    /// The `shifu` binary the agents' hooks call.
    pub shifu_bin: String,
    /// The `statusLine` command in the user's own `~/.claude/settings.json`, read once at start (APP-SPEC-B3).
    pub user_statusline: Option<String>,
}

/// An absent state file is normal on first use. Decoding and other I/O failures must reach the caller.
pub fn read_optional_text(path: &Path) -> std::io::Result<Option<String>> {
    use std::io::Read;
    let (mut file, _) = match open_regular_file(path) {
        Ok(opened) => opened,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(Some(text))
}

/// Metadata used by desktop watchers to notice replacements and in-place changes.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileStamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    pub fn read(path: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path)?;
        Ok(Self { device: m.dev(), inode: m.ino(), size: m.len(),
            modified: (m.mtime(), m.mtime_nsec()), changed: (m.ctime(), m.ctime_nsec()) })
    }

    /// Whether a change made after this stamp was read could leave it as it is. File systems stamp with a clock
    /// that may be coarse (Linux updates a folder's times every few milliseconds, some file systems every second or
    /// two), so a change in the same tick as the last one keeps the same time; one well after it cannot.
    pub fn may_hide_changes(&self, now: std::time::SystemTime) -> bool {
        const CLOCK_TICK: std::time::Duration = std::time::Duration::from_secs(2);
        let (secs, nanos) = self.modified;
        let Ok(secs) = u64::try_from(secs) else { return false };
        let modified = std::time::UNIX_EPOCH + std::time::Duration::new(secs, nanos.clamp(0, 999_999_999) as u32);
        match now.duration_since(modified) {
            Ok(age) => age < CLOCK_TICK,
            // Stamped ahead of this clock: a change now gets an earlier time, unless it is within the same tick.
            Err(ahead) => ahead.duration() < CLOCK_TICK,
        }
    }
}

fn open_regular_file(path: &Path) -> std::io::Result<(std::fs::File, u64)> {
    use std::fs::OpenOptions;
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::OpenOptionsExt;

    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(Error::new(ErrorKind::InvalidData, format!("not a regular file: {}", path.display())));
    }
    Ok((file, meta.len()))
}

/// Read a size-limited app record without waiting for a pipe writer.
pub(crate) fn read_bounded_record(path: &Path, limit: usize, too_large: &'static str) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind, Read};
    let (file, size) = open_regular_file(path)?;
    if size > limit as u64 {
        return Err(Error::new(ErrorKind::InvalidData, too_large));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(Error::new(ErrorKind::InvalidData, too_large));
    }
    Ok(bytes)
}

/// Publish one complete version, even when multiple threads save in the same directory. A reader sees the old
/// file or the new one, never part of one. An existing file keeps its mode.
pub fn write_atomic(dest: &Path, text: &str) -> Result<(), String> {
    write_atomic_mode(dest, text, None, false)
}

/// `write_atomic` for a file only its owner may read (credentials): the new version is `0600` from its first byte,
/// whatever mode the old one had.
pub fn write_atomic_private(dest: &Path, text: &str) -> Result<(), String> {
    write_atomic_mode(dest, text, Some(0o600), false)
}

/// Sync the private record and its directory before acknowledging a durable decision.
pub(crate) fn write_durable_private(dest: &Path, text: &str) -> Result<(), String> {
    write_atomic_mode(dest, text, Some(0o600), true)
}

fn write_atomic_mode(dest: &Path, text: &str, forced: Option<u32>, durable: bool) -> Result<(), String> {
    use std::fs::{self, OpenOptions, Permissions};
    use std::io::{ErrorKind, Write};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let parent = dest.parent().ok_or_else(|| format!("missing parent for {}", dest.display()))?;
    let mode = match dest.symlink_metadata() {
        _ if forced.is_some() => forced,
        Ok(meta) if meta.is_file() => Some(meta.permissions().mode() & 0o777),
        Ok(_) => None,
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(format!("inspect {} failed: {e}", dest.display())),
    };
    let (tmp, mut file) = loop {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".shifu-write-{}-{id}.tmp", std::process::id()));
        if path == dest {
            continue;
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(mode.unwrap_or(0o666));
        match options.open(&path) {
            Ok(file) => break (path, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("create temporary file for {} failed: {e}", dest.display())),
        }
    };
    let result = (|| {
        file.write_all(text.as_bytes())?;
        if let Some(mode) = mode {
            file.set_permissions(Permissions::from_mode(mode))?;
        }
        if durable { file.sync_all()?; }
        drop(file);
        fs::rename(&tmp, dest)?;
        if durable { fs::File::open(parent)?.sync_all()?; }
        Ok::<(), std::io::Error>(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("save {} failed: {e}", dest.display()))
}

/// The desktop app's tmux server: `shifu-app`, or a `shifu-app-…` one an app was pointed at for development or
/// tests. A conversation there lives in a session of its own name; the terminal workbench's layout (one `shifu`
/// session, a sidebar pane in every window) is for the workbench's own server.
pub fn app_socket(socket: &str) -> bool {
    socket == "shifu-app" || socket.starts_with("shifu-app-")
}

/// Marks the app's server (`conf_text`, and again at every launch for a server an older app started), so a CLI
/// pointed at it under another name (`SHIFU_APP_SOCKET`) knows it too.
const APP_MARK: &str = "@shifu_app";

/// Whether `tmux` is the desktop app's server: by its name (`app_socket`), the app's own socket setting, or the mark
/// the app leaves on it.
pub fn is_app_server(tmux: &Tmux) -> bool {
    app_socket(&tmux.socket)
        || std::env::var("SHIFU_APP_SOCKET").is_ok_and(|s| s == tmux.socket)
        || tmux.run(["show-options", "-gqv", APP_MARK]).is_ok_and(|v| v.trim() == "1")
}

/// The app's settings as a CLI started inside it sees them (`SHIFU_HOME`, `SHIFU_SOCKET`, `SHIFU_APP_SHIFU`).
pub fn cli_config() -> Config {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let user_home = var("HOME").unwrap_or_default();
    Config {
        home: var("SHIFU_HOME").map(Into::into).unwrap_or_else(|| Path::new(&user_home).join(".shifu/app")),
        socket: var("SHIFU_SOCKET").unwrap_or_else(|| "shifu-app".into()),
        // This CLI itself runs, so it stands in for the app's bundled copy when nothing is set.
        shifu_bin: crate::clis::resolve_shifu(
            var("SHIFU_APP_SHIFU").as_deref(),
            std::env::current_exe().ok().as_deref(),
            &user_home,
            &var("PATH").unwrap_or_default(),
        )
        .unwrap_or_else(|| "shifu".into()),
        user_statusline: statusline::user_command_from_file(&Path::new(&user_home).join(".claude/settings.json")),
    }
}

/// Size of a freshly created session; the first attached terminal resizes it.
const NEW_COLS: &str = "120";
const NEW_ROWS: &str = "40";

/// tmux turns `.` and `:` in a session name into `_`, so `attach -t =<agent name>` would miss it.
pub fn session_name(agent_name: &str) -> String {
    agent_name.replace(['.', ':'], "_")
}

/// `=` makes tmux match the name exactly instead of by prefix.
pub fn exact_target(agent_name: &str) -> String {
    format!("={}", session_name(agent_name))
}

/// Resolve the named conversation and its active pane together. For a missing target,
/// tmux display-message can succeed with empty output; attaching to "" picks another session.
pub fn attachment_target(tmux: &Tmux, agent: &Agent) -> Res<(String, String)> {
    match reclaim_moved(tmux, agent) {
        // Only the workbench can move this one: say how, instead of "can't find session".
        Err(e) if e.starts_with(WORKBENCH_ONLY) => return Err(e),
        Err(e) => eprintln!("shifu-app: could not give {} its own session back: {e}", agent.name),
        Ok(_) => {}
    }
    let target = format!("{}:", exact_target(&agent.name));
    let actual = tmux.run(["display-message", "-p", "-t", &target, "#{session_id} #{pane_id}"])?;
    let (session, pane) = actual.trim().split_once(' ').ok_or("会话还未接回")?;
    if !session.starts_with('$') || Some(pane) != agent.pane_id.as_deref() {
        return Err("会话窗格已经改变，请重新连接".into());
    }
    Ok((session.to_string(), pane.to_string()))
}

/// A conversation whose own session is gone while its pane still runs elsewhere on the server: the terminal
/// workbench's `shifu` session, where `shifu new` used to put conversations it started on the app's server (and where
/// the workbench's split actions move panes). The app opens a conversation by its session name, so such a pane could
/// not be opened ("can't find session"). The pane moves into a session of its name again, and a workbench sidebar
/// left alone in its old window goes. Returns whether it moved one.
pub fn reclaim_moved(tmux: &Tmux, agent: &Agent) -> Res<bool> {
    if agent.pane_id.is_none() || !plain_name(&agent.name) || tmux.run(["has-session", "-t", &exact_target(&agent.name)]).is_ok() {
        return Ok(false);
    }
    let _starting = tmux.start_lock()?;
    let Some(current) = agent::load(&agent.name)? else { return Ok(false) };
    if current.pane_id != agent.pane_id {
        return Ok(false);
    }
    reclaim_locked(tmux, &current)
}

/// Only a name `agent::is_safe_name` accepts goes into the tmux format and command below.
fn plain_name(name: &str) -> bool {
    agent::is_safe_name(name)
}

/// `reclaim_moved` for a caller holding `Tmux::start_lock` (launches, Resume and Close hold it too), with `record`
/// read under that lock: after a tmux restart a launch clears pane ids the new server may reuse (`forget_lost_panes`),
/// so the id is current. The pane must be in the workbench's session and claimed by no other record; that check and
/// the move are one tmux command, so nothing moves it in between.
fn reclaim_locked(tmux: &Tmux, record: &Agent) -> Res<bool> {
    let name = &record.name;
    let own = exact_target(name);
    let Some(pane) = record.pane_id.clone() else { return Ok(false) };
    if !plain_name(name) || tmux.run(["has-session", "-t", &own]).is_ok() {
        return Ok(false);
    }
    if agent::list().0.iter().filter(|a| a.pane_id.as_deref() == Some(pane.as_str())).count() != 1 {
        return Ok(false);
    }
    let Ok(found) = tmux.run(["display-message", "-p", "-t", &pane, "#{pane_dead} #{window_id} #{session_name}"]) else {
        return Ok(false);
    };
    let [dead, old_window, session] = found.trim().splitn(3, ' ').collect::<Vec<_>>()[..] else { return Ok(false) };
    if dead != "0" || session != crate::tmux::SESSION {
        return Ok(false);
    }
    match owns(tmux, &pane, record) {
        Owner::Yes => {}
        Owner::No => return Ok(false),
        Owner::Unconfirmed => {
            let detail = serde_json::json!({ "name": name, "socket": tmux.socket, "tmux": tmux.bin().to_string_lossy() });
            return Err(format!("{WORKBENCH_ONLY}{detail}"));
        }
    }
    let old_window = old_window.to_string();
    // The session needs a window to exist; a placeholder holds it while the pane moves in, then goes.
    let placeholder = tmux.run([
        "new-session", "-d", "-P", "-F", "#{window_id}", "-s", &session_name(name), "-x", NEW_COLS, "-y", NEW_ROWS,
        "-c", &crate::tmux::literal_dir(&record.cwd), "sleep 30",
    ])?;
    let in_workbench = format!("#{{==:#{{session_name}},{}}}", crate::tmux::SESSION);
    let moved = tmux.run(["if-shell", "-F", "-t", &pane, &in_workbench, &format!("break-pane -d -s {pane} -t '{own}:'"), ""]);
    let now = tmux.run(["display-message", "-p", "-t", &pane, "#{session_name} #{window_id}"]).unwrap_or_default();
    let window = now.trim().strip_prefix(&format!("{} ", session_name(name))).map(str::to_string);
    let _ = tmux.run(["kill-window", "-t", placeholder.trim()]);
    moved?;
    let Some(window) = window else { return Ok(false) };
    for option in ["allow-rename", "automatic-rename"] {
        let _ = tmux.run(["set-option", "-w", "-t", &window, option, "off"]);
    }
    // A workbench sidebar now alone in the old window goes. Whether it is still alone is asked again by tmux when it
    // removes it, so a conversation joined there meanwhile keeps its sidebar.
    let left = tmux.run(["list-panes", "-t", &old_window, "-F", "#{pane_id} #{pane_start_command}"]).unwrap_or_default();
    if let [(sidebar, command)] = left.lines().filter_map(|l| l.split_once(' ')).collect::<Vec<_>>()[..]
        && workbench_sidebar(command)
    {
        let _ = tmux.run(["if-shell", "-F", "-t", &old_window, "#{==:#{window_panes},1}", &format!("kill-pane -t {sidebar}"), ""]);
    }
    let _lock = agent::lock()?;
    if let Some(latest) = agent::load(name)?
        && latest.pane_id.as_deref() == Some(pane.as_str())
    {
        agent::save(&Agent { window_id: Some(window), ..latest })?;
    }
    Ok(true)
}

/// What tmux shows about whether a workbench pane is a conversation's own.
#[derive(Debug, PartialEq, Eq)]
enum Owner {
    Yes,
    No,
    /// Marked as a conversation's, with no identity to read: left to the workbench, see `WORKBENCH_ONLY`.
    Unconfirmed,
}

/// Starts the error `reclaim_locked` gives for an `Owner::Unconfirmed` pane, followed by JSON with the conversation's
/// `name`, the server's `socket` and the `tmux` program driving it; the app turns it into how to open the workbench
/// and use or end that shell there (app/src/attacherror.ts).
pub const WORKBENCH_ONLY: &str = "workbench-only:";

/// Positive evidence that `pane` is `record`'s, not one a restarted server gave the same id (the workbench's home
/// pane, another conversation): SHIFU_ID in its process's environment, which every launch sets, says whose it is.
/// A process whose environment macOS does not show (its own binaries, such as the stock /bin/zsh of a terminal
/// conversation) carries no identity Shifu can read: window titles and status marks come from the same records,
/// and start times can match a shell that took over a stale id. Such a marked pane is `Unconfirmed`: the app does
/// not move or end it, and says how to keep using or close it in the workbench.
fn owns(tmux: &Tmux, pane: &str, record: &Agent) -> Owner {
    match pane_owner(tmux, pane) {
        Some(owner) if owner == record.name => Owner::Yes,
        Some(_) => Owner::No,
        None => {
            let mark = tmux.run(["display-message", "-p", "-t", pane, "#{@shifu_status}"]).unwrap_or_default();
            if mark.trim().is_empty() { Owner::No } else { Owner::Unconfirmed }
        }
    }
}

/// The conversation a pane was started for: `SHIFU_ID` in the environment of the pane's process (`new_session_args`,
/// `open_agent_window` and Resume all set it). `None` when it has none or it cannot be read.
pub(crate) fn pane_owner(tmux: &Tmux, pane: &str) -> Option<String> {
    let pid = tmux.run(["display-message", "-p", "-t", pane, "#{pane_pid}"]).ok()?;
    let pid: u32 = pid.trim().parse().ok()?;
    let environ = std::fs::read(format!("/proc/{pid}/environ")).map(|bytes| {
        bytes.split(|b| *b == 0).map(|v| String::from_utf8_lossy(v).into_owned()).collect::<Vec<_>>()
    });
    let vars = match environ {
        Ok(vars) => vars,
        // macOS has no /proc: `ps -E` prints the command followed by its environment.
        Err(_) => {
            let mut ps = Command::new(crate::subprocess::system_tool("ps"));
            ps.args(["-E", "-ww", "-o", "command=", "-p", &pid.to_string()]);
            run_command(ps).ok()?.split_whitespace().map(str::to_string).collect()
        }
    };
    vars.iter().rev().find_map(|v| v.strip_prefix("SHIFU_ID=")).map(str::to_string)
}

/// The workbench's sidebar pane as tmux reports its start command: `"'<…>/shifu' sidebar"`, the
/// `tmux::sidebar_command` text in double quotes.
fn workbench_sidebar(command: &str) -> bool {
    let command = command.trim();
    let command = command.strip_prefix('"').and_then(|c| c.strip_suffix('"')).unwrap_or(command);
    command
        .strip_suffix(" sidebar")
        .and_then(|program| program.strip_prefix('\'').and_then(|p| p.strip_suffix('\'')))
        .is_some_and(|path| Path::new(path).file_name().is_some_and(|f| f == "shifu"))
}

/// Config the app writes before it starts a tmux server (APP-SPEC-A1 §1).
pub fn conf_text() -> String {
    // tmux reads this only when it starts. Later clients must not relabel a surviving server.
    format!("\
set -g mouse on
set -g @shifu_app 1
set -g @shifu_start_version {}
set -g status off
set -s escape-time 10
set -g history-limit 50000
set -g default-terminal \"tmux-256color\"
set -as terminal-features \",*:RGB\"
set -as terminal-features \",*:extkeys\"
set -as terminal-features \",*:hyperlinks\"
set -s extended-keys on
set -g allow-passthrough on
set -g set-clipboard on
set -g focus-events on
set -g window-size latest
setw -g aggressive-resize on
# A dead pane must stay so the app can show \"exited\" and resume it; set globally so there is no window
# between creating the pane and flagging it.
setw -g remain-on-exit on
", env!("CARGO_PKG_VERSION"))
}

/// Lets OSC 8 links (Claude shows a Markdown link as its label only, the path rides in the link) reach the app's
/// terminal. `conf_text` covers a new server; a server started by an older Shifu gets it here, before the window
/// attaches, since tmux reads a client's features only when it attaches.
pub fn ensure_links(tmux: &Tmux) -> Res<()> {
    if tmux.run(["show", "-s", "terminal-features"])?.contains("hyperlinks") {
        return Ok(());
    }
    tmux.run(["set", "-as", "terminal-features", ",*:hyperlinks"]).map(|_| ())
}

/// `new-session` arguments; prints `<pane_id> <window_id>`.
pub fn new_session_args(agent_name: &str, cwd: &str, launch: &str) -> Vec<String> {
    let cwd = &crate::tmux::literal_dir(cwd);
    let mut args: Vec<String> = [
        "new-session", "-d", "-P", "-F", "#{pane_id} #{window_id}", "-s", &session_name(agent_name), "-c", cwd, "-e",
        &format!("SHIFU_ID={agent_name}"), "-x", NEW_COLS, "-y", NEW_ROWS,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.extend(path_env());
    args.push(launch.to_string());
    args
}

/// `-e PATH=…`: the PATH the app found the agents in (see `clis`), so a CLI installed through nvm, volta and the
/// like starts too. A wake also sets the client environment (see `wake::client_path`).
fn path_env() -> Vec<String> {
    crate::clis::agent_path().map(|path| vec!["-e".to_string(), format!("PATH={path}")]).unwrap_or_default()
}

fn write_conf(cfg: &Config) -> Res<()> {
    std::fs::create_dir_all(&cfg.home).map_err(|e| format!("create {} failed: {e}", cfg.home.display()))?;
    // Whole or not at all: a tmux server another launch is starting at this moment may be reading it.
    write_atomic(&cfg.home.join("tmux.conf"), &conf_text())
}

/// Starts the session (and the tmux server if it is not running) and records pane/window ids on the agent file.
/// The agent file must exist before the process starts: its first hook has to find it.
fn start_session(cfg: &Config, record: &Agent, launch: &str) -> Res<()> {
    write_conf(cfg)?;
    let tmux = Tmux::from_env();
    // See `Tmux::start_lock`. Held over new-session, which returns once the session exists.
    let _starting = tmux.start_lock()?;
    start_session_locked(&tmux, &cfg.shifu_bin, record, launch, None)
}

/// `start_session` for a caller already holding `Tmux::start_lock` (Resume holds it from its decision on).
fn start_session_locked(tmux: &Tmux, shifu: &str, record: &Agent, launch: &str, path: Option<&str>) -> Res<()> {
    tmux.forget_lost_panes(Some(&record.name))?;
    let mut cmd = tmux.server_command();
    if let Some(path) = path { cmd.env("PATH", path); }
    // The conversation's computer-use launch secret, handed to the agent alone: not through `new-session -e`, which
    // would put it in the session's environment for every later pane.
    let (launch, token_file) = crate::computer::with_launch_token(shifu, launch, &record.name, record.label.as_deref());
    cmd.args(new_session_args(&record.name, &record.cwd, &launch));
    let created = run_command(cmd).inspect_err(|_| { if let Some(file) = &token_file { let _ = std::fs::remove_file(file); } })?;
    let _ = tmux.run(["set-option", "-g", APP_MARK, "1"]);
    let (pane, window) = created.split_once(' ').ok_or_else(|| format!("unexpected new-session output: {created:?}"))?;
    // Re-read under the lock so a hook that already fired, or fires now, is not overwritten.
    let _lock = agent::lock()?;
    let current = agent::load(&record.name)?.ok_or_else(original_changed)?;
    if path.is_some() && (current.created_at != record.created_at || current.session_id != record.session_id || current.kind != record.kind || current.cwd != record.cwd) {
        return Err(original_changed());
    }
    agent::save(&Agent { pane_id: Some(pane.to_string()), window_id: Some(window.to_string()), ..current })
}


/// The shared library writes the agent's hooks file. Claude's gets the app's `statusLine` too (APP-SPEC-B3), in the
/// same single write: a Claude starting meanwhile reads the file with both or with the previous version, never the
/// hooks without the status line.
fn write_settings(cfg: &Config, kind: Kind, cwd: &str) -> Res<String> {
    if kind != Kind::Claude {
        return write_claude_hooks(kind, &cfg.shifu_bin);
    }
    let path = crate::commands::agent_hook_path(kind);
    let mut settings = crate::launch::claude_hooks_json(&cfg.shifu_bin, crate::clis::claude_version());
    statusline::install(cfg, &mut settings)?;
    let rules = crate::read_grants::rules(&cfg.home, Path::new(cwd));
    if !rules.is_empty() {
        // Claude accepts inline JSON. The shared hook file stays permission-free.
        settings["permissions"] = serde_json::json!({"allow": rules});
        return Ok(settings.to_string());
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    write_atomic(&path, &text)?;
    Ok(path.to_string_lossy().to_string())
}

/// `kind` is `claude`, `codex`, or any other program name. Returns the agent's name.
/// A model or effort picked in the new-agent popover goes into a shell command (quoted), but only ids like
/// `claude-opus-5-5`, `gpt-6.1-sol` or `high` are expected.
fn check_pick(what: &str, value: Option<&str>) -> Res<()> {
    match value {
        // '/' for Kimi's, opencode's and Pi's ids (`kimi-code/k3`, `openrouter/x:free`);
        // '[' ']' for Claude's long-context ids (`opus[1m]`), which its own model list offers.
        Some(v) if v.is_empty() || !v.chars().all(|c| c.is_ascii_alphanumeric() || "._-/:[]".contains(c)) => {
            Err(format!("{what} {v:?} is not a model id"))
        }
        _ => Ok(()),
    }
}

/// Every agent name the app's task list (`<home>/tasks.json`) mentions; empty when there is none or it is unreadable.
fn names_in_tasks(home: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(home.join("tasks.json")) else { return Vec::new() };
    let Ok(file) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    file["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|t| t["agents"].as_array().into_iter().flatten())
        .filter_map(|a| a.as_str().map(str::to_string))
        .collect()
}

pub fn create_agent(cfg: &Config, command: &str, cwd: &str, model: Option<&str>, effort: Option<&str>) -> Res<String> {
    create_agent_with(cfg, command, cwd, model, effort, &[])
}

/// `create_agent` for the app's pickers: only an agent the app offers (`agents_spec::offered_with`), resolved from the
/// same read of agents.json it was checked against, so it runs the chosen entry or reports that the entry is gone.
pub fn create_offered_agent(cfg: &Config, kind: &str, cwd: &str, model: Option<&str>, effort: Option<&str>) -> Res<String> {
    let users = crate::agents_spec::offered_snapshot(kind)?;
    create_agent_in(cfg, kind, cwd, model, effort, &[], Some(&users), None)
}

/// `create_agent`, with `extra` words passed on to the agent after the model flags (`shifu new … -- <extra>`).
pub fn create_agent_with(cfg: &Config, command: &str, cwd: &str, model: Option<&str>, effort: Option<&str>, extra: &[String]) -> Res<String> {
    create_agent_in(cfg, command, cwd, model, effort, extra, None, None)
}

#[allow(clippy::too_many_arguments)] // each is one launch setting the callers above pass straight through
pub(crate) fn create_agent_in(
    cfg: &Config,
    command: &str,
    cwd: &str,
    model: Option<&str>,
    effort: Option<&str>,
    extra: &[String],
    users: Option<&[crate::user_agents::UserAgent]>,
    destination: Option<crate::placement::Destination>,
) -> Res<String> {
    check_pick("model", model)?;
    check_pick("effort", effort)?;
    let dir = Path::new(cwd).canonicalize().map_err(|e| format!("directory {cwd} unusable: {e}"))?;
    if !dir.is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }
    let kind = Kind::of_command(command);
    let now = now_secs();
    // A task may still list an agent whose record is gone; reusing that name would put the new agent in two tasks.
    let (record, _launch) = agent::reserve(&names_in_tasks(&cfg.home), command, &dir, |name| Agent {
        name,
        kind,
        command: command.to_string(),
        cwd: dir.to_string_lossy().to_string(),
        created_at: now,
        status: Status::Starting,
        status_since: now,
        window_id: None,
        pane_id: None,
        session_id: None,
        last_message: None, waiting_for: None, approval: None,
        model: model.map(str::to_string),
        effort: effort.map(str::to_string),
        label: (command == "terminal").then(|| "终端".to_string()), turn_done: false, silent: false, prompted: Some(false), asleep: false, pending_work: false, rev: 0, wait: Default::default(),
    })?;
    let name = record.name.clone();
    // Publish membership before the child can run its startup hook. Release the task lock before tmux.
    let placed = destination.is_some();
    if let Some(dest) = destination && let Err(e) = dest.assign(cfg, &name) {
        agent::release(&record)?;
        return Err(e);
    }
    let started = write_settings(cfg, kind, &record.cwd).and_then(|settings| {
        let mut flags = model_flags(kind, model, effort);
        flags.extend(extra.iter().cloned());
        let launch = agent_command_with(kind, command, &cfg.shifu_bin, &settings, &flags, crate::launch::permissions(), users);
        start_session(cfg, &record, &launch)
    });
    if let Err(e) = started {
        agent::release(&record)?;
        // Desktop close takes the task lock before the launch lock. Never wait in reverse order.
        drop(_launch);
        if placed {
            crate::placement::rollback(cfg, &name).map_err(|why| format!("{e}; removing {name} from task failed: {why}"))?;
        }
        return Err(e);
    }
    if let Err(e) = record_recent(&record.cwd) {
        eprintln!("shifu-app: recent directory not recorded: {e}");
    }
    Ok(name)
}

/// Restarts an exited agent: in place when its dead pane is still there, otherwise in a new session.
///
/// This is what a click asks for. It delivers nothing, so only a start that failed is an error: one whose program runs
/// and has not shown the conversation yet goes on by itself (`wake::recheck`).
pub fn resume_agent(cfg: &Config, name: &str) -> Res<()> {
    restart_agent(cfg, name, false, None).map(|_| ())
}

/// The member the user selected, as it appeared when they requested the original conversation.
pub struct Original<'a> {
    pub task_id: &'a str,
    pub session_id: &'a str,
    pub cwd: &'a str,
    pub kind: &'a str,
}

impl Original<'_> {
    fn check(&self, cfg: &Config, a: &Agent) -> Res<()> {
        let tasks = crate::taskfile::read(cfg)?.ok_or_else(original_changed)?;
        let mut owners = tasks.tasks.iter().filter(|t| t.agents.contains(&a.name));
        if owners.next().is_none_or(|t| t.id != self.task_id || t.agents.iter().filter(|n| *n == &a.name).count() != 1)
            || owners.next().is_some() || tasks.tasks.iter().filter(|t| t.id == self.task_id).count() != 1
            || !Path::new(self.cwd).is_absolute() || !Path::new(self.cwd).is_dir()
            || !matches!(a.kind, Kind::Claude | Kind::Codex) || !restartable(a)
            || a.session_id.as_deref() != Some(self.session_id) || a.cwd != self.cwd || a.kind.as_str() != self.kind {
            return Err(original_changed());
        }
        Ok(())
    }
}

pub(crate) fn original_changed() -> String {
    crate::lang::tr("无法确认原对话的身份，请重新查看任务和成员。", "Cannot confirm the original conversation. Check the task and its members.").to_owned()
}

pub fn resume_original(cfg: &Config, name: &str, expected: &Original<'_>) -> Res<()> {
    match restart_agent(cfg, name, false, Some(Exact::Member(expected)))? {
        wake::Seen::Back => Ok(()),
        // Its caller opens the member only once it is confirmed.
        wake::Seen::NotYet => Err(wake::unconfirmed()),
        wake::Seen::Elsewhere => Err(original_changed()),
    }
}

/// Wakes `before` for a message. `true` once its conversation is proven back; `false` when the program started for it
/// still runs and has not shown it: a message may then be queued for it, and waits in the queue for that proof.
pub(crate) fn wake_for_delivery(cfg: &Config, before: &Agent) -> Res<bool> {
    match restart_agent(cfg, &before.name, false, Some(Exact::Recipient(before)))? {
        wake::Seen::Back => Ok(true),
        wake::Seen::NotYet => Ok(false),
        wake::Seen::Elsewhere => Err(original_changed()),
    }
}

#[derive(Clone, Copy)]
enum Exact<'a> {
    Member(&'a Original<'a>),
    Recipient(&'a Agent),
}

impl Exact<'_> {
    fn check(self, cfg: &Config, current: &Agent) -> Res<()> {
        match self {
            Self::Member(want) => want.check(cfg, current),
            Self::Recipient(a) if a.created_at == current.created_at && a.cwd == current.cwd
                && a.kind == current.kind && a.session_id == current.session_id && restartable(current) => Ok(()),
            _ => Err(original_changed()),
        }
    }
}

/// Starts an agent that ended right at its launch again, the way it was meant to start: a conversation with history
/// (`prompted`, or an older record that names its session) is resumed again, as the launch that failed meant to; one
/// that never began starts fresh, and so does an older record with no session id, where "the latest conversation in
/// this folder" (`--continue`) could be another one (#315).
pub fn retry_agent(cfg: &Config, name: &str) -> Res<()> {
    restart_agent(cfg, name, true, None).map(|_| ())
}

/// The command a relaunch runs for `intent` (`Agent::launch_intent`); the app's and the workbench's relaunches share it.
pub fn launch_for(intent: &agent::LaunchIntent, record: &Agent, shifu: &str, settings: &str, pick: &[String]) -> String {
    let perms = crate::launch::permissions();
    match intent {
        agent::LaunchIntent::Fresh => agent_command(record.kind, &record.command, shifu, settings, pick, perms),
        agent::LaunchIntent::ResumeById(id) => resume_command(record.kind, &record.command, shifu, settings, Some(id), pick, perms),
        agent::LaunchIntent::ResumeLatest => resume_command(record.kind, &record.command, shifu, settings, None, pick, perms),
    }
}

fn restart_agent(cfg: &Config, name: &str, retry: bool, original: Option<Exact<'_>>) -> Res<wake::Seen> {
    let called = std::time::Instant::now();
    agent::check_name(name)?;
    let initial = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
    if let Some(want) = original { want.check(cfg, &initial)?; }
    // Decided and carried out as one launch: a create or another Resume of this agent finishes first, and no
    // launch on the socket looks at the panes until this one's pane is recorded (see `agent::Launch`).
    let (membership, _launch) = if matches!(original, Some(Exact::Member(_))) {
        // Task edits take membership before launch. Never hold up all tasks while a
        // previous request is waiting for this member to load.
        loop {
            let lock = crate::taskfile::lock(cfg)?;
            if let Some(launch) = agent::Launch::try_begin(name)? { break (Some(lock), launch) }
            drop(lock);
            drop(agent::Launch::begin(name)?);
        }
    } else { (None, agent::Launch::begin(name)?) };
    let locked = std::time::Instant::now();
    write_conf(cfg)?;
    let tmux = Tmux::from_env();
    let starting = tmux.start_lock()?;
    let pending = relaunch_locked(cfg, &tmux, name, retry, false, original)?;
    drop(starting);
    drop(membership);
    let seen = match pending {
        Some(wake) => {
            // Someone else's start was waited for at the lock already: callers wait for it together, not one after the other.
            let from = if wake.began_before(locked) { called } else { std::time::Instant::now() };
            wake.verify(cfg, &tmux, from + wake::patience(original.is_some()))?
        }
        None => wake::Seen::Back,
    };
    if let Some(want) = original {
        let now = agent::load(name)?.ok_or_else(original_changed)?;
        want.check(cfg, &now)?;
        if now.created_at != initial.created_at || now.effective_status(&tmux.known_panes()?) == Status::Exited {
            return Err(original_changed());
        }
    }
    Ok(seen)
}

/// `restart_agent` for a caller that holds the agent's `Launch` and the socket's `Tmux::start_lock`, as Restart does
/// from ending the process to starting it again. `exact`: only a relaunch that reopens the saved id goes ahead (Restart
/// promised that conversation); anything else is refused before the record is touched, for the Resume banner.
fn relaunch_locked(cfg: &Config, tmux: &Tmux, name: &str, retry: bool, exact: bool, original: Option<Exact<'_>>) -> Res<Option<wake::Wake>> {
    // Read now, not before the wait: the launch waited for may have given it a live pane.
    let mut record = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
    // An unanswered query is not an exited agent: restarting a live one would collide with its session.
    let mut panes = tmux.known_panes()?;
    let pending = wake::pending(&cfg.home, name);
    if pending && !record.pane_id.as_ref().is_some_and(|p| panes.get(p).is_some_and(|i| !i.dead))
        && wake::reclaim(cfg, tmux, &record)?
    {
        record = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
        panes = tmux.known_panes()?;
    }
    // Starting with no pane, while this holds its `Launch`: no launch of it is running, so one died.
    let abandoned = record.pane_id.is_none() && record.status == Status::Starting;
    if let Some(want) = original { want.check(cfg, &record)?; }
    let task = match original { Some(Exact::Member(want)) => Some(want.task_id), _ => None };
    if (record.asleep || original.is_some() || pending) && record.pane_id.as_ref().is_some_and(|p| panes.contains_key(p))
        && agent::list().0.iter().any(|other| other.name != name && other.pane_id == record.pane_id)
    {
        return Err(original_changed());
    }
    if !abandoned && record.effective_status(&panes) != Status::Exited {
        if pending {
            let attempt = wake::Attempt::for_member(&cfg.home, &record, task)?;
            return Ok(Some(wake::Wake { before: record, attempt }));
        }
        if original.is_some() {
            if let Some(pane) = record.pane_id.as_deref()
                && panes.get(pane).is_some_and(|p| !p.dead && Some(&p.window_id) == record.window_id.as_ref())
                && matches!(owns(tmux, pane, &record), Owner::Yes)
                && !matches!(record.status, Status::Starting | Status::Exited)
                && wake::live_member(&cfg.home, tmux, pane, &record) {
                return Ok(None);
            }
            return Err(original_changed());
        }
        return Err(format!("{name} is still running"));
    }
    if matches!(original, Some(Exact::Recipient(_))) && !record.asleep && !pending {
        return Err(original_changed());
    }
    let settings = write_settings(cfg, record.kind, &record.cwd)?;
    // Decided and written on the record as it is now, under the lock every hook takes: a hook that finished while
    // tmux was asked (a prompt, the id of its conversation) is part of the decision and is kept, never overwritten
    // by the copy read before.
    let (fresh, launch, before, written, attempt) = {
        let _lock = agent::lock()?;
        let current = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
        if let Some(want) = original { want.check(cfg, &current)?; }
        let guarded = record.asleep || current.asleep || original.is_some() || pending;
        if guarded && (record.rev != current.rev || record.created_at != current.created_at
            || record.session_id != current.session_id || record.kind != current.kind || record.cwd != current.cwd
            || record.pane_id != current.pane_id || record.asleep != current.asleep || !restartable(&current)) {
            return Err(original_changed());
        }
        let pick = model_flags(current.kind, current.model.as_deref(), current.effort.as_deref());
        // What it opens: a new conversation, that one, or the folder's latest (`Agent::launch_intent`).
        let intent = current.launch_intent(retry);
        if exact && !matches!(intent, agent::LaunchIntent::ResumeById(_)) {
            return Err(not_restartable(name));
        }
        let fresh = intent == agent::LaunchIntent::Fresh;
        let mut launch = launch_for(&intent, &current, &cfg.shifu_bin, &settings, &pick);
        if !guarded { wake::forget_verified(&cfg.home, name)?; }
        let attempt = guarded.then(|| wake::Attempt::begin(&cfg.home, &current, task)).transpose()?;
        if let Some(ticket) = &attempt { launch = ticket.command(&launch); }
        // Reattaching a saved Codex conversation need not emit SessionStart, and does not submit a turn.
        // Write before launch so a prompt/tool hook during startup can still replace this idle state.
        let status = if !guarded && current.kind == Kind::Codex && matches!(intent, agent::LaunchIntent::ResumeById(_)) { Status::Idle } else { Status::Starting };
        if let Err(e) = agent::save(&current.relaunching(status, fresh)) {
            if attempt.is_some() { wake::clear(&cfg.home, name)?; }
            return Err(e);
        }
        // As saved (its revision raised), to tell later whether a hook wrote since.
        let written = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
        (fresh, launch, current, written, attempt)
    };
    let path = attempt.as_ref().map(|_| wake::client_path(&cfg.home));
    let restarted = &written;
    let live_pane = restarted.pane_id.clone().filter(|p| panes.contains_key(p));
    let launched = match &live_pane {
        Some(pane) => {
            // A retry or a fresh start begins from a blank pane, so the next failure is read from its own output only.
            if fresh || retry {
                let _ = tmux.run(["send-keys", "-R", "-t", pane.as_str()]);
                let _ = tmux.run(["clear-history", "-t", pane.as_str()]);
            }
            let id = format!("SHIFU_ID={name}");
            // Restart (`exact`) has seen its own agent end: without -k, tmux refuses to replace a process the pane
            // may have been given since, which nothing here has checked.
            let kill: &[&str] = if exact || attempt.is_some() { &[] } else { &["-k"] };
            let dir = crate::tmux::literal_dir(&restarted.cwd);
            let mut args: Vec<String> = ["respawn-pane"].iter().chain(kill).chain(&["-t", pane.as_str(), "-c", dir.as_str(), "-e", id.as_str()])
                .map(|s| s.to_string()).collect();
            args.extend(path_env());
            let (launch, token_file) = crate::computer::with_launch_token(&cfg.shifu_bin, &launch, name, restarted.label.as_deref());
            args.push(launch);
            let mut cmd = tmux.command();
            if let Some(path) = &path { cmd.env("PATH", path); }
            cmd.args(args);
            run_command(cmd).map(|_| ()).inspect_err(|_| { if let Some(file) = &token_file { let _ = std::fs::remove_file(file); } })
        }
        None => start_session_locked(tmux, &cfg.shifu_bin, restarted, &launch, path.as_deref()),
    };
    if let Err(e) = &launched {
        let was_asleep = attempt.as_ref().is_some_and(|t| t.was_asleep);
        // A refused respawn may mean another process has taken the pane. Keep it
        // guarded until its identity or exit can be verified. Never write to it.
        if attempt.is_some() && let Some(pane) = &live_pane
            && tmux.probe_panes()?.get(pane).is_some_and(|p| !p.dead) {
            return Err(wake::unconfirmed());
        }
        if was_asleep { crate::sleep_log::record(crate::sleep_log::Event::WakeFailed, name, e); }
        // Nothing was started: say so, and keep only a pane that is really there to restart in. Written on the
        // record as it is now, reconciled field by field (`Agent::after_failed_relaunch`): a hook's newer id and any
        // turn stay, otherwise the conversation it would have replaced is still the one on record (#315).
        let _lock = agent::lock()?;
        if let Some(current) = agent::load(name)? {
            if attempt.is_some() && (current.created_at != before.created_at || current.kind != before.kind
                || current.cwd != before.cwd || current.session_id != before.session_id || current.rev != written.rev) {
                return Err(original_changed());
            }
            let window_id = live_pane.as_ref().and(current.window_id.clone());
            let kept = current.after_failed_relaunch(&before, &written);
            // Still the conversation that was asleep: it stays asleep, so the next message tries to wake it again.
            let asleep = was_asleep && kept.session_id == before.session_id;
            agent::save(&Agent { status: Status::Exited, status_since: now_secs(), pane_id: live_pane, window_id, asleep, ..kept })?;
        }
        if attempt.is_some() { wake::clear(&cfg.home, name)?; }
    }
    launched?;
    Ok(attempt.map(|attempt| wake::Wake { before, attempt }))
}

/// Keep the record until the conversation ends. A live workbench pane must be reclaimed before its session can
/// be ended. An exited workbench pane has no process left to identify, so Close dismisses only the record.
pub fn kill_agent(name: &str) -> Res<()> {
    end_checked(name, None).map(|_| ())
}

/// Whether a conversation may be ended now, asked by `end_checked`.
type MayEnd<'a> = &'a dyn Fn(&Tmux, &Agent) -> Res<()>;

/// `kill_agent` for a command an agent may run (`shifu end`, #548): asks `may_end` first, refuses when the
/// conversation's tmux session holds any other pane or window, and gives the record as it was ended.
pub fn kill_agent_if(name: &str, may_end: MayEnd) -> Res<Agent> {
    end_checked(name, Some(may_end))
}

/// `may_end` is asked of the record as it is under the record lock, which is held until the conversation has ended: a
/// hook reporting a new turn, an approval or a question is either in that record already or waits until the record is
/// gone.
fn end_checked(name: &str, may_end: Option<MayEnd>) -> Res<Agent> {
    agent::check_name(name)?;
    let record = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
    let _launch = agent::Launch::begin(&record.name)?;
    let tmux = Tmux::from_env();
    let _starting = tmux.start_lock()?;
    let _reports = may_end.map(|_| agent::lock()).transpose()?;
    let record = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
    if let Some(may_end) = may_end {
        may_end(&tmux, &record)?;
    }
    if let Some(pane) = &record.pane_id
        && let Some(info) = tmux.known_panes()?.get(pane)
    {
        let exited_workbench = info.dead
            && tmux.run(["display-message", "-p", "-t", pane, "#{pane_dead} #{session_name}"])?
                == format!("1 {}", crate::tmux::SESSION);
        if !exited_workbench {
            end_conversation_pane(&tmux, &record, pane, may_end.is_some())?;
        }
    }
    // A hook that is already saving finishes first. Later hooks see that the record is gone.
    let _lock = agent::lock()?;
    agent::remove(name)?;
    Ok(record)
}

/// Whether `record`'s conversation can be ended now and picked up again later (#285): its agent type resumes a
/// saved conversation by its id, and the id is known. Without one, Resume falls back to "the latest conversation
/// in this folder" (`--continue`, `--last`), which can be another one, so those are never offered for closing.
pub fn resumable_later(record: &Agent) -> bool {
    record.session_id.as_deref().is_some_and(|s| !s.trim().is_empty())
        && crate::agents_spec::of_kind(record.kind).is_some_and(|spec| !spec.resume_by_id.is_empty())
}

/// Whether Restart can bring back `record`'s very conversation: resumable by its saved id (`resumable_later`), and a
/// relaunch would open that id (`Agent::launch_intent`), not start fresh as it does for one never given a turn.
pub fn restartable(record: &Agent) -> bool {
    resumable_later(record) && matches!(record.launch_intent(false), agent::LaunchIntent::ResumeById(_))
}

/// The conversations on screen in the app right now (the shown tab of every pane, the focused one included), as
/// the page reports them on every tab, split and focus change (`set_on_screen`). A close stops if its conversation
/// is among them at any step (#285).
static ON_SCREEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Replaces the set of conversations on screen.
pub fn set_on_screen(names: Vec<String>) {
    *ON_SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = names;
}

fn on_screen(name: &str) -> bool {
    ON_SCREEN.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|n| n == name)
}

/// A conversation as the user saw it when they confirmed closing it (#285). It is closed only while its record is
/// still exactly this revision of this saved conversation: any change saved since (a hook's, a new pane) changes `rev`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Seen {
    pub name: String,
    pub session_id: String,
    pub rev: u64,
    /// Shifu's own sleep of a long-waiting conversation (#361), not the person's click: it is also left open while
    /// something it started serves on a port (`serves`), or while it holds a live computer-use grant
    /// (`grant_refusal`, #511), which would end with it.
    #[serde(default)]
    pub sleep: bool,
}

/// Whether the record and pane allow a close: still the revision seen, of the same saved conversation
/// in the same pane, its last report a finished turn (`Agent::turn_done`, which records from before it lack) with
/// nothing still coming (`Agent::pending_work`), still waiting on a reply and resumable by its id.
/// The caller must also ask the app to check for open questions.
fn closable(record: &Agent, seen: &Seen, pane: Option<&str>, panes: &std::collections::HashMap<String, agent::PaneInfo>) -> Res<()> {
    let name = &record.name;
    if !resumable_later(record) || record.session_id.as_deref() != Some(seen.session_id.as_str()) {
        return Err(crate::trf!("「{name}」没有存下能原样接回的会话，没有关闭", "{name} has no saved conversation to reopen exactly; it was left open"));
    }
    if record.rev != seen.rev || pane.is_some_and(|p| record.pane_id.as_deref() != Some(p)) {
        return Err(crate::trf!("「{name}」刚有了新动静，没有关闭", "{name} changed since it was offered; it was left open"));
    }
    if !record.turn_done {
        return Err(crate::trf!("「{name}」上一轮没确认答完（可能在等你回答提问），没有关闭", "{name} has no finished turn on record (it may be waiting on an answer to a question); it was left open"));
    }
    // Its background tasks and scheduled wakeups live in its process and are not brought back by a resume (#529).
    if record.pending_work {
        return Err(crate::trf!("「{name}」还有后台任务在跑或排了定时唤醒，关掉就没了，没有关闭", "{name} still has background tasks running or wakeups scheduled, which closing it would end; it was left open"));
    }
    if on_screen(name) {
        return Err(crate::trf!("「{name}」正开在屏幕上，没有关闭", "{name} is open on screen; it was left open"));
    }
    let status = record.effective_status(panes);
    if status != Status::NeedsReply {
        return Err(crate::trf!("「{name}」{}，只关在等回复的对话", "{name} is {}; only conversations waiting on a reply are closed", status.label()));
    }
    Ok(())
}

/// Read-only Past Tasks preflight. It neither sleeps nor marks a conversation read.
/// A finished turn is insufficient: drafts, retained tool state and unknown probes keep it listed.
pub fn past_task_ready(record: &Agent, check: &dyn Fn(&Agent) -> Res<()>) -> Res<()> {
    let refuse = |reason: &str| Err(format!("{}: {reason}", record.name));
    if !resumable_later(record) { return refuse("original session identity is unavailable"); }
    if record.pending_work { return refuse("background work or a scheduled wakeup is pending"); }
    if record.approval.is_some() || matches!(record.status, Status::NeedsApproval | Status::Running | Status::Starting) {
        return refuse("work or approval is pending");
    }
    if !record.asleep && !record.turn_done { return refuse("the last turn is not confirmed finished"); }
    if record.wait.current.as_ref().is_some_and(|wait| matches!(wait.kind, crate::status::WaitKind::Approval | crate::status::WaitKind::QuestionTool | crate::status::WaitKind::TurnQuestion)) {
        return refuse("an answer or approval is pending");
    }
    check(record)?;
    let home = agent::shifu_home();
    // Unlike the sidebar's best-effort question list, a preflight cannot treat a damaged file as no question.
    match std::fs::read_dir(home.join("asks")) {
        Ok(entries) => for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|ext| ext == "json") {
                let data = read_bounded_record(&path, 4 << 20, "question record is too large").map_err(|e| e.to_string())?;
                let _: crate::bridge::Ask = serde_json::from_slice(&data).map_err(|_| format!("{}: question state cannot be verified", record.name))?;
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
        Err(error) => return Err(error.to_string()),
    }
    if crate::supervision::read(&home, record)?.is_some_and(|progress| progress.phase == "observing" || progress.phase == "stalled") {
        return refuse("an active observation is pending");
    }
    if crate::snooze::Snoozes::load(&home).of(record, record.status, now_secs()).is_some() {
        return refuse("a later reminder is pending");
    }
    if crate::ask_you::unanswered(&home, record).is_some() { return refuse("an answer is pending"); }
    if crate::inbox::undelivered(&home, record)? != 0 { return refuse("messages are pending"); }
    if crate::computer::has_pending_request(&record.name) { return refuse("a computer-use approval is pending"); }
    if crate::computer::holds_live_grant(&record.name) { return refuse("a computer-use approval is still live"); }
    let tmux = Tmux::from_env();
    let panes = tmux.known_panes()?;
    if record.asleep && record.effective_status(&panes) == Status::Exited { return Ok(()); }
    if record.effective_status(&panes) != Status::NeedsReply { return refuse("background state is not confirmed"); }
    let pane = record.pane_id.as_deref().ok_or_else(|| format!("{}: pane identity is unavailable", record.name))?;
    if !matches!(owns(&tmux, pane, record), Owner::Yes) { return refuse("pane ownership is not confirmed"); }
    let target = pane_process(&tmux, pane).and_then(Target::of).ok_or_else(|| format!("{}: process identity is unavailable", record.name))?;
    if !composer_blank(&tmux, pane, record.kind) { return refuse("the input box has a draft or cannot be read"); }
    if serves(target.pid) != Some(false) { return refuse("a listening program exists or cannot be ruled out"); }
    if stray_work(target.pid) != Some(false) { return refuse("background programs exist or cannot be ruled out"); }
    if !target.current(&tmux, pane) || agent::load(&record.name)?.as_ref() != Some(record) {
        return refuse("the conversation changed during the check");
    }
    Ok(())
}

/// The pane's input box is positively empty (`inbox::box_surely_empty`, stricter than the queue's check): a sleep
/// would lose a draft, so anything that might be one keeps the conversation awake.
pub(crate) fn composer_blank(tmux: &Tmux, pane: &str, kind: agent::Kind) -> bool {
    tmux.run(["capture-pane", "-e", "-p", "-t", pane]).is_ok_and(|screen| crate::inbox::box_surely_empty(kind, &screen))
}

/// A process the sleep's signal could reach, as `ps` shows it, with the file it runs (`exe`) when known.
#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub pgid: i32,
    pub zombie: bool,
    pub exe: Option<String>,
}

/// The only helper a sleep may stop alongside the agent: the system's `caffeinate`, which Claude runs to keep the Mac
/// awake and whose one job ends with it. Told by the file it runs, not its name. Anything else under an agent may be
/// doing work, an interpreter or a plugin's server included, however it was started (review of #362, 2026-12-06).
pub const SAFE_TO_STOP: &[&str] = &["/usr/bin/caffeinate"];

/// The processes a sleep's signal to the agent `pid` could end that are not known to be safe to stop (#361):
/// everything below the agent, at any depth, and everything in its process group, each judged by the file it runs
/// (`SAFE_TO_STOP`), never by its parent or when it started. A process that has ended and waits to be reaped does
/// nothing. A list without the agent vouches for nothing.
pub fn strays(procs: &[Proc], pid: i32) -> Vec<i32> {
    let Some(agent) = procs.iter().find(|p| p.pid == pid) else { return vec![pid] };
    let mut reach = vec![pid];
    let mut i = 0;
    while i < reach.len() {
        let parent = reach[i];
        reach.extend(procs.iter().filter(|p| p.ppid == parent && !reach.contains(&p.pid)).map(|p| p.pid).collect::<Vec<_>>());
        i += 1;
    }
    if agent.pgid == pid {
        reach.extend(procs.iter().filter(|p| p.pgid == pid && !reach.contains(&p.pid)).map(|p| p.pid).collect::<Vec<_>>());
    }
    let safe = |p: &Proc| p.exe.as_deref().is_some_and(|exe| SAFE_TO_STOP.contains(&exe));
    procs.iter().filter(|p| p.pid != pid && reach.contains(&p.pid) && !p.zombie && !safe(p)).map(|p| p.pid).collect()
}

/// The file a process runs, from the system rather than its command line.
#[cfg(target_os = "macos")]
fn executable(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    // SAFETY: the buffer is as long as the size passed; the call writes at most that many bytes.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

#[cfg(not(target_os = "macos"))]
fn executable(pid: i32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok().map(|p| p.to_string_lossy().into_owned())
}

/// Whether the sleep's signal to `pid` could end something besides it and what is safe to stop (`strays`): a job a
/// turn left running, say. `None` when that cannot be told.
fn stray_work(pid: i32) -> Option<bool> {
    let limits = crate::subprocess::Limits { timeout: std::time::Duration::from_secs(5), max_bytes: 8 << 20, own_group: true };
    let mut ps = std::process::Command::new(crate::subprocess::system_tool("ps"));
    ps.args(["-axo", "pid=,ppid=,pgid=,stat="]).env("LC_ALL", "C").stdin(std::process::Stdio::null());
    let out = crate::subprocess::run(&mut ps, &limits).ok().filter(|o| o.status.is_some_and(|s| s.success()) && !o.timed_out() && !o.stdout_truncated)?;
    let procs: Vec<Proc> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| {
        let mut it = l.split_whitespace();
        let (pid, ppid, pgid) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
        Some(Proc { pid, ppid, pgid, zombie: it.next()?.starts_with('Z'), exe: None })
    }).collect();
    if !procs.iter().any(|p| p.pid == pid) {
        return None;
    }
    // Only what is reached is looked up; a pid gone by now reads as unknown, which keeps it awake.
    let reached: Vec<Proc> = strays(&procs, pid).iter().filter_map(|s| procs.iter().find(|p| p.pid == *s)).map(|p| Proc { exe: executable(p.pid), ..p.clone() }).collect();
    let mut known: Vec<Proc> = procs.iter().filter(|p| !reached.iter().any(|r| r.pid == p.pid)).cloned().collect();
    known.extend(reached);
    Some(!strays(&known, pid).is_empty())
}

/// A computer-use approval the conversation's present launch holds would end with a sleep: waking it is a new launch,
/// with a new token (#511). Such a conversation is left running, as one serving a port is.
fn grant_refusal(name: &str) -> Res<()> {
    if crate::computer::holds_live_grant(name) {
        return Err(crate::trf!("「{name}」有本人批准、还没到期的电脑操作授权，睡着再叫醒授权就没了，没有让它睡", "{name} holds a computer-use approval that is still live, which waking it from sleep would end; it was left running"));
    }
    Ok(())
}

fn stray_refusal(name: &str, pid: i32) -> Res<()> {
    match stray_work(pid) {
        Some(false) => Ok(()),
        Some(true) => Err(crate::trf!("「{name}」下面还有它跑的程序在运行（比如后台任务），没有让它睡", "{name} still has a program it ran going (a background job, say); it was left running")),
        None => Err(crate::trf!("「{name}」没能确认它跑的程序都结束了，没有让它睡", "{name}: could not confirm the programs it ran have ended; it was left running")),
    }
}

/// Whether a program `pid` started (not `pid` itself: Claude and Codex keep a local port of their own) listens on a
/// TCP port: a dev server or preview it runs would end with it. `None` when that cannot be told.
fn serves(pid: i32) -> Option<bool> {
    let procs = crate::memory::Procs::snapshot();
    // A listing that failed or missed the process cannot say what is below it.
    if !procs.contains(pid) {
        return None;
    }
    let below: Vec<i32> = procs.tree(pid).into_iter().filter(|p| *p != pid).collect();
    if below.is_empty() {
        return Some(false);
    }
    let list = below.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
    let mut lsof = std::process::Command::new("lsof");
    lsof.args(["-nP", "-a", "-p", &list, "-iTCP", "-sTCP:LISTEN", "-t"]);
    let limits = crate::subprocess::Limits { timeout: std::time::Duration::from_secs(5), max_bytes: 1 << 16, own_group: true };
    let out = crate::subprocess::run(&mut lsof, &limits).ok().filter(|o| !o.timed_out())?;
    // lsof exits 1 with nothing printed when no such file is open; a pid printed is a listener.
    match (out.status.and_then(|s| s.code()), out.stdout.iter().any(|b| !b.is_ascii_whitespace())) {
        (_, true) => Some(true),
        (Some(0 | 1), false) => Some(false),
        _ => None,
    }
}

/// The exact process a close signals: the pane's process, its group and when it started. A pid reused by another
/// process, or a pane given another process, no longer matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Target {
    pid: i32,
    pgid: i32,
    started: u64,
}

impl Target {
    fn of(pid: i32) -> Option<Target> {
        let (pgid, started) = process_identity(pid)?;
        Some(Target { pid, pgid, started })
    }

    /// Still the pane's process and still the same process.
    fn current(&self, tmux: &Tmux, pane: &str) -> bool {
        pane_process(tmux, pane) == Some(self.pid) && Target::of(self.pid) == Some(*self)
    }

    /// Its process group when it leads one (as the process tmux starts in a pane does), else only itself.
    fn signal(&self, signal: libc::c_int) {
        let to = if self.pgid == self.pid { -self.pid } else { self.pid };
        // SAFETY: a plain syscall; `to` is checked to be this conversation's own process just before.
        unsafe { libc::kill(to, signal) };
    }
}

fn pane_process(tmux: &Tmux, pane: &str) -> Option<i32> {
    tmux.run(["display-message", "-p", "-t", pane, "#{pane_dead} #{pane_pid}"]).ok()?.trim().strip_prefix("0 ")?.parse().ok()
}

/// `(process group, start time in microseconds)` of a live process.
#[cfg(target_os = "macos")]
fn process_identity(pid: i32) -> Option<(i32, u64)> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a proc_bsdinfo of `size` bytes, what PROC_PIDTBSDINFO fills.
    let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size) };
    (n == size).then(|| (info.pbi_pgid as i32, info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec))
}

/// From `/proc/<pid>/stat`: the process group (field 5) and the start time in clock ticks (field 22).
#[cfg(not(target_os = "macos"))]
fn process_identity(pid: i32) -> Option<(i32, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    Some((fields.get(2)?.parse().ok()?, fields.get(19)?.parse().ok()?))
}

/// The last `lines` lines a conversation shows, read-only, for a look through the glass without opening its tab
/// (#364), as `shifu read` gives them: wrapped lines joined, trailing blank ones dropped. `None` when it has no pane
/// of its own to read (never started here, or the pane is not confirmed as its own).
pub fn peek(name: &str, lines: u32) -> Res<Option<String>> {
    agent::check_name(name)?;
    let Some(record) = agent::load(name)? else { return Ok(None) };
    let Some(pane) = record.pane_id.clone() else { return Ok(None) };
    let tmux = Tmux::from_env();
    if !matches!(owns(&tmux, &pane, &record), Owner::Yes) {
        return Ok(None);
    }
    let start = format!("-{}", lines.clamp(1, 200));
    let screen = tmux.run(["capture-pane", "-J", "-p", "-S", &start, "-t", &pane])?;
    Ok(Some(last_lines(&screen, lines.clamp(1, 200) as usize)))
}

/// The last `n` lines of a captured screen, without the blank lines under its last text.
pub fn last_lines(screen: &str, n: usize) -> String {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let end = lines.iter().rposition(|l| !l.is_empty()).map_or(0, |i| i + 1);
    lines[end.saturating_sub(n)..end].join("\n")
}

/// Ends an idle conversation's agent to free its memory, as if it had quit by itself (#285): its pane stays,
/// dead, its record stays with its session id, so it shows as exited and opening it resumes the same conversation
/// (`resume_agent`). Only on the user's word, for the conversation as they saw it (`Seen`). `check` is asked again
/// at every step, under the record lock: the app reads open Codex question tools fresh there.
///
/// Its process group gets SIGHUP, what closing its terminal would send, and SIGKILL if it is still there after
/// `CLOSE_WAIT`. Before each signal, under the record lock the hooks write under, the conversation must still be
/// closable (`closable`: same revision, session and pane) and the pane must still hold the very process first found
/// there; anything else stops the close. Should it end on its own after reporting something (its SessionEnd), the
/// close stops too: nothing newer than what the user saw is ever acted on.
///
/// Each outcome is a line of the sleep log (`sleep_log`, #513): slept or closed, or kept awake or left open with
/// the reason.
pub fn close_idle(seen: &Seen, check: &dyn Fn(&Agent) -> Res<()>) -> Res<()> {
    let result = close_idle_now(seen, check);
    use crate::sleep_log::Event;
    let event = match (&result, seen.sleep) {
        (Ok(()), true) => Event::Slept,
        (Ok(()), false) => Event::Closed,
        (Err(_), true) => Event::KeptAwake,
        (Err(_), false) => Event::LeftOpen,
    };
    crate::sleep_log::record(event, &seen.name, result.as_ref().err().map_or("", String::as_str));
    result
}

fn close_idle_now(seen: &Seen, check: &dyn Fn(&Agent) -> Res<()>) -> Res<()> {
    let name = seen.name.as_str();
    agent::check_name(name)?;
    let _launch = agent::Launch::begin(name)?;
    let tmux = Tmux::from_env();
    let _starting = tmux.start_lock()?;
    let record = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
    closable(&record, seen, None, &tmux.known_panes()?)?;
    if !seen.sleep {
        check(&record)?;
    }
    let pane = record.pane_id.clone().ok_or_else(|| format!("{name} has no pane"))?;
    if agent::list().0.iter().any(|other| other.name != record.name && other.pane_id.as_deref() == Some(pane.as_str())) {
        return Err(format!("{name}: another conversation refers to pane {pane}; nothing was closed"));
    }
    let target = pane_process(&tmux, &pane).and_then(Target::of).ok_or_else(|| format!("{name}: no process in pane {pane}"))?;
    if !matches!(owns(&tmux, &pane, &record), Owner::Yes) || !target.current(&tmux, &pane) {
        return Err(format!("{name}: pane {pane} is not confirmed as its own; nothing was closed"));
    }
    // Only a conversation a message can wake (`bridge::woken`, the queue's kinds) is put to sleep.
    if seen.sleep && !matches!(record.kind, agent::Kind::Claude | agent::Kind::Codex) {
        return Err(crate::trf!("「{name}」这类对话收到消息时叫不醒，没有让它睡", "{name} is a kind a message cannot wake; it was left running"));
    }
    if seen.sleep {
        grant_refusal(name)?;
        match serves(target.pid) {
            Some(false) => {}
            Some(true) => return Err(crate::trf!("「{name}」启动的程序在监听端口（比如开发服务器），没有让它睡", "{name} started a program that listens on a port (a dev server, say); it was left running")),
            None => return Err(crate::trf!("「{name}」没能确认它启动的程序没在监听端口，没有让它睡", "{name}: could not confirm nothing it started listens on a port; it was left running")),
        }
        stray_refusal(name, target.pid)?;
        // The app reads the entire Codex transcript for this check. A protected conversation
        // can be refused without it. Still check afresh before each signal below.
        check(&record)?;
    }
    let ended = || Target::of(target.pid) != Some(target);
    for signal in [libc::SIGHUP, libc::SIGKILL] {
        {
            let _lock = agent::lock()?;
            if ended() {
                // A conversation that exited during the initial check must not wake on a later message.
                if seen.sleep && signal == libc::SIGHUP {
                    return Err(crate::trf!("「{name}」在检查休眠条件时已自行结束", "{name} ended during the sleep check"));
                }
                break;
            }
            let now = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
            closable(&now, seen, Some(&pane), &tmux.known_panes()?)?;
            check(&now)?;
            if !target.current(&tmux, &pane) {
                return Err(format!("{name}: pane {pane} has another process now; nothing more was signalled"));
            }
            // Shifu's own sleep keeps a reply being typed: a saved session brings the conversation back, not a
            // draft in its input box. Only a box positively seen empty, as the queue sees it before it types (#361).
            if seen.sleep && signal == libc::SIGHUP && !composer_blank(&tmux, &pane, now.kind) {
                return Err(crate::trf!("「{name}」的输入框里有没发出的字（或认不出输入框），没有让它睡", "{name} has unsent text in its input box (or the box could not be read); it was left running"));
            }
            // Again just before the signal: a job may have started since the first look.
            if seen.sleep && signal == libc::SIGHUP {
                stray_refusal(name, target.pid)?;
            }
            // Before each signal: the person may have approved a grant since the first look, or while an agent that
            // ignores the hangup was given time to end.
            if seen.sleep {
                grant_refusal(name)?;
            }
            // Last, after the transcript scan and the process probe, and held while the signal goes out: a report
            // of what is on screen that arrives meanwhile either lands before this look or waits until after.
            let screen = ON_SCREEN.lock().unwrap_or_else(|e| e.into_inner());
            if screen.iter().any(|n| n == name) {
                return Err(crate::trf!("「{name}」正开在屏幕上，没有关闭", "{name} is open on screen; it was left open"));
            }
            target.signal(signal);
            drop(screen);
        }
        let end = std::time::Instant::now() + CLOSE_WAIT;
        while !ended() && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if ended() {
            break;
        }
    }
    if !ended() {
        return Err(format!("{name} did not end; it was left as it was"));
    }
    // tmux marks the pane dead once it has reaped the process; until then a saved Exited would read as running.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while pane_process(&tmux, &pane).is_some() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Written only over the very revision the user saw, in the same conversation and pane; anything saved since (its
    // SessionEnd, or newer activity) stands.
    let _lock = agent::lock()?;
    let current = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
    let same = current.session_id.as_deref() == Some(seen.session_id.as_str()) && current.pane_id.as_deref() == Some(pane.as_str());
    // Asleep is what a message can wake (`bridge::woken`): Claude and Codex. Other kinds closed by hand show Exited.
    let wakeable = matches!(current.kind, agent::Kind::Claude | agent::Kind::Codex);
    if same && current.rev == seen.rev {
        agent::save(&Agent { status: Status::Exited, status_since: now_secs(), turn_done: false, asleep: wakeable, ..current })?;
    } else if wakeable && same && current.status == Status::Exited && !current.asleep {
        // Its own SessionEnd hook, run as the signal ended it, wrote Exited first: still this conversation in this
        // pane, ended by this close, so it is marked asleep as well and a message can wake it (#361).
        agent::save(&Agent { asleep: true, ..current })?;
    }
    Ok(())
}

/// How long `close_idle` and `restart_conversation` wait for an agent to end after each signal.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Restart, from a conversation's menu: ends its agent and starts it again in the same pane, resuming the same saved
/// conversation, so it runs the agent CLI and Shifu hooks installed now (an update). Only for one a relaunch reopens
/// by its saved id (`restartable`): anything else could come back as another conversation or a blank one, so it is
/// refused before anything is signalled. One already ended is resumed as it is.
///
/// Unlike `close_idle` this is the person's own word on this very conversation, given now: it goes ahead whether it is
/// on screen, focused or working. What it keeps is the safety of the signal: the agent's `Launch` and the socket's
/// start lock are held from the first look to the new start (no Resume, wake or second Restart runs in between), the
/// pane must be positively its own (`owns`), no other record may name the pane, and before each signal, under the
/// record lock, the pane must still hold the very process first found there (`Target`) and the record must still be
/// resumable in that pane. SIGHUP first, SIGKILL after `CLOSE_WAIT`. If it does not end, it is left running and the
/// error says so; if the new start fails, the record is left exited with its saved id, for the Resume banner.
pub fn restart_conversation(cfg: &Config, name: &str, confirmed: bool) -> Res<()> {
    agent::check_name(name)?;
    agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
    let _launch = agent::Launch::begin(name)?;
    write_conf(cfg)?;
    let tmux = Tmux::from_env();
    let _starting = tmux.start_lock()?;
    let record = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
    if !restartable(&record) {
        return Err(not_restartable(name));
    }
    if record.effective_status(&tmux.known_panes()?) != Status::Exited {
        end_own_agent(&tmux, &record, confirmed)?;
    }
    let pending = relaunch_locked(cfg, &tmux, name, false, true, None)?;
    drop(_starting);
    if let Some(wake) = pending { wake.verify(cfg, &tmux, std::time::Instant::now() + wake::patience(false))?; }
    Ok(())
}

fn not_restartable(name: &str) -> String {
    crate::trf!("「{name}」没有存下能原样接回的会话，没有重启", "{name} has no saved conversation to reopen exactly; it was not restarted")
}

/// Whether a Restart would cut off work in progress: a running turn, an approval or a question waiting on the person
/// (a reply asked for without a finished turn on record, as Claude's question tool leaves it). The menu asks for a
/// second click then; the backend looks again before its first signal.
pub fn restart_interrupts(record: &Agent, panes: &std::collections::HashMap<String, agent::PaneInfo>) -> bool {
    match record.effective_status(panes) {
        Status::Running | Status::NeedsApproval => true,
        Status::NeedsReply => !record.turn_done,
        _ => false,
    }
}

/// Ends `record`'s own agent process for a Restart and waits until tmux shows its pane dead. Held by the caller: the
/// agent's `Launch` and the socket's start lock. `confirmed`: the person confirmed restarting it while it works; if
/// not, it must still be between turns (`restart_interrupts`) when the first signal goes out.
fn end_own_agent(tmux: &Tmux, record: &Agent, confirmed: bool) -> Res<()> {
    let name = record.name.as_str();
    let pane = record.pane_id.clone().ok_or_else(|| format!("{name} has no pane"))?;
    if agent::list().0.iter().any(|other| other.name != record.name && other.pane_id.as_deref() == Some(pane.as_str())) {
        return Err(format!("{name}: another conversation refers to pane {pane}; nothing was restarted"));
    }
    let target = pane_process(tmux, &pane).and_then(Target::of).ok_or_else(|| format!("{name}: no process in pane {pane}"))?;
    if !matches!(owns(tmux, &pane, record), Owner::Yes) || !target.current(tmux, &pane) {
        return Err(format!("{name}: pane {pane} is not confirmed as its own; nothing was restarted"));
    }
    let ended = || Target::of(target.pid) != Some(target);
    for signal in [libc::SIGHUP, libc::SIGKILL] {
        {
            let _lock = agent::lock()?;
            if ended() {
                break;
            }
            let now = agent::load(name)?.ok_or_else(|| format!("no agent named {name}"))?;
            if !restartable(&now) {
                return Err(not_restartable(name));
            }
            if now.pane_id.as_deref() != Some(pane.as_str()) || !target.current(tmux, &pane) {
                return Err(format!("{name}: pane {pane} has another process now; nothing more was signalled"));
            }
            if !confirmed && signal == libc::SIGHUP && restart_interrupts(&now, &tmux.known_panes()?) {
                return Err(crate::trf!("「{name}」刚开始干活，没有重启；要重启请再选一次「重启」并确认", "{name} has just started working; it was not restarted. Choose Restart again and confirm to restart it"));
            }
            target.signal(signal);
        }
        let end = std::time::Instant::now() + CLOSE_WAIT;
        while !ended() && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if ended() {
            break;
        }
    }
    if !ended() {
        return Err(crate::trf!("「{name}」没有结束，仍在运行，没有重启", "{name} did not end; it is still running and was not restarted"));
    }
    // tmux marks the pane dead once it has reaped the process; until then the relaunch would find it running.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while pane_process(tmux, &pane).is_some() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

/// End a pane under the socket lock. Older records can point to the same pane, even when their names normalize
/// to the same tmux session name. Check the record claim before relying on the session name. `alone`: only while the
/// session holds nothing else.
fn end_conversation_pane(tmux: &Tmux, record: &Agent, pane: &str, alone: bool) -> Res<()> {
    let name = &record.name;
    if agent::list().0.iter().any(|other| other.name != *name && other.pane_id.as_deref() == Some(pane)) {
        return Err(format!("{name}: multiple conversations refer to pane {pane}; cannot close it safely"));
    }
    reclaim_locked(tmux, record)?;
    let own = session_name(name);
    if !plain_name(name) {
        return Err(format!("{name} is not a name Shifu makes; nothing was closed"));
    }
    // tmux checks that the pane is still in the intended session when it ends the session.
    let mut holds = format!("#{{==:#{{session_name}},{own}}}");
    if alone {
        // Ending the session ends everything in it: tmux checks in the same step that this pane is all there is.
        holds = format!("#{{&&:{holds},#{{==:#{{session_windows}}/#{{window_panes}},1/1}}}}");
    }
    let ended = tmux.run(["if-shell", "-F", "-t", pane, &holds, &format!("kill-session -t ={own}"), ""]);
    let in_own = || tmux.run(["display-message", "-p", "-t", pane, "#{session_name}"]).is_ok_and(|session| session.trim() == own);
    match ended {
        _ if !tmux.known_panes()?.contains_key(pane) => Ok(()),
        // Not `alone`, as End in the app asks, these close with it.
        Ok(_) if alone && in_own() => Err(crate::trf!(
            "「{name}」的 tmux 会话里还有别的窗格或窗口，结束它会把它们一起关掉，所以没有结束；应用里的「结束」同样会关掉它们",
            "{name}'s tmux session holds other panes or windows, which would close with it, so it was left open. End in the app closes those as well"
        )),
        Ok(_) => Err(format!("{name}'s pane is not in its own session; nothing was closed")),
        Err(e) => Err(e),
    }
}

/// Shift+Enter in the CSI u form, which Claude Code and Codex both read as "new line".
const SHIFT_ENTER: &str = "\x1b[13;2u";

/// Written straight into the agent's pane. Sent through the attached terminal instead, tmux parses it as a key and,
/// for programs that did not ask for extended keys (Codex), turns it into a plain Enter, which submits.
pub fn send_shift_enter(name: &str) -> Res<()> {
    let tmux = Tmux::from_env();
    let pane = own_pane(&tmux, name)?;
    tmux.run(["send-keys", "-t", &pane, "-l", SHIFT_ENTER]).map(|_| ())
}

/// The pane of the conversation `name`, once its session (`exact_target`) is seen to hold that pane. Keys go to that
/// pane only: two names can share a session name (`claude-my.proj` and `claude-my_proj`, from before `make_name`
/// kept them apart), and then the session found by name may be the other conversation's.
fn own_pane(tmux: &Tmux, name: &str) -> Res<String> {
    let record = agent::load(name)?.ok_or_else(|| crate::trf!("没有叫 {name} 的对话", "No conversation named {name}"))?;
    let pane = record.pane_id.ok_or_else(|| crate::trf!("{name} 没有窗格", "{name} has no pane"))?;
    let target = format!("{}:", exact_target(name));
    let active = tmux.run(["display-message", "-p", "-t", &target, "#{pane_id}"]).unwrap_or_default();
    if active.trim() != pane {
        return Err(crate::trf!(
            "{name} 的会话里不是它自己的窗格，按键没有发出",
            "{name}'s session does not hold its own pane; no keys were sent"
        ));
    }
    Ok(pane)
}

/// Leaves tmux's scroll mode, if the pane is in it. A wheel turn over a program that does not take the mouse
/// (CodeBuddy) starts that mode, and then Enter and the arrows move tmux's cursor instead of reaching the program.
/// The inner command names the pane too: left bare it goes to whichever session tmux thinks is current, which with
/// several agents open is another one, and that one answers "not in a mode".
pub fn leave_scroll(name: &str) -> Res<()> {
    let tmux = Tmux::from_env();
    let pane = own_pane(&tmux, name)?;
    tmux.run(["if-shell", "-F", "-t", &pane, "#{pane_in_mode}", &cancel_scroll(&pane)]).map(|_| ())
}

/// The inner command is parsed by tmux again, so the target goes in a tmux double-quoted string: a `'` in it can't end it.
fn cancel_scroll(target: &str) -> String {
    format!("send-keys -t {} -X cancel", crate::launch::tmux_dq(target))
}

pub fn reveal(cwd: &str) -> Res<()> {
    let mut cmd = Command::new("open");
    cmd.args(["-R", cwd]);
    run_command(cmd).map(|_| ())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_peek_is_the_last_lines_above_the_blank_bottom() {
        let screen = "one\ntwo  \nthree\n\n   \n";
        assert_eq!(super::last_lines(screen, 2), "two\nthree");
        assert_eq!(super::last_lines(screen, 10), "one\ntwo\nthree");
        assert_eq!(super::last_lines("\n\n", 5), "");
    }

    use super::*;

    #[test]
    fn past_task_preflight_rejects_work_and_unknown_identity_without_starting_or_writing() {
        let base: Agent = serde_json::from_value(serde_json::json!({
            "name":"data", "kind":"codex", "command":"codex", "cwd":"/fixture/project", "created_at":1,
            "status":"needs_reply", "status_since":1, "window_id":null, "pane_id":null,
            "session_id":"original", "last_message":null, "turn_done":true
        })).unwrap();
        let mut cases = Vec::new();
        let mut record = base.clone(); record.pending_work = true; cases.push((record, "background work"));
        let mut record = base.clone(); record.status = Status::Running; cases.push((record, "work or approval"));
        let mut record = base.clone(); record.status = Status::NeedsApproval; cases.push((record, "work or approval"));
        let mut record = base.clone(); record.turn_done = false; cases.push((record, "not confirmed finished"));
        let mut record = base.clone(); record.session_id = None; cases.push((record, "identity is unavailable"));
        for (record, reason) in cases {
            let before = record.clone();
            let error = past_task_ready(&record, &|_| panic!("early refusal should not reach transcript probes")).unwrap_err();
            assert!(error.contains(reason), "{error}");
            assert_eq!(record, before);
        }
        let mut asleep = base.clone(); asleep.asleep = true; asleep.turn_done = false; asleep.status = Status::Exited;
        assert!(past_task_ready(&asleep, &|_| Err("sleep probe reached".into())).unwrap_err().contains("sleep probe reached"));
        let before = base.clone();
        assert!(past_task_ready(&base, &|_| Err("data: question unknown".into())).unwrap_err().contains("question unknown"));
        assert_eq!(base, before);
    }

    #[test]
    fn remembered_read_is_inline_with_the_hooks_and_statusline() {
        use crate::read_grants::{self, Grant};
        let home = crate::test_common::test_dir::root().canonicalize().unwrap().join(format!("shifu-read-settings-{}", std::process::id()));
        let project = home.join("project");
        let shared = home.join("Joe's notes");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir(&shared).unwrap();
        let cfg = Config { home: home.clone(), socket: "test".into(), shifu_bin: "/test/shifu".into(), user_statusline: None };
        let grant = Grant::new(&project, &shared).unwrap();
        read_grants::set(&home, &grant, true).unwrap();
        let settings = write_settings(&cfg, Kind::Claude, project.to_str().unwrap()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&settings).unwrap();
        assert_eq!(json["permissions"], serde_json::json!({"allow": [format!("Read(/{}/**)", shared.display())]}));
        assert!(json["hooks"]["PermissionRequest"].is_array());
        assert!(json["statusLine"]["command"].is_string());
        assert!(!home.join("claude-hooks.json").exists());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_close_target_is_one_exact_process() {
        let me = std::process::id() as i32;
        let target = Target::of(me).expect("this process has an identity");
        assert_eq!(Target::of(me), Some(target), "the same process reads the same each time");
        // SAFETY: getpgrp only reads this process's group.
        assert_eq!(target.pgid, unsafe { libc::getpgrp() });
        assert!(target.started > 0);
        assert_ne!(Target { started: target.started + 1, ..target }, target, "a reused pid starts at another time");
        assert_eq!(Target::of(-1), None);
        let mut child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let other = Target::of(child.id() as i32).unwrap();
        assert!(other.started >= target.started);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(Target::of(other.pid), None, "a reaped process has no identity left");
    }

    #[test]
    fn cancel_scroll_quotes_the_target() {
        assert_eq!(cancel_scroll("=claude-a:"), "send-keys -t \"=claude-a:\" -X cancel");
        assert_eq!(cancel_scroll("=a'b \"c\" $d; e:"), "send-keys -t \"=a'b \\\"c\\\" \\$d; e:\" -X cancel");
    }

    #[test]
    fn only_the_workbench_sidebar_counts_as_one() {
        assert!(workbench_sidebar("\"'/Users/me/.cargo/bin/shifu' sidebar\""));
        assert!(workbench_sidebar("'/Applications/Shifu.app/Contents/Resources/bin/shifu' sidebar"));
        assert!(!workbench_sidebar("\"tail -f sidebar-notes.txt\""));
        assert!(!workbench_sidebar("\"sh -c 'sleep 603' notes sidebar\""));
        assert!(!workbench_sidebar("\"'/usr/bin/vim' sidebar\""));
        assert!(!workbench_sidebar(""));
    }

    #[test]
    fn model_picks_allow_claude_long_context_ids_but_not_shell_text() {
        assert!(check_pick("model", Some("opus[1m]")).is_ok());
        assert!(check_pick("model", Some("kimi-code/k3")).is_ok());
        assert!(check_pick("model", Some("opus; rm -rf ~")).is_err());
        assert!(check_pick("model", Some("")).is_err());
    }

    #[test]
    fn names_a_task_still_lists_count_as_taken() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-names-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        assert!(names_in_tasks(&home).is_empty());
        std::fs::write(home.join("tasks.json"), r#"{"tasks":[{"agents":["claude-w-10"]},{"agents":["codex-w","claude-w-10"]},{}]}"#).unwrap();
        assert_eq!(names_in_tasks(&home), ["claude-w-10", "codex-w", "claude-w-10"]);
        let mut taken = names_in_tasks(&home);
        taken.push("claude-w".into());
        assert_eq!(crate::agent::make_name("claude", Path::new("/x/w"), &taken), "claude-w-2");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn record_reads_bound_size_and_finish_when_a_path_is_a_pipe() {
        use std::fs;
        use std::os::unix::fs::{FileTypeExt, symlink};
        use std::sync::mpsc;
        use std::time::Duration;
        let dir = crate::test_common::test_dir::root().join(format!("shifu-bounded-record-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let regular = dir.join("regular");
        fs::write(&regular, b"1234").unwrap();
        let link = dir.join("link");
        symlink(&regular, &link).unwrap();
        assert_eq!(read_bounded_record(&link, 4, "too large").unwrap(), b"1234");
        assert_eq!(read_optional_text(&link).unwrap().as_deref(), Some("1234"));
        assert_eq!(read_bounded_record(&regular, 3, "too large").unwrap_err().to_string(), "too large");
        let pipe = dir.join("pipe");
        assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let (done, result) = mpsc::channel();
        let target = pipe.clone();
        std::thread::spawn(move || { let _ = done.send((read_bounded_record(&target, 4, "too large"), read_optional_text(&target))); });
        let (record, text) = result.recv_timeout(Duration::from_secs(2)).expect("state read waited for a pipe writer");
        assert_eq!(record.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(text.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        assert!(fs::metadata(&pipe).unwrap().file_type().is_fifo());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_private_save_is_owner_only_even_over_a_readable_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_common::test_dir::root().join(format!("shifu-private-write-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keys.json");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic_private(&path, "new").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((mode, text.as_str()), (0o600, "new"));
    }

    #[test]
    fn overlapping_saves_publish_whole_versions_to_the_requested_files() {
        use std::{fs, sync::Barrier, thread};
        use std::os::unix::fs::PermissionsExt;

        let dir = crate::test_common::test_dir::root().join(format!("shifu-overlapping-writes-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let shared = dir.join("shared.json");
        fs::write(&shared, "before").unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o600)).unwrap();
        let versions: Vec<_> = (0..12).map(|n| format!("record {n:02}\n").repeat(24 * 1024)).collect();
        let barrier = Barrier::new(versions.len());
        let results = thread::scope(|scope| {
            let jobs: Vec<_> = versions.iter().enumerate().map(|(n, version)| {
                let distinct = dir.join(format!("state.{n}"));
                let (barrier, shared) = (&barrier, &shared);
                scope.spawn(move || {
                    barrier.wait();
                    let first = write_atomic(&distinct, version);
                    barrier.wait();
                    let second = write_atomic(shared, version);
                    (first, second)
                })
            }).collect();
            jobs.into_iter().map(|job| job.join().unwrap()).collect::<Vec<_>>()
        });
        let shared_contents = fs::read_to_string(&shared).unwrap();
        let permissions = fs::metadata(&shared).unwrap().permissions().mode() & 0o777;
        let individual: Vec<_> = (0..versions.len()).map(|n| fs::read_to_string(dir.join(format!("state.{n}"))).ok()).collect();
        let failed_dest = dir.join("existing-directory");
        fs::create_dir(&failed_dest).unwrap();
        assert!(write_atomic(&failed_dest, "incomplete").is_err());
        let remaining = fs::read_dir(&dir).unwrap().count();
        fs::remove_dir_all(&dir).unwrap();
        assert!(results.iter().all(|(a, b)| a.is_ok() && b.is_ok()), "{results:?}");
        assert!(versions.contains(&shared_contents));
        assert_eq!(permissions, 0o600);
        assert!(individual.iter().zip(&versions).all(|(saved, expected)| saved.as_ref() == Some(expected)));
        assert_eq!(remaining, versions.len() + 2);
    }

    #[test]
    fn session_name_follows_tmux_renaming_of_dots_and_colons() {
        assert_eq!(session_name("claude-proj"), "claude-proj");
        assert_eq!(session_name("claude-my.proj"), "claude-my_proj");
        assert_eq!(exact_target("codex-a.b"), "=codex-a_b");
    }

    #[test]
    fn new_session_args_pass_cwd_id_and_launch_verbatim() {
        let got = new_session_args("codex-a.b", "/tmp/中文 目录", "'codex' -c 'x'");
        assert!(new_session_args("a", "/p/#{session_name}", "x").contains(&"/p/##{session_name}".to_string()));
        // No launch secret through tmux (the caller wraps the launch: `computer::with_launch_token`).
        assert!(!got.iter().any(|a| a.contains("SHIFU_COMPUTER_TOKEN")));
        let want = [
            "new-session", "-d", "-P", "-F", "#{pane_id} #{window_id}", "-s", "codex-a_b", "-c", "/tmp/中文 目录", "-e",
            "SHIFU_ID=codex-a.b", "-x", "120", "-y", "40", "'codex' -c 'x'",
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn conf_has_the_required_options_and_no_status_bar_or_sidebar() {
        let conf = conf_text();
        assert!(conf.contains(concat!("set -g @shifu_start_version ", env!("CARGO_PKG_VERSION"), "\n")));
        for line in [
            "set -g mouse on",
            "set -g status off",
            "set -s escape-time 10",
            "set -g history-limit 50000",
            "set -g default-terminal \"tmux-256color\"",
            "set -as terminal-features \",*:RGB\"",
            "set -as terminal-features \",*:extkeys\"",
            "set -as terminal-features \",*:hyperlinks\"",
            "set -s extended-keys on",
            "set -g allow-passthrough on",
            "set -g set-clipboard on",
            "set -g focus-events on",
            "set -g window-size latest",
            "setw -g aggressive-resize on",
            "setw -g remain-on-exit on",
        ] {
            assert!(conf.lines().any(|l| l == line), "missing: {line}");
        }
        assert!(!conf.contains("sidebar") && !conf.contains("status-right"));
    }
}
