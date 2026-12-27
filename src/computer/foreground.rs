//! When an agent may take the person's foreground: only while they are away from the keyboard and mouse,
//! or never. Foreground means bringing a window forward (`--restore-window`, `--foreground-fallback`) or the
//! system clipboard (`paste-text`). The helper hands back the frontmost app, window and pointer afterwards.
// Computer use runs on macOS only: elsewhere this module is compiled but not called.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_IDLE_SECONDS: f64 = 10.0;
/// Without `--idle-wait-ms` (or `--timeout-ms`) a foreground request waits this long for the person to pause:
/// long enough that a person who is typing is rarely refused, short enough for an agent's two-minute tool call.
pub const DEFAULT_WAIT: Duration = Duration::from_millis(90_000);
/// The most `--idle-wait-ms` may ask for.
pub const MAX_IDLE_WAIT_MS: u64 = 600_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Foreground only after `idle_seconds` without keyboard or mouse input.
    WhenIdle,
    /// Never; foreground requests are refused before anything is sent.
    Never,
}

pub struct Gate {
    pub mode: Mode,
    pub idle_seconds: f64,
    /// Seconds since the person's last keyboard or mouse input; `None` when it cannot be read.
    pub person_idle: Box<dyn Fn() -> Option<f64>>,
    pub sleep: Box<dyn Fn(Duration)>,
    /// Where the helper's own foreground input is remembered (`foreground-input.json` in the computer home).
    pub clock: Option<PathBuf>,
    /// True once the caller has given up on the request (an MCP client cancelled it): the wait ends at once.
    pub stop: Box<dyn Fn() -> bool>,
    /// Whether an action first asks the helper if the person is typing in its app (`wait_while_typing`). Always on
    /// outside tests; `test_gate` leaves it off for fake helpers that do not answer the question.
    pub typing_wait: bool,
    /// Whether this Mac's screen is locked (`screen_locked`); `None` when macOS cannot be asked. Locked, reads and
    /// actions are refused before anything is sent (`screen_refusal`).
    pub screen_locked: Box<dyn Fn() -> Option<bool>>,
    /// `in_desktop_session`; asked only when `screen_locked` has no answer.
    pub in_desktop_session: fn() -> bool,
    /// What `refusal` measured when it last let a foreground request go: only input after that can be the agent's.
    pub admitted: std::cell::RefCell<Option<Value>>,
}

/// Foreground clicks and keys are posted at the HID tap, so the input clock counts them as the person's.
/// Each admitted request is remembered with the person's real last input; a later reading that falls inside
/// that window is the agent's own and is replaced by the remembered one.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OwnInput {
    pub from: f64,
    pub until: f64,
    pub person_last_input: f64,
}

/// Seconds since the person's input, given the raw clock and the agent's last foreground window.
pub fn person_idle_at(now: f64, raw_idle: f64, own: Option<OwnInput>) -> f64 {
    let last_input = now - raw_idle;
    match own {
        Some(own) if last_input >= own.from - 0.05 && last_input <= own.until + 0.5 => now - own.person_last_input,
        _ => raw_idle,
    }
}

fn unix_now() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) }

impl Gate {
    /// Env (`SHIFU_COMPUTER_FOREGROUND`, `SHIFU_COMPUTER_IDLE_SECONDS`) over `<SHIFU_HOME>/settings.json`
    /// (`computer_foreground`, `computer_idle_seconds`) over the defaults (when idle, 10 s).
    pub fn from_environment(computer_home: PathBuf) -> Result<Gate, String> {
        let settings = std::fs::read_to_string(crate::agent::shifu_home().join("settings.json")).ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
        let (mode, idle_seconds) = policy(
            std::env::var("SHIFU_COMPUTER_FOREGROUND").ok().as_deref(),
            std::env::var("SHIFU_COMPUTER_IDLE_SECONDS").ok().as_deref(),
            &settings,
        )?;
        Ok(Gate { mode, idle_seconds, person_idle: Box::new(seconds_since_person_input), sleep: Box::new(std::thread::sleep),
            clock: Some(computer_home.join("foreground-input.json")), stop: Box::new(|| false), typing_wait: true,
            screen_locked: Box::new(screen_locked), in_desktop_session, admitted: Default::default() })
    }

