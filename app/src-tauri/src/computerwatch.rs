//! The watch view's side of Shifu computer use (PR E of docs/design/computer-use.md): what agents did on this Mac,
//! read from the relay's files, and the Stop switch, written back to them. Files are the interface; all of them live
//! in the one computer home, `~/.shifu/computer` under the user's home folder as the system reports it (`home`):
//!
//! - `actions/<YYYY-MM-DD>.jsonl`: one line per action that changed the screen, appended by the relay, and one per
//!   answer the person gives to a request for apps, appended here (`answer`). Read here as a bounded tail of the two
//!   newest days; a half-written last line or a bad line is skipped, never fatal.
//! - `actions/shots/<name>`: the before/after screenshots those lines name. Served only by bare file name.
//! - `control.json`: `{"v":1,"stopped","stoppedAt","stopGeneration","overlay"}`. Stop and Resume here, or
//!   `shifu computer stop-all` / `resume`. Fields the app does not know are kept as they are.
//! - `grants/<conversation>.json` (PR D): Stop sets `revokedAt` on each, for good. Written only here, when the person
//!   approves a request from `grant-requests/<id>.json` (`shifu::computer::grants`); there is no command for it.
//!
//! A watcher stats those files every `POLL` and pushes `computer` to the page when anything changed, the way the
//! agent list is pushed (agents.rs).

use serde::Serialize;
use serde_json::{Map, Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

// The relay's switch and record, and its grants: the CLI's own code, which it builds only on macOS, where computer use
// runs. Elsewhere (CI compiles this crate on Linux, #476) these stand-ins answer as a Mac with no relay would: no
// computer home of its own, a switch that is not stopped, no requests, and no answer to give.
#[cfg(target_os = "macos")]
use shifu::computer::{grants, record};

#[cfg(not(target_os = "macos"))]
mod record {
    use std::path::{Path, PathBuf};
    pub struct Control { pub stopped: bool, pub generation: u64 }
    pub fn fixed_dir() -> Result<PathBuf, String> { Err(super::NO_RELAY.into()) }
    pub fn read_control(_dir: &Path) -> Result<Control, String> { Ok(Control { stopped: false, generation: 0 }) }
    pub fn answered(_dir: &Path, _request: &serde_json::Value, _approved: bool, _name: impl Fn(&str) -> Option<String>,
        _now: std::time::SystemTime) -> Result<(), String> { Err(super::NO_RELAY.into()) }
}

#[cfg(not(target_os = "macos"))]
mod grants {
    use serde_json::Value;
    use std::path::Path;
    use std::time::SystemTime;
    pub const REQUESTS: &str = "grant-requests";
    pub fn list_requests(_dir: &Path, _now: SystemTime) -> Vec<Value> { Vec::new() }
    pub fn approve(_dir: &Path, _id: &str, _now: SystemTime) -> Result<Value, String> { Err(super::NO_RELAY.into()) }
    pub fn deny(_dir: &Path, _id: &str, _now: SystemTime) -> Result<Option<Value>, String> { Err(super::NO_RELAY.into()) }
}

#[cfg(not(target_os = "macos"))]
const NO_RELAY: &str = "computer use runs only on macOS";

const POLL: Duration = Duration::from_millis(500);
/// While the window is hidden: what the watcher pushes is drawn only by the page (and the app menu's count of
/// waiting requests). Stop is not on this path: the panel's button and ⌃⌥⌘. write the switch directly.
const POLL_HIDDEN: Duration = Duration::from_secs(2);
/// The page shows at most this many actions: the newest ones.
pub const MAX_ACTIONS: usize = 400;
/// Read from the end of each day's file at most this much; older lines of a busy day are left out.
const MAX_TAIL: u64 = 512 * 1024;
/// A screenshot bigger than this is not sent to the page.
const MAX_SHOT: u64 = 24 * 1024 * 1024;

/// The one computer home every relay driving this Mac reads its Stop from and writes its record to:
/// `~/.shifu/computer` under the home folder the system has for this user. Not `$HOME` and not
/// `SHIFU_COMPUTER_HOME`, so no caller's choice of home hides an agent from the panel or from Stop.
pub fn home() -> PathBuf {
    // The relay's own answer (src/computer/record.rs), so the panel and every relay always agree on the place. Only
    // a debug build honours its test override, as the CLI's does.
    record::fixed_dir().unwrap_or_else(|_| PathBuf::from("/var/empty/.shifu/computer"))
}

/// The user's home folder from the user database (`getpwuid_r`).
#[cfg(all(test, target_os = "macos"))]
fn system_home() -> Option<PathBuf> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;
    let mut buf = vec![0 as libc::c_char; 4096];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: every pointer is to memory owned here and sized as passed; `found` is null or points to `pwd`.
    let rc = unsafe { libc::getpwuid_r(libc::getuid(), &mut pwd, buf.as_mut_ptr(), buf.len(), &mut found) };
    if rc != 0 || found.is_null() || pwd.pw_dir.is_null() { return None; }
    // SAFETY: `pw_dir` points into `buf`, NUL-terminated by getpwuid_r.
    let dir = unsafe { CStr::from_ptr(pwd.pw_dir) };
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(dir.to_bytes()));
    path.is_absolute().then_some(path)
}

/// What the page gets: the newest actions (oldest first, as they were written), how many lines could not be read,
/// the switch, and whether the global hotkey works.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub actions: Vec<Value>,
    pub skipped: usize,
    pub control: Value,
    #[serde(rename = "controlError")]
    pub control_error: Option<String>,
    pub hotkey: Hotkey,
    /// Only in Stop's answer: Stop is on, but these permissions could not be withdrawn. (Stop's `Err` means the
    /// switch itself was not written.)
    #[serde(rename = "revokeError", skip_serializing_if = "Option::is_none")]
    pub revoke_error: Option<String>,
    /// Only in the answer to `computer_grant_answer`: the answer stands, but the record has no line of it.
    #[serde(rename = "recordError", skip_serializing_if = "Option::is_none")]
    pub record_error: Option<String>,
    /// Requests for apps waiting for the person (`shifu computer request`), oldest first, without token hashes.
    pub requests: Vec<Value>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Hotkey {
    pub registered: bool,
    pub error: Option<String>,
}

/// The hotkey's state, set once at startup.
#[derive(Default)]
pub struct HotkeyState(pub Mutex<Hotkey>);

/// `2026-12-07.jsonl`: a day's file of the action record.
fn is_day_file(name: &str) -> bool {
    let b = name.as_bytes();
    name.len() == 16 && name.ends_with(".jsonl")
        && b[..10].iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

/// The two newest days' files, newest first. Named by date, so the newest sorts last whatever clock wrote them.
fn day_files(home: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(home.join("actions")) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_day_file(n))
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    names.truncate(2);
    names.into_iter().map(|n| home.join("actions").join(n)).collect()
}

/// The complete lines in the last `MAX_TAIL` bytes of `path`, parsed; `skipped` counts complete lines that are not
/// a JSON object. A last line without its newline is still being written: kept only if it already parses.
fn tail(path: &Path, max: u64) -> (Vec<Value>, usize) {
    let Ok(mut file) = open_regular(path) else { return (Vec::new(), 0) };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    // One byte before the window too, to tell whether the window starts a line.
    let start = len.saturating_sub(max).saturating_sub(1);
    if file.seek(SeekFrom::Start(start)).is_err() { return (Vec::new(), 0); }
    let mut bytes = Vec::with_capacity((len - start) as usize);
    if file.take(max + 1).read_to_end(&mut bytes).is_err() { return (Vec::new(), 0); }
    let mut text = &bytes[..];
    // Started inside a line: drop its end.
    if start > 0 {
        match text.iter().position(|b| *b == b'\n') {
            Some(at) => text = &text[at + 1..],
            None => return (Vec::new(), 0),
        }
    }
    let complete = text.ends_with(b"\n");
    let mut lines: Vec<&[u8]> = text.split(|b| *b == b'\n').collect();
    if complete { lines.pop(); }
    let last = lines.len().saturating_sub(1);
    let (mut out, mut skipped) = (Vec::new(), 0);
    for (i, line) in lines.into_iter().enumerate() {
        if line.iter().all(u8::is_ascii_whitespace) { continue; }
        match serde_json::from_slice::<Value>(line) {
            Ok(value @ Value::Object(_)) => out.push(value),
            _ if i == last && !complete => {}
            _ => skipped += 1,
        }
    }
    (out, skipped)
}

/// The person's own answer to a request for apps (`record::answered`), not an action of an agent's.
fn is_answer(line: &Value) -> bool { matches!(line["kind"].as_str(), Some("approved" | "denied")) }

