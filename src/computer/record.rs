//! What the person can check and control: the record of what agents did to the screen (`actions/`) and the switch
//! that stops them (`control.json`). Both live at one fixed place, `~/.shifu/computer/` under the home directory the
//! system reports for this user (not `$HOME`, not `SHIFU_COMPUTER_HOME`), so every relay sees the same Stop and writes
//! the one record the desktop app reads. Only test builds point elsewhere. Grants (`grants.rs`) live there too, and
//! the relay checks them here, just before each dispatch.
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CONTROL_FILE: &str = "control.json";
/// Held (flock, exclusive) around every read-modify-write of `control.json`.
pub const CONTROL_LOCK: &str = "control.lock";
/// Record files and screenshots older than this are deleted when a relay starts.
pub const RETENTION: Duration = Duration::from_secs(14 * 24 * 3600);
/// A window's last observation counts as the "before" of an action only if it is this recent.
const BEFORE_MAX_AGE: Duration = Duration::from_secs(120);
/// How many windows' last screenshots the relay keeps in memory for "before" images.
const REMEMBERED_WINDOWS: usize = 8;

/// The fixed place of `control.json`, `actions/`, `grants/` and `grant-requests/`.
pub fn fixed_dir() -> Result<PathBuf, String> {
    #[cfg(test)]
    {
        // Test builds never see the person's real switch or record.
        Ok(crate::test_common::test_dir::root().join(format!("shifu-test-computer-{}", std::process::id())))
    }
    #[cfg(not(test))]
    {
        // Debug builds only (integration tests run the real binary): never honoured by a release build.
        #[cfg(debug_assertions)]
        if let Some(dir) = std::env::var_os("SHIFU_COMPUTER_TEST_FIXED_HOME").filter(|d| !d.is_empty()) {
            return Ok(PathBuf::from(dir));
        }
        // A debug build given a temporary Shifu home is under test (AGENTS.md rule 5): it keeps its computer-use
        // folder there too, so launching or closing a test conversation never touches the person's launch records.
        #[cfg(debug_assertions)]
        if let Some(home) = std::env::var_os("SHIFU_HOME").filter(|h| !h.is_empty()).map(PathBuf::from).filter(|h| temporary(h)) {
            return Ok(home.join("computer-fixed"));
        }
        Ok(user_home()?.join(".shifu/computer"))
    }
}

/// Whether `path` is in the temporary folder, where tests keep their Shifu homes.
pub(crate) fn temporary(path: &Path) -> bool {
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let temp = std::env::temp_dir();
    [temp.clone(), canonical(&temp), PathBuf::from("/tmp"), PathBuf::from("/private/tmp")].iter().any(|t| path.starts_with(t) || canonical(path).starts_with(t))
}

/// The home directory of this user as the system's user database has it; `$HOME` can be changed by any caller.
#[cfg(not(test))]
fn user_home() -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStrExt;
    let mut buffer = vec![0 as libc::c_char; 16 * 1024];
    // SAFETY: getpwuid_r fills `entry` with pointers into `buffer`, which outlives every use below.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    let status = unsafe { libc::getpwuid_r(libc::getuid(), &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut found) };
    if status != 0 || found.is_null() || entry.pw_dir.is_null() {
        return Err(crate::lang::tr("无法从系统读取用户目录", "Cannot read the home folder from the system").into());
    }
    let bytes = unsafe { std::ffi::CStr::from_ptr(entry.pw_dir) }.to_bytes();
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(bytes));
    if !path.is_absolute() { return Err(crate::lang::tr("系统给出的用户目录不是绝对路径", "The home folder the system gives is not an absolute path").into()); }
    Ok(path)
}

/// `user_home`, for the screenshot clean-up; `None` in test builds, which never see the person's real home.
pub(super) fn system_home() -> Option<PathBuf> {
    #[cfg(test)]
    { None }
    #[cfg(not(test))]
    { user_home().ok() }
}

/// The default Shifu home (`.shifu` in the system's home directory): conversations of another home get a tag in
/// their grant files (`grants::home_tag`).
pub fn default_shifu_home() -> Option<PathBuf> {
    #[cfg(test)]
    { None }
    #[cfg(not(test))]
    { user_home().ok().map(|home| home.join(".shifu")) }
}

pub(super) fn private_dir(path: &Path) -> Result<(), String> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path).map_err(|e| crate::trf!("创建 {} 失败：{e}", "Could not create {}: {e}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())
}

/// Writes `bytes` to a private temporary file beside `path`, then renames it over `path`.
pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    write_through(&path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id())), path, bytes)
}

/// `write_atomic` by way of `temporary`, which must not be there yet: one that is stays as it is.
fn write_through(temporary: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    let failed = |e: std::io::Error| crate::trf!("写入 {} 失败：{e}", "Could not write {}: {e}", path.display());
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(temporary).map_err(failed)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all()).and_then(|()| fs::rename(temporary, path));
    if written.is_err() { let _ = fs::remove_file(temporary); }
    written.map_err(failed)
}

// ---------------------------------------------------------------------------------------------------------------
// control.json

#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub stopped: bool,
    pub stopped_at: Value,
    pub generation: u64,
}

/// The switch as it is now. A missing file means running; a file that cannot be read means stopped (`Err`), so a
/// broken switch never lets input through. `shifu computer resume` rewrites it.
const CONTROL_LIMIT: u64 = 64 * 1024;

pub fn read_control(dir: &Path) -> Result<Control, String> {
    let path = dir.join(CONTROL_FILE);
    let mut text = String::new();
    match File::open(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Control { stopped: false, stopped_at: Value::Null, generation: 0 }),
        Err(e) => return Err(e.to_string()),
        // One byte past the limit, so an oversized file is refused whole rather than parsed from its start (the
        // helper's reader refuses it the same way).
        Ok(file) => { file.take(CONTROL_LIMIT + 1).read_to_string(&mut text).map_err(|e| e.to_string())?; }
    }
    if text.len() as u64 > CONTROL_LIMIT { return Err(format!("control.json is larger than {CONTROL_LIMIT} bytes")); }
    let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let stopped = value["stopped"].as_bool().ok_or("stopped is not true or false")?;
    let generation = match &value["stopGeneration"] {
        Value::Null => 0,
        other => other.as_u64().ok_or("stopGeneration is not a whole number")?,
    };
    Ok(Control { stopped, stopped_at: value["stoppedAt"].clone(), generation })
}