    /// What stands in for `request` when it must not go to the relay now; `None` lets it go. `runtime::send`, the one
    /// place the CLI and MCP write to a relay, asks this for every request, once it is connected and just before it
    /// writes. What is asked comes from the request alone, so nobody on the way there can leave it out: is the screen
    /// locked, has the caller given up, and for the foreground or the clipboard, is the person away.
    pub fn refusal(&self, request: &Value) -> Option<Value> {
        if let Some(refusal) = self.screen_refusal(request) { return Some(refusal); }
        // After it, as it can take a moment (`in_desktop_session`).
        if (self.stop)() { return Some(super::observation::not_sent()); }
        match admit(self, reason(request["method"].as_str().unwrap_or(""), &request["params"])?, Duration::ZERO) {
            Ok(admitted) => { self.admitted.replace(Some(admitted)); None }
            Err(mut refusal) => { refusal["result"]["notSent"] = json!(true); Some(refusal) }
        }
    }

    /// What a read or an action gets instead of being sent while the screen is locked: the next step is the person's
    /// (unlocking), so the agent waits instead of reading "window not found" into it. Also where macOS does not say
    /// whether it is locked, outside the desktop session: nothing else would keep agents off a locked screen there.
    /// Three requests neither read nor act and always go: `handshake` (`capabilities`), `relayInfo` and `stop`.
    pub fn screen_refusal(&self, request: &Value) -> Option<Value> {
        if matches!(request["method"].as_str(), Some("handshake" | "relayInfo" | "stop")) { return None; }
        let (next_step, message) = match (self.screen_locked)() {
            Some(true) => ("wait", screen_locked_message().to_string()),
            None if !(self.in_desktop_session)() => ("stop", outside_desktop_session(crate::lang::tr("这里问不到 macOS 屏幕是否锁着，所以什么都没有读取或发出",
                "macOS does not say here whether the screen is locked, so nothing was read or sent"))),
            _ => return None,
        };
        Some(json!({"ok":false,"error":{"code":"screen_locked","message":message},
            "result":{"notSent":true,"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":next_step,"message":message}}}))
    }

    fn own_input(&self) -> Option<OwnInput> {
        serde_json::from_slice(&std::fs::read(self.clock.as_ref()?).ok()?).ok()
    }

    /// Seconds since the person last used the keyboard or mouse, not counting the agent's own foreground input.
    pub fn person_idle(&self) -> Option<f64> {
        let raw = (self.person_idle)()?;
        Some(person_idle_at(unix_now(), raw, self.own_input()))
    }

    /// Called after an admitted request: input until now was the agent's.
    pub fn remember(&self, admitted: &Value) {
        let (Some(path), Some(from), Some(idle)) = (&self.clock, admitted["admittedAt"].as_f64(), admitted["idleSeconds"].as_f64()) else { return };
        let own = OwnInput { from, until: unix_now(), person_last_input: from - idle };
        if let Ok(bytes) = serde_json::to_vec(&own) { let _ = std::fs::write(path, bytes); }
    }
}

pub fn policy(mode: Option<&str>, idle: Option<&str>, settings: &Value) -> Result<(Mode, f64), String> {
    let mode_text = mode.map(str::to_string).or_else(|| settings["computer_foreground"].as_str().map(str::to_string));
    let mode = match mode_text.as_deref().map(str::trim) {
        None | Some("" | "idle" | "when-idle" | "when_idle") => Mode::WhenIdle,
        Some("never" | "off" | "0" | "false") => Mode::Never,
        Some(other) => return Err(crate::trf!("SHIFU_COMPUTER_FOREGROUND / computer_foreground 只接受 idle 或 never，不认识 {other}", "SHIFU_COMPUTER_FOREGROUND / computer_foreground only takes idle or never, not {other}")),
    };
    let idle_seconds = match idle {
        Some(text) => text.trim().parse::<f64>().map_err(|_| crate::lang::tr("SHIFU_COMPUTER_IDLE_SECONDS 需要秒数", "SHIFU_COMPUTER_IDLE_SECONDS needs a number of seconds").to_string())?,
        None => settings["computer_idle_seconds"].as_f64().unwrap_or(DEFAULT_IDLE_SECONDS),
    };
    if !idle_seconds.is_finite() || !(0.0..=86_400.0).contains(&idle_seconds) {
        return Err(crate::lang::tr("空闲秒数需在 0 到 86400 之间", "Idle seconds must be between 0 and 86400").into());
    }
    Ok((mode, idle_seconds))
}