/// The newest `max` actions of the two newest days, oldest first, with every answer of the person's in the lines
/// read: an approval does not leave the panel because an agent then took many steps.
pub fn read_actions(home: &Path, max: usize) -> (Vec<Value>, usize) {
    let (mut actions, mut skipped) = (Vec::new(), 0);
    for path in day_files(home).into_iter().rev() {
        let (lines, bad) = tail(&path, MAX_TAIL);
        actions.extend(lines);
        skipped += bad;
    }
    let mut over = actions.iter().filter(|line| !is_answer(line)).count().saturating_sub(max);
    actions.retain(|line| {
        let keep = over == 0 || is_answer(line);
        if !keep { over -= 1; }
        keep
    });
    (actions, skipped)
}

fn default_control() -> Map<String, Value> {
    match json!({"v": 1, "stopped": false, "stoppedAt": null, "stopGeneration": 0, "overlay": false}) {
        Value::Object(map) => map,
        _ => unreachable!(),
    }
}

/// `control.json` as the relay reads it, by the relay's own `read_control` (src/computer/record.rs): missing means
/// not stopped, overlay (the agent cursor) off. One the relay cannot read or would not believe (`stopped` not true or false,
/// `stopGeneration` not a whole number, too large, not JSON) is reported and counts as stopped (`stopped: true` in
/// the map), as the relay counts it. The fields the file does have are kept, so Stop can rewrite it without losing them.
pub fn read_control(home: &Path) -> (Map<String, Value>, Option<String>) {
    let path = home.join("control.json");
    // Something other than a file there (a pipe would block the relay's open) counts as unreadable unopened.
    let verdict = match fs::metadata(&path) {
        Ok(meta) if !meta.is_file() => Err("not a regular file".to_string()),
        _ => record::read_control(home),
    };
    // What is stored, leniently, as the relay keeps it when rewriting: whatever object is there, read no further
    // than the relay would (one that is too large is left behind whole, and Stop writes a fresh switch).
    let stored = stored_control(&path).unwrap_or_default();
    match verdict {
        Ok(control) => {
            let mut map = default_control();
            map.extend(stored);
            // The relay's reading decides; the map only carries the rest.
            map.insert("stopped".into(), json!(control.stopped));
            map.insert("stopGeneration".into(), json!(control.generation));
            (map, None)
        }
        Err(e) => (stopped_control(stored), Some(format!("{}: {e}", path.display()))),
    }
}

/// Whatever JSON object `control.json` holds, when it is within the relay's limit. Opened without waiting (a pipe
/// put there never blocks the watcher), following a link as the relay does.
fn stored_control(path: &Path) -> Option<Map<String, Value>> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    if !file.metadata().ok()?.is_file() { return None; }
    let mut bytes = Vec::new();
    file.take(CONTROL_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > CONTROL_LIMIT { return None; }
    match serde_json::from_slice::<Value>(&bytes).ok()? { Value::Object(map) => Some(map), _ => None }
}

/// The relay reads no more of `control.json` than this, and refuses a larger one (src/computer/record.rs).
const CONTROL_LIMIT: u64 = 64 * 1024;

/// The defaults under what was found, read as stopped.
fn stopped_control(found: Map<String, Value>) -> Map<String, Value> {
    let mut control = default_control();
    control.extend(found);
    control.insert("stopped".into(), json!(true));
    control
}

/// Changes the switch: `stopped` and `overlay` as given, the rest of the file kept (a newer relay's fields too). Every Stop raises `stopGeneration`, so a request that waited through Stop and Resume is still refused;
/// the first one records when. Resume clears `stoppedAt` and leaves the generation. Written whole, private, by rename.
/// Holds `control.lock` exclusively, as the CLI does around its own read-modify-write of `control.json`, so neither
/// writes from a stale copy: a Stop is never cleared and `stopGeneration` never goes back. Released on drop.
struct ControlLock(File);

impl ControlLock {
    fn take(home: &Path) -> Result<ControlLock, String> {
        let path = home.join("control.lock");
        let file = OpenOptions::new().read(true).write(true).create(true).mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        loop {
            // SAFETY: a valid descriptor owned by `file`.
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 { return Ok(ControlLock(file)); }
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted { return Err(format!("{}: {error}", path.display())); }
        }
    }
}

impl Drop for ControlLock {
    fn drop(&mut self) {
        // SAFETY: as above; closing the file would release it too.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

pub fn write_control(home: &Path, stopped: Option<bool>, overlay: Option<bool>, now: SystemTime) -> Result<Map<String, Value>, String> {
    write_control_seen(home, stopped, overlay, now, None)
}

/// `write_control` for a Resume the person gave while looking at Stop number `seen` (`stopGeneration`): refused when
/// a newer Stop came meanwhile (the hotkey, `stop-all`), so a Resume never clears a Stop nobody saw, and refused
/// without `seen`. A switch the relay would not believe is left as it is, except by Stop.
pub fn write_control_seen(home: &Path, stopped: Option<bool>, overlay: Option<bool>, now: SystemTime, seen: Option<u64>)
    -> Result<Map<String, Value>, String> {
    fs::create_dir_all(home).map_err(|e| format!("{}: {e}", home.display()))?;
    let _lock = ControlLock::take(home)?;
    // A file that cannot be read is replaced by Stop, which must work whatever state the switch was left in. Anything
    // else leaves it alone: writing the defaults back would resume computer use without anyone asking.
    let (mut control, unreadable) = read_control(home);
    if let Some(error) = unreadable && stopped != Some(true) {
        return Err(error);
    }
    let generation = control.get("stopGeneration").and_then(Value::as_u64).unwrap_or(0);
    if stopped == Some(false) {
        match seen {
            None => return Err(crate::tr("恢复要说明是在看哪一次停止时按的；没有恢复", "A Resume must name the Stop it was given for; nothing was resumed").into()),
            Some(seen) if seen != generation => {
                return Err(shifu::trf!("恢复前又停了一次（第 {} 次），请看一眼再恢复", "Stopped again before this Resume (stop {}); look again, then resume", generation));
            }
            Some(_) => {}
        }
    }
    control.insert("v".into(), json!(1));
    if let Some(stopped) = stopped {
        let was = control.get("stopped").and_then(Value::as_bool).unwrap_or(false);
        control.insert("stopped".into(), json!(stopped));
        if stopped {
            let generation = control.get("stopGeneration").and_then(Value::as_u64).unwrap_or(0);
            control.insert("stopGeneration".into(), json!(generation + 1));
            if !was || control.get("stoppedAt").is_none_or(Value::is_null) {
                control.insert("stoppedAt".into(), json!(rfc3339(now)));
            }
        } else {
            control.insert("stoppedAt".into(), Value::Null);
        }
    }
    if let Some(overlay) = overlay {
        control.insert("overlay".into(), json!(overlay));
    } else if !control.get("overlay").is_some_and(Value::is_boolean) {
        // The agent cursor is off unless the person turned it on.
        control.insert("overlay".into(), json!(false));
    }
    let text = serde_json::to_string_pretty(&Value::Object(control.clone())).map_err(|e| e.to_string())? + "\n";
    shifu::app_session::write_atomic_private(&home.join("control.json"), &text)?;
    Ok(control)
}

/// Stop takes back for good every grant approved before it (PR D's `grants/*.json`, `generation` below `before`, the
/// Stop's own `stopGeneration`): `revokedAt` is set on each that has none. Under `control.lock`, the lock approval
/// takes, so a Resume and a fresh approval that came after this Stop are never swept by it.
/// Returns how many it revoked; a file it cannot read or write is reported and the others are still done.
pub fn revoke_grants(home: &Path, before: u64, now: SystemTime) -> (usize, Vec<String>) {
    let dir = home.join("grants");
    // The folder itself, never one a link points to: Stop rewrites only grants.
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return (0, vec![format!("{} is not a folder", dir.display())]),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (0, Vec::new()),
        Err(e) => return (0, vec![format!("{}: {e}", dir.display())]),
    }
    let _lock = match ControlLock::take(home) {
        Ok(lock) => lock,
        Err(e) => return (0, vec![e]),
    };
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) => return (0, vec![format!("{}: {e}", dir.display())]),
    };
    let (mut revoked, mut errors) = (0, Vec::new());
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") || entry.file_name().to_string_lossy().starts_with('.') { continue; }
        let result = (|| {
            let mut text = String::new();
            open_regular(&path).and_then(|mut f| f.read_to_string(&mut text)).map_err(|e| e.to_string())?;
            let Value::Object(mut grant) = serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())? else {
                return Err("not a JSON object".to_string());
            };
            if grant.get("revokedAt").is_some_and(|v| !v.is_null()) { return Ok(false); }
            // Approved after this Stop (a Resume came between): not this Stop's to take back.
            if grant.get("generation").and_then(Value::as_u64).is_some_and(|g| g >= before) { return Ok(false); }
            grant.insert("revokedAt".into(), json!(rfc3339(now)));
            let text = serde_json::to_string_pretty(&Value::Object(grant)).map_err(|e| e.to_string())? + "\n";
            shifu::app_session::write_atomic_private(&path, &text).map(|_| true)
        })();
        match result {
            Ok(true) => revoked += 1,
            Ok(false) => {}
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    (revoked, errors)
}