/// The stop generation a request notes when it starts, before any wait. `None` when the switch cannot be read:
/// the relay refuses such requests anyway.
#[cfg(test)]
pub fn generation(dir: &Path) -> Option<u64> { read_control(dir).ok().map(|c| c.generation) }

/// control.json as stored, leniently: whatever object is there (`{}` if none), for rewriting it. A malformed
/// `stopped` still leaves a readable `stopGeneration`, which is what a Resume confirms.
fn stored_control(dir: &Path) -> Value {
    fs::read(dir.join(CONTROL_FILE)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// Takes `control.lock` (exclusive, released when the file is dropped). Every read-modify-write of control.json
/// (here and in the desktop app) holds it, so two Stops never count as one and a Resume never undoes a Stop it did not
/// see; an approval holds it too, so the generation it binds a grant to is the current one.
pub(super) fn lock_control(dir: &Path) -> Result<File, String> {
    private_dir(dir)?;
    let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(dir.join(CONTROL_LOCK))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok(lock)
}

/// `resuming` is the generation the person confirmed: a Stop since then is not lifted by that confirmation.
fn write_control(dir: &Path, stopped: bool, now: SystemTime, resuming: Option<u64>) -> Result<Value, String> {
    let _lock = lock_control(dir)?;
    let path = dir.join(CONTROL_FILE);
    // Keep what the desktop app wrote (overlay and anything newer).
    let mut control = stored_control(dir);
    let counted = control["stopGeneration"].as_u64();
    let generation = counted.unwrap_or(0);
    let was_stopped = control["stopped"] == true;
    if resuming.is_some_and(|confirmed| confirmed != generation) {
        return Err(crate::lang::tr("确认期间又有人按了停止；没有恢复，需要本人再运行一次 shifu computer resume", "Someone stopped agents again while you were confirming; nothing was resumed. Run shifu computer resume again").into());
    }
    control["v"] = json!(1);
    if stopped {
        control["stopGeneration"] = json!(super::grants::next_stop(dir, generation));
        if !was_stopped || !control["stoppedAt"].is_string() { control["stoppedAt"] = json!(iso_time(now)); }
    } else {
        // A switch whose count cannot be read counted as stopped: lifting that ends what was approved before, as a Stop does.
        control["stopGeneration"] = json!(if counted.is_none() && path.exists() { super::grants::next_stop(dir, 0) } else { generation });
        control["stoppedAt"] = Value::Null;
    }
    control["stopped"] = json!(stopped);
    // The agent cursor is off unless the person turned it on.
    if !control["overlay"].is_boolean() { control["overlay"] = json!(false); }
    let bytes = serde_json::to_vec_pretty(&control).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes)?;
    Ok(control)
}

/// Stop revokes every grant for good (`revokedAt`), after the switch: the new generation already voids them, so a
/// Stop interrupted here still leaves none usable.
pub fn revoke_all_grants(dir: &Path, now: SystemTime) -> Result<(), String> {
    super::grants::revoke(dir, super::grants::Which::All, now).map(|_| ())
}

/// `shifu computer stop-all`: anyone may stop, with no token and no helper.
pub fn stop_all(dir: &Path, now: SystemTime) -> Result<Value, String> {
    let control = write_control(dir, true, now, None)?;
    // Only grants approved before this Stop: a Resume and an approval that slipped in since stay.
    let before = control["stopGeneration"].as_u64().unwrap_or(u64::MAX);
    super::grants::revoke(dir, super::grants::Which::Before(before), now)?;
    Ok(json!({"ok":true,"result":{"stopped":true,"stoppedAt":control["stoppedAt"],"stopGeneration":control["stopGeneration"],
        "control":dir.join(CONTROL_FILE),
        "nextStep":crate::lang::tr("所有改变屏幕的操作和占用前台的读取都会被拒绝；只有本人能恢复：桌面应用里的恢复按钮，或 shifu computer resume", "Every action that changes the screen and every read that takes the foreground is refused; only the person can resume: the Resume button in the desktop app, or shifu computer resume")}}))
}

/// `shifu computer resume`: only the person, confirmed by macOS (`confirm`), may lift a Stop.
pub fn resume(dir: &Path, now: SystemTime, confirm: impl FnOnce(&str) -> Result<(), String>) -> Result<Value, String> {
    // The Stop being lifted is the one the person saw when confirming; a newer Stop needs a new confirmation.
    // Read the way the locked writer reads it, so a switch with a malformed `stopped` can still be repaired.
    let confirmed = stored_control(dir)["stopGeneration"].as_u64().unwrap_or(0);
    confirm(crate::lang::tr("恢复 Agent 对这台 Mac 的屏幕操作", "resume agents' screen actions on this Mac"))?;
    let control = write_control(dir, false, now, Some(confirmed))?;
    Ok(json!({"ok":true,"result":{"stopped":false,"stopGeneration":control["stopGeneration"],"control":dir.join(CONTROL_FILE)}}))
}

/// `Err` when the switch is off (or unreadable): for requests handled outside the relay, such as `permissions`.
/// Running, and (with `generation`) not stopped since that generation was read, even if resumed since.
pub fn still_running(dir: &Path, generation: Option<u64>) -> Result<(), Value> {
    match read_control(dir) {
        Ok(control) if !control.stopped && generation.is_none_or(|g| g == control.generation) => Ok(()),
        state => Err(stopped_refusal(state.err())),
    }
}

/// A guarded request without a stop generation comes from a client older than this relay: it may have waited for
/// the person across a Stop and a Resume, so it is not trusted to be current.
fn outdated_client_refusal() -> Value {
    let message = crate::lang::tr("发出请求的 shifu 比转接进程旧，没有带停止开关的代数；未发送。请更新 Shifu，让所有 shifu 命令同一版本", "The shifu command that sent this is older than the relay and carries no stop generation; nothing was sent. Update Shifu so every shifu command is the same version");
    json!({"ok":false,"error":{"code":"client_outdated","message":message},
        "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop","message":message}}})
}

pub fn stopped_refusal(unreadable: Option<String>) -> Value {
    let message = match unreadable {
        None => crate::lang::tr("本人已停止 Agent 操作这台 Mac（Stop）；改变屏幕和占用前台的请求都不会执行。不要重试或绕过，等本人恢复", "The person has stopped agents from operating this Mac (Stop); nothing that changes the screen or takes the foreground runs. Do not retry or get around it; wait for the person to resume").to_string(),
        Some(e) => crate::trf!("无法读取停止开关 control.json（{e}），按已停止处理；由本人运行 shifu computer resume", "Cannot read the stop switch control.json ({e}), so it counts as stopped; the person runs shifu computer resume"),
    };
    json!({"ok":false,"error":{"code":"computer_stopped","message":message},
        "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop","message":message}}})
}