/// Why a request takes the foreground or the clipboard, if it does.
pub fn reason(method: &str, params: &Value) -> Option<&'static str> {
    if params["restoreWindow"] == true { Some("restore_window") }
    else if params["briefForeground"] == true { Some("foreground_fallback") }
    else if uses_clipboard(method, params) { Some("clipboard") }
    else { None }
}

/// Whether a request reaches the person's clipboard: `paste-text`, and a copy, cut or paste shortcut (Cmd+C, Cmd+X,
/// Cmd+V) sent with `press-key` or `hotkey`. The one classifier for both the idle gate (`reason`) and the grant
/// check (`record::needs_foreground_grant`). The helper takes a chord's parts in any order (`KeyChord.parse`), so the
/// key and the modifier are looked for anywhere in it.
pub fn uses_clipboard(method: &str, params: &Value) -> bool {
    method == "pasteText" || (matches!(method, "pressKey" | "hotkey") && params["key"].as_str().is_some_and(clipboard_chord))
}

fn clipboard_chord(key: &str) -> bool {
    let parts: Vec<String> = key.split('+').map(|p| p.trim().to_lowercase()).collect();
    parts.iter().any(|p| matches!(p.as_str(), "v" | "c" | "x"))
        && parts.iter().any(|m| matches!(m.as_str(), "cmd" | "command" | "meta" | "super" | "win" | "cmdorctrl" | "commandorcontrol" | "⌘"))
}

/// Waits up to `budget` for the person to pause. `Ok(details)` to go ahead, `Err(response)` to refuse.
pub fn admit(gate: &Gate, reason: &str, budget: Duration) -> Result<Value, Value> {
    let required = gate.idle_seconds;
    if gate.mode == Mode::Never {
        return Err(refusal("foreground_disabled", reason, None, required, 0,
            crate::lang::tr("本机设置禁止 Agent 使用前台或剪贴板（SHIFU_COMPUTER_FOREGROUND / settings.json 的 computer_foreground 为 never）；请改用后台读取、后台点击或 set-value，不要绕过设置", "This Mac's settings forbid agents from using the foreground or the clipboard (SHIFU_COMPUTER_FOREGROUND / computer_foreground in settings.json is never); use background reads, background clicks or set-value instead, and do not get around the setting")));
    }
    let start = Instant::now();
    loop {
        if (gate.stop)() {
            return Err(refusal("cancelled", reason, None, required, start.elapsed().as_millis() as u64,
                crate::lang::tr("请求已被取消，未切换前台、未动剪贴板", "The request was cancelled; the foreground and clipboard were left alone")));
        }
        let idle = gate.person_idle();
        if let Some(seconds) = idle.filter(|&seconds| seconds >= required) {
            return Ok(json!({"reason":reason,"idleSeconds":round(seconds),"requiredIdleSeconds":required,
                "waitedMs":start.elapsed().as_millis() as u64,"admittedAt":unix_now()}));
        }
        let elapsed = start.elapsed();
        if elapsed >= budget {
            return Err(refusal("user_active", reason, idle, required, elapsed.as_millis() as u64,
                crate::lang::tr("本人正在使用这台 Mac，未切换前台、未动剪贴板；请改用后台路径（get-app-state、后台 click、set-value、type-text），或稍后再试，不要去掉门槛或换工具绕过", "The person is using this Mac; the foreground and clipboard were left alone. Use a background route (get-app-state, background click, set-value, type-text) or try again later; do not remove the gate or switch tools to get around it")));
        }
        let wait = idle.map_or(Duration::from_millis(250), |s| Duration::from_secs_f64((required - s).max(0.05)));
        (gate.sleep)(wait.min(Duration::from_millis(250)).min(budget - elapsed));
    }
}