/// A screenshot's file name as the action record gives it: one plain name, no folder, nothing hidden.
pub fn safe_shot_name(name: &str) -> bool {
    let ext_ok = name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg")
    });
    ext_ok && name.len() <= 200 && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The bytes of `actions/shots/<name>`, when `name` is a plain screenshot name and the file is a regular file there
/// (no link followed, neither the file nor its folder).
pub fn read_shot(home: &Path, name: &str) -> Result<Vec<u8>, String> {
    if !safe_shot_name(name) { return Err(format!("not a screenshot name: {name:?}")); }
    let dir = home.join("actions").join("shots");
    // Neither folder may be a link: the screenshot is the record's, not a file elsewhere.
    for folder in [home.join("actions"), dir.clone()] {
        let meta = fs::symlink_metadata(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        if !meta.is_dir() { return Err(format!("{} is not a folder", folder.display())); }
    }
    let file = open_regular(&dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len > MAX_SHOT { return Err(format!("{name}: too large ({len} bytes)")); }
    read_limited(file, len, MAX_SHOT).map_err(|e| format!("{name}: {e}"))
}

/// Reads at most `limit` bytes, one more to tell a file that grew after it was measured (`expected`) from one that
/// did not: never more than `limit + 1` in memory, and an error when there is more.
fn read_limited(reader: impl Read, expected: u64, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(expected.min(limit) as usize);
    reader.take(limit + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit { return Err(format!("too large (more than {limit} bytes)")); }
    Ok(bytes)
}

/// Opens a regular file without following a link at its last component.
fn open_regular(path: &Path) -> std::io::Result<File> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    Ok(file)
}

/// `2026-12-07T10:04:05Z`.
pub fn rfc3339(at: SystemTime) -> String {
    let secs = at.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn snapshot(home: &Path, hotkey: Hotkey) -> Snapshot {
    let (actions, skipped) = read_actions(home, MAX_ACTIONS);
    let (control, control_error) = read_control(home);
    let mut requests = grants::list_requests(home, SystemTime::now());
    label_homes(&mut requests, &shifu::agent::shifu_home());
    Snapshot { actions, skipped, control: Value::Object(control), control_error, hotkey, revoke_error: None, record_error: None, requests }
}

/// Marks each request whose conversation Shifu launched in a home other than this app's (`app_home`) with that
/// home (`otherHome`, `~`-shortened), so a card never passes off a workbench conversation as this window's namesake.
/// The card's title comes from the request (the launch record), never from this window's conversations.
fn label_homes(requests: &mut [Value], app_home: &Path) {
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mine = canonical(app_home);
    let user = std::env::var_os("HOME").map(PathBuf::from);
    for request in requests {
        let other = request["home"].as_str().map(PathBuf::from).filter(|home| canonical(home) != mine).map(|home| {
            match user.as_deref().and_then(|u| home.strip_prefix(u).ok()) {
                Some(rest) => format!("~/{}", rest.display()),
                None => home.display().to_string(),
            }
        });
        request["otherHome"] = serde_json::json!(other);
    }
}

/// What changing files look like from outside: name, length and modification time of each file the page reads.
fn signature(home: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let mut files = day_files(home);
    files.push(home.join("control.json"));
    // A request arriving, answered, replaced or expiring (no file changes then: the count of waiting ones does).
    files.push(home.join(grants::REQUESTS));
    if let Ok(entries) = fs::read_dir(home.join(grants::REQUESTS)) {
        let mut requests: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        requests.sort();
        files.extend(requests);
    }
    let mut seen: Vec<_> = files.into_iter().filter_map(|p| {
        let meta = fs::symlink_metadata(&p).ok()?;
        Some((p, meta.len(), meta.modified().ok()))
    }).collect();
    let waiting = grants::list_requests(home, SystemTime::now()).len();
    seen.push((home.join(grants::REQUESTS), waiting as u64, None));
    seen
}

fn hotkey_of(app: &AppHandle) -> Hotkey {
    app.state::<HotkeyState>().0.lock().map(|h| h.clone()).unwrap_or_default()
}

/// The app menu's way into the panel (Shifu → Computer Use…), whatever happened lately.
pub const MENU_ID: &str = "computer-watch";

/// Its text: it says Stopped while Stop is on, else how many requests wait for the person.
pub fn menu_label(chinese: bool, stopped: bool, waiting: usize) -> String {
    match (chinese, stopped, waiting) {
        (true, false, 0) => "电脑操作…".into(),
        (true, true, _) => "电脑操作（已停止）…".into(),
        (true, false, n) => format!("电脑操作（{n} 个待批准）…"),
        (false, false, 0) => "Computer Use…".into(),
        (false, true, _) => "Computer Use (Stopped)…".into(),
        (false, false, n) => format!("Computer Use ({n} waiting)…"),
    }
}

/// Brings the app menu's item up to date with the switch and the waiting requests.
fn mark_menu(app: &AppHandle, stopped: bool, waiting: usize) {
    let Some(menu) = app.menu() else { return };
    let Ok(items) = menu.items() else { return };
    for item in items {
        let Some(sub) = item.as_submenu() else { continue };
        if let Some(found) = sub.get(MENU_ID).and_then(|i| i.as_menuitem().cloned()) {
            if let Err(e) = found.set_text(menu_label(crate::ui_chinese(), stopped, waiting)) {
                eprintln!("shifu-app: computer menu item: {e}");
            }
            return;
        }
    }
}

fn push(app: &AppHandle) {
    let snapshot = snapshot(&home(), hotkey_of(app));
    mark_menu(app, snapshot.control.get("stopped").and_then(Value::as_bool).unwrap_or(false), snapshot.requests.len());
    if let Err(e) = app.emit("computer", snapshot) {
        eprintln!("shifu-app: emit computer failed: {e}");
    }
}

/// Pushes `computer` whenever the record or the switch changes on disk.
pub fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut seen = signature(&home());
        let first = snapshot(&home(), Hotkey::default());
        mark_menu(&app, first.control.get("stopped").and_then(Value::as_bool).unwrap_or(false), first.requests.len());
        loop {
            crate::hidden::WINDOW.pause(POLL, POLL_HIDDEN);
            let now = signature(&home());
            if now != seen {
                seen = now;
                push(&app);
            }
        }
    });
}

/// Stops every agent's computer use: the switch first (the relay refuses from its next request on), then the grants.
/// `Err` when the switch could not be written. `Ok(Some(note))` when Stop is on but a grant could not be taken back,
/// so the panel never claims they all were.
fn stop_all(home: &Path) -> Result<Option<String>, String> {
    let now = SystemTime::now();
    let control = write_control(home, Some(true), None, now)?;
    let generation = control.get("stopGeneration").and_then(Value::as_u64).unwrap_or(u64::MAX);
    let (_, errors) = revoke_grants(home, generation, now);
    if errors.is_empty() { return Ok(None); }
    for e in &errors { eprintln!("shifu-app: revoke grant: {e}"); }
    Ok(Some(shifu::trf!("已停止，但有 {} 份批准没能收回，恢复前请检查：{}", "Stopped, but {} permissions could not be withdrawn; check them before resuming: {}",
        errors.len(), errors.join("; "))))
}

/// Who a notification about the hotkey's Stop is from: a click on it opens the panel (`notify-jump`).
pub const STOP_NOTICE: &str = "@computer";

/// What the hotkey's Stop tells the page (`event` with `payload`) and, when it failed, the person through a system
/// notification: the hotkey is pressed with Shifu in the background, where nothing on the page would be seen.
#[derive(Debug, PartialEq)]
struct HotkeyReport {
    event: &'static str,
    payload: String,
    notice: Option<(&'static str, String)>,
}

fn hotkey_stop(home: &Path) -> HotkeyReport {
    match stop_all(home) {
        Ok(note) => HotkeyReport { event: "computer-stopped", payload: note.unwrap_or_default(), notice: None },
        Err(e) => {
            let message = shifu::trf!("按了 ⌃⌥⌘. 但没能停止电脑操作：{}", "⌃⌥⌘. was pressed but computer use was not stopped: {}", e);
            HotkeyReport { event: "computer-stop-failed", payload: message.clone(),
                notice: Some((crate::tr("没能停止电脑操作", "Computer use was not stopped"), message)) }
        }
    }
}

/// Control-Option-Command-period, from anywhere: the same as the panel's Stop. Registering it can fail (another app
/// holds the combination); the app runs on and the panel says the hotkey is unavailable.
pub fn register_hotkey(app: &tauri::App) {
    use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
    let result = app.handle().plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .map_err(|e| e.to_string())
        .and_then(|_| {
            let shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER), Code::Period);
            app.global_shortcut().on_shortcut(shortcut, |app, _, event| {
                if event.state() != ShortcutState::Pressed { return; }
                let report = hotkey_stop(&home());
                if !report.payload.is_empty() { eprintln!("shifu-app: stop computer use: {}", report.payload); }
                if let Err(e) = app.emit(report.event, &report.payload) { eprintln!("shifu-app: emit {}: {e}", report.event); }
                // A notification never takes focus; only a click on it brings Shifu forward, to the panel.
                if let Some((title, body)) = report.notice
                    && let Err(e) = crate::notify::send(app.clone(), STOP_NOTICE.into(), title.into(), body) {
                    eprintln!("shifu-app: stop notification: {e}");
                }
                push(app);
            }).map_err(|e| e.to_string())
        });
    let state = match result {
        Ok(()) => Hotkey { registered: true, error: None },
        Err(e) => {
            eprintln!("shifu-app: hotkey Control-Option-Command-period unavailable: {e}");
            Hotkey { registered: false, error: Some(e) }
        }
    };
    if let Ok(mut hotkey) = app.state::<HotkeyState>().0.lock() { *hotkey = state; }
}