// ---------------------------------------------------------------------------------------------------------------
// The relay's check and record

/// The record's name for a request that changes the screen; `None` for reads.
pub fn kind(method: &str) -> Option<&'static str> {
    Some(match method {
        "click" => "click", "setValue" => "set-value", "typeText" => "type-text", "pasteText" => "paste-text",
        "pressKey" => "press-key", "hotkey" => "hotkey", "scroll" => "scroll", "drag" => "drag",
        "performSecondaryAction" => "perform-secondary-action",
        _ => return None,
    })
}

const COMMAND_KEYS: [&str; 9] = ["cmd", "command", "meta", "super", "win", "cmdorctrl", "commandorcontrol", "ctrl", "control"];
/// Keys the record may name: they move or confirm, they do not enter text.
const NAMED_KEYS: [&str; 19] = ["return", "enter", "tab", "backspace", "delete", "escape", "esc", "left", "right", "down", "up",
    "insert", "home", "pageup", "page_up", "forwarddelete", "end", "pagedown", "page_down"];

/// Whether a key or shortcut enters text: a character key without Command/Control (Shift and Option still type), a
/// paste shortcut (Command-V), or anything the record cannot tell apart from those.
/// Parsed as the helper parses it (`KeyChord`): modifiers and exactly one key, spaces and case ignored. A chord that
/// does not parse that way counts as text.
fn key_enters_text(spec: &str) -> bool {
    let parts: Vec<String> = spec.split('+').map(|p| p.trim().to_lowercase()).collect();
    let modifier = |p: &String| COMMAND_KEYS.contains(&p.as_str()) || matches!(p.as_str(), "alt" | "option" | "shift");
    let keys: Vec<&String> = parts.iter().filter(|p| !modifier(p)).collect();
    if parts.iter().any(String::is_empty) || keys.len() != 1 { return true; }
    let (base, command) = (keys[0], parts.iter().any(|p| COMMAND_KEYS.contains(&p.as_str())));
    if key_pastes(spec) { return true; }
    if base.chars().count() == 1 { return !command; }
    // Space types a character; any other name the record does not know is treated as text.
    !NAMED_KEYS.contains(&base.as_str())
}

/// A shortcut that inserts text from somewhere else: Command-V (paste) or Control-Y (yank, which inserts the text a
/// macOS text view last killed with Control-K).
fn key_pastes(spec: &str) -> bool {
    let parts: Vec<String> = spec.split('+').map(|p| p.trim().to_lowercase()).collect();
    let has = |names: &[&str]| parts.iter().any(|p| names.contains(&p.as_str()));
    (has(&["v"]) && has(&COMMAND_KEYS)) || (has(&["y"]) && has(&["ctrl", "control"]))
}

/// Text entry: no images in the record, and the summary names no text or key.
fn text_entry(kind: &str, params: &Value) -> bool {
    match kind {
        "type-text" | "paste-text" | "set-value" => true,
        "press-key" | "hotkey" => params["key"].as_str().is_none_or(key_enters_text),
        _ => false,
    }
}

/// Whether the relay refuses this request while stopped: it changes the screen or takes the foreground.
pub fn guarded(method: &str, params: &Value) -> bool { kind(method).is_some() || takes_foreground(method, params) }

/// Refusals that guard the person's windows; recorded even for reads, so attempts to reach them show up.
/// Read refusals that are recorded (with the read's kind, the code and no images): protections, the switch, a
/// helper that lacks a feature, missing permission, display capture without a grant scope, and the grant codes: a
/// caller without a grant, or reaching outside it, shows up.
pub(crate) const PROTECTION_CODES: [&str; 15] = ["app_blocked", "security_prompt_protected", "shifu_protected", "secure_field_protected", "sign_in_protected",
    "window_unchecked", "computer_stopped", "feature_unsupported", "permission_denied", "needs_grants",
    "grant_required", "grant_scope", "grant_expired", "grant_revoked", "task_unknown"];

fn read_kind(method: &str) -> &'static str {
    match method {
        "getAppState" => "get-app-state", "listWindows" => "list-windows", "listApps" => "list-apps",
        "getDesktopState" => "get-desktop-state", "zoom" => "zoom", _ => "read",
    }
}

/// What the helper will actually do, not which flag asked for it: bring a window forward (`restoreWindow`, the
/// fallback read's `briefForeground`, `keepForeground`) or use the clipboard (`pasteText`, a screen change anyway).
pub(super) fn takes_foreground(method: &str, params: &Value) -> bool {
    params["restoreWindow"] == true || params["briefForeground"] == true || params["keepForeground"] == true
        || params["foregroundFallback"] == true || method == "pasteText"
}

/// What a grant must allow with `foreground: true`: the foreground effects, and the person's clipboard
/// (`foreground::uses_clipboard`, the idle gate's own classifier).
pub(super) fn needs_foreground_grant(method: &str, params: &Value) -> bool {
    takes_foreground(method, params) || super::foreground::uses_clipboard(method, params)
}

/// Who asked, as the CLI says (`conversation`, `task`, `stopGeneration` and `grantTokens` at the top of the
/// request), and `interim`: the response is a step of a `--wait-for` the caller may never receive. The helper never
/// sees these, and the record keeps no token.
#[derive(Clone)]
struct Caller {
    conversation: Value,
    task: Value,
    generation: Option<u64>,
    interim: bool,
    /// A read made only to prepare another request (`observation::preparing`): its refusal is that request's, and
    /// the CLI records it as that request, so it is not recorded here.
    preparing: bool,
    tokens: Vec<String>,
}

impl Caller {
    fn take(request: &mut Value) -> Caller {
        let (conversation, task, generation, interim, preparing, tokens) = match request.as_object_mut() {
            Some(map) => (map.remove("conversation"), map.remove("task"), map.remove("stopGeneration"), map.remove("interim"), map.remove("preparing"),
                map.remove("grantTokens")),
            None => (None, None, None, None, None, None),
        };
        let name = |value: Option<Value>| value.filter(|v| v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 200)).unwrap_or(Value::Null);
        let tokens = tokens.as_ref().and_then(Value::as_array).map(|all| all.iter().take(8)
            .filter_map(|t| t.as_str().filter(|t| super::grants::valid_token(t)).map(str::to_string)).collect()).unwrap_or_default();
        Caller { conversation: name(conversation), task: name(task), generation: generation.and_then(|g| g.as_u64()),
                 interim: interim.is_some_and(|i| i != false), preparing: preparing.is_some_and(|p| p == true), tokens }
    }
}