/// Whether a request changes the screen (an action, not a read): the requests the helper pauses while the person
/// types in their app (`AppProtection.inputMethods`), and the ones the action record names (`record::kind`).
pub fn changes_screen(method: &str) -> bool {
    matches!(method, "click" | "performSecondaryAction" | "setValue" | "typeText" | "pasteText" | "pressKey" | "hotkey" | "scroll" | "drag")
}

/// How recent a key press counts as typing, as the helper decides it.
const TYPING_WINDOW_SECONDS: f64 = 3.0;

/// Answers to the typing question that end the wait and stand for the action, which is not sent: the person's Stop
/// (since the action was accepted), and the protections and grant refusals that would refuse the action itself.
/// So does a question that was not sent (`result.notSent`: no relay to ask, or the screen locked). Any other failure
/// (an older helper that does not know the question, an app it cannot find) is no reason to wait, and the action goes.
pub const ENDS_TYPING_WAIT: [&str; 10] = ["computer_stopped", "app_blocked", "shifu_protected", "security_prompt_protected", "permission_denied",
    "grant_required", "grant_scope", "grant_expired", "grant_revoked", "task_unknown"];

/// Before an action is sent, waits while the person is typing in the app it aims at, like the idle gate: `query`
/// asks the helper (`typingState`, read-only, resolves only the app), and the wait lasts up to `budget`. `Ok(waited)`
/// to send the action now; `Err(response)` to refuse it unsent: `user_active` (reason `typing`) when they kept typing,
/// `cancelled` when the caller gave up. A helper that cannot answer (an older one, an app it cannot find) is no reason
/// to wait: the action goes and meets its own checks. Nothing is resent after this: if they start typing again
/// before dispatch, the helper refuses the action outright.
pub fn wait_while_typing(gate: &Gate, budget: Duration, mut query: impl FnMut() -> Result<Value, String>) -> Result<Result<Duration, Value>, String> {
    let start = Instant::now();
    let mut slept = Duration::ZERO;
    loop {
        // Measured, or counted when the sleep is a test's: whichever is longer.
        let elapsed = start.elapsed().max(slept);
        if (gate.stop)() {
            let message = crate::lang::tr("请求已被取消；本人在打字，动作没有发出", "The request was cancelled while the person was typing; the action was not sent");
            return Ok(Err(json!({"ok":false,"error":{"code":"cancelled","message":message},"result":{"notSent":true,
                "foregroundGate":{"reason":"typing","waitedMs":elapsed.as_millis() as u64},
                "recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop","message":message}}})));
        }
        let mut state = query()?;
        if state["result"]["notSent"] == true || ENDS_TYPING_WAIT.contains(&state["error"]["code"].as_str().unwrap_or("")) {
            if !state["result"].is_object() { state["result"] = json!({}); }
            state["result"]["notSent"] = json!(true);
            return Ok(Err(state));
        }
        if state["ok"] != true || state["result"]["typing"] != true { return Ok(Ok(if slept.is_zero() { Duration::ZERO } else { elapsed })); }
        let since = state["result"]["secondsSinceKey"].as_f64();
        if elapsed >= budget {
            let message = crate::lang::tr("本人正在这个应用里打字，动作没有发出；等本人停下再试，不要换应用、换工具或反复重试绕过", "The person is typing in this app, so the action was not sent; try again once they stop, and do not switch apps, switch tools or retry over and over to get around it");
            return Ok(Err(json!({"ok":false,"error":{"code":"user_active","message":message},"result":{
                "foregroundGate":{"reason":"typing","secondsSinceKey":since.map(round),"typingWindowSeconds":TYPING_WINDOW_SECONDS,
                    "waitedMs":elapsed.as_millis() as u64},
                "recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"wait","message":message}}})));
        }
        let pause = since.map_or(Duration::from_millis(250), |s| Duration::from_secs_f64((TYPING_WINDOW_SECONDS - s).max(0.05)));
        let pause = pause.min(Duration::from_millis(500)).min(budget - elapsed);
        (gate.sleep)(pause);
        slept += pause;
    }
}

fn refusal(code: &str, reason: &str, idle: Option<f64>, required: f64, waited: u64, message: &str) -> Value {
    json!({"ok":false,"error":{"code":code,"message":message},"result":{
        "foregroundGate":{"reason":reason,"idleSeconds":idle.map(round),"requiredIdleSeconds":required,"waitedMs":waited},
        "recovery":{"automaticRetry":false,"actionReported":false,"nextStep":if code == "user_active" {"use_background_or_wait"} else {"use_background"},"message":message}}})
}

fn round(seconds: f64) -> f64 { (seconds * 10.0).round() / 10.0 }

/// Hardware keyboard and mouse event types only: the catch-all counter also resets on the helper's own
/// background (pid-posted) clicks, which would make the agent look like a busy person.
#[cfg(target_os = "macos")]
pub fn seconds_since_person_input() -> Option<f64> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }
    const HID_SYSTEM_STATE: i32 = 1;
    // keyDown, flagsChanged, mouseMoved, left/right/other mouse down, leftMouseDragged, scrollWheel.
    let seconds = [10u32, 12, 5, 1, 3, 25, 6, 22].iter()
        // SAFETY: a pure query of the window server's input clock; no pointers are passed.
        .map(|&kind| unsafe { CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, kind) })
        .fold(f64::INFINITY, f64::min);
    seconds.is_finite().then_some(seconds)
}

#[cfg(not(target_os = "macos"))]
pub fn seconds_since_person_input() -> Option<f64> { None }

/// Whether this Mac's screen is locked: `CGSSessionScreenIsLocked` in this login session's dictionary, which macOS
/// sets while the lock screen is up and removes once the person unlocks. `None` when this process is in no window
/// server session to ask (started over SSH, for one). One call, no process started, no prompt.
#[cfg(target_os = "macos")]
pub fn screen_locked() -> Option<bool> {
    use std::ffi::c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithBytes(alloc: *const c_void, bytes: *const u8, length: isize, encoding: u32, external: u8) -> *const c_void;
        fn CFDictionaryGetValue(dictionary: *const c_void, key: *const c_void) -> *const c_void;
        fn CFGetTypeID(value: *const c_void) -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFBooleanGetValue(boolean: *const c_void) -> u8;
        fn CFRelease(value: *const c_void);
    }
    // Debug builds only (integration tests run the real binary against a fake relay, whatever this Mac's own screen
    // is doing): never honoured by a release build.
    #[cfg(debug_assertions)]
    if let Some(state) = std::env::var_os("SHIFU_COMPUTER_TEST_SCREEN_LOCKED").filter(|s| !s.is_empty()) { return Some(state == "1"); }
    const UTF8: u32 = 0x0800_0100;
    const KEY: &[u8] = b"CGSSessionScreenIsLocked";
    // SAFETY: both objects are created here (Copy, Create) and released once; the value is borrowed from the
    // dictionary (Get) and read before the dictionary is released.
    unsafe {
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() { return None; }
        let key = CFStringCreateWithBytes(std::ptr::null(), KEY.as_ptr(), KEY.len() as isize, UTF8, 0);
        if key.is_null() { CFRelease(session); return None; }
        let value = CFDictionaryGetValue(session, key);
        // Present means locked, unless it is a boolean that says no.
        let locked = !value.is_null() && (CFGetTypeID(value) != CFBooleanGetTypeID() || CFBooleanGetValue(value) != 0);
        CFRelease(key);
        CFRelease(session);
        Some(locked)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn screen_locked() -> Option<bool> { None }

/// Whether this process is in the Mac's desktop session. A tmux server that outlived a desktop login is not
/// (`launchctl managername` says `Background` there instead of `Aqua`), nor is any conversation in it. No answer within
/// two seconds counts as not.
pub fn in_desktop_session() -> bool { says_aqua(std::process::Command::new("/bin/launchctl").arg("managername"), Duration::from_secs(2)) }

fn says_aqua(ask: &mut std::process::Command, timeout: Duration) -> bool {
    let limits = crate::subprocess::Limits { timeout, max_bytes: 64, own_group: true };
    crate::subprocess::run(ask.stdin(std::process::Stdio::null()), &limits).is_ok_and(|out| !out.timed_out() && out.stdout.trim_ascii() == b"Aqua")
}

/// A failure outside the desktop session, with what the person can do about it.
pub fn outside_desktop_session(failure: &str) -> String {
    crate::trf!("{failure}。这个对话不在 Mac 当前的桌面会话里，可能比上次登录 Mac 还早。请告诉本人：重启 Mac 并登录，再在 Shifu 里恢复对话；不要自行结束任何对话",
        "{failure}. This conversation is outside the Mac's desktop session; it may be older than the last Mac login. Tell the person: restart the Mac, log in, then resume the conversations in Shifu. Do not end any conversation yourself")
}

/// What to do about `screen_locked`: wait for the person.
pub fn screen_locked_message() -> &'static str {
    crate::lang::tr("这台 Mac 的屏幕已锁定，什么都没有读取或发出。等本人解锁后再试；不要反复重试，也不要尝试解锁",
        "This Mac's screen is locked, so nothing was read or sent. Try again once the person has unlocked it; do not retry over and over or try to unlock it")
}

#[cfg(test)]
pub fn test_gate(mode: Mode, idle: Vec<f64>) -> Gate {
    let samples = std::cell::RefCell::new(idle.into_iter());
    let last = std::cell::Cell::new(0.0);
    Gate {
        mode, idle_seconds: DEFAULT_IDLE_SECONDS,
        person_idle: Box::new(move || { if let Some(v) = samples.borrow_mut().next() { last.set(v); } Some(last.get()) }),
        sleep: Box::new(|_| {}),
        clock: None,
        stop: Box::new(|| false),
        typing_wait: false,
        screen_locked: Box::new(|| None),
        in_desktop_session: || true,
        admitted: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_overrides_settings_and_bad_values_are_errors_not_silent_defaults() {
        assert_eq!(policy(None, None, &Value::Null).unwrap(), (Mode::WhenIdle, 10.0));
        let settings = json!({"computer_foreground":"never","computer_idle_seconds":30});
        assert_eq!(policy(None, None, &settings).unwrap(), (Mode::Never, 30.0));
        assert_eq!(policy(Some("idle"), Some("5"), &settings).unwrap(), (Mode::WhenIdle, 5.0));
        assert!(policy(Some("sometimes"), None, &Value::Null).is_err());
        assert!(policy(None, Some("-1"), &Value::Null).is_err());
        assert!(policy(None, Some("soon"), &Value::Null).is_err());
    }

    #[test]
    fn the_agents_own_foreground_input_does_not_count_as_the_person() {
        let own = OwnInput { from: 100.0, until: 101.0, person_last_input: 40.0 };
        // Clock reset at 100.8 by the agent's click: the person was last seen at 40.
        assert_eq!(person_idle_at(102.0, 1.2, Some(own)), 62.0);
        // Input after the window is the person's.
        assert_eq!(person_idle_at(105.0, 2.0, Some(own)), 2.0);
        assert_eq!(person_idle_at(105.0, 2.0, None), 2.0);
    }

    #[test]
    fn only_foreground_and_clipboard_requests_are_gated() {
        assert_eq!(reason("click", &json!({"restoreWindow":true})), Some("restore_window"));
        assert_eq!(reason("pasteText", &json!({})), Some("clipboard"));
        for method in ["click", "typeText", "pressKey", "getAppState", "setValue", "scroll"] {
            assert_eq!(reason(method, &json!({})), None, "{method}");
        }
    }

    #[test]
    fn an_action_aimed_at_the_app_the_person_types_in_waits_before_it_is_sent() {
        let typing = || Ok(json!({"id":1,"ok":true,"result":{"pid":45,"typing":true,"secondsSinceKey":0.4,"typingWindowSeconds":3}}));
        let stopped = || Ok(json!({"id":1,"ok":true,"result":{"pid":45,"typing":false,"typingWindowSeconds":3}}));
        let sleeps = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = sleeps.clone();
        let gate = Gate { mode: Mode::WhenIdle, idle_seconds: DEFAULT_IDLE_SECONDS, person_idle: Box::new(|| Some(100.0)),
            sleep: Box::new(move |d| log.borrow_mut().push(d)), clock: None, stop: Box::new(|| false), typing_wait: true,
            screen_locked: Box::new(|| None), in_desktop_session: || true, admitted: Default::default() };
        // They stop after two answers: go ahead, having waited.
        let mut answers = vec![typing(), typing(), stopped()].into_iter();
        let waited = wait_while_typing(&gate, Duration::from_secs(90), || answers.next().unwrap()).unwrap().unwrap();
        assert_eq!(sleeps.borrow().len(), 2);
        assert!(waited > Duration::ZERO);
        // Not typing: no wait at all.
        assert_eq!(wait_while_typing(&gate, Duration::from_secs(90), stopped).unwrap().unwrap(), Duration::ZERO);
        // They keep typing: refused, unsent, once the budget is spent.
        let mut asked = 0;
        let refused = wait_while_typing(&gate, Duration::from_secs(2), || { asked += 1; typing() }).unwrap().unwrap_err();
        assert_eq!(refused["error"]["code"], "user_active");
        assert_eq!(refused["result"]["foregroundGate"]["reason"], "typing");
        assert_eq!(refused["result"]["foregroundGate"]["secondsSinceKey"], 0.4);
        assert_eq!(refused["result"]["recovery"]["nextStep"], "wait");
        assert!(asked > 1, "it waited and asked again");
        // A helper that cannot answer (older, or the app is not found) is no reason to wait.
        assert!(wait_while_typing(&gate, Duration::from_secs(90), || Ok(json!({"ok":false,"error":{"code":"invalid_request"}}))).unwrap().is_ok());
        // A question that was not sent (no relay to ask) says nothing about the person: the action does not go.
        let unasked = wait_while_typing(&gate, Duration::from_secs(90), || Ok(super::super::observation::not_written("relay_unavailable", "no helper"))).unwrap().unwrap_err();
        assert_eq!((&unasked["error"]["code"], &unasked["result"]["notSent"]), (&json!("relay_unavailable"), &json!(true)));
        // The caller cancels during the wait: refused, unsent.
        let gate = Gate { stop: Box::new(|| true), ..test_gate(Mode::WhenIdle, vec![100.0]) };
        let r = wait_while_typing(&gate, Duration::from_secs(90), typing).unwrap().unwrap_err();
        assert_eq!((r["error"]["code"].as_str(), r["result"]["notSent"].as_bool()), (Some("cancelled"), Some(true)));
    }

    #[test]
    fn a_session_question_that_gets_no_answer_does_not_hang_and_means_no() {
        let ask = |script: &str, timeout: u64| says_aqua(std::process::Command::new("/bin/sh").args(["-c", script]), Duration::from_millis(timeout));
        assert!(ask("echo Aqua", 30_000));
        assert!(!ask("echo Background", 30_000));
        let since = Instant::now();
        assert!(!ask("echo Aqua; exec sleep 60", 500));
        assert!(since.elapsed() < Duration::from_secs(30), "{:?}", since.elapsed());
        assert!(!says_aqua(&mut std::process::Command::new("/nonexistent/launchctl"), Duration::from_secs(30)));
    }

    #[test]
    fn waits_for_a_pause_then_refuses_with_a_next_step() {
        let gate = test_gate(Mode::WhenIdle, vec![2.0, 4.0, 12.0]);
        let ok = admit(&gate, "restore_window", Duration::from_secs(60)).unwrap();
        assert_eq!(ok["idleSeconds"], 12.0);
        let busy = test_gate(Mode::WhenIdle, vec![0.5]);
        let refused = admit(&busy, "clipboard", Duration::ZERO).unwrap_err();
        assert_eq!(refused["error"]["code"], "user_active");
        assert_eq!(refused["result"]["recovery"]["automaticRetry"], false);
        assert_eq!(refused["result"]["foregroundGate"]["reason"], "clipboard");
        let never = test_gate(Mode::Never, vec![1000.0]);
        assert_eq!(admit(&never, "restore_window", Duration::from_secs(5)).unwrap_err()["error"]["code"], "foreground_disabled");
    }
}