#[tauri::command]
pub async fn computer_watch_get(app: AppHandle) -> Snapshot {
    let hotkey = hotkey_of(&app);
    tauri::async_runtime::spawn_blocking(move || snapshot(&home(), hotkey)).await.unwrap_or_else(|e| Snapshot {
        // Not read: counts as stopped, as an unreadable switch does.
        actions: Vec::new(), skipped: 0, control: Value::Object(stopped_control(Map::new())), control_error: Some(e.to_string()),
        hotkey: Hotkey::default(), revoke_error: None, record_error: None, requests: Vec::new(),
    })
}

/// Stop (`stopped: true`), Resume (`false`), the agent cursor (`overlay`). Resume is the person's: it comes only from
/// this button (or `shifu computer resume`, which asks macOS to confirm the owner); grants stay revoked.
#[tauri::command]
pub async fn computer_control_set(app: AppHandle, stopped: Option<bool>, overlay: Option<bool>, generation: Option<u64>)
    -> Result<Snapshot, String> {
    let hotkey = hotkey_of(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let home = home();
        let mut revoke_error = None;
        if stopped == Some(true) {
            revoke_error = stop_all(&home)?;
            if overlay.is_some() { write_control(&home, None, overlay, SystemTime::now())?; }
        } else {
            write_control_seen(&home, stopped, overlay, SystemTime::now(), generation)?;
        }
        let mut snapshot = snapshot(&home, hotkey);
        snapshot.revoke_error = revoke_error;
        mark_menu(&app, snapshot.control.get("stopped").and_then(Value::as_bool).unwrap_or(false), snapshot.requests.len());
        Ok(snapshot)
    }).await.map_err(|e| e.to_string())?
}

/// The person's answer to an agent's request for apps (PR D), from the panel's card: approve writes the grant (bound
/// to the request's token hash and the current stop generation; refused while stopped), deny drops the request. This
/// is the only way a grant is given: there is no command for it, and agents cannot reach Shifu's windows.
/// Once the answer has happened, it is a line of the day's record too (`record::answered`). `Ok(Some)`: it has, but
/// that line could not be written. An approval that is refused, and a denial with nothing left to turn down, have none.
pub fn answer(home: &Path, id: &str, approve: bool, now: SystemTime) -> Result<Option<String>, String> {
    let answered = if approve { Some(grants::approve(home, id, now)?) } else { grants::deny(home, id, now)? };
    let Some(request) = answered else { return Ok(None) };
    Ok(record::answered(home, &request, approve, app_name, now).err().map(|e| shifu::trf!(
        "你的答复已经生效，但没能写进记录：{}", "Your answer counts, but it could not be written to the record: {}", e)))
}

/// What macOS calls the app with this bundle ID, as Finder shows it; `None` when it is not installed.
#[cfg(target_os = "macos")]
fn app_name(bundle_id: &str) -> Option<String> {
    use objc2_foundation::{NSFileManager, NSString};
    objc2::rc::autoreleasepool(|_| {
        let app = objc2_app_kit::NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))?;
        let name = NSFileManager::defaultManager().displayNameAtPath(&*app.path()?).to_string();
        // With "Show all filename extensions" on, Finder's name for it ends in the extension.
        Some(name.strip_suffix(".app").unwrap_or(&name).to_string()).filter(|n| !n.is_empty())
    })
}

#[cfg(not(target_os = "macos"))]
fn app_name(_bundle_id: &str) -> Option<String> { None }