/// A refusal the CLI decided before sending (stopped when the request arrived, or the foreground gate).
fn decided_refusal(code: &str) -> Value {
    if code == "computer_stopped" { return stopped_refusal(None); }
    json!({"ok":false,"error":{"code":code,"message":crate::lang::tr("请求未发出", "The request was not sent")},
        "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop"}}})
}

/// What is recorded or remembered once the response has (or has not) reached the caller.
enum Pending {
    Record { request: Value, caller: Caller, kind: &'static str, response: Value },
    Read { request: Value, caller: Caller, response: Value },
}

enum Shot { Data { data: String, extension: &'static str }, File(String) }

/// Whose view a remembered screenshot is: two conversations can share a `--session`, and two launches a
/// conversation's name. `grant` is the `grantNamespace` the relay set from the token whose grant it checked; a
/// request it did not forward under a grant has none, and never sees another's image.
#[derive(Clone, PartialEq)]
struct Viewer {
    grant: Value,
    conversation: Value,
    task: Value,
    session: String,
}

impl Viewer {
    fn of(caller: &Caller, params: &Value) -> Viewer {
        Viewer { grant: params["grantNamespace"].clone(), conversation: caller.conversation.clone(), task: caller.task.clone(),
                 session: params["session"].as_str().unwrap_or("default").to_string() }
    }
}

struct Seen {
    viewer: Viewer,
    window: u64,
    at: Instant,
    shot: Shot,
}

/// What `relayInfo` answers; a CLI that gets anything else is talking to an older relay and replaces it.
/// Unchanged by later features: a CLI from before them replaces any relay that answers something else, which also
/// ends the helper and every session's snapshots. A feature says so in the replies it changes (`preparing`), or in
/// `relayInfo` beside the protocol (`grants`, which this CLI requires: a relay without it enforces no grant;
/// `actionControl`: every action carries `control.json`'s path, where the helper reads the agent cursor's setting).
pub const RELAY_PROTOCOL: u64 = 1;

pub struct Relay {
    /// False when the helper's handshake lacks `supports.safety` (an older helper): only its handshake passes.
    pub helper_current: bool,
    dir: PathBuf,
    seen: VecDeque<Seen>,
    clock: Box<dyn Fn() -> SystemTime>,
    /// Tests of the record and the switch stand in this grant (its apps) for the caller's own; the grant tests set
    /// `None` and go through the files like a release build.
    #[cfg(test)]
    pub test_grant: Option<Vec<String>>,
}

impl Relay {
    pub fn new(dir: PathBuf) -> Relay {
        Relay { helper_current: true, dir, seen: VecDeque::new(), clock: Box::new(SystemTime::now),
            #[cfg(test)]
            test_grant: Some(vec!["*".into()]) }
    }

    /// The apps the caller's grant covers, checked now (a grant that expired or was revoked while the request waited
    /// stops it here), or the refusal. A foreground effect needs `foreground` in the grant, the menu bar strip
    /// `menubar`. With the apps, the namespace of the holder's helper caches (the first 32 hex digits of its token's
    /// hash) and whether the grant includes the menu bar.
    fn authorize(&self, caller: &Caller, method: &str, params: &Value) -> Result<(Vec<String>, Option<String>, bool), Value> {
        #[cfg(test)]
        if let Some(apps) = &self.test_grant { return Ok((apps.clone(), None, false)); }
        let generation = read_control(&self.dir).map_err(|e| stopped_refusal(Some(e)))?.generation;
        let grant = super::grants::find(&self.dir, &caller.tokens, generation, (self.clock)())
            .map_err(|denial| super::grants::denial_refusal(&denial))?;
        // The task of the conversation the token was launched as, now (after any idle or typing wait), from the
        // launch record: never a name or home the caller names.
        super::grants::check_task(&self.dir, &grant, (self.clock)())?;
        if needs_foreground_grant(method, params) && !grant.foreground { return Err(super::grants::foreground_refusal()); }
        if super::grants::wants_menubar(method, params) && !grant.menubar { return Err(super::grants::menubar_refusal()); }
        let namespace = grant.token_hash.get(..32).map(str::to_string);
        Ok((grant.apps, namespace, grant.menubar))
    }

    /// Whether the caller holds a grant that includes the menu bar, now: what `capabilities` reports as
    /// `surfaces.menubar` (with the helper's own answer). Anything that would refuse the grant means no.
    fn menubar_granted(&self, caller: &Caller) -> bool {
        #[cfg(test)]
        if self.test_grant.is_some() { return false; }
        let Ok(control) = read_control(&self.dir) else { return false };
        let Ok(grant) = super::grants::find(&self.dir, &caller.tokens, control.generation, (self.clock)()) else { return false };
        grant.menubar && super::grants::check_task(&self.dir, &grant, (self.clock)()).is_ok()
    }

    fn actions(&self) -> PathBuf { self.dir.join("actions") }

    /// Deletes days of the record and its screenshots older than `RETENTION`: files Shifu can tell it wrote (`is_day`,
    /// `is_shot`), in folders of its own, not where a link leads. Anything else there is someone else's, and
    /// `actions.lock` stays. Run when a relay starts.
    pub fn prune(&self) {
        let now = (self.clock)();
        let actions = self.actions();
        for (folder, ours) in [(&actions, is_day as fn(&Path) -> bool), (&actions.join("shots"), is_shot)] {
            if !fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir()) { return; }
            let Ok(entries) = fs::read_dir(folder) else { continue };
            for entry in entries.flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                let old = meta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age > RETENTION);
                if meta.is_file() && old && ours(&entry.path()) { let _ = fs::remove_file(entry.path()); }
            }
        }
    }

    /// One request from a caller: refused while stopped, else passed to `forward` (the helper). Screen-changing
    /// requests and refusals are recorded; a read's screenshot is remembered as the "before" of the next action.
    #[cfg(test)]
    pub fn handle(&mut self, request: Value, forward: impl FnOnce(&Value) -> Result<Value, String>) -> Result<Value, String> {
        self.handle_then(request, forward, |_, _| true)
    }

    /// As `handle`, with `deliver` sending the response to the caller and saying whether it arrived. What the helper
    /// answered is recorded either way, but its screenshots are kept (as the action's after image, or as the next
    /// action's before image) only once the caller has them: a client that disconnected never saw them.
    /// `deliver(result, confirm)`: writes the response to the caller. `confirm` says the record could keep an image
    /// because of it (the response carries a screenshot, or it is an action that would get a before image from an
    /// earlier read): then it counts as delivered only once the CLI confirms it saved and printed the response.
    pub fn handle_then(&mut self, request: Value, forward: impl FnOnce(&Value) -> Result<Value, String>,
        deliver: impl FnOnce(&Result<Value, String>, bool) -> bool) -> Result<Value, String> {
        let (result, pending) = self.dispatch(request, forward);
        let confirm = match (&result, &pending) {
            (Ok(response), _) if !response["result"]["screenshot"]["data"].is_null() => true,
            (_, Some(Pending::Record { response, .. })) => response["result"]["action"].is_object(),
            _ => false,
        };
        let delivered = deliver(&result, confirm);
        match pending {
            Some(Pending::Record { request, caller, kind, response }) => self.record(&request, &caller, kind, &response, delivered),
            Some(Pending::Read { request, caller, response }) if delivered => self.remember_read(&request, &caller, &response),
            _ => {}
        }
        result
    }

    /// A read marked `preparing` gets the mark back on its reply: this relay left any refusal of it to the caller
    /// to record. A relay from before the mark returns no such echo, and the caller knows it recorded the refusal.
    fn dispatch(&mut self, request: Value, forward: impl FnOnce(&Value) -> Result<Value, String>) -> (Result<Value, String>, Option<Pending>) {
        let preparing = request["preparing"] == true;
        let (mut result, pending) = self.dispatch_request(request, forward);
        if preparing && let Ok(response) = &mut result && response.is_object() { response["preparing"] = json!(true); }
        (result, pending)
    }