#[tauri::command]
pub async fn computer_grant_answer(app: AppHandle, id: String, approve: bool) -> Result<Snapshot, String> {
    let hotkey = hotkey_of(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let home = home();
        let record_error = answer(&home, &id, approve, SystemTime::now())?;
        let mut snapshot = snapshot(&home, hotkey);
        snapshot.record_error = record_error;
        mark_menu(&app, snapshot.control.get("stopped").and_then(Value::as_bool).unwrap_or(false), snapshot.requests.len());
        Ok(snapshot)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn computer_shot(name: String) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || read_shot(&home(), &name).map(tauri::ipc::Response::new))
        .await.map_err(|e| e.to_string())?
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::io::Write;

    struct Home(PathBuf);
    impl Home {
        fn new(tag: &str) -> Home {
            let path = crate::test_dir::root().join(format!("shifu-watch-{tag}-{}-{:?}", std::process::id(), SystemTime::now()
                .duration_since(UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir_all(path.join("actions/shots")).unwrap();
            Home(path)
        }
        fn write(&self, rel: &str, text: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }
    impl Drop for Home {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn line(id: &str) -> String { format!("{{\"v\":1,\"id\":\"{id}\",\"at\":\"2026-12-07T10:00:00Z\",\"kind\":\"click\"}}\n") }
    fn ids(values: &[Value]) -> Vec<&str> { values.iter().map(|v| v["id"].as_str().unwrap()).collect() }
    const AT: Duration = Duration::from_secs(1_796_637_845); // 2026-12-07T10:04:05Z

    #[test]
    fn reads_the_two_newest_days_oldest_first_and_skips_bad_lines() {
        let home = Home::new("days");
        home.write("actions/2026-12-05.jsonl", &line("old"));
        home.write("actions/2026-12-06.jsonl", &format!("{}not json\n[1,2]\n\n{}", line("a"), line("b")));
        home.write("actions/2026-12-07.jsonl", &line("c"));
        home.write("actions/notes.jsonl", &line("stray"));
        let (actions, skipped) = read_actions(&home.0, 100);
        assert_eq!(ids(&actions), ["a", "b", "c"]);
        assert_eq!(skipped, 2);
    }

    #[test]
    fn a_half_written_last_line_is_left_for_the_next_read() {
        let home = Home::new("partial");
        home.write("actions/2026-12-07.jsonl", &format!("{}{{\"v\":1,\"id\":\"half", line("a")));
        assert_eq!(read_actions(&home.0, 100), (vec![serde_json::from_str(&line("a")).unwrap()], 0));
    }

    #[test]
    fn keeps_only_the_newest_actions_and_reads_a_bounded_tail() {
        let home = Home::new("bounded");
        let many: String = (0..50).map(|i| line(&format!("n{i:02}"))).collect();
        home.write("actions/2026-12-07.jsonl", &many);
        let (actions, _) = read_actions(&home.0, 3);
        assert_eq!(ids(&actions), ["n47", "n48", "n49"]);
        // A tail that starts inside a line drops that line's end, not the next line.
        let path = home.0.join("actions/2026-12-07.jsonl");
        let each = line("n00").len() as u64;
        let (lines, skipped) = tail(&path, each * 2 + 5);
        assert_eq!((ids(&lines), skipped), (vec!["n48", "n49"], 0));
        // One that starts exactly at a line keeps that line.
        let (lines, _) = tail(&path, each * 2);
        assert_eq!(ids(&lines), ["n48", "n49"]);
        let (lines, _) = tail(&path, each * 2 - 1);
        assert_eq!(ids(&lines), ["n49"]);
    }

    #[test]
    fn many_steps_do_not_push_the_persons_answers_out() {
        let home = Home::new("answers-kept");
        let answer = |id: &str, kind: &str| line(id).replace("click", kind);
        let steps = |name: &str| (0..5).map(|i| line(&format!("{name}{i}"))).collect::<String>();
        home.write("actions/2026-12-07.jsonl", &format!("{}{}{}{}", answer("yes", "approved"), steps("a"), answer("no", "denied"), steps("b")));
        assert_eq!(ids(&read_actions(&home.0, 3).0), ["yes", "no", "b2", "b3", "b4"]);
        assert_eq!(read_actions(&home.0, 100).0.len(), 12);
    }

    #[test]
    fn a_missing_home_has_no_actions_and_a_default_switch() {
        let missing = crate::test_dir::root().join("shifu-watch-no-such-home");
        assert_eq!(read_actions(&missing, 10), (Vec::new(), 0));
        let (control, error) = read_control(&missing);
        assert_eq!(Value::Object(control), json!({"v":1,"stopped":false,"stoppedAt":null,"stopGeneration":0,"overlay":false}));
        assert_eq!(error, None);
    }

    #[test]
    fn stop_and_resume_rewrite_the_switch_keeping_other_fields() {
        let home = Home::new("control");
        home.write("control.json", r#"{"v":1,"stopped":false,"stoppedAt":null,"stopGeneration":4,"overlay":true,"policy":"read-only","future":7}"#);
        let now = UNIX_EPOCH + AT;
        write_control(&home.0, Some(true), None, now).unwrap();
        let (control, error) = read_control(&home.0);
        assert_eq!(error, None);
        assert_eq!(Value::Object(control), json!({"v":1,"stopped":true,"stoppedAt":"2026-12-07T10:04:05Z","stopGeneration":5,
            "overlay":true,"policy":"read-only","future":7}));
        // Stopping again raises the generation and keeps the first time.
        write_control(&home.0, Some(true), Some(false), now + Duration::from_secs(60)).unwrap();
        let control = read_control(&home.0).0;
        assert_eq!((&control["stoppedAt"], &control["stopGeneration"], &control["overlay"]), (&json!("2026-12-07T10:04:05Z"), &json!(6), &json!(false)));
        // Resume: not stopped, the generation stays, the fields the app does not own stay.
        write_control_seen(&home.0, Some(false), None, now, Some(6)).unwrap();
        let control = read_control(&home.0).0;
        assert_eq!((&control["stopped"], &control["stoppedAt"], &control["stopGeneration"], &control["policy"], &control["future"]),
            (&json!(false), &Value::Null, &json!(6), &json!("read-only"), &json!(7)));
        // The overlay switch alone changes nothing else.
        write_control(&home.0, None, Some(true), now).unwrap();
        let control = read_control(&home.0).0;
        assert_eq!((&control["stopped"], &control["stopGeneration"], &control["overlay"]), (&json!(false), &json!(6), &json!(true)));
        // Private, and no temporary file left behind.
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(home.0.join("control.json")).unwrap().permissions().mode() & 0o777, 0o600);
        let names: Vec<_> = fs::read_dir(&home.0).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
    }

    #[test]
    fn writers_in_turn_never_lose_a_stop_or_roll_back_the_generation() {
        let home = Home::new("lock");
        let threads: Vec<_> = (0..4).map(|i| {
            let home = home.0.clone();
            std::thread::spawn(move || for n in 0..40 {
                // Two stop, two switch the overlay: every Stop must be counted, whoever wrote in between.
                if i % 2 == 0 { write_control(&home, Some(true), None, SystemTime::now()).unwrap(); }
                else { write_control(&home, None, Some(n % 2 == 0), SystemTime::now()).unwrap(); }
            })
        }).collect();
        for thread in threads { thread.join().unwrap(); }
        let control = read_control(&home.0).0;
        assert_eq!((&control["stopped"], &control["stopGeneration"]), (&json!(true), &json!(80)));
        // The lock is a file of its own, private.
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(home.0.join("control.lock")).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_resume_never_clears_a_stop_it_did_not_see() {
        let home = Home::new("seen");
        let now = SystemTime::now();
        write_control(&home.0, Some(true), None, now).unwrap();
        // The hotkey stops again while the person's Resume (made looking at stop 1) waits for the lock.
        write_control(&home.0, Some(true), None, now).unwrap();
        assert!(write_control_seen(&home.0, Some(false), None, now, Some(1)).is_err());
        assert_eq!(read_control(&home.0).0["stopped"], json!(true));
        write_control_seen(&home.0, Some(false), None, now, Some(2)).unwrap();
        assert_eq!(read_control(&home.0).0["stopped"], json!(false));
    }

    #[test]
    fn an_oversized_switch_counts_as_stopped_is_read_no_further_and_stop_writes_one_the_relay_accepts() {
        let home = Home::new("oversized");
        // Valid JSON, but past the relay's 64 KB limit: the relay refuses it, so it counts as stopped.
        let big = format!(r#"{{"stopped":false,"stopGeneration":3,"padding":"{}"}}"#, "x".repeat(70 * 1024));
        home.write("control.json", &big);
        let (control, error) = read_control(&home.0);
        assert!(error.is_some_and(|e| e.contains("larger")), "an oversized switch was believed");
        assert_eq!(control["stopped"], json!(true));
        // Not read past the limit: none of its fields came along.
        assert!(control.get("padding").is_none());
        assert!(stored_control(&home.0.join("control.json")).is_none());
        // Overlay and Resume leave it alone; Stop rewrites it small, and the relay reads that one as stopped.
        assert!(write_control(&home.0, None, Some(false), SystemTime::now()).is_err());
        assert_eq!(fs::read_to_string(home.0.join("control.json")).unwrap(), big);
        stop_all(&home.0).unwrap();
        let relay = shifu::computer::record::read_control(&home.0).expect("the relay reads the rewritten switch");
        assert!(relay.stopped);
        assert_eq!(read_control(&home.0).1, None);
        // A pipe where the switch goes never blocks the reader.
        let piped = Home::new("piped");
        let fifo = std::ffi::CString::new(piped.0.join("control.json").to_str().unwrap()).unwrap();
        // SAFETY: a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(stored_control(&piped.0.join("control.json")).is_none());
        let (control, error) = read_control(&piped.0);
        assert!(error.is_some() && control["stopped"] == json!(true));
    }

    #[test]
    fn a_resume_must_name_the_stop_it_was_given_for() {
        let home = Home::new("unnamed");
        write_control(&home.0, Some(true), None, SystemTime::now()).unwrap();
        // Missing: refused, still stopped.
        let error = write_control_seen(&home.0, Some(false), None, SystemTime::now(), None).unwrap_err();
        assert!(error.contains("Resume") || error.contains("恢复"), "{error}");
        assert_eq!(read_control(&home.0).0["stopped"], json!(true));
        // Stale (an older Stop's number): refused, still stopped.
        write_control(&home.0, Some(true), None, SystemTime::now()).unwrap();
        assert!(write_control_seen(&home.0, Some(false), None, SystemTime::now(), Some(1)).is_err());
        assert_eq!(read_control(&home.0).0["stopped"], json!(true));
        // The overlay switch needs none.
        write_control(&home.0, None, Some(false), SystemTime::now()).unwrap();
        assert_eq!((&read_control(&home.0).0["stopped"], &read_control(&home.0).0["overlay"]), (&json!(true), &json!(false)));
    }

    #[test]
    fn a_held_lock_makes_the_app_wait_for_the_other_writer() {
        let home = Home::new("held");
        let held = ControlLock::take(&home.0).unwrap();
        let writer = { let home = home.0.clone(); std::thread::spawn(move || write_control(&home, Some(true), None, SystemTime::now())) };
        std::thread::sleep(Duration::from_millis(150));
        assert!(!writer.is_finished(), "wrote while another writer held control.lock");
        drop(held);
        writer.join().unwrap().unwrap();
        assert_eq!(read_control(&home.0).0["stopGeneration"], json!(1));
    }

    #[test]
    fn a_broken_switch_is_reported_and_stop_still_works() {
        let home = Home::new("broken");
        home.write("control.json", "{\"v\":1,\"stop");
        assert!(read_control(&home.0).1.is_some());
        assert_eq!(stop_all(&home.0).unwrap(), None);
        let (control, error) = read_control(&home.0);
        assert_eq!((control["stopped"].clone(), error), (json!(true), None));
    }

    #[test]
    fn a_switch_the_relay_would_not_believe_counts_as_stopped_and_is_never_overwritten_with_defaults() {
        // As src/computer/record.rs reads it: `stopped` must be true or false, `stopGeneration` absent, null or whole.
        for text in ["{}", r#"{"v":1,"overlay":true}"#, r#"{"stopped":"no"}"#, r#"{"stopped":null}"#,
            r#"{"stopped":false,"stopGeneration":-1}"#, r#"{"stopped":false,"stopGeneration":"3"}"#, "[]", "7"] {
            let home = Home::new("invalid");
            home.write("control.json", text);
            let (control, error) = read_control(&home.0);
            assert!(error.is_some(), "{text} was believed");
            assert_eq!(control["stopped"], json!(true), "{text} did not count as stopped");
            // The overlay switch and Resume leave the file exactly as it was.
            assert!(write_control(&home.0, None, Some(false), SystemTime::now()).is_err(), "{text}");
            let generation = control.get("stopGeneration").and_then(Value::as_u64);
            assert!(write_control_seen(&home.0, Some(false), None, SystemTime::now(), generation.or(Some(0))).is_err(), "{text}");
            assert_eq!(fs::read_to_string(home.0.join("control.json")).unwrap(), text);
        }
        // Valid ones are believed: a missing generation is 0.
        let home = Home::new("valid");
        home.write("control.json", r#"{"stopped":false}"#);
        assert_eq!(read_control(&home.0).1, None);
        // Stop rewrites an invalid one into a valid one, keeping the fields it had.
        home.write("control.json", r#"{"policy":"read-only","stopGeneration":"x","overlay":"maybe"}"#);
        stop_all(&home.0).unwrap();
        let (control, error) = read_control(&home.0);
        assert_eq!(error, None);
        assert_eq!((&control["stopped"], &control["stopGeneration"], &control["policy"], &control["overlay"]),
            (&json!(true), &json!(1), &json!("read-only"), &json!(false)));
        assert!(control["stoppedAt"].is_string());
    }

    #[test]
    fn only_stop_replaces_a_switch_it_cannot_read() {
        let home = Home::new("unreadable");
        home.write("control.json", "{\"v\":1,\"stopped\":tr");
        // The overlay switch, or a Resume, would write the defaults back (not stopped): refused, file untouched.
        assert!(write_control(&home.0, None, Some(false), SystemTime::now()).is_err());
        assert!(write_control(&home.0, Some(false), None, SystemTime::now()).is_err());
        assert_eq!(fs::read_to_string(home.0.join("control.json")).unwrap(), "{\"v\":1,\"stopped\":tr");
        write_control(&home.0, Some(true), None, SystemTime::now()).unwrap();
        assert_eq!(read_control(&home.0).0["stopped"], json!(true));
    }

    #[test]
    fn a_grant_that_cannot_be_taken_back_is_reported_and_stop_stays_on() {
        let home = Home::new("stuck-grant");
        home.write("grants/claude-1.json", r#"{"v":1,"conversation":"claude-1","revokedAt":null}"#);
        home.write("grants/broken.json", "{");
        let error = stop_all(&home.0).unwrap().expect("a note about broken.json");
        assert!(error.contains("broken.json"), "{error}");
        assert_eq!(read_control(&home.0).0["stopped"], json!(true));
        // The others were still taken back.
        let grant: Value = serde_json::from_str(&fs::read_to_string(home.0.join("grants/claude-1.json")).unwrap()).unwrap();
        assert!(grant["revokedAt"].is_string());
        // A grants folder that cannot be listed is not an empty one.
        let unlisted = Home::new("unlisted");
        fs::write(unlisted.0.join("grants"), "not a folder").unwrap();
        assert_eq!(revoke_grants(&unlisted.0, 1, SystemTime::now()).1.len(), 1);
        // A grants folder that is a link elsewhere is not followed: nothing there is rewritten.
        let linked = Home::new("linked-grants");
        let elsewhere = Home::new("elsewhere");
        elsewhere.write("notes.json", r#"{"keep":true}"#);
        std::os::unix::fs::symlink(&elsewhere.0, linked.0.join("grants")).unwrap();
        assert_eq!(revoke_grants(&linked.0, 1, SystemTime::now()).1.len(), 1);
        assert_eq!(fs::read_to_string(elsewhere.0.join("notes.json")).unwrap(), r#"{"keep":true}"#);
    }

    #[test]
    fn the_hotkey_tells_a_failed_stop_apart_from_one_that_missed_a_permission() {
        // Stop on, one permission stuck: the page hears `computer-stopped` with the note; no notification.
        let partly = Home::new("hotkey-partly");
        partly.write("grants/broken.json", "{");
        let report = hotkey_stop(&partly.0);
        assert_eq!(report.event, "computer-stopped");
        assert!(report.payload.contains("broken.json"), "{}", report.payload);
        assert_eq!(report.notice, None);
        assert_eq!(read_control(&partly.0).0["stopped"], json!(true));
        // All stopped: nothing to say.
        let fine = Home::new("hotkey-fine");
        assert_eq!(hotkey_stop(&fine.0), HotkeyReport { event: "computer-stopped", payload: String::new(), notice: None });
        // The switch could not be written (here a folder stands where control.json goes): a distinct event, and a
        // system notification since Shifu is likely in the background.
        let failed = Home::new("hotkey-failed");
        fs::create_dir(failed.0.join("control.json")).unwrap();
        let report = hotkey_stop(&failed.0);
        assert_eq!(report.event, "computer-stop-failed");
        let (title, body) = report.notice.clone().expect("a notification");
        assert!(!title.is_empty() && body == report.payload && report.payload.contains("control.json"), "{report:?}");
        assert!(failed.0.join("control.json").is_dir());
    }

    #[test]
    fn a_click_on_the_failure_notification_opens_the_panel() {
        // main.ts opens the panel for a notify-jump from this sender.
        let page = include_str!("../../src/computerwatch.ts");
        assert!(page.contains(&format!("export const STOP_NOTICE = \"{STOP_NOTICE}\";")));
    }

    #[test]
    fn a_stop_from_the_panel_makes_the_relay_refuse_the_next_action_before_the_helper_sees_it() {
        use shifu::computer::record::Relay;
        // One isolated computer home for both sides: the relay of the merged CLI and this panel.
        let home = Home::new("end-to-end");
        let mut relay = Relay::new(home.0.clone());
        // The conversation's grant, approved from the panel's card (PR D); the CLI sends its launch secret.
        let approve_one = || { let id = ask(&home.0, "claude-1", &["com.apple.TextEdit"]); answer(&home.0, &id, true, SystemTime::now()).unwrap(); };
        approve_one();
        let tokens = || vec![launch_token("claude-1")];
        let click = |generation: u64| json!({"id":1,"method":"click","conversation":"claude-1","stopGeneration":generation,
            "grantTokens":tokens(),"params":{"app":"TextEdit","windowId":7,"x":10,"y":10}});
        let clicked = json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":7},"verification":{"state":"verified"}}});
        // Running: the click reaches the (fake) helper and is recorded.
        let mut sent = 0;
        let first = relay.handle_then(click(0), |_| { sent += 1; Ok(clicked.clone()) }, |_, _| true).unwrap();
        assert_eq!((first["ok"].clone(), sent), (json!(true), 1));

        // The person presses Stop in the panel: the command's own path.
        assert_eq!(stop_all(&home.0).unwrap(), None);

        // A click noted before the Stop (generation 0) and one noted after it (1): both refused, neither sent.
        for generation in [0, 1] {
            let refused = relay.handle_then(click(generation), |_| panic!("the helper got a click while stopped"), |_, _| true).unwrap();
            assert_eq!(refused["ok"], json!(false), "{refused}");
            assert_eq!(refused["error"]["code"], json!("computer_stopped"), "{refused}");
        }
        // The panel reads the relay's record: the click, then the two refusals, for the same conversation, after the
        // person's own approval.
        let (mut actions, skipped) = read_actions(&home.0, 100);
        assert_eq!(skipped, 0);
        assert_eq!((&actions[0]["kind"], &actions[0]["conversation"]), (&json!("approved"), &json!("claude-1")));
        actions.remove(0);
        let seen: Vec<_> = actions.iter().map(|a| (a["ok"].clone(), a["error"]["code"].clone(), a["conversation"].clone())).collect();
        assert_eq!(seen, vec![
            (json!(true), Value::Null, json!("claude-1")),
            (json!(false), json!("computer_stopped"), json!("claude-1")),
            (json!(false), json!("computer_stopped"), json!("claude-1")),
        ]);
        // Shaped as the page's model reads it (computerfeed.ts): version, id, ISO time, kind, summary.
        for action in &actions {
            assert_eq!(action["v"], json!(1));
            assert!(action["id"].is_string() && action["kind"] == "click" && action["summary"].is_string(), "{action}");
            assert!(action["at"].as_str().is_some_and(|at| at.ends_with('Z') && at.len() == 24), "{action}");
        }
        // After the person's Resume (naming the Stop they saw), a click noted before the Stop never runs, and the grant
        // from before the Stop is void; once the person approves a new request, a click at the current generation runs.
        write_control_seen(&home.0, Some(false), None, SystemTime::now(), Some(1)).unwrap();
        let refused = relay.handle_then(click(0), |_| panic!("an old request ran after Resume"), |_, _| true).unwrap();
        assert_eq!(refused["error"]["code"], json!("computer_stopped"));
        let refused = relay.handle_then(click(1), |_| panic!("a grant from before the Stop was used"), |_, _| true).unwrap();
        assert_eq!(refused["error"]["code"], json!("grant_revoked"), "{refused}");
        approve_one();
        let mut sent = 0;
        relay.handle_then(click(1), |_| { sent += 1; Ok(clicked.clone()) }, |_, _| true).unwrap();
        assert_eq!(sent, 1);
    }

    #[test]
    fn stop_revokes_every_grant_for_good() {
        let home = Home::new("grants");
        home.write("grants/claude-1.json", r#"{"v":1,"conversation":"claude-1","apps":["com.apple.TextEdit"],"revokedAt":null}"#);
        home.write("grants/codex-2.json", r#"{"v":1,"conversation":"codex-2","revokedAt":"2026-12-01T00:00:00Z"}"#);
        assert_eq!(stop_all(&home.0).unwrap(), None);
        home.write("grants/bad.json", "nope");
        let read = |name: &str| serde_json::from_str::<Value>(&fs::read_to_string(home.0.join("grants").join(name)).unwrap()).unwrap();
        assert!(read("claude-1.json")["revokedAt"].is_string());
        assert_eq!(read("claude-1.json")["apps"], json!(["com.apple.TextEdit"]));
        assert_eq!(read("codex-2.json")["revokedAt"], json!("2026-12-01T00:00:00Z"));
        assert!(read_control(&home.0).0["stopped"].as_bool().unwrap());
        let (revoked, errors) = revoke_grants(&home.0, u64::MAX, SystemTime::now());
        assert_eq!((revoked, errors.len()), (0, 1));
    }

    #[test]
    fn a_stop_never_sweeps_a_grant_approved_after_it() {
        let home = Home::new("late-grant");
        // Approved at generation 0, before the Stop; and one approved after a Resume, at generation 1.
        home.write("grants/old.json", r#"{"v":1,"conversation":"old","generation":0,"revokedAt":null}"#);
        home.write("grants/fresh.json", r#"{"v":1,"conversation":"fresh","generation":1,"revokedAt":null}"#);
        // The sweep of the Stop that made generation 1 (it set stopGeneration 1) runs late.
        assert_eq!(revoke_grants(&home.0, 1, SystemTime::now()), (1, Vec::new()));
        let read = |name: &str| serde_json::from_str::<Value>(&fs::read_to_string(home.0.join("grants").join(name)).unwrap()).unwrap();
        assert!(read("old.json")["revokedAt"].is_string());
        assert!(read("fresh.json")["revokedAt"].is_null());
        // A grant with no generation is taken back.
        home.write("grants/unknown.json", r#"{"v":1,"conversation":"unknown","revokedAt":null}"#);
        assert_eq!(revoke_grants(&home.0, 1, SystemTime::now()).0, 1);
    }

    #[test]
    fn screenshots_are_served_only_by_plain_name_from_their_folder() {
        let home = Home::new("shots");
        home.write("actions/shots/a1-before.png", "png");
        home.write("secret.png", "secret");
        assert_eq!(read_shot(&home.0, "a1-before.png").unwrap(), b"png");
        for bad in ["../secret.png", "../../secret.png", "/etc/passwd", "shots/a1-before.png", ".hidden.png", "a1-before.txt",
            "..png", "a b.png", "a\0.png", "", "x.png/..", "%2e%2e%2fsecret.png"] {
            assert!(read_shot(&home.0, bad).is_err(), "{bad:?} was served");
        }
        // A link inside the folder is not followed.
        std::os::unix::fs::symlink(home.0.join("secret.png"), home.0.join("actions/shots/link.png")).unwrap();
        assert!(read_shot(&home.0, "link.png").is_err());
        // Nor is a shots folder that is itself a link, or an actions folder that is.
        let other = Home::new("shots-elsewhere");
        fs::remove_dir_all(other.0.join("actions/shots")).unwrap();
        std::os::unix::fs::symlink(home.0.join("actions/shots"), other.0.join("actions/shots")).unwrap();
        assert!(read_shot(&other.0, "a1-before.png").is_err());
        let third = Home::new("actions-elsewhere");
        fs::remove_dir_all(third.0.join("actions")).unwrap();
        std::os::unix::fs::symlink(home.0.join("actions"), third.0.join("actions")).unwrap();
        assert!(read_shot(&third.0, "a1-before.png").is_err());
    }

    #[test]
    fn a_screenshot_is_read_no_further_than_the_limit() {
        // Measured small, then grown: the read stops one byte past the limit and refuses it.
        let grown = std::io::Cursor::new(vec![7u8; 1000]);
        assert!(read_limited(grown, 10, 100).unwrap_err().contains("too large"));
        assert_eq!(read_limited(std::io::Cursor::new(vec![7u8; 100]), 100, 100).unwrap().len(), 100);
        // A file over the limit on disk is refused before it is read (sparse: no space used).
        let home = Home::new("huge-shot");
        let file = File::create(home.0.join("actions/shots/huge.png")).unwrap();
        file.set_len(MAX_SHOT + 1).unwrap();
        assert!(read_shot(&home.0, "huge.png").unwrap_err().contains("too large"));
    }

    #[test]
    fn the_watcher_notices_an_appended_action_and_a_new_switch() {
        let home = Home::new("signature");
        let before = signature(&home.0);
        home.write("actions/2026-12-07.jsonl", &line("a"));
        let one = signature(&home.0);
        assert_ne!(before, one);
        let mut file = OpenOptions::new().append(true).open(home.0.join("actions/2026-12-07.jsonl")).unwrap();
        file.write_all(line("b").as_bytes()).unwrap();
        assert_ne!(signature(&home.0), one);
        let two = signature(&home.0);
        write_control(&home.0, Some(true), None, SystemTime::now()).unwrap();
        assert_ne!(signature(&home.0), two);
    }

    #[test]
    fn the_computer_home_is_the_relays_the_system_users_whatever_the_environment_says() {
        // The relay's place: HOME and SHIFU_COMPUTER_HOME do not move it (only the relay's debug-build test
        // overrides would: SHIFU_COMPUTER_TEST_FIXED_HOME, or a temporary SHIFU_HOME, which keeps it beside itself).
        let temporary = std::env::var_os("SHIFU_HOME").map(PathBuf::from).is_some_and(|h| {
            let temp = std::env::temp_dir();
            [temp.canonicalize().unwrap_or(temp.clone()), temp, PathBuf::from("/tmp"), PathBuf::from("/private/tmp")].iter().any(|t| h.starts_with(t))
        });
        if std::env::var_os("SHIFU_COMPUTER_TEST_FIXED_HOME").is_none() && !temporary {
            let system = system_home().expect("a home folder in the user database");
            assert_eq!(home(), system.join(".shifu/computer"));
        }
        assert_eq!(home(), shifu::computer::record::fixed_dir().unwrap());
        let source = include_str!("computerwatch.rs");
        let body = &source[source.find("pub fn home()").unwrap()..source.find("/// The user's home folder").unwrap()];
        assert!(!body.contains("var_os") && !body.contains("env::var"), "{body}");
    }

    #[test]
    fn the_menu_item_says_when_computer_use_is_stopped_or_requests_wait() {
        assert_eq!(menu_label(false, false, 0), "Computer Use…");
        assert_eq!(menu_label(false, true, 0), "Computer Use (Stopped)…");
        assert_eq!(menu_label(true, true, 2), "电脑操作（已停止）…");
        assert_eq!(menu_label(false, false, 2), "Computer Use (2 waiting)…");
        assert_eq!(menu_label(true, false, 1), "电脑操作（1 个待批准）…");
    }

    /// The launch secret Shifu gave conversation `name` in these tests.
    fn launch_token(name: &str) -> String { shifu::computer::grants::sha256_hex(&format!("launch {name}")) }

    /// An agent's request, as `shifu computer request` writes it.
    /// `at`: how long ago it was asked, so cards come in a known order.
    fn ask_at(home: &Path, name: &str, apps: &[&str], ago: Duration) -> String {
        use shifu::computer::grants::{Ask, caller, register_launch, request};
        // Shifu launched it in a fixture Shifu home with no task list: in no task.
        register_launch(home, &launch_token(name), &home.join("shifu-home"), name, None, SystemTime::now()).unwrap();
        let me = caller(Some(name), None, Path::new("/nowhere/.shifu"), Some(Path::new("/nowhere/.shifu"))).unwrap();
        let ask = Ask { apps: apps.iter().map(|a| a.to_string()).collect(), foreground: false, menubar: false, duration: Duration::from_secs(7200), reason: "check the build".into() };
        request(home, &me, &launch_token(name), None, &ask, SystemTime::now() - ago).unwrap()["result"]["requestId"].as_str().unwrap().to_string()
    }
    fn ask(home: &Path, name: &str, apps: &[&str]) -> String { ask_at(home, name, apps, Duration::ZERO) }

    #[test]
    fn the_panel_lists_waiting_requests_without_hashes_and_its_answer_writes_or_drops_the_grant() {
        let home = Home::new("requests");
        let first = ask_at(&home.0, "claude-r", &["com.apple.TextEdit"], Duration::from_secs(60));
        let before = signature(&home.0);
        let second = ask(&home.0, "codex-r", &["com.apple.Notes"]);
        assert_ne!(signature(&home.0), before, "a new request wakes the panel");
        // One that expires changes no file, but still wakes it.
        let stale = Home::new("expiring");
        ask_at(&stale.0, "claude-r", &["com.apple.TextEdit"], Duration::from_secs(24 * 3600 - 1));
        let waiting = signature(&stale.0);
        std::thread::sleep(Duration::from_millis(1100));
        assert_ne!(signature(&stale.0), waiting, "an expired request wakes the panel");
        let listed = snapshot(&home.0, Hotkey::default()).requests;
        assert_eq!(ids(&listed), [first.as_str(), second.as_str()]);
        assert_eq!(listed[0]["conversation"], "claude-r");
        assert_eq!(listed[0]["apps"], serde_json::json!(["com.apple.TextEdit"]));
        assert!(!serde_json::to_string(&listed).unwrap().contains("tokenSha256"), "{listed:?}");
        // Approve writes the grant, bound to the token's hash; deny drops the other request.
        answer(&home.0, &first, true, SystemTime::now()).unwrap();
        answer(&home.0, &second, false, SystemTime::now()).unwrap();
        assert!(snapshot(&home.0, Hotkey::default()).requests.is_empty());
        // Grant files are named by the token's hash, not the conversation.
        let grant_file = |name: &str| home.0.join("grants").join(format!("{}.json", &shifu::computer::grants::sha256_hex(&launch_token(name))[..32]));
        let grant: Value = serde_json::from_str(&fs::read_to_string(grant_file("claude-r")).unwrap()).unwrap();
        assert_eq!((&grant["apps"], &grant["conversation"]), (&serde_json::json!(["com.apple.TextEdit"]), &serde_json::json!("claude-r")));
        assert_eq!(grant["tokenSha256"], shifu::computer::grants::sha256_hex(&launch_token("claude-r")));
        assert!(grant["revokedAt"].is_null());
        assert!(!grant_file("codex-r").exists());
        // An answered request is gone: answering again fails.
        assert!(answer(&home.0, &first, true, SystemTime::now()).is_err());
    }

    /// The day's record as it is on disk, whatever day it is.
    fn written(home: &Path) -> String { day_files(home).iter().map(|p| fs::read_to_string(p).unwrap()).collect() }

    #[test]
    fn both_answers_are_lines_of_the_record_without_the_token_its_hash_or_the_reason() {
        let home = Home::new("answered");
        let first = ask(&home.0, "claude-r", &["com.apple.TextEdit", "dev.example.not-installed"]);
        let second = ask(&home.0, "codex-r", &["com.apple.Notes"]);
        let now = UNIX_EPOCH + Duration::from_millis(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64);
        assert_eq!(answer(&home.0, &first, true, now).unwrap(), None);
        assert_eq!(answer(&home.0, &second, false, now).unwrap(), None);
        let (lines, skipped) = read_actions(&home.0, 10);
        assert_eq!(skipped, 0);
        let expected = |id: &str, kind: &str, who: &str, apps: Value| json!({"v":1,"id":id,"at":shifu::computer::record::iso_time(now),
            "conversation":who,"kind":kind,"answeredBy":"app","apps":apps,"foreground":false,"menubar":false,"durationSeconds":7200});
        assert_eq!(lines, [
            expected(&first, "approved", "claude-r", json!([{"bundleId":"com.apple.TextEdit","name":app_name("com.apple.TextEdit")},
                {"bundleId":"dev.example.not-installed","name":null}])),
            expected(&second, "denied", "codex-r", json!([{"bundleId":"com.apple.Notes","name":app_name("com.apple.Notes")}])),
        ]);
        for name in ["claude-r", "codex-r"] {
            let token = launch_token(name);
            assert!(!written(&home.0).contains(&token), "the record holds the launch token");
            assert!(!written(&home.0).contains(&shifu::computer::grants::sha256_hex(&token)), "the record holds the token's hash");
        }
        assert!(!written(&home.0).contains("check the build"), "the record holds the reason");
    }

    #[test]
    fn only_an_answer_that_happened_is_in_the_record() {
        let home = Home::new("not-answered");
        // Stopped, then lapsed after a day, then replaced by a newer request of the same conversation.
        let first = ask(&home.0, "claude-r", &["com.apple.TextEdit"]);
        home.write("control.json", r#"{"v":1,"stopped":true,"stopGeneration":1}"#);
        assert!(answer(&home.0, &first, true, SystemTime::now()).is_err());
        home.write("control.json", r#"{"v":1,"stopped":false,"stopGeneration":1}"#);
        let late = SystemTime::now() + Duration::from_secs(24 * 3600 + 60);
        assert!(answer(&home.0, &first, true, late).is_err());
        let second = ask(&home.0, "claude-r", &["com.apple.Notes"]);
        assert!(answer(&home.0, &first, true, SystemTime::now()).is_err());
        // A denial with nothing left to turn down is no denial: replaced, or too old for the panel to show.
        assert_eq!(answer(&home.0, &first, false, SystemTime::now()).unwrap(), None);
        assert_eq!(answer(&home.0, &second, false, late).unwrap(), None);
        assert_eq!(written(&home.0), "");
        // Answered twice, written once.
        let third = ask(&home.0, "claude-r", &["com.apple.Notes"]);
        answer(&home.0, &third, false, SystemTime::now()).unwrap();
        answer(&home.0, &third, false, SystemTime::now()).unwrap();
        assert!(answer(&home.0, &third, true, SystemTime::now()).is_err());
        assert_eq!(ids(&read_actions(&home.0, 10).0), [third.as_str()]);
    }

    #[test]
    fn an_answer_the_record_cannot_take_still_counts_and_is_told() {
        let home = Home::new("unwritable-record");
        // A file stands where the record's folder goes.
        fs::remove_dir_all(home.0.join("actions")).unwrap();
        fs::write(home.0.join("actions"), "in the way").unwrap();
        let first = ask(&home.0, "claude-r", &["com.apple.TextEdit"]);
        let second = ask(&home.0, "codex-r", &["com.apple.Notes"]);
        for (id, approve) in [(&first, true), (&second, false)] {
            let note = answer(&home.0, id, approve, SystemTime::now()).unwrap().expect("a note about the record");
            assert!(note.contains("actions"), "{note}");
        }
        assert!(snapshot(&home.0, Hotkey::default()).requests.is_empty());
        let tokens = [launch_token("claude-r")];
        assert!(shifu::computer::grants::find(&home.0, &tokens, 0, SystemTime::now()).is_ok(), "the approval was undone");
        // The page is told under the name it reads (computerfeed.ts), and only when there is something to tell.
        let mut told = snapshot(&home.0, Hotkey::default());
        assert!(serde_json::to_value(&told).unwrap().get("recordError").is_none());
        told.record_error = Some("full".into());
        assert_eq!(serde_json::to_value(&told).unwrap()["recordError"], json!("full"));
    }

    #[test]
    fn an_app_is_called_what_finder_calls_it() {
        // In the Mac's own language, so not compared with a word; never the bundle's file name or its ID.
        let name = app_name("com.apple.TextEdit").expect("TextEdit comes with macOS");
        assert!(!name.is_empty() && !name.ends_with(".app") && !name.contains('/') && name != "com.apple.TextEdit", "{name}");
        assert_eq!(app_name("dev.example.not-installed"), None);
    }

    /// The default two homes, with a conversation of the same name in each: both cards together, each with the
    /// title and home of its own launch. Only the one not of this app's home is marked as another home's.
    #[test]
    fn same_named_conversations_of_two_homes_each_show_their_own_title_and_home() {
        use shifu::computer::grants::{Ask, Card, Launch, register_launch, request_with};
        let fixed = Home::new("two-homes");
        let (workbench, app) = (fixed.0.join("user/.shifu"), fixed.0.join("user/.shifu/app"));
        fs::create_dir_all(&app).unwrap();
        let ask = Ask { apps: vec!["com.apple.TextEdit".into()], foreground: false, menubar: false, duration: Duration::from_secs(7200), reason: "edit".into() };
        for (home, title, ago) in [(&workbench, "Workbench chat", 60), (&app, "Desktop chat", 0)] {
            let token = shifu::computer::grants::new_token().unwrap();
            register_launch(&fixed.0, &token, home, "claude-same", Some(title), SystemTime::now()).unwrap();
            let launch = Launch { home: home.clone(), home_tag: None, conversation: "claude-same".into(), title: Some(title.into()) };
            request_with(&fixed.0, &launch.caller(), &Card { launch: Some(&launch), standalone: false }, &token, None, &ask,
                SystemTime::now() - Duration::from_secs(ago)).unwrap();
        }
        let mut listed = shifu::computer::grants::list_requests(&fixed.0, SystemTime::now());
        label_homes(&mut listed, &app);
        let cards: Vec<(Value, Value)> = listed.iter().map(|r| (r["title"].clone(), r["otherHome"].clone())).collect();
        assert_eq!(cards, [
            (serde_json::json!("Workbench chat"), serde_json::json!(workbench.display().to_string())),
            (serde_json::json!("Desktop chat"), Value::Null),
        ]);
    }

    #[test]
    fn nothing_is_approved_while_stopped() {
        let home = Home::new("stopped-approve");
        let id = ask(&home.0, "claude-r", &["com.apple.TextEdit"]);
        home.write("control.json", r#"{"v":1,"stopped":true,"stopGeneration":3}"#);
        assert!(answer(&home.0, &id, true, SystemTime::now()).is_err());
        assert!(!home.0.join("grants/claude-r.json").exists());
        assert_eq!(snapshot(&home.0, Hotkey::default()).requests.len(), 1, "it still waits");
    }

    #[test]
    fn dates_are_written_in_utc() {
        assert_eq!(rfc3339(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(UNIX_EPOCH + AT), "2026-12-07T10:04:05Z");
        assert_eq!(rfc3339(UNIX_EPOCH + Duration::from_secs(951_782_400)), "2000-02-29T00:00:00Z");
    }
}