    fn dispatch_request(&mut self, mut request: Value, forward: impl FnOnce(&Value) -> Result<Value, String>) -> (Result<Value, String>, Option<Pending>) {
        let caller = Caller::take(&mut request);
        let method = request["method"].as_str().unwrap_or("").to_string();
        if method == "relayInfo" {
            // Answered here: an older relay passes it to the helper, which does not know it, so the CLI can tell.
            return (Ok(json!({"id":request["id"],"ok":true,"result":{"relay":RELAY_PROTOCOL,"grants":true,"actionControl":true,"helperCurrent":self.helper_current}})), None);
        }
        if !request["params"].is_object() && !request["params"].is_null() {
            return (Ok(json!({"id":request["id"],"ok":false,"error":{"code":"invalid_request","message":"params must be an object"}})), None);
        }
        let kind = kind(&method);
        let guarded = kind.is_some() || takes_foreground(&method, &request["params"]);
        // An older helper protects neither Shifu's windows nor password stores from reads: only its handshake passes.
        // The CLI's typing question is answered "unknown" without a record: the CLI then sends the action, whose own
        // refusal is the one recorded.
        if !self.helper_current && method == "typingState" {
            return (Ok(json!({"id":request["id"],"ok":false,"error":{"code":"feature_unsupported","message":"typingState needs a current helper"}})), None);
        }
        if !self.helper_current && method != "handshake" {
            let message = crate::lang::tr("辅助程序太旧，不会拒绝受保护的窗口、不会在多步动作中途停下、也不会守住授权范围；未发送。重新安装：bash scripts/install-computer.sh，或更新 Shifu 桌面应用", "The helper is too old to refuse protected windows, stop multi-step actions midway or keep to a grant; nothing was sent. Reinstall it: bash scripts/install-computer.sh, or update the Shifu desktop app");
            let refusal = json!({"ok":false,"error":{"code":"feature_unsupported","message":message},
                "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop","message":message}}});
            // Every refusal is recorded, reads included (a preparing read's by the caller, as its request).
            if !caller.preparing { self.record(&request, &caller, kind.unwrap_or_else(|| read_kind(&method)), &refusal, true); }
            return (Ok(refusal), None);
        }
        // Checked here, just before dispatch: after any idle wait the caller went through. A request that started
        // before a Stop (its generation is older) is refused in every later step, even after a Resume.
        if guarded || caller.generation.is_some() {
            let control = read_control(&self.dir);
            let refusal = match &control {
                Err(e) => guarded.then(|| stopped_refusal(Some(e.clone()))),
                Ok(control) if caller.generation.is_some_and(|g| g != control.generation) => Some(stopped_refusal(None)),
                Ok(control) if guarded && control.stopped => Some(stopped_refusal(None)),
                Ok(_) if guarded && caller.generation.is_none() => Some(outdated_client_refusal()),
                Ok(_) => None,
            };
            if let Some(refusal) = refusal {
                if !caller.preparing { self.record(&request, &caller, kind.unwrap_or_else(|| read_kind(&method)), &refusal, true); }
                return (Ok(refusal), None);
            }
            // Actions made of several steps (pages of a scroll, moves of a drag, characters, the presses of a double
            // click): the helper reads the switch between steps and stops, letting go of the button, if this
            // generation has passed. Every action carries it: the helper also reads the agent cursor's setting
            // (`overlay`) there.
            if let (Ok(control), true) = (&control, kind.is_some()) {
                request["params"]["stopControl"] = json!({"path":self.dir.join(CONTROL_FILE),"generation":control.generation});
            }
        }
        if request["params"].is_null() { request["params"] = json!({}); }
        // The grant, checked here, after the switch: every request but a bare capability read (`capabilities`) needs
        // one. A read that prepares another request (its handshake, window list or typing question) is checked like
        // it: the same caller, and the action's own app in its params, which the helper resolves within the scope.
        // The helper limits the request to the granted apps (`grantScope`: which apps it may resolve, list and
        // capture); whatever a caller wrote there is replaced.
        // Its snapshots, capture IDs and the record's "before" images are the holder's (`grantNamespace`, from the
        // token whose grant was checked), within the caller's session: another launch naming the same conversation
        // or session never shares them.
        if let Some(params) = request["params"].as_object_mut() { params.remove("grantScope"); params.remove("grantNamespace"); }
        let mut menubar = None;
        if method != "handshake" || caller.preparing {
            match self.authorize(&caller, &method, &request["params"]) {
                Ok((apps, namespace, granted)) => {
                    menubar = Some(granted);
                    request["params"]["grantScope"] = json!({"bundleIds": apps, "menubar": granted});
                    if let Some(namespace) = namespace { request["params"]["grantNamespace"] = json!(namespace); }
                }
                Err(refusal) => {
                    // A preparing read's refusal is the request's: the caller records it once, as that request.
                    if !caller.preparing { self.record(&request, &caller, kind.unwrap_or_else(|| read_kind(&method)), &refusal, true); }
                    return (Ok(refusal), None);
                }
            }
        }
        // The helper takes input only from a relay that has done the checks above; whatever a caller wrote here is
        // replaced. An older relay never sets it, so a newer helper refuses what it passes on.
        request["params"]["relayChecked"] = json!(true);
        let mut result = forward(&request);
        // The menu bar strip is there for this caller only when its grant includes it, whatever the helper can do.
        if method == "handshake" && let Ok(response) = &mut result && response["result"]["supports"]["surfaces"].is_object() {
            let granted = menubar.unwrap_or_else(|| self.menubar_granted(&caller));
            let helper = response["result"]["supports"]["surfaces"]["menubar"] == true;
            response["result"]["supports"]["surfaces"]["menubar"] = json!(helper && granted);
        }
        // What is recorded once the helper answers (or does not): screen changes, and a look at the menu bar, which
        // changes nothing but shows every app's icons.
        let recorded = kind.or_else(|| super::grants::wants_menubar(&method, &request["params"]).then_some("zoom"));
        let pending = match (&result, recorded) {
            (Ok(response), Some(kind)) => Some(Pending::Record { request, caller, kind, response: response.clone() }),
            (Err(e), Some(kind)) => {
                let response = json!({"ok":false,"error":{"code":"transport_error","message":e}});
                Some(Pending::Record { request, caller, kind, response })
            }
            // The refusal of the typing question, or of any read marked `preparing`, ends what the CLI was preparing,
            // and the CLI records it once, as the action.
            (Ok(response), None) if PROTECTION_CODES.contains(&response["error"]["code"].as_str().unwrap_or("")) && method != "typingState" && !caller.preparing => {
                Some(Pending::Record { request, caller, kind: read_kind(&method), response: response.clone() })
            }
            // Only an observation the caller receives becomes the window's last seen state: a poll does not.
            (Ok(response), None) if method == "getAppState" && !caller.interim => Some(Pending::Read { request, caller, response: response.clone() }),
            _ => None,
        };
        (result, pending)
    }



    /// Records a refusal the CLI decided itself (stopped when the request started, the foreground gate, a stopped
    /// `permissions`) and returns it. Runs in the CLI's own process: nothing is sent anywhere, so no relay, helper
    /// or older version can turn it into an action.
    pub fn refuse(&mut self, request: Value, code: &str) -> Value {
        self.refuse_with(request, decided_refusal(code))
    }

    /// As `refuse`, with the refusal given (a missing grant, decided before any relay or helper is started).
    pub fn refuse_with(&mut self, mut request: Value, refusal: Value) -> Value {
        let caller = Caller::take(&mut request);
        let method = request["method"].as_str().unwrap_or("").to_string();
        let kind = kind(&method).unwrap_or(if method == "permissions" { "permissions" } else { read_kind(&method) });
        self.record(&request, &caller, kind, &refusal, true);
        refusal
    }

    fn remember_read(&mut self, request: &Value, caller: &Caller, response: &Value) {
        let viewer = Viewer::of(caller, &request["params"]);
        let (Some(window), Some(data)) = (response["result"]["snapshot"]["window"]["id"].as_u64(),
            response["result"]["screenshot"]["data"].as_str()) else { return };
        let Some(extension) = extension(&response["result"]["screenshot"]) else { return };
        self.remember(&viewer, window, Shot::Data { data: data.to_string(), extension });
    }

    fn remember(&mut self, viewer: &Viewer, window: u64, shot: Shot) {
        self.forget(viewer, window);
        self.seen.push_back(Seen { viewer: viewer.clone(), window, at: Instant::now(), shot });
        while self.seen.len() > REMEMBERED_WINDOWS { self.seen.pop_front(); }
    }

    fn forget(&mut self, viewer: &Viewer, window: u64) {
        self.seen.retain(|s| !(s.viewer == *viewer && s.window == window));
    }

    /// The last screenshot of this window the caller already received, written to `shots/` if it is not there yet.
    fn before(&mut self, viewer: &Viewer, window: u64, id: &str) -> Value {
        let Some(seen) = self.seen.iter_mut().find(|s| s.viewer == *viewer && s.window == window) else { return Value::Null };
        if seen.at.elapsed() > BEFORE_MAX_AGE { return Value::Null; }
        let (name, data) = match &seen.shot {
            Shot::File(name) => return json!(name),
            Shot::Data { data, extension } => (format!("{id}-before.{extension}"), data),
        };
        match write_shot(&self.dir.join("actions/shots"), &name, data) {
            Ok(()) => { seen.shot = Shot::File(name.clone()); json!(name) }
            Err(e) => { eprintln!("shifu computer: {e}"); Value::Null }
        }
    }

    /// `delivered`: the caller received `response`. Otherwise its screenshot is neither stored nor remembered.
    fn record(&mut self, request: &Value, caller: &Caller, kind: &str, response: &Value, delivered: bool) {
        let now = (self.clock)();
        let id = record_id(now);
        let params = &request["params"];
        let result = &response["result"];
        let action = &result["action"];
        let snapshot = &result["snapshot"];
        let viewer = Viewer::of(caller, params);
        let session = viewer.session.as_str();
        let window = action["targetWindowId"].as_u64().or_else(|| snapshot["window"]["id"].as_u64()).or_else(|| params["windowId"].as_u64());
        // The screenshot is of the window observed afterwards, which can differ from the target (it closed).
        let observed = snapshot["window"]["id"].as_u64().or(window);
        // Images only for an action the helper reports it performed, never for text entry, and only screenshots
        // the caller already received: the last observation of the window and the one this response carries.
        let (mut before, mut after) = (Value::Null, Value::Null);
        if let Some(window) = window {
            // A caller that disconnected kept neither image: no before is written for it either.
            if action.is_object() && !text_entry(kind, params) && !delivered {
                self.forget(&viewer, window);
            } else if action.is_object() && !text_entry(kind, params) {
                before = self.before(&viewer, window, &id);
                // The caller of a wait is handed a later observation instead, and a caller that disconnected got
                // nothing: either way this screenshot is not one it received.
                let shot = if caller.interim || !delivered { None } else { result["screenshot"]["data"].as_str().zip(extension(&result["screenshot"])) };
                if let Some((data, extension)) = shot {
                    let name = format!("{id}-after.{extension}");
                    match write_shot(&self.dir.join("actions/shots"), &name, data) {
                        Ok(()) => {
                            after = json!(name);
                            if observed != Some(window) { self.forget(&viewer, window); }
                            if let Some(observed) = observed { self.remember(&viewer, observed, Shot::File(name)); }
                        }
                        Err(e) => eprintln!("shifu computer: {e}"),
                    }
                } else {
                    self.forget(&viewer, window);
                }
            } else if action.is_object() {
                self.forget(&viewer, window);
            }
        }
        let ok = response["ok"] == true;
        let app = snapshot["app"]["name"].as_str().map(str::to_string).or_else(|| params["app"].as_str().map(str::to_string))
            // No app is the target of a look at the menu bar: the panel names the menu bar instead.
            .or_else(|| (kind == "zoom" && params["menubar"] == true).then(|| "Menu bar".to_string()));
        let mut entry = json!({
            "v": 1,
            "id": id,
            "at": iso_time(now),
            "conversation": if caller.conversation.is_null() { json!(session) } else { caller.conversation.clone() },
            "task": caller.task,
            "app": app,
            "bundleId": snapshot["app"]["bundleId"].as_str(),
            "windowId": window,
            "kind": kind,
            "summary": summary(kind, params, &action["target"]),
            "ok": ok,
            "verification": action["verification"]["state"].as_str().map(|state| clip(state, 32)),
            // Why the helper could not verify it (`suspected_noop`, `synthetic_input`, `value_mismatch`, …): a code,
            // kept only while it looks like one, so nothing the helper might put there quotes text.
            "verificationReason": action["verification"]["reason"].as_str().filter(|reason| code_like(reason, 32)),
            "point": point(&action["target"]["point"]),
            "before": before,
            "after": after,
            // Allowlisted: the verification state and reason and the error code only. Expected and read-back values,
            // previews and messages can quote the text that was set or typed.
            "error": if ok { Value::Null } else { json!({"code":clip(response["error"]["code"].as_str().unwrap_or("unknown"), 64)}) },
        });
        scrub(&mut entry, params);
        if let Err(e) = append(&self.actions(), &entry, now) { eprintln!("shifu computer: {e}"); }
    }
}

fn extension(screenshot: &Value) -> Option<&'static str> {
    match screenshot["format"].as_str() {
        None | Some("png") => Some("png"),
        Some("jpeg") => Some("jpg"),
        Some(_) => None,
    }
}

/// Whether the file is a screenshot of an action, by its name: `<record_id>-before.png` (or `-after`, or `.jpg`), or the
/// one `write_atomic` writes it under first, which a crash leaves: `.<name>.<process>.<n>.tmp`.
fn is_shot(path: &Path) -> bool {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    let name = match name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp")).map(|n| n.rsplitn(3, '.').collect::<Vec<_>>()).as_deref() {
        Some([n, process, name]) if number(n) && number(process) => name,
        _ => name,
    };
    let Some((stem, "png" | "jpg")) = name.rsplit_once('.') else { return false };
    matches!(stem.split('-').collect::<Vec<_>>()[..], [ms, process, n, "before" | "after"]
        if ms.len() >= 13 && [ms, process, n].into_iter().all(number))
}

/// Whether the file is one day of the record: `<day>.jsonl`, beginning with an entry of that day.
fn is_day(path: &Path) -> bool {
    let Some(day) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".jsonl")) else { return false };
    let mut line = String::new();
    let read = File::open(path).and_then(|file| std::io::BufReader::new(file.take(1024 * 1024)).read_line(&mut line));
    read.is_ok() && serde_json::from_str::<Value>(&line).is_ok_and(|entry| is_entry(&entry) && entry["at"].as_str().and_then(|at| at.get(..10)) == Some(day))
}

/// Whether `append` wrote the entry, by what it has had in every version: the format's number, an ID as `record_id` (an
/// action) or `grants::request_id` (an answer) makes it, the time as `iso_time` writes it, and what was done.
fn is_entry(entry: &Value) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let id = entry["id"].as_str().map(|id| id.split('-').collect::<Vec<_>>());
    let made = match id.as_deref() {
        Some([ms, process, n]) => ms.len() >= 13 && [ms, process, n].into_iter().all(|part| digits(part)),
        Some([_, _]) => super::grants::is_request_id(entry["id"].as_str().unwrap_or_default()),
        _ => false,
    };
    let timed = entry["at"].as_str().is_some_and(|at| super::grants::parse_time(at).is_some_and(|time| iso_time(time) == at));
    entry["v"] == 1 && made && timed && entry["kind"].is_string()
}

fn write_shot(dir: &Path, name: &str, data: &str) -> Result<(), String> {
    let bytes = super::runtime::decode_base64(data).ok_or_else(|| crate::lang::tr("截图解码失败", "Decoding the screenshot failed").to_string())?;
    private_dir(dir)?;
    write_atomic(&dir.join(name), &bytes)
}

/// Held (flock, exclusive) by every writer of the daily record files, here and in any other relay.
pub const ACTIONS_LOCK: &str = "actions.lock";

/// One line, appended (O_APPEND) with one write while holding `actions.lock`, so lines from relays writing at
/// once never mix and no writer replaces another's file.
fn append(dir: &Path, entry: &Value, now: SystemTime) -> Result<(), String> {
    private_dir(dir)?;
    let path = dir.join(format!("{}.jsonl", &iso_time(now)[..10]));
    let mut line = serde_json::to_vec(entry).map_err(|e| e.to_string())?;
    line.push(b'\n');
    let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(dir.join(ACTIONS_LOCK))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut file = OpenOptions::new().create(true).append(true).mode(0o600).open(&path)
        .map_err(|e| crate::trf!("打开 {} 失败：{e}", "Could not open {}: {e}", path.display()))?;
    file.write_all(&line).and_then(|()| file.sync_data())
        .map_err(|e| crate::trf!("写入 {} 失败：{e}", "Could not write {}: {e}", path.display()))
}

/// The person's answer to a request for apps, as one line of the day's record beside the actions, so the panel can
/// show it after the card is gone and the clean-up takes it with the rest. `request` is what `grants::approve` or
/// `grants::deny` gave back: only what really happened has one. `name`: what macOS calls an app, when it knows it.
/// Only the fields listed here are written: never the launch token, its hash or the reason the agent gave.
/// `answeredBy` is always `app` (you, in the app), the only place where a request can be answered.
pub fn answered(dir: &Path, request: &Value, approved: bool, name: impl Fn(&str) -> Option<String>, now: SystemTime) -> Result<(), String> {
    let apps: Vec<Value> = request["apps"].as_array().into_iter().flatten().filter_map(Value::as_str)
        .map(|id| json!({"bundleId": id, "name": name(id).map(|n| clip(&n, 60)).filter(|n| !n.is_empty())})).collect();
    append(&dir.join("actions"), &json!({
        "v": 1,
        "id": request["id"],
        "at": iso_time(now),
        "conversation": request["conversation"],
        "kind": if approved { "approved" } else { "denied" },
        "answeredBy": "app",
        "apps": apps,
        "foreground": request["foreground"] == true,
        "menubar": request["menubar"] == true,
        "durationSeconds": request["durationSeconds"],
    }), now)
}

fn record_id(now: SystemTime) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ms = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{ms:013}-{}-{n}", std::process::id())
}

fn point(value: &Value) -> Value {
    match (value["x"].as_f64(), value["y"].as_f64()) {
        (Some(x), Some(y)) => json!({"x":x,"y":y,"display":value["display"].as_u64()}),
        _ => Value::Null,
    }
}

/// UTC, to the millisecond: `2026-12-07T09:30:00.123Z`. The record's file name is its first ten characters.
pub fn iso_time(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Days to civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", rest / 3600, rest % 3600 / 60, rest % 60, since.subsec_millis())
}

/// A machine code of at most `max` bytes: lowercase letters, digits and `_`, starting with a letter.
fn code_like(text: &str, max: usize) -> bool {
    text.len() <= max && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn clip(text: &str, max: usize) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = clean.trim();
    if clean.chars().count() <= max { return clean.to_string(); }
    format!("{}…", clean.chars().take(max).collect::<String>())
}

/// `AXPopUpButton` → `pop up button`.
fn role_words(role: &str) -> String {
    let bare = role.strip_prefix("AX").unwrap_or(role);
    let mut out = String::new();
    for (i, c) in bare.chars().enumerate() {
        if c.is_uppercase() && i > 0 { out.push(' '); }
        out.extend(c.to_lowercase());
    }
    clip(&out, 40)
}

/// The element a request names, for people: its name when the helper gave one, else its role and index.
fn element(params: &Value, key: &str, target: &Value) -> Option<String> {
    let index = params[key].as_u64()?;
    if target["elementIndex"].as_u64() == Some(index) {
        if let Some(name) = target["name"].as_str().map(|n| clip(n, 60)).filter(|n| !n.is_empty()) {
            return Some(format!("\"{}\"", name.replace('"', "'")));
        }
        if let Some(role) = target["role"].as_str().filter(|r| !r.is_empty()) {
            return Some(format!("{} #{index}", role_words(role)));
        }
    }
    Some(format!("element #{index}"))
}

fn coordinates(params: &Value, x: &str, y: &str) -> Option<String> {
    Some(format!("({}, {})", params[x].as_f64()?.round(), params[y].as_f64()?.round()))
}

fn characters(params: &Value, key: &str) -> usize { params[key].as_str().map_or(0, |t| t.chars().count()) }

/// Short text for people. Never the text typed, pasted or set: only how long it is.
fn summary(kind: &str, params: &Value, target: &Value) -> String {
    let on = |key: &str| element(params, key, target);
    match kind {
        "click" => {
            let verb = if params["mouseButton"] == "right" { "right-click" }
                else if params["clickCount"].as_u64().is_some_and(|n| n >= 2) { "double-click" } else { "click" };
            match on("elementIndex").or_else(|| coordinates(params, "x", "y").map(|p| format!("at {p}"))) {
                Some(what) => format!("{verb} {what}"),
                None => verb.to_string(),
            }
        }
        "set-value" => format!("set value of {} ({} characters)", on("elementIndex").unwrap_or_else(|| "element".into()), characters(params, "value")),
        "type-text" => match on("elementIndex") {
            Some(what) => format!("type {} characters into {what}", characters(params, "text")),
            None => format!("type {} characters", characters(params, "text")),
        },
        "paste-text" => format!("paste {} characters", characters(params, "text")),
        "press-key" | "hotkey" if text_entry(kind, params) => {
            if params["key"].as_str().is_some_and(key_pastes) { "paste with a shortcut".to_string() } else { "press a character key".to_string() }
        }
        "press-key" => format!("press {}", clip(params["key"].as_str().unwrap_or("?"), 40)),
        "hotkey" => format!("hotkey {}", clip(params["key"].as_str().unwrap_or("?"), 40)),
        "scroll" => {
            let mut text = format!("scroll {}", clip(params["direction"].as_str().unwrap_or("?"), 10));
            if let Some(what) = on("elementIndex") { text += &format!(" on {what}"); }
            text
        }
        "drag" => {
            let from = on("fromElementIndex").or_else(|| coordinates(params, "fromX", "fromY")).unwrap_or_else(|| "?".into());
            let to = on("toElementIndex").or_else(|| coordinates(params, "toX", "toY")).unwrap_or_else(|| "?".into());
            format!("drag from {from} to {to}")
        }
        "perform-secondary-action" => format!("{} on {}", clip(params["action"].as_str().unwrap_or("action"), 40),
            on("elementIndex").unwrap_or_else(|| "element".into())),
        "get-app-state" => if params["restoreWindow"] == true || params["briefForeground"] == true || params["keepForeground"] == true
            || params["foregroundFallback"] == true { "read the window in the foreground".to_string() } else { "read the window".to_string() },
        "list-windows" => "list windows".to_string(),
        "zoom" if params["menubar"] == true => match params["display"].as_u64() {
            Some(display) => format!("look at the menu bar of display {display}"),
            None => "look at the menu bar".to_string(),
        },
        "permissions" => "open the permission window".to_string(),
        other => other.to_string(),
    }
}

/// Last line of defence: if the typed or set text shows up in the summary anyway (an element named like it), drop it.
fn scrub(entry: &mut Value, params: &Value) {
    let secrets: Vec<&str> = ["text", "value"].iter().filter_map(|k| params[*k].as_str()).map(str::trim).filter(|s| s.chars().count() >= 4).collect();
    if entry["summary"].as_str().is_some_and(|s| secrets.iter().any(|secret| s.contains(secret))) { entry["summary"] = json!(entry["kind"]); }
}

#[cfg(test)]
mod tests;
