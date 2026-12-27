//! Bounded observation and explicit postconditions. Actions are never replayed.
// Computer use runs on macOS only: elsewhere this module is compiled but not called.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};
use super::foreground::{self, Gate};

const OPTIONS: &[&str] = &[
    "match", "limit", "role", "within", "ancestors", "waitFor", "waitForGone", "waitForEnabled",
    "waitForWindow", "timeoutMs", "expectPath", "expectMissingPath", "foregroundFallback",
];
const WAIT_OPTIONS: &[&str] = &["waitFor", "waitForGone", "waitForEnabled", "waitForWindow", "expectPath", "expectMissingPath"];
const SCREENSHOT_OPTIONS: &[&str] = &["screenshotFormat", "screenshotScale", "screenshotMaxEdge"];

fn has_any(params: &Value, keys: &[&str]) -> bool {
    keys.iter().any(|&key| !params[key].is_null())
}

pub fn validate(method: &str, params: &Value) -> Result<(), String> {
    if params["backgroundOnly"] == true {
        if params["restoreWindow"] == true || params["foregroundFallback"] == true || params["briefForeground"] == true {
            return Err(crate::lang::tr("--background-only 不能使用前台恢复或前台读取兜底", "--background-only cannot use foreground restore or the foreground read fallback").into());
        }
        if !matches!(method, "handshake" | "listApps" | "listWindows" | "getAppState" | "getDesktopState" | "zoom" | "setValue") {
            return Err(crate::lang::tr("--background-only 仅支持读取和文本框 set-value；当前动作可能改变焦点、打开窗口或使用合成输入／剪贴板，未执行", "--background-only only supports reads and set-value on text fields; this action may change focus, open windows or use synthetic input/the clipboard, so it was not run").into());
        }
    }
    validate_observation(method, params)?;
    let waiting = has_any(params, WAIT_OPTIONS);
    if !params["waitFor"].is_null() && params["waitFor"] == params["waitForGone"] {
        return Err(crate::lang::tr("等待出现和消失的文字不能相同", "The text to wait to appear and to disappear cannot be the same").into());
    }
    if matches!(method, "handshake" | "listApps" | "listWindows" | "stop")
        && (has_any(params, OPTIONS) || has_any(params, SCREENSHOT_OPTIONS) || params["fullTree"] == true)
    {
        return Err(crate::lang::tr("筛选、等待和截图参数只用于窗口读取或窗口操作", "Filter, wait and screenshot options are only for reading or acting on a window").into());
    }
    for key in ["match", "role"].into_iter().chain(WAIT_OPTIONS.iter().copied()) {
        if params[key].as_str().is_some_and(|s| s.trim().is_empty()) { return Err(crate::trf!("{key} 不能为空", "{key} cannot be empty")); }
    }
    if params["noScreenshot"] == true && has_any(params, SCREENSHOT_OPTIONS) {
        return Err(crate::lang::tr("--no-screenshot 不能与截图格式、比例或尺寸一起使用", "--no-screenshot cannot be used with a screenshot format, scale or size").into());
    }
    if params["screenshotFormat"].as_str().is_some_and(|s| !matches!(s, "png" | "jpeg")) {
        return Err(crate::lang::tr("--screenshot-format 只支持 png 和 jpeg", "--screenshot-format only supports png and jpeg").into());
    }
    if params["screenshotScale"].as_f64() == Some(0.0) || params["screenshotMaxEdge"].as_u64() == Some(0) {
        return Err(crate::lang::tr("截图比例和尺寸需大于零", "Screenshot scale and size must be greater than zero").into());
    }
    if params["limit"].as_u64().is_some_and(|n| n == 0 || n > 1200) { return Err(crate::lang::tr("--limit 范围是 1 到 1200", "--limit must be 1 to 1200").into()); }
    if params["ancestors"] == true && params["match"].is_null() && params["role"].is_null() { return Err(crate::lang::tr("--ancestors 需要和 --match 或 --role 一起用", "--ancestors needs --match or --role").into()); }
    if params["timeoutMs"].as_u64().is_some_and(|n| n > 30000) { return Err(crate::lang::tr("--timeout-ms 最多 30000 毫秒", "--timeout-ms is at most 30000 milliseconds").into()); }
    if params["idleWaitMs"].as_u64().is_some_and(|n| n > foreground::MAX_IDLE_WAIT_MS) { return Err(crate::lang::tr("--idle-wait-ms 最多 600000 毫秒", "--idle-wait-ms is at most 600000 milliseconds").into()); }
    if !params["idleWaitMs"].is_null() && foreground::reason(method, params).is_none() && !foreground::changes_screen(method) {
        return Err(crate::lang::tr("--idle-wait-ms 只用于动作（等本人停止打字、或等本人空闲后用前台／剪贴板的上限）", "--idle-wait-ms is only for actions (the most to wait for the person to stop typing, or to be idle before the foreground/clipboard is used)").into());
    }
    if !params["timeoutMs"].is_null() && !waiting && foreground::reason(method, params).is_none() && !foreground::changes_screen(method) {
        return Err(crate::lang::tr("--timeout-ms 需要至少一个等待条件，或用于动作（等本人停止打字或空闲的上限）", "--timeout-ms needs at least one wait condition, or an action (the most to wait for the person to stop typing or be idle)").into());
    }
    if params["keepForeground"] == true && params["restoreWindow"] != true {
        return Err(crate::lang::tr("--keep-foreground 只和 --restore-window 一起用", "--keep-foreground only goes with --restore-window").into());
    }
    if params["foregroundFallback"] == true && (method != "getAppState" || !waiting || params["restoreWindow"] == true) {
        return Err(crate::lang::tr("--foreground-fallback 只用于带等待条件的 get-app-state，且不能和 --restore-window 同用", "--foreground-fallback is only for get-app-state with a wait condition, and cannot be used with --restore-window").into());
    }
    for key in ["expectPath", "expectMissingPath"] {
        if let Some(path) = params[key].as_str()
            && !Path::new(path).is_absolute() { return Err(crate::trf!("{key} 需要绝对路径", "{key} needs an absolute path")); }
    }
    if !params["expectPath"].is_null() && params["expectPath"] == params["expectMissingPath"] {
        return Err(crate::lang::tr("存在和不存在条件不能指向同一路径", "The exists and missing conditions cannot name the same path").into());
    }
    Ok(())
}

/// The keys each new observation request takes; anything else is refused rather than silently ignored.
const DESKTOP_KEYS: &[&str] = &["session", "display", "noScreenshot", "screenshotFormat", "screenshotScale", "screenshotMaxEdge", "backgroundOnly"];
const ZOOM_KEYS: &[&str] = &["session", "app", "windowId", "display", "menubar", "x", "y", "width", "height", "screenshotFormat", "backgroundOnly"];
/// Methods that act on a window and return its snapshot, so they can carry element frames.
const WINDOW_SNAPSHOT_METHODS: &[&str] = &["getAppState", "click", "performSecondaryAction", "setValue", "typeText", "pasteText", "pressKey", "hotkey", "scroll", "drag"];

/// get-desktop-state, zoom, element frames and capture IDs.
fn validate_observation(method: &str, params: &Value) -> Result<(), String> {
    let only = |keys: &[&str]| -> Result<(), String> {
        let extra: Vec<&String> = params.as_object().map(|o| o.keys().filter(|k| !keys.contains(&k.as_str())).collect()).unwrap_or_default();
        match extra.first() {
            None => Ok(()),
            Some(key) => Err(crate::trf!("{method} 不接受 {key}", "{method} does not take {key}")),
        }
    };
    match method {
        "getDesktopState" => only(DESKTOP_KEYS)?,
        "zoom" if params["menubar"] == true => {
            only(ZOOM_KEYS)?;
            // The menu bar strip of a display (the main one without --display): a fixed region, no window.
            for key in ["app", "windowId", "x", "y", "width", "height"] {
                if !params[key].is_null() { return Err(crate::trf!("zoom --menubar 只拍菜单栏这一条，不接受 {key}", "zoom --menubar captures the menu bar strip only; it does not take {key}")); }
            }
        }
        "zoom" => {
            only(ZOOM_KEYS)?;
            // A window (--app and --window-id) or a display (--display, answered with needs_grants until grants).
            let display = !params["display"].is_null();
            if display && (!params["app"].is_null() || !params["windowId"].is_null()) {
                return Err(crate::lang::tr("zoom 只放大一个窗口（--app 和 --window-id）或一个显示器（--display），不能同时给", "zoom takes one window (--app and --window-id) or one display (--display), not both").into());
            }
            let target: &[&str] = if display { &[] } else { &["windowId"] };
            for key in target.iter().chain(["x", "y", "width", "height"].iter()) {
                if params[key].is_null() { return Err(crate::trf!("zoom 需要 {key}", "zoom needs {key}")); }
            }
            if params["width"].as_f64() == Some(0.0) || params["height"].as_f64() == Some(0.0) {
                return Err(crate::lang::tr("zoom 的宽和高需大于零", "zoom's width and height must be greater than zero").into());
            }
        }
        _ => {
            for (key, owner) in [("display", "get-desktop-state"), ("width", "zoom"), ("height", "zoom")] {
                if !params[key].is_null() { return Err(crate::trf!("{key} 只用于 {owner}", "{key} is only for {owner}")); }
            }
        }
    }
    if params["elementFrames"] == true && !WINDOW_SNAPSHOT_METHODS.contains(&method) {
        return Err(crate::lang::tr("--element-frames 只用于读取或操作窗口", "--element-frames is only for reading or acting on a window").into());
    }
    if let Some(id) = params.get("captureId") {
        if id.as_str().is_none_or(|s| s.trim().is_empty()) { return Err(crate::lang::tr("--capture-id 不能为空", "--capture-id cannot be empty").into()); }
        let coordinates: &[&str] = match method {
            "click" | "scroll" => &["x", "y"],
            "drag" => &["fromX", "fromY", "toX", "toY"],
            _ => return Err(crate::lang::tr("--capture-id 只用于坐标点击、滚动和拖拽", "--capture-id is only for coordinate clicks, scrolls and drags").into()),
        };
        if has_any(params, &["elementIndex", "fromElementIndex", "toElementIndex"]) || coordinates.iter().any(|k| params[*k].is_null()) {
            return Err(crate::lang::tr("--capture-id 只用于坐标动作，不和控件索引同用", "--capture-id is only for coordinate actions, not with element indexes").into());
        }
        if params["restoreWindow"] == true {
            return Err(crate::lang::tr(
                "--capture-id 不和 --restore-window 同用：带核对的坐标动作在后台执行。要在前台操作，先把窗口拿到前台，再重新观察，然后操作",
                "--capture-id does not go with --restore-window: guarded coordinate actions run in the background. For foreground work, raise the window first, observe again, then act",
            ).into());
        }
    }
    Ok(())
}

const FILTERS: [&str; 4] = ["match", "limit", "role", "within"];

fn index_of(line: &str) -> Option<u64> { line.trim_start().split_once(' ')?.0.parse().ok() }
fn depth(line: &str) -> usize { line.bytes().take_while(|b| *b == b'\t').count() }

/// Words macOS puts in front of a type, so `--role button` also finds "radio button" and "pop up button".
const QUALIFIERS: [&str; 21] = ["menu", "radio", "pop", "up", "toggle", "disclosure", "default", "search", "secure", "tab", "check", "combo",
    "close", "minimize", "zoom", "full", "screen", "increment", "decrement", "arrow", "page"];

/// The type is the leading words after the index ("button", "radio button", "pop up button"); a
/// label that merely contains the word does not count. At most two known qualifiers may precede it.
fn has_role(line: &str, roles: &[String]) -> bool {
    let text = line.trim_start().split_once(' ').map_or("", |(_, rest)| rest).to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    roles.iter().any(|role| {
        let want: Vec<&str> = role.split_whitespace().collect();
        (0..=2).any(|skip| words.len() >= skip + want.len() && words[skip..skip + want.len()] == want[..]
            && words[..skip].iter().all(|w| QUALIFIERS.contains(w)))
    })
}

fn control_lines(tree: &str) -> impl Iterator<Item = &str> {
    tree.lines().filter(|line| {
        let text = line.trim_start();
        text.split_once(' ').is_some_and(|(index, _)| !index.is_empty() && index.bytes().all(|c| c.is_ascii_digit()))
    })
}

fn conditions(options: &Value, response: &Value) -> Result<Vec<Value>, String> {
    let mut checks = Vec::new();
    let snap = &response["result"]["snapshot"];
    let tree = snap["treeText"].as_str().unwrap_or("");
    if let Some(text) = options["waitFor"].as_str() {
        let found = control_lines(tree).any(|l| l.contains(text));
        checks.push(json!({"kind":"text", "expected":text, "met":found}));
    }
    if let Some(text) = options["waitForGone"].as_str() {
        let absent = control_lines(tree).next().is_some() && !control_lines(tree).any(|l| l.contains(text));
        let complete = snap["truncation"]["truncated"] == false && snap["truncation"]["maxDepthReached"] == false;
        checks.push(json!({"kind":"text_absent", "expected":text, "met":absent && complete}));
    }
    if let Some(text) = options["waitForEnabled"].as_str() {
        let matched = snap["enabledElementIndices"].as_array().and_then(|enabled| {
            control_lines(tree).filter(|line| line.contains(text)).filter_map(index_of)
                .find(|&index| enabled.iter().any(|value| value.as_u64() == Some(index)))
        });
        checks.push(json!({"kind":"enabled_element", "expected":text, "elementIndex":matched, "windowId":snap["window"]["id"], "met":matched.is_some()}));
    }
    for (key, expected) in [("expectPath", true), ("expectMissingPath", false)] {
        if let Some(path) = options[key].as_str() {
            // symlink_metadata observes the named entry, including dangling symlinks.
            let exists = match std::fs::symlink_metadata(path) {
                Ok(_) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => return Err(crate::trf!("无法核对路径 {path}：{e}", "Cannot check the path {path}: {e}")),
            };
            checks.push(json!({"kind":"path", "path":path, "exists":exists, "expectedExists":expected, "met":exists == expected}));
        }
    }
    Ok(checks)
}

/// Fields at the top of a request that every sub-request carries to the relay: who asked, the stop generation
/// noted when the request started (a Stop since then refuses the rest of it), and the caller's grant tokens.
const CARRIED: [&str; 4] = ["stopGeneration", "conversation", "task", "grantTokens"];

fn carried(request: &Value, mut sub: Value) -> Value {
    for key in CARRIED {
        if !request[key].is_null() { sub[key] = request[key].clone(); }
    }
    sub
}

/// A read made only to prepare the request (its capability handshake, the windows before a --wait-for-window
/// action). It carries the request's stop generation, so a Stop is refused before anything else (even an app that
/// has quit), but the relay does not record its refusal (`preparing`): the caller records the request itself
/// (`computer::dispatch`), so the record names the action, once.
fn preparing(request: &Value, sub: Value) -> Value {
    let mut sub = carried(request, sub);
    sub["preparing"] = json!(true);
    sub
}

fn window_query(request: &Value) -> Value {
    let mut params = request["params"].as_object().unwrap().clone();
    params.retain(|key, _| matches!(key.as_str(), "app" | "session" | "backgroundOnly"));
    carried(request, json!({"id":request["id"],"method":"listWindows","params":params}))
}

fn window_check(inventory: &Value, title: &str, previous_ids: Option<&HashSet<u64>>) -> Result<Value, String> {
    let found = if inventory["error"]["code"] == "app_not_found" {
        None
    } else {
        let windows = inventory["result"]["windows"].as_array()
            .filter(|_| inventory["ok"] == true)
            .ok_or_else(|| crate::trf!("无法核对窗口：{}", "Cannot check the windows: {}", inventory["error"]["message"].as_str().unwrap_or(crate::lang::tr("辅助程序没有返回窗口列表", "the helper returned no window list"))))?;
        windows.iter().find(|window| {
            window["title"].as_str().is_some_and(|name| name.contains(title))
                && window["id"].as_u64().is_some_and(|id| previous_ids.is_none_or(|ids| !ids.contains(&id)))
        })
    };
    Ok(json!({"kind":"window", "expected":title, "new":previous_ids.is_some(), "window":found, "met":found.is_some()}))
}

#[cfg(test)]
pub fn execute(request: Value, mut call: impl FnMut(Value) -> Result<Value, String>) -> Result<Value, String> {
    execute_gated(request, &foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]), |r, _| call(r))
}

/// The code of a request that was abandoned before it was written to the helper (an MCP client cancelled or went
/// away): nothing reached the helper, so nothing of the person's input since admission is the agent's.
pub const NOT_SENT: &str = "cancelled_before_send";

/// The response for a request abandoned before it was written.
pub fn not_sent() -> Value {
    not_written(NOT_SENT, crate::lang::tr("请求已取消或客户端已断开，未发送给辅助程序", "The request was cancelled or the client went away; it was not sent to the helper"))
}

/// A failure known to come before any byte of the request was written (the relay could not be reached or started,
/// the request was too large, the caller gave up): `result.notSent` marks it, so nothing since admission is taken
/// for the agent's own input. A failure that may come after a write stays an `Err`.
pub fn not_written(code: &str, message: &str) -> Value {
    json!({"ok":false,"error":{"code":code,"message":message},
        "result":{"notSent":true,"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop",
            "message":crate::lang::tr("什么都没有发出，原因见 error；不会自动重试", "Nothing was sent; error says why, and nothing is retried automatically")}}})
}

/// Whether a step after an action was refused before it reached the helper: here (`notSent`), or by the relay for the
/// grant, a Stop or an old helper.
fn unsent(response: &Value) -> bool {
    response["result"]["notSent"] == true || response["error"]["code"].as_str()
        .is_some_and(|c| c.starts_with("grant_") || matches!(c, "task_unknown" | "computer_stopped" | "feature_unsupported"))
}

/// The answer when a step after the request itself was refused or not sent. The request did go, so this says what was not
/// observed and never that nothing was sent. `acted`: an action has run, and a refusal made here must not read as the
/// action's own, or the agent would send that again.
fn not_observed(mut refusal: Value, acted: bool) -> Value {
    let code = refusal["error"]["code"].clone();
    // The screen is locked, or this conversation cannot tell (`Gate::screen_refusal`): then no later read will do better.
    let unknown = code == "screen_locked" && refusal["result"]["recovery"]["nextStep"] == "stop";
    let why = match code.as_str().unwrap_or_default() {
        "screen_locked" if unknown => foreground::outside_desktop_session(crate::lang::tr("这里问不到 macOS 屏幕是否锁着", "macOS does not say here whether the screen is locked")),
        "screen_locked" => crate::lang::tr("屏幕锁上了，等本人解锁", "the screen is locked; wait for the person to unlock it").into(),
        NOT_SENT | "cancelled" => crate::lang::tr("请求已取消或客户端已断开", "the request was cancelled or the client went away").into(),
        "relay_unavailable" => refusal["error"]["message"].as_str().unwrap_or_default().into(),
        code => code.to_string(),
    };
    if !acted {
        let message = crate::trf!("等待没有做完，窗口没有再读取：{why}", "The wait was cut short and the window was not read again: {why}");
        refusal["error"]["message"] = json!(message);
        refusal["result"]["recovery"]["message"] = json!(message);
        refusal["result"].as_object_mut().unwrap().remove("notSent");
        return refusal;
    }
    let message = crate::trf!("动作已经发出（回执见 result.action），不要重做；只是之后没能观察结果：{why}",
        "The action was sent (its receipt is in result.action), so do not repeat it; only its result was not observed: {why}");
    let mut answer = json!({"ok":false,"error":{"code":code,"message":message},"result":{"postcondition":{"state":"observation_failed"}}});
    if refusal["result"]["notSent"] == true {
        answer["error"] = json!({"code":"observation_failed","reason":code,"message":message});
        answer["result"]["recovery"] = json!({"automaticRetry":false,"actionReported":true,"nextStep":if unknown { "stop" } else { "observe" },"message":message});
    }
    answer
}

/// `call` sends one request, or answers with what stands in for it (`notSent`) when the gate it is given refuses it just
/// before the write (`runtime::call`).
pub fn execute_gated(mut request: Value, gate: &Gate, mut call: impl FnMut(Value, &Gate) -> Result<Value, String>) -> Result<Value, String> {
    let mut call = |request: Value| call(request, gate);
    // Capabilities the caller requires beyond what the request itself needs (`requires`: [category, capability,
    // label]; MCP's actions), checked first, so their refusal is this request's one refusal.
    let required_by_caller: Vec<(String, String, String)> = request.as_object_mut().and_then(|o| o.remove("requires"))
        .and_then(|v| v.as_array().cloned()).unwrap_or_default().iter()
        .filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string(), e[2].as_str()?.to_string()))).collect();
    let params = &request["params"];
    let verification_capabilities = [
        (params["backgroundOnly"] == true && request["method"] != "handshake", "input", "backgroundOnly", "background_only_unsupported", crate::lang::tr("严格后台模式", "strict background mode")),
        (has_any(params, SCREENSHOT_OPTIONS), "observation", "screenshotOptions", "feature_unsupported", crate::lang::tr("截图设置", "screenshot settings")),
        (!params["waitForEnabled"].is_null(), "observation", "enabledElements", "feature_unsupported", crate::lang::tr("控件可用状态核对", "checking whether elements are enabled")),
        (!params["waitForWindow"].is_null(), "windows", "offscreenDiscovery", "feature_unsupported", crate::lang::tr("窗口核对", "checking windows")),
        (request["method"] == "typeText" && !params["elementIndex"].is_null(), "actions", "typeTextElement", "feature_unsupported", crate::lang::tr("按控件索引输入文字", "typing text by element index")),
        // Without it an older helper would leave the person's desktop with the target app in front.
        (params["restoreWindow"] == true || params["foregroundFallback"] == true, "input", "foregroundRestore", "feature_unsupported", crate::lang::tr("前台操作后还原原应用、窗口和鼠标位置", "restoring the previous app, window and mouse position after foreground actions")),
        (request["method"] == "getDesktopState", "observation", "desktopState", "feature_unsupported", crate::lang::tr("桌面状态与显示器截图", "desktop state and display screenshots")),
        (request["method"] == "zoom", "observation", "zoom", "feature_unsupported", crate::lang::tr("窗口区域放大", "zooming into a window region")),
        // An older helper would read --menubar as a window or display zoom and refuse it confusingly.
        (request["method"] == "zoom" && params["menubar"] == true, "surfaces", "menubar", "feature_unsupported", crate::lang::tr("菜单栏截图", "the menu bar strip")),
        (params["elementFrames"] == true, "observation", "screenshotPixelFrames", "feature_unsupported", crate::lang::tr("控件截图像素框", "element frames in screenshot pixels")),
        // An older helper would ignore the ID and click a screen that may have changed.
        (!params["captureId"].is_null(), "actions", "captureId", "feature_unsupported", crate::lang::tr("截图 captureId 核对", "checking a screenshot's captureId")),
        // An older helper would ignore the snapshot ID and use whatever snapshot it holds.
        (!params["snapshotId"].is_null(), "actions", "snapshotBinding", "feature_unsupported", crate::lang::tr("按快照核对控件索引", "binding element indexes to the snapshot they were read from")),
    ];
    if !required_by_caller.is_empty() || verification_capabilities.iter().any(|&(required, ..)| required) {
        // Older helpers ignore unknown parameters. Verify support before sending the target request.
        let capabilities = call(preparing(&request, json!({"id":1,"method":"handshake","params":{}})))?;
        if capabilities["ok"] == false { return Ok(capabilities); }
        let unsupported = |category: &str, capability: &str, code: &str, label: &str| json!({"ok":false,"error":{
            "code":code,
            "message":crate::trf!("当前辅助程序不支持{label}，目标请求未发送；请更新 Shifu 后运行 shifu computer install", "The current helper does not support {label}; the target request was not sent. Update Shifu, then run shifu computer install")
        },"result":{"unsupported":format!("{category}.{capability}"),"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop"}}});
        let supports = |category: &str, capability: &str| capabilities["ok"] == true && capabilities["result"]["supports"][category][capability] == true;
        for (category, capability, label) in &required_by_caller {
            if !supports(category, capability) { return Ok(unsupported(category, capability, "feature_unsupported", label)); }
        }
        for (required, category, capability, code, label) in verification_capabilities {
            if required && !supports(category, capability) { return Ok(unsupported(category, capability, code, label)); }
        }
    }
    // After the helper is known to restore, before anything is sent that could take the foreground.
    let params = &request["params"];
    let foreground_budget = params["idleWaitMs"].as_u64().or_else(|| params["timeoutMs"].as_u64())
        .map_or(foreground::DEFAULT_WAIT, Duration::from_millis);
    let gate_reason = foreground::reason(request["method"].as_str().unwrap_or(""), &request["params"]);
    let mut gate_details = match gate_reason {
        None => None,
        Some(reason) => match foreground::admit(gate, reason, foreground_budget) {
            Ok(details) => Some(details),
            Err(refusal) => return Ok(refusal),
        },
    };
    // An action aimed at the app the person is typing in waits for them to stop, before anything is resolved or sent
    // (foreground::wait_while_typing); a request that needs the foreground has just waited for them to be idle,
    // which covers typing. Reads never wait. The question is a read that prepares the action (`preparing`) but
    // carries no stop generation: the CLI reads the switch itself before each question (`computer::dispatch`), and
    // a Stop is refused and recorded as the action itself.
    let mut typing_waited = Duration::ZERO;
    if gate.typing_wait && gate_reason.is_none() && foreground::changes_screen(request["method"].as_str().unwrap_or("")) {
        let mut question = preparing(&request, json!({"id":1,"method":"typingState","params":{"app":request["params"]["app"].clone()}}));
        question.as_object_mut().unwrap().remove("stopGeneration");
        match foreground::wait_while_typing(gate, foreground_budget, || call(question.clone()))? {
            Ok(waited) => typing_waited = waited,
            Err(refusal) => return Ok(refusal),
        }
    }
    let mut options = json!({});
    for &key in OPTIONS {
        if let Some(value) = request["params"].as_object_mut().unwrap().remove(key) { options[key] = value; }
    }
    let waiting = has_any(&options, WAIT_OPTIONS);
    // While waiting, a response is a poll the caller may never get (a later one replaces it, or the wait fails):
    // the relay records it but keeps none of its screenshots as the window's last seen state.
    if waiting { request["interim"] = json!(true); }
    let tree_wait = has_any(&options, &["waitFor", "waitForGone", "waitForEnabled"]);
    let window_title = options["waitForWindow"].as_str();
    let is_read = request["method"] == "getAppState";
    let window_baseline = if !is_read && window_title.is_some() {
        let inventory = call(preparing(&request, window_query(&request)))?;
        if inventory["ok"] != true { return Ok(inventory); }
        let result = &inventory["result"];
        let pid = result["app"]["pid"].as_u64().ok_or(crate::lang::tr("无法确定窗口所属进程，动作未发送", "Cannot tell which process owns the window; the action was not sent"))?;
        let windows = result["windows"].as_array().ok_or(crate::lang::tr("无法获取动作前的窗口，动作未发送", "Cannot get the windows before the action; the action was not sent"))?;
        let ids = windows.iter().map(|w| w["id"].as_u64().ok_or(crate::lang::tr("窗口列表缺少 ID，动作未发送", "A window in the list has no ID; the action was not sent")))
            .collect::<Result<HashSet<_>, _>>()?;
        // Use the exact process that supplied the baseline, even if the app's name is shared.
        request["params"]["app"] = json!(format!("pid:{pid}"));
        Some(ids)
    } else { None };
    let window_request = window_title.map(|_| window_query(&request));
    let filtered = FILTERS.iter().any(|key| !options[key].is_null());
    if waiting || filtered { request["params"]["fullTree"] = json!(true); }
    if !options["waitForEnabled"].is_null() { request["params"]["includeEnabledElements"] = json!(true); }
    // Under a wait the caller keeps only the last response, so no response in the loop may become the helper's
    // baseline of what the caller saw (an element index sent by pixels is checked against that baseline).
    if waiting { request["params"]["mayDiscard"] = json!(true); }
    // A client that saw only matching rows cannot reconstruct the next delta.
    if filtered { request["params"]["treeViewFiltered"] = json!(true); }
    let timeout = Duration::from_millis(options["timeoutMs"].as_u64().unwrap_or(5000));
    let start = Instant::now();
    let explicit_window = !request["params"]["windowId"].is_null() || !request["params"]["windowIndex"].is_null();
    let response = call(request.clone());
    // The helper refused because the person started typing after the wait: nothing was sent, and their keys are
    // theirs, not the helper's.
    let typing_refused = matches!(&response, Ok(r) if r["error"]["code"] == "user_active" && r["error"]["reason"] == "typing");
    let sent = !matches!(&response, Ok(r) if r["result"]["notSent"] == true);
    if let (Some(details), Some(fresh)) = (&mut gate_details, gate.admitted.take()) {
        // Starting the relay can take seconds: only input after the admission just before the write can be the agent's.
        for key in ["admittedAt", "idleSeconds"] { details[key] = fresh[key].clone(); }
    }
    if let Some(details) = &mut gate_details {
        // Only input the helper may have made is the agent's; a request never written made none.
        if sent && !typing_refused { gate.remember(details); }
        details.as_object_mut().unwrap().remove("admittedAt");
    }
    let mut response = response?;
    if typing_refused && response["result"]["foregroundGate"].is_null() {
        if !response["result"].is_object() { response["result"] = json!({}); }
        let since = response["error"]["secondsSinceKey"].as_str().and_then(|s| s.parse::<f64>().ok());
        response["result"]["foregroundGate"] = json!({"reason":"typing","secondsSinceKey":since,"atDispatch":true});
    }
    if !typing_waited.is_zero() && response["result"].is_object() {
        response["result"]["typingPause"] = json!({"waitedMs": typing_waited.as_millis() as u64});
    }
    // A refusal at the last check carries its own measurement (the person active again, or typing), which stays.
    if let Some(details) = &gate_details
        && response["result"].is_object() && response["result"]["foregroundGate"].is_null() { response["result"]["foregroundGate"] = details.clone(); }
    let action = response["result"]["action"].clone();
    let typing_pause = response["result"]["typingPause"].clone();
    let mut used_foreground = false;
    let mut fallback_skipped: Option<&str> = None;
    // Observes again until the conditions hold or the time is up. A step that was not sent ends it: no further poll. (One
    // the relay refuses to a read is the read's own answer.)
    let ends = |step: &Value| if action.is_null() { step["result"]["notSent"] == true } else { unsent(step) };
    let refused = loop {
        if !waiting { break None; }
        let retryable = is_read && matches!(response["error"]["code"].as_str(), Some("window_not_found" | "app_not_found"));
        let observation_error = response["result"]["observationError"].as_object();
        let target_lost = !action.is_null() && !tree_wait
            && matches!(observation_error.and_then(|e| e["code"].as_str()).or_else(|| response["error"]["code"].as_str()),
                Some("window_not_found" | "window_stale"));
        if response["ok"] != true && !retryable && !target_lost { break None; }
        if tree_wait && (explicit_window || !options["waitForEnabled"].is_null()) {
            let target_window = action["targetWindowId"].as_u64();
            let observed_window = response["result"]["snapshot"]["window"]["id"].as_u64();
            if let (Some(target), Some(observed)) = (target_window, observed_window)
                && target != observed
            {
                response["ok"] = json!(false);
                response["error"] = json!({
                    "code":"observation_failed",
                    "message":crate::lang::tr("观察窗口与动作目标窗口不一致", "The observed window is not the window the action targeted")
                });
                response["result"]["postcondition"] = json!({"state":"observation_failed"});
                break None;
            }
        }
        let check_results = (|| {
            let mut checks = conditions(&options, &response)?;
            if let (Some(title), Some(query)) = (window_title, &window_request) {
                let inventory = call(query.clone())?;
                if ends(&inventory) { return Ok(Err(inventory)); }
                checks.push(window_check(&inventory, title, window_baseline.as_ref())?);
            }
            Ok(Ok(checks))
        })();
        let checks = match check_results {
            Ok(Ok(checks)) => checks,
            Ok(Err(refusal)) => break Some(refusal),
            Err(message) if !action.is_null() => {
                response["ok"] = json!(false);
                response["error"] = json!({"code":"observation_failed","message":message});
                response["result"]["postcondition"] = json!({"state":"observation_failed"});
                break None;
            }
            Err(message) => return Err(message),
        };
        let met = (response["ok"] == true || target_lost) && checks.iter().all(|c| c["met"] == true);
        if met || start.elapsed() >= timeout {
            if target_lost && observation_error.is_none() {
                response["result"] = json!({"observationError":response["error"].clone()});
            }
            if !response["result"].is_object() { response["result"] = json!({}); }
            response["result"]["postcondition"] = json!({"state":if met {"met"} else {"timeout"},"checks":checks,"foregroundFallbackUsed":used_foreground,"foregroundFallbackSkipped":fallback_skipped,"elapsedMs":start.elapsed().as_millis() as u64});
            if met && target_lost {
                response["ok"] = json!(true);
                response.as_object_mut().unwrap().remove("error");
            } else if !met {
                response["ok"] = json!(false);
                response["error"] = json!({"code":"postcondition_timeout","message":crate::lang::tr("未观察到要求的结果；动作不会自动重做，请检查当前状态", "The required result was not observed; the action is not redone automatically, check the current state")});
            }
            break None;
        }
        // Keep polling the same window. A mutating command is dispatched exactly once.
        let window = response["result"]["snapshot"]["window"]["id"].clone();
        if !window.is_null() {
            request["params"].as_object_mut().unwrap().remove("windowIndex");
            request["params"]["windowId"] = window;
        }
        request["method"] = json!("getAppState");
        request["params"].as_object_mut().unwrap().retain(|k, _| SCREENSHOT_OPTIONS.contains(&k.as_str())
            || matches!(k.as_str(), "app" | "session" | "windowId" | "windowIndex" | "noScreenshot" | "fullTree"
                | "treeViewFiltered" | "backgroundOnly" | "includeEnabledElements" | "elementFrames" | "mayDiscard"));
        let interval = if options["foregroundFallback"] == true { (timeout / 2).min(Duration::from_millis(200)) } else { Duration::from_millis(200) };
        std::thread::sleep(interval.min(timeout.saturating_sub(start.elapsed())));
        if target_lost { continue; }
        if !used_foreground && options["foregroundFallback"] == true && start.elapsed() >= timeout / 2 {
            // The person comes first: no waiting here, the next poll asks again until the budget ends.
            match foreground::admit(gate, "foreground_fallback", Duration::ZERO) {
                Ok(_) => {
                    request["params"]["briefForeground"] = json!(true);
                    used_foreground = true;
                    fallback_skipped = None;
                }
                Err(refusal) => fallback_skipped = Some(if refusal["error"]["code"] == "user_active" { "user_active" } else { "foreground_disabled" }),
            }
        }
        let mut polled = call(request.clone());
        if let Ok(refusal) = &polled && refusal["result"]["notSent"] == true && refusal["error"]["code"] == "user_active" {
            // The person came back since that admission (the relay may have restarted): poll in the background instead, and
            // try the fallback again on a later poll. No other refusal is got around like this.
            fallback_skipped = Some("user_active");
            used_foreground = false;
            request["params"].as_object_mut().unwrap().remove("briefForeground");
            polled = call(request.clone());
        }
        response = match polled {
            Ok(refusal) if ends(&refusal) => break Some(refusal),
            Ok(response) => response,
            Err(message) if !action.is_null() => {
                json!({"ok":false,"error":{"code":"observation_failed","message":message},"result":{"postcondition":{"state":"observation_failed"}}})
            }
            Err(message) => return Err(message),
        };
    };
    if let Some(refusal) = refused {
        response = not_observed(refusal, !action.is_null());
        if action.is_null() { return Ok(response); }
    }
    if !action.is_null() {
        if !response["result"].is_object() { response["result"] = json!({}); }
        response["result"]["action"] = action;
        if response["result"]["action"]["verification"].is_object() {
            response["result"]["action"]["verification"]["scope"] = json!("element");
        }
        response["result"]["action"]["taskCompletion"] = json!("not_checked");
        // The poll that answered last does not know the action waited for the person to stop typing.
        if !typing_pause.is_null() { response["result"]["typingPause"] = typing_pause; }
    }
    // What this process refused or could not send (`notSent`, `not_observed`, or the person kept typing) already says what
    // to do next.
    let says_next = response["result"]["recovery"].is_object()
        && (matches!(response["error"]["code"].as_str(), Some("user_active" | "observation_failed")) || response["result"]["notSent"] == true);
    if response["ok"] == false && !says_next {
        if !response["result"].is_object() { response["result"] = json!({}); }
        let (next_step, message) = match response["error"]["code"].as_str() {
            // Only the helper's refusal reaches here (the CLI's own carry their recovery): typing started after the
            // wait, just before dispatch. Nothing was sent, and it is not resent: what the action aimed at may have
            // changed under the typing.
            Some("user_active") => ("observe", crate::lang::tr("本人在动作发出前一刻开始在这个应用里打字，动作没有发出、也不会自动重发；先重新观察，确认目标还在，再决定下一步", "The person started typing in this app just before the action was sent; nothing was sent and it is not resent. Observe again to check the target is still there before deciding the next step")),
            Some("permission_denied") => ("check_permissions", crate::lang::tr("请检查辅助功能与屏幕录制权限，完成授权后再决定下一步；不会自动重试", "Check the Accessibility and Screen Recording permissions, and decide the next step once access is granted; nothing is retried automatically")),
            Some("needs_grants") => ("window_capture", crate::lang::tr("这个辅助程序或转接进程太旧，不能按授权拍整屏；请改用一个窗口的截图或 zoom --app --window-id，或更新 Shifu", "This helper or relay is too old to capture a display within a grant; use a window's screenshot or zoom --app --window-id instead, or update Shifu")),
            Some("display_capture_not_actionable") => ("observe", crate::lang::tr("显示器截图和显示器区域 zoom 的 captureId 只用来看，不能用来瞄准动作，什么也没发送；先观察目标窗口（get-app-state，或带 --window-id 的 zoom），用那张截图的 captureId", "A display screenshot's or display zoom's captureId is for looking, not for aiming; nothing was sent. Observe the target window (get-app-state, or zoom with --window-id) and use that capture's captureId")),
            Some("pixel_fallback_needs_background") => ("use_background", crate::lang::tr("这个控件只能按像素点击或滚动，前台模式不这样做；请去掉 --restore-window 重试，走带核对的后台路径", "This element can only be clicked or scrolled by pixels, which foreground mode does not do; retry without --restore-window so the checked background path is used")),
            Some("computer_stopped") => ("stop", crate::lang::tr("本人已停止 Agent 操作这台 Mac；不要重试或绕过，等本人恢复后再重新观察", "The person has stopped agents on this Mac; do not retry or get around it, and observe again once they resume")),
            Some("sign_in_protected" | "secure_field_protected") => ("stop", crate::lang::tr("这个窗口或表单里有密码框：登录和认证由本人完成，Agent 不在里面输入或点击；请本人处理", "This window or form has a password field: signing in is the person's to do, and agents neither type nor click in it; ask the person")),
            Some("window_unchecked") => ("stop", crate::lang::tr("这个窗口太大（或层级太深），查不完是否有密码框，所以不接受 Agent 输入；请本人完成这一步", "This window is too large (or too deep) to check fully for a password field, so it takes no agent input; ask the person to do this step")),
            Some("recipient_unknown") => ("observe", crate::lang::tr("辅助功能说不出键盘焦点在哪个输入框，文字没有发出（或只发出了一部分）；先观察，再用 type-text --element-index 或 set-value 指定输入框", "Accessibility cannot say which field has keyboard focus, so the text was not sent (or only partly); observe, then name the field with type-text --element-index or set-value")),
            // The relay's own advice says which (ask, wait, or stop); this is for a refusal that lost it.
            Some("grant_required" | "grant_expired" | "grant_scope") => ("request_grant", crate::lang::tr("没有覆盖这个请求的电脑操作授权：用 shifu computer request --app <bundle-id> --reason <为什么> 申请，等本人在 Shifu 桌面应用里批准后再试；不会自动重试", "No computer-use grant covers this request: ask with shifu computer request --app <bundle-id> --reason <why>, and try again once the person approves it in the Shifu desktop app; nothing is retried automatically")),
            Some("grant_revoked") => ("stop", crate::lang::tr("本人已收回授权（撤销或停止）；不要绕过，告诉本人，只有本人希望继续时才重新申请", "The person took the grant back (revoked, or Stop); do not get around it, tell the person, and ask again only if they want you to continue")),
            Some("client_outdated") => ("stop", crate::lang::tr("这个 shifu 命令比转接进程旧；请更新 Shifu 后再试", "This shifu command is older than the relay; update Shifu, then try again")),
            Some("security_prompt_protected" | "shifu_protected") => ("stop", crate::lang::tr("这是系统安全／授权提示、系统设置或 Shifu 自己的窗口，Agent 不能操作；请本人处理", "This is a system security or consent prompt, System Settings, or Shifu's own window, which agents may not operate; ask the person to handle it")),
            Some("app_blocked" | "invalid_argument" | "background_only_unsupported") => ("stop", crate::lang::tr("请停止当前请求，检查应用限制、后台模式或修正参数后再决定下一步", "Stop this request; check the app's limits or background mode, or fix the options, before deciding the next step")),
            _ => ("observe", crate::lang::tr("请先观察当前状态，确认动作是否已执行，再决定下一步；不会自动重试", "Observe the current state first and confirm whether the action ran before deciding the next step; nothing is retried automatically")),
        };
        let action_reported = !response["result"]["action"].is_null();
        // A grant refusal comes with the relay's advice (ask, wait for the person, or stop): kept as it is.
        // Not after an action that ran: then the advice ("nothing was sent") would be about a later poll, not the action.
        let relay_advice = response["error"]["code"].as_str().is_some_and(|c| c.starts_with("grant_"))
            && response["result"]["recovery"]["nextStep"].is_string() && !action_reported;
        if !relay_advice {
            response["result"]["recovery"] = json!({
                "automaticRetry": false,
                "actionReported": action_reported,
                "nextStep": next_step,
                "message": message,
            });
        }
    }
    if FILTERS.iter().any(|key| !options[key].is_null()) {
        let snap = &mut response["result"]["snapshot"];
        if let Some(tree) = snap["treeText"].as_str() {
            let all: Vec<&str> = control_lines(tree).collect();
            // --within narrows to one control and everything nested under it.
            let scope = match options["within"].as_u64() {
                None => Some(0..all.len()),
                Some(n) => all.iter().position(|l| index_of(l) == Some(n)).map(|p| {
                    let end = all[p + 1..].iter().position(|l| depth(l) <= depth(all[p])).map_or(all.len(), |e| p + 1 + e);
                    p..end
                }),
            };
            let needle = options["match"].as_str().unwrap_or("").to_lowercase();
            let roles: Vec<String> = options["role"].as_str().unwrap_or("").split(',').map(|r| r.trim().to_lowercase()).filter(|r| !r.is_empty()).collect();
            let hits: Vec<usize> = scope.clone().unwrap_or(0..0)
                .filter(|&i| all[i].to_lowercase().contains(&needle) && (roles.is_empty() || has_role(all[i], &roles))).collect();
            let matched = hits.len();
            let limit = options["limit"].as_u64().unwrap_or(1200) as usize;
            let mut keep: std::collections::BTreeSet<usize> = hits.iter().take(limit).copied().collect();
            let shown = keep.len();
            if options["ancestors"] == true {
                for &hit in hits.iter().take(limit) {
                    let mut level = depth(all[hit]);
                    for i in (0..hit).rev() {
                        if level == 0 { break; }
                        if depth(all[i]) < level { level = depth(all[i]); keep.insert(i); }
                    }
                }
            }
            let text = keep.iter().map(|&i| all[i]).collect::<Vec<_>>().join("\n");
            let mut view = json!({"filtered":true,"matched":matched,"shown":shown,"omitted":matched - shown,"indexesPreserved":true});
            if options["ancestors"] == true { view["ancestorsShown"] = json!(keep.len() - shown); }
            if !options["within"].is_null() { view["withinFound"] = json!(scope.is_some()); }
            let shown: HashSet<String> = keep.iter().filter_map(|&i| index_of(all[i])).map(|n| n.to_string()).collect();
            snap["treeText"] = json!(text);
            snap["view"] = view;
            // Frames follow the rows shown, so a filtered read stays small.
            if let Some(frames) = snap.get_mut("elementFrames").and_then(|f| f.get_mut("frames")).and_then(Value::as_object_mut) {
                frames.retain(|index, _| shown.contains(index));
            }
        }
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_mode_does_not_send_target_request_to_an_old_helper() {
        let mut methods = Vec::new();
        let response = execute(request("setValue", json!({"backgroundOnly":true})), |r| {
            methods.push(r["method"].as_str().unwrap().to_owned());
            Ok(json!({"ok":true,"result":{"supports":{"input":{"background":true}}}}))
        }).unwrap();
        assert_eq!(methods, ["handshake"]);
        assert_eq!(response["ok"], false);
        assert_eq!(response["error"]["code"], "background_only_unsupported");
        assert_eq!(response["result"]["recovery"]["actionReported"], false);
    }

    #[test]
    fn a_snapshot_id_is_not_sent_to_a_helper_that_would_ignore_it() {
        let mut methods = Vec::new();
        let response = execute(request("click", json!({"elementIndex":3,"snapshotId":"s1"})), |r| {
            methods.push(r["method"].as_str().unwrap().to_owned());
            Ok(json!({"ok":true,"result":{"supports":{"actions":{"click":true}}}}))
        }).unwrap();
        assert_eq!(methods, ["handshake"]);
        assert_eq!(response["error"]["code"], "feature_unsupported");
    }

    #[test]
    fn strict_mode_preserves_helper_connection_errors() {
        let error = execute(request("getAppState", json!({"backgroundOnly":true})), |_| Err("host unavailable".into())).unwrap_err();
        assert_eq!(error, "host unavailable");
        let response = execute(request("getAppState", json!({"backgroundOnly":true})), |_| {
            Ok(json!({"ok":false,"error":{"code":"permission_denied","message":"existing diagnostic"}}))
        }).unwrap();
        assert_eq!(response["error"]["code"], "permission_denied");
    }

    #[test]
    fn strict_policy_is_retained_when_polling_after_a_single_assignment() {
        let mut methods = Vec::new();
        let response = execute(request("setValue", json!({"backgroundOnly":true,"value":"hello","waitFor":"Ready","timeoutMs":1000})), |r| {
            let method = r["method"].as_str().unwrap();
            methods.push(method.to_owned());
            match method {
                "handshake" => Ok(json!({"ok":true,"result":{"supports":{"input":{"backgroundOnly":true}}}})),
                "setValue" => Ok(json!({"ok":true,"result":{"action":{"path":"accessibility","targetWindowId":42},"snapshot":{"window":{"id":42},"treeText":"0 text Saving"}}})),
                "getAppState" => {
                    assert_eq!(r["params"]["backgroundOnly"], true);
                    assert!(r["params"]["value"].is_null());
                    Ok(json!({"ok":true,"result":{"snapshot":{"window":{"id":42},"treeText":"0 text Ready"}}}))
                },
                _ => panic!("unexpected call: {method}"),
            }
        }).unwrap();
        assert_eq!(methods, ["handshake", "setValue", "getAppState"]);
        assert_eq!(response["ok"], true);
        assert_eq!(response["result"]["action"]["taskCompletion"], "not_checked");
    }

    #[test]
    fn ordinary_assignment_keeps_the_existing_helper_protocol() {
        let mut methods = Vec::new();
        let response = execute(request("setValue", json!({})), |r| {
            methods.push(r["method"].as_str().unwrap().to_owned());
            Ok(json!({"ok":true,"result":{"action":{"path":"accessibility"}}}))
        }).unwrap();
        assert_eq!(methods, ["setValue"]);
        assert_eq!(response["ok"], true);
    }

    #[test]
    fn new_controls_require_a_matching_helper_before_input() {
        for (method, params) in [
            ("click", json!({"screenshotFormat":"jpeg"})),
            ("click", json!({"waitForEnabled":"Save"})),
            ("click", json!({"waitForWindow":"Result"})),
            ("typeText", json!({"elementIndex":0, "text":"Input"})),
        ] {
            let mut calls = 0;
            let response = execute(request(method, params), |r| {
                calls += 1;
                assert_eq!(r["method"], "handshake");
                Ok(json!({"ok":true,"result":{"supports":{}}}))
            }).unwrap();
            assert_eq!(response["error"]["code"], "feature_unsupported");
            assert_eq!(response["result"]["recovery"]["actionReported"], false);
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn new_window_can_verify_an_action_whose_target_closed() {
        let mut calls = Vec::new();
        let response = execute(request("click", json!({"windowId":23,"waitForWindow":"Result","timeoutMs":0})), |r| {
            let method = r["method"].as_str().unwrap();
            calls.push(method.to_owned());
            match method {
                "handshake" => Ok(json!({"ok":true,"result":{"supports":{"windows":{"offscreenDiscovery":true}}}})),
                "listWindows" if calls.len() == 2 => Ok(json!({"ok":true,"result":{"app":{"pid":45},"windows":[{"id":23,"title":"Original"},{"id":24,"title":"Result"}]}})),
                "click" => {
                    assert_eq!(r["params"]["app"], "pid:45");
                    Ok(json!({"ok":false,"error":{"code":"observation_failed"},"result":{
                        "action":{"targetWindowId":23},"observationError":{"code":"window_not_found"}
                    }}))
                }
                "listWindows" => {
                    assert_eq!(r["params"]["app"], "pid:45");
                    Ok(json!({"ok":true,"result":{"windows":[{"id":24,"title":"Result"},{"id":25,"title":"Result"}]}}))
                }
                _ => panic!("unexpected call: {method}"),
            }
        }).unwrap();
        assert_eq!(calls, ["handshake", "listWindows", "click", "listWindows"]);
        assert_eq!(response["ok"], true);
        assert_eq!(response["result"]["postcondition"]["checks"][0]["window"]["id"], 25);
        assert_eq!(response["result"]["action"]["targetWindowId"], 23);
        assert_eq!(response["result"]["observationError"]["code"], "window_not_found");
    }

    fn request(method: &str, options: Value) -> Value {
        let mut params = json!({"app":"test", "noScreenshot":true});
        params.as_object_mut().unwrap().extend(options.as_object().unwrap().clone());
        json!({"id":1,"method":method,"params":params})
    }
    fn snapshot(tree: &str) -> Value {
        json!({"ok":true,"result":{"snapshot":{"treeText":tree,"elementCount":4,"window":{"id":23}}}})
    }
    #[test]
    fn waiting_and_filtering_require_full_provider_trees() {
        for options in [json!({"waitFor":"Ready","timeoutMs":0}), json!({"waitForGone":"Busy","timeoutMs":0}), json!({"expectPath":"/","timeoutMs":0}), json!({"match":"Ready"}), json!({"limit":2})] {
            let r = execute(request("click", options), |q| {
                assert_eq!(q["params"]["fullTree"], true, "postconditions and filters need unchanged elements too");
                let mut s = snapshot("0 window\n8 text Ready");
                s["result"]["snapshot"]["truncation"] = json!({"truncated":false,"maxDepthReached":false});
                Ok(s)
            }).unwrap();
            assert_eq!(r["ok"], true);
        }
        execute(request("click", json!({})), |q| {
            assert!(q["params"]["fullTree"].is_null(), "ordinary actions may use incremental output");
            Ok(snapshot("0 window"))
        }).unwrap();
    }
    #[test]
    fn filtered_responses_cannot_seed_a_complete_delta_baseline() {
        execute(request("getAppState", json!({"match":"Ready"})), |q| {
            assert_eq!(q["params"]["treeViewFiltered"], true);
            Ok(snapshot("0 window\n8 text Ready"))
        }).unwrap();
        execute(request("getAppState", json!({"waitFor":"Ready","timeoutMs":0})), |q| {
            assert!(q["params"]["treeViewFiltered"].is_null());
            Ok(snapshot("0 window\n8 text Ready"))
        }).unwrap();
    }
    #[test]
    fn filtered_output_preserves_indexes_and_reports_omissions() {
        let r = execute(request("getAppState", json!({"match":"保存","limit":1})), |_| Ok(snapshot("App=x\nWindow: 保存\n\n0 window\n\t17 button 保存\n\t28 button 另存保存\nThe focused UI element is 17 button 保存."))).unwrap();
        assert_eq!(r["result"]["snapshot"]["treeText"], "\t17 button 保存");
        assert!(r["result"]["snapshot"].get("elementFrames").is_none(), "frames appear only when asked for");
        assert_eq!(r["result"]["snapshot"]["view"]["matched"], 2);
        assert_eq!(r["result"]["snapshot"]["view"]["shown"], 1);
    }
    const FORM: &str = "App=x\nWindow: 表单\n\n0 standard window 表单\n\t1 group 账号\n\t\t2 text field 邮箱\n\t\t3 radio button 个人\n\t\t4 button 保存\n\t5 group 页脚\n\t\t6 button 保存草稿\n\t\t7 link 帮助\nThe focused UI element is 2 text field 邮箱.";
    fn view(params: Value) -> Value { execute(request("getAppState", params), |_| Ok(snapshot(FORM))).unwrap()["result"]["snapshot"].clone() }
    #[test]
    fn role_filter_keeps_only_controls_of_the_named_types() {
        let s = view(json!({"role":"button"}));
        assert_eq!(s["treeText"], "\t\t3 radio button 个人\n\t\t4 button 保存\n\t\t6 button 保存草稿");
        let r = execute(request("getAppState", json!({"role":"button"})), |_| Ok(snapshot("0 window\n\t1 close button\n\t2 full screen button\n\t3 decrement arrow button\n\t4 text button"))).unwrap();
        assert_eq!(r["result"]["snapshot"]["view"]["matched"], 3);
        let s = view(json!({"role":"text field, link"}));
        assert_eq!(s["treeText"], "\t\t2 text field 邮箱\n\t\t7 link 帮助");
        assert_eq!(s["view"]["matched"], 2);
        // A label that merely contains the word is not that type.
        let r = execute(request("getAppState", json!({"role":"link"})), |_| Ok(snapshot("0 window\n\t1 button copy link\n\t2 link Docs"))).unwrap();
        assert_eq!(r["result"]["snapshot"]["treeText"], "\t2 link Docs");
    }
    #[test]
    fn within_reads_only_one_controls_subtree() {
        let s = view(json!({"within":5}));
        assert_eq!(s["treeText"], "\t5 group 页脚\n\t\t6 button 保存草稿\n\t\t7 link 帮助");
        let s = view(json!({"within":1,"match":"保存"}));
        assert_eq!(s["treeText"], "\t\t4 button 保存");
        let s = view(json!({"within":99}));
        assert_eq!(s["treeText"], "");
        assert_eq!(s["view"]["withinFound"], false);
    }
    #[test]
    fn ancestors_show_where_each_match_sits_without_counting_as_matches() {
        let s = view(json!({"match":"保存","ancestors":true}));
        assert_eq!(s["treeText"], "0 standard window 表单\n\t1 group 账号\n\t\t4 button 保存\n\t5 group 页脚\n\t\t6 button 保存草稿");
        assert_eq!(s["view"]["matched"], 2);
        assert_eq!(s["view"]["ancestorsShown"], 3);
        let s = view(json!({"match":"保存","ancestors":true,"limit":1}));
        assert_eq!(s["treeText"], "0 standard window 表单\n\t1 group 账号\n\t\t4 button 保存");
        assert_eq!(s["view"]["omitted"], 1);
    }
    #[test]
    fn new_filters_force_a_full_tree_and_reject_empty_or_pointless_use() {
        for options in [json!({"role":"button"}), json!({"within":3})] {
            execute(request("getAppState", options), |q| { assert_eq!(q["params"]["fullTree"], true); assert_eq!(q["params"]["treeViewFiltered"], true); Ok(snapshot("0 window")) }).unwrap();
        }
        assert!(validate("getAppState", &json!({"role":" "})).is_err());
        assert!(validate("getAppState", &json!({"ancestors":true})).is_err());
        assert!(validate("listApps", &json!({"role":"button"})).is_err());
        // --idle-wait-ms bounds only the wait for the person to pause, on requests that need the foreground.
        assert!(validate("click", &json!({"restoreWindow":true,"idleWaitMs":600000})).is_ok());
        assert!(validate("pasteText", &json!({"idleWaitMs":0})).is_ok());
        assert!(validate("click", &json!({"restoreWindow":true,"idleWaitMs":600001})).is_err());
        // A background action waits for the person to stop typing in its app, up to this limit; a read never waits.
        assert!(validate("click", &json!({"idleWaitMs":1000})).is_ok());
        // --timeout-ms is that limit too when no postcondition is asked for; a read without a wait has no use for it.
        assert!(validate("typeText", &json!({"text":"x","timeoutMs":1000})).is_ok());
        assert!(validate("getAppState", &json!({"timeoutMs":1000})).is_err());
        assert!(validate("getAppState", &json!({"idleWaitMs":1000})).is_err());
        assert_eq!(foreground::DEFAULT_WAIT, std::time::Duration::from_secs(90));
    }
    #[test]
    fn waits_for_control_not_window_title_and_never_repeats_action() {
        let mut methods = Vec::new();
        let r = execute(request("click", json!({"waitFor":"Ready","timeoutMs":1000,"match":"Done"})), |q| {
            methods.push(q["method"].as_str().unwrap().to_owned());
            assert!(q["params"].get("waitFor").is_none());
            if methods.len() == 1 {
                let mut s = snapshot("Window: Ready\n0 window");
                s["result"]["action"] = json!({"verification":{"state":"verified"}}); Ok(s)
            } else {
                assert_eq!(q["params"]["windowId"], 23);
                Ok(snapshot("0 window\n8 text Ready\n9 text Done"))
            }
        }).unwrap();
        assert_eq!(methods, ["click","getAppState"]);
        assert_eq!(r["result"]["postcondition"]["state"], "met");
        assert_eq!(r["result"]["action"]["verification"]["scope"], "element");
    }
    #[test]
    fn verified_element_does_not_hide_a_failed_file_condition() {
        let missing = crate::test_common::test_dir::root().join(format!("shifu-not-created-{}", std::process::id()));
        let r = execute(request("setValue", json!({"expectPath":missing,"timeoutMs":0})), |_| {
            let mut s = snapshot("0 text field new.txt");
            s["result"]["action"] = json!({"verification":{"state":"verified"}}); Ok(s)
        }).unwrap();
        assert_eq!(r["ok"], false);
        assert_eq!(r["error"]["code"], "postcondition_timeout");
        assert_eq!(r["result"]["action"]["verification"]["state"], "verified");
    }
    #[test]
    fn stops_on_permission_error_without_retry() {
        let mut calls = 0;
        let r = execute(request("getAppState", json!({"waitFor":"Ready"})), |_| {
            calls += 1; Ok(json!({"ok":false,"error":{"code":"permission_denied"}}))
        }).unwrap();
        assert_eq!(calls, 1); assert_eq!(r["error"]["code"], "permission_denied");
    }
    fn restoring_helper() -> Value {
        json!({"ok":true,"result":{"supports":{"input":{"foregroundRestore":true}}}})
    }
    #[test]
    fn foreground_waits_for_the_person_and_never_sends_while_they_are_active() {
        use foreground::{Mode, test_gate};
        for (gate, code) in [(test_gate(Mode::WhenIdle, vec![1.0]), "user_active"), (test_gate(Mode::Never, vec![1000.0]), "foreground_disabled")] {
            // A copy, cut or paste shortcut reaches the clipboard as paste-text does, in any order of its parts.
            for (method, options) in [("click", json!({"restoreWindow":true,"elementIndex":1,"timeoutMs":0})), ("pasteText", json!({"text":"x","timeoutMs":0})),
                ("hotkey", json!({"key":"cmd+v","timeoutMs":0})), ("pressKey", json!({"key":"C+Command","timeoutMs":0})), ("hotkey", json!({"key":"CmdOrCtrl+X","timeoutMs":0}))] {
                let mut sent = vec![];
                let r = execute_gated(request(method, options), &gate, |q, _| {
                    if q["method"] == "handshake" { return Ok(restoring_helper()); }
                    sent.push(q["method"].clone()); Ok(snapshot("0 window"))
                }).unwrap();
                assert_eq!(r["error"]["code"], code, "{method}");
                assert!(sent.is_empty(), "{method}: {sent:?}");
                assert_eq!(r["result"]["recovery"]["automaticRetry"], false);
            }
        }
        let idle = test_gate(Mode::WhenIdle, vec![30.0]);
        let r = execute_gated(request("click", json!({"restoreWindow":true,"elementIndex":1})), &idle, |q, _| {
            if q["method"] == "handshake" { return Ok(restoring_helper()); }
            Ok(json!({"ok":true,"result":{"action":{"targetWindowId":1}}}))
        }).unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["result"]["foregroundGate"]["idleSeconds"], 30.0);
        assert!(r["result"]["foregroundGate"]["admittedAt"].is_null());
    }
    /// Starting the relay can take seconds: input the person made meanwhile is theirs, not the agent's.
    #[test]
    fn the_agents_own_input_counts_from_the_check_just_before_the_write() {
        let dir = crate::test_common::test_dir::TestDir::new("computer-own-input");
        let clock = dir.join("foreground-input.json");
        // Away for 100 s when the command starts; at the write, last seen 30 s ago.
        let gate = foreground::Gate { clock: Some(clock.clone()), ..foreground::test_gate(foreground::Mode::WhenIdle, vec![100.0, 30.0]) };
        let r = execute_gated(request("click", json!({"restoreWindow":true,"elementIndex":1})), &gate, |q, gate| {
            if let Some(refusal) = gate.refusal(&q) { return Ok(refusal); }
            Ok(if q["method"] == "handshake" { restoring_helper() } else { json!({"ok":true,"result":{"action":{"targetWindowId":1}}}) })
        }).unwrap();
        assert_eq!((&r["ok"], &r["result"]["foregroundGate"]["idleSeconds"]), (&json!(true), &json!(30.0)), "{r}");
        let own: foreground::OwnInput = serde_json::from_slice(&std::fs::read(&clock).unwrap()).unwrap();
        assert!((own.from - own.person_last_input - 30.0).abs() < 0.01, "{own:?}");
    }
    /// `execute` with the typing question on, as outside tests.
    fn execute_typing(request: Value, mut call: impl FnMut(Value) -> Result<Value, String>) -> Result<Value, String> {
        let gate = foreground::Gate { typing_wait: true, ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
        execute_gated(request, &gate, |r, _| call(r))
    }
    fn typing_state(typing: bool) -> Value {
        if typing { json!({"ok":true,"result":{"pid":45,"typing":true,"secondsSinceKey":2.5,"typingWindowSeconds":3}}) }
        else { json!({"ok":true,"result":{"pid":45,"typing":false,"typingWindowSeconds":3}}) }
    }
    #[test]
    fn an_action_waits_before_it_is_sent_while_the_person_types_then_goes_once() {
        // A real half-second wait before the click (typing 2.5 s ago), with only 200 ms to see its result after.
        let gate = foreground::Gate { mode: foreground::Mode::WhenIdle, idle_seconds: foreground::DEFAULT_IDLE_SECONDS,
            person_idle: Box::new(|| Some(100.0)), sleep: Box::new(std::thread::sleep), clock: None, stop: Box::new(|| false), typing_wait: true,
            screen_locked: Box::new(|| None), in_desktop_session: || true, admitted: Default::default() };
        let mut methods = Vec::new();
        let r = execute_gated(request("click", json!({"elementIndex":1,"idleWaitMs":5000,"waitFor":"Ready","timeoutMs":200})), &gate, |q, _| {
            let method = q["method"].as_str().unwrap().to_owned();
            methods.push(method.clone());
            match method.as_str() {
                "typingState" => {
                    // Only the app is asked about, and the question carries no stop generation.
                    assert_eq!(q["params"], json!({"app":"test"}));
                    Ok(typing_state(methods.len() == 1))
                }
                "click" => { let mut s = snapshot("0 window"); s["result"]["action"] = json!({"targetWindowId":23}); Ok(s) }
                _ => Ok(snapshot("0 window\n8 text Ready")),
            }
        }).unwrap();
        assert_eq!(methods, ["typingState", "typingState", "click", "getAppState"]);
        assert_eq!(r["result"]["postcondition"]["state"], "met", "{r}");
        assert!(r["result"]["typingPause"]["waitedMs"].as_u64().unwrap() >= 500);
    }
    #[test]
    fn an_action_is_not_sent_while_the_person_keeps_typing() {
        let mut methods = Vec::new();
        let r = execute_typing(request("typeText", json!({"text":"hello","idleWaitMs":2000})), |q| {
            methods.push(q["method"].as_str().unwrap().to_owned());
            Ok(typing_state(true))
        }).unwrap();
        assert_eq!(r["error"]["code"], "user_active");
        assert_eq!(r["result"]["foregroundGate"]["reason"], "typing");
        assert_eq!(r["result"]["recovery"]["nextStep"], "wait");
        assert!(methods.len() > 1 && methods.iter().all(|m| m == "typingState"), "{methods:?}");
    }
    #[test]
    fn typing_that_starts_after_the_wait_refuses_the_action_outright() {
        // Not typing when asked; typing by the time the helper has read the window: refused, nothing sent, and not
        // sent again.
        let mut methods = Vec::new();
        let r = execute_typing(request("typeText", json!({"text":"hello","idleWaitMs":60000})), |q| {
            methods.push(q["method"].as_str().unwrap().to_owned());
            Ok(if q["method"] == "typingState" { typing_state(false) }
               else { json!({"ok":false,"error":{"code":"user_active","message":"typing","reason":"typing","secondsSinceKey":"0.30","typingWindowSeconds":"3"}}) })
        }).unwrap();
        assert_eq!(methods, ["typingState", "typeText"]);
        assert_eq!(r["error"]["code"], "user_active");
        assert_eq!(r["result"]["foregroundGate"]["reason"], "typing");
        assert_eq!(r["result"]["foregroundGate"]["secondsSinceKey"], 0.3);
        assert_eq!(r["result"]["recovery"]["nextStep"], "observe");
        assert_eq!(r["result"]["recovery"]["actionReported"], false);
    }
    #[test]
    fn a_foreground_request_waits_for_idle_not_typing_and_a_typing_refusal_is_not_the_helpers_input() {
        let clock = crate::test_common::test_dir::root().join(format!("shifu-typing-clock-{}", std::process::id()));
        let _ = std::fs::remove_file(&clock);
        let gate = foreground::Gate { clock: Some(clock.clone()), ..foreground::test_gate(foreground::Mode::WhenIdle, vec![30.0]) };
        let mut methods = Vec::new();
        let r = execute_gated(request("pasteText", json!({"text":"x"})), &gate, |q, _| {
            methods.push(q["method"].as_str().unwrap().to_owned());
            Ok(json!({"ok":false,"error":{"code":"user_active","message":"typing","reason":"typing","secondsSinceKey":"0.10"}}))
        }).unwrap();
        // The idle gate (10 s without any input) covers typing: no typing question.
        assert_eq!(methods, ["pasteText"]);
        assert_eq!(r["result"]["foregroundGate"]["reason"], "typing", "the refusal keeps its own details");
        assert!(!clock.exists(), "the person's keys were taken for the helper's");
    }
    #[test]
    fn a_read_that_used_up_its_wait_is_not_given_another() {
        let mut calls = 0;
        let r = execute(request("getAppState", json!({"waitFor":"Ready","timeoutMs":150})), |_| {
            calls += 1;
            std::thread::sleep(Duration::from_millis(200));
            Ok(snapshot("0 window"))
        }).unwrap();
        assert_eq!((r["error"]["code"].as_str(), calls), (Some("postcondition_timeout"), 1));
        assert!(r["result"]["postcondition"]["elapsedMs"].as_u64().unwrap() >= 200);
    }
    #[test]
    fn helpers_that_cannot_restore_the_desktop_get_no_foreground_request() {
        let mut sent = 0;
        let r = execute(request("click", json!({"restoreWindow":true,"elementIndex":1})), |q| {
            if q["method"] == "handshake" { return Ok(json!({"ok":true,"result":{"supports":{"input":{}}}})); }
            sent += 1; Ok(snapshot("0 window"))
        }).unwrap();
        assert_eq!(r["error"]["code"], "feature_unsupported");
        assert_eq!(sent, 0);
    }
    #[test]
    fn foreground_fallback_is_skipped_while_the_person_works() {
        let gate = foreground::test_gate(foreground::Mode::WhenIdle, vec![0.5]);
        let r = execute_gated(request("getAppState", json!({"waitFor":"body","timeoutMs":20,"foregroundFallback":true})), &gate, |q, _| {
            if q["method"] == "handshake" { return Ok(restoring_helper()); }
            assert_ne!(q["params"]["briefForeground"], true);
            Ok(snapshot("0 window"))
        }).unwrap();
        assert_eq!(r["result"]["postcondition"]["foregroundFallbackUsed"], false);
        assert_eq!(r["result"]["postcondition"]["foregroundFallbackSkipped"], "user_active");
    }
    #[test]
    fn fallback_is_explicit_once_and_only_reads() {
        let mut calls = 0;
        let r = execute(request("getAppState", json!({"waitFor":"body","timeoutMs":20,"foregroundFallback":true})), |q| {
            if q["method"] == "handshake" { return Ok(restoring_helper()); }
            calls += 1;
            assert_eq!(q["method"], "getAppState");
            if q["params"]["briefForeground"] == true { Ok(snapshot("2 text body")) }
            else { Ok(snapshot("0 window")) }
        }).unwrap();
        assert_eq!(r["result"]["postcondition"]["state"], "met");
        assert_eq!(r["result"]["postcondition"]["foregroundFallbackUsed"], true);
        assert_eq!(calls, 2);
    }
    /// What the command gets, and which requests it made, when the first step `at` gets `refusal` instead of an answer.
    fn refused_at(request: Value, at: &str, refusal: &Value) -> (Value, Vec<String>) {
        let mut methods: Vec<String> = Vec::new();
        let answer = execute_typing(request, |q| {
            let method = if q["params"]["briefForeground"] == true { "briefForeground" } else { q["method"].as_str().unwrap() };
            // `listWindows` before the action is a step of its own.
            let step = if method == "listWindows" && !methods.contains(&"click".into()) { "windowsBefore" } else { method };
            methods.push(step.into());
            if step == at { return Ok(refusal.clone()); }
            Ok(match method {
                "handshake" => json!({"ok":true,"result":{"supports":{"input":{"foregroundRestore":true},"windows":{"offscreenDiscovery":true}}}}),
                "typingState" => typing_state(false),
                "listWindows" => json!({"ok":true,"result":{"app":{"pid":42},"windows":[]}}),
                "click" => { let mut s = snapshot("0 window"); s["result"]["action"] = json!({"targetWindowId":23}); s }
                _ => snapshot("0 window"),
            })
        }).unwrap();
        (answer, methods)
    }

    fn locked(state: Option<bool>) -> Value {
        foreground::Gate { screen_locked: Box::new(move || state), in_desktop_session: || false, ..foreground::test_gate(foreground::Mode::WhenIdle, vec![]) }
            .refusal(&json!({"method":"getAppState","params":{}})).unwrap()
    }

    #[test]
    fn a_step_that_is_not_sent_ends_the_command_and_never_hides_an_action_that_ran() {
        let revoked = json!({"ok":false,"error":{"code":"grant_revoked","message":"nothing was sent"},
            "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop","message":"nothing was sent"}}});
        let click = || request("click", json!({"elementIndex":1,"waitFor":"Ready","waitForWindow":"Done","timeoutMs":1000}));
        let steps = ["handshake", "typingState", "windowsBefore", "click", "listWindows", "getAppState"];
        for refusal in [locked(Some(true)), locked(None), not_sent(), not_written("relay_unavailable", "The helper did not start: reason"), revoked] {
            let code = refusal["error"]["code"].clone();
            for (n, at) in steps.iter().enumerate() {
                let (r, methods) = refused_at(click(), at, &refusal);
                assert_eq!(methods, steps[..=n], "{at}, {code}: {r}");
                let told = r.to_string();
                if n < 4 {
                    // Up to the click itself: the refusal is the answer, and it says that nothing was sent.
                    assert_eq!((&r["error"], &r["result"]["notSent"] == true), (&refusal["error"], *at == "typingState" || refusal["result"]["notSent"] == true), "{at}: {r}");
                    assert!(r["result"]["action"].is_null(), "{r}");
                    continue;
                }
                // After it: the receipt, why it was not observed, and nothing that reads as if the click had not gone.
                assert_eq!((&r["result"]["action"]["targetWindowId"], &r["result"]["recovery"]["actionReported"]), (&json!(23), &json!(true)), "{at}: {r}");
                assert_eq!(r["result"]["postcondition"], json!({"state":"observation_failed"}), "{r}");
                assert!(r["error"]["message"].as_str().unwrap().contains("动作已经发出"), "{r}");
                for lie in ["notSent", "nothing was sent", "什么都没有", "未发送"] { assert!(!told.contains(lie), "{at}: {r}"); }
                if code == "grant_revoked" { assert_eq!((&r["error"]["code"], &r["result"]["recovery"]["nextStep"]), (&code, &json!("stop"))); }
                else {
                    let next = if refusal == locked(None) { "stop" } else { "observe" };
                    assert_eq!((&r["error"]["code"], &r["error"]["reason"], &r["result"]["recovery"]["nextStep"]), (&json!("observation_failed"), &code, &json!(next)));
                    assert_eq!(told.contains("重启 Mac"), next == "stop", "{r}");
                }
                if code == "relay_unavailable" { assert!(told.contains("The helper did not start: reason"), "{r}"); }
            }
            // A read: what it was refused for, and only that the rest did not happen. The poll that may bring the window
            // forward is not made again in the background.
            if code == "grant_revoked" { continue; }
            let (r, methods) = refused_at(request("getAppState", json!({"waitFor":"Ready","timeoutMs":20,"foregroundFallback":true})), "briefForeground", &refusal);
            assert_eq!((methods.iter().filter(|m| *m == "briefForeground").count(), methods.last().unwrap().as_str()), (1, "briefForeground"));
            assert_eq!((&r["error"]["code"], &r["result"]["recovery"]["nextStep"]), (&code, &refusal["result"]["recovery"]["nextStep"]), "{r}");
            for lie in ["notSent", "什么都没有", "未发送"] { assert!(!r.to_string().contains(lie), "{r}"); }
        }
    }
    #[test]
    fn window_not_ready_can_appear_but_actions_are_not_retried_on_error() {
        let mut calls = 0;
        let r = execute(request("getAppState", json!({"waitFor":"Ready","timeoutMs":1000})), |_| {
            calls += 1;
            if calls == 1 { Ok(json!({"ok":false,"error":{"code":"window_not_found"}})) }
            else { Ok(snapshot("9 text Ready")) }
        }).unwrap();
        assert_eq!(r["ok"], true); assert_eq!(calls, 2);
        let mut calls = 0;
        let r = execute(request("click", json!({"waitFor":"Ready"})), |_| {
            calls += 1; Ok(json!({"ok":false,"error":{"code":"window_not_found"}}))
        }).unwrap();
        assert_eq!(r["ok"], false); assert_eq!(calls, 1);
    }
    #[test]
    fn fallback_keeps_waiting_after_single_foreground_read() {
        let mut calls = 0;
        let mut foreground = 0;
        let r = execute(request("getAppState", json!({"waitFor":"Ready","timeoutMs":2000,"foregroundFallback":true})), |q| {
            if q["method"] == "handshake" { return Ok(restoring_helper()); }
            calls += 1;
            if q["params"]["briefForeground"] == true { foreground += 1; }
            // Ready only appears after the single foreground read, so the result does not depend on scheduler timing.
            Ok(snapshot(if foreground >= 1 && calls >= 3 {"3 text Ready"} else {"0 window"}))
        }).unwrap();
        assert_eq!(r["ok"], true); assert_eq!(foreground, 1);
    }
    #[test]
    fn transport_failure_keeps_action_receipt() {
        let mut calls = 0;
        let r = execute(request("click", json!({"waitFor":"Ready","timeoutMs":300})), |_| {
            calls += 1;
            if calls > 1 { return Err("connection lost".into()); }
            let mut s = snapshot("0 window");
            s["result"]["action"] = json!({"targetWindowId":23}); Ok(s)
        }).unwrap();
        assert_eq!(r["ok"], false);
        assert_eq!(r["error"]["code"], "observation_failed");
        assert_eq!(r["result"]["action"]["targetWindowId"], 23);
        assert_eq!(calls, 2);
    }
    #[test]
    fn gone_needs_complete_tree() {
        for truncated in [true, false] {
            let r = execute(request("getAppState", json!({"waitForGone":"Loading","timeoutMs":0})), |_| {
                let mut s = snapshot("0 window"); s["result"]["snapshot"]["truncation"] = json!({"truncated":truncated,"maxDepthReached":false}); Ok(s)
            }).unwrap();
            assert_eq!(r["ok"], !truncated);
            assert_eq!(r["result"]["postcondition"]["state"], if truncated {"timeout"} else {"met"});
        }
    }
    #[test]
    fn gone_rejects_present_empty_or_incomplete_observation() {
        for (tree, truncation) in [
            ("0 window\n2 text Loading", json!({"truncated":false,"maxDepthReached":false})),
            ("", json!({"truncated":false,"maxDepthReached":false})),
            ("0 window", json!(null)),
            ("0 window", json!({"truncated":false,"maxDepthReached":true})),
            ("0 window", json!({"truncated":true,"maxDepthReached":false})),
        ] {
            let r = execute(request("getAppState", json!({"waitForGone":"Loading","timeoutMs":0})), |_| {
                let mut s = snapshot(tree); s["result"]["snapshot"]["truncation"] = truncation.clone(); Ok(s)
            }).unwrap();
            assert_eq!(r["ok"], false, "{tree}: {truncation}");
        }
    }
    #[test]
    fn path_check_failure_preserves_action() {
        let parent = crate::test_common::test_dir::root().join(format!("shifu-observation-file-{}", std::process::id()));
        std::fs::write(&parent, "fixture").unwrap();
        let path = parent.join("child");
        assert_eq!(std::fs::symlink_metadata(&path).unwrap_err().kind(), std::io::ErrorKind::NotADirectory);
        let r = execute(request("click", json!({"expectPath":path,"timeoutMs":0})), |_| {
            let mut s = snapshot("0 window"); s["result"]["action"] = json!({"targetWindowId":23}); Ok(s)
        }).unwrap();
        std::fs::remove_file(parent).unwrap();
        assert_eq!(r["error"]["code"], "observation_failed");
        assert_eq!(r["result"]["postcondition"]["state"], "observation_failed");
        assert_eq!(r["result"]["action"]["targetWindowId"], 23);
        assert_eq!(r["result"]["action"]["taskCompletion"], "not_checked");
    }
    #[test]
    fn text_postcondition_cannot_use_another_explicit_window() {
        for selector in [json!({"windowId":23}), json!({"windowIndex":0})] {
            for condition in [json!({"waitFor":"Ready"}), json!({"waitForGone":"Loading"})] {
                let mut options = json!({"timeoutMs":0});
                options.as_object_mut().unwrap().extend(selector.as_object().unwrap().clone());
                options.as_object_mut().unwrap().extend(condition.as_object().unwrap().clone());
                let mut calls = 0;
                let r = execute(request("click", options), |_| {
                    calls += 1;
                    let mut s = snapshot("0 window\n8 text Ready");
                    s["result"]["snapshot"]["window"]["id"] = json!(24);
                    s["result"]["snapshot"]["truncation"] = json!({"truncated":false,"maxDepthReached":false});
                    s["result"]["action"] = json!({"targetWindowId":23});
                    Ok(s)
                }).unwrap();
                assert_eq!(r["ok"], false, "{selector}: {condition}");
                assert_eq!(r["error"]["code"], "observation_failed");
                assert_eq!(r["result"]["postcondition"]["state"], "observation_failed");
                assert_eq!(r["result"]["action"]["targetWindowId"], 23);
                assert_eq!(r["result"]["snapshot"]["window"]["id"], 24);
                assert_eq!(calls, 1);
            }
        }
    }
    #[test]
    fn window_change_preserves_file_conditions_and_app_scoped_text_wait() {
        let missing = crate::test_common::test_dir::root().join(format!("shifu-not-created-window-condition-{}", std::process::id()));
        for options in [json!({"windowId":23,"expectMissingPath":missing,"timeoutMs":0}), json!({"waitFor":"Ready","timeoutMs":0})] {
            let r = execute(request("click", options), |_| {
                let mut s = snapshot("0 window\n8 text Ready");
                s["result"]["snapshot"]["window"]["id"] = json!(24);
                s["result"]["action"] = json!({"targetWindowId":23});
                Ok(s)
            }).unwrap();
            assert_eq!(r["ok"], true);
            assert_eq!(r["result"]["postcondition"]["state"], "met");
        }
    }
    #[test]
    fn new_observation_requests_need_a_helper_that_knows_them() {
        for (method, params, capability) in [
            ("getDesktopState", json!({}), "desktopState"),
            ("zoom", json!({"windowId":1,"x":0,"y":0,"width":5,"height":5}), "zoom"),
            ("getAppState", json!({"elementFrames":true}), "screenshotPixelFrames"),
            ("click", json!({"x":1,"y":2,"captureId":"cap_1"}), "captureId"),
        ] {
            let mut sent = Vec::new();
            let r = execute(json!({"id":1,"method":method,"params":params}), |q| {
                sent.push(q["method"].as_str().unwrap().to_owned());
                Ok(json!({"ok":true,"result":{"supports":{"observation":{"screenshot":true},"actions":{"click":true}}}}))
            }).unwrap();
            assert_eq!(r["error"]["code"], "feature_unsupported", "{capability}");
            assert_eq!(sent, ["handshake"], "{capability}: the target request must not reach an old helper");
        }
        let mut sent = Vec::new();
        let r = execute(json!({"id":1,"method":"click","params":{"app":"x","x":1,"y":2,"captureId":"cap_1"}}), |q| {
            sent.push(q["method"].as_str().unwrap().to_owned());
            if q["method"] == "handshake" { return Ok(json!({"ok":true,"result":{"supports":{"actions":{"captureId":true}}}})); }
            assert_eq!(q["params"]["captureId"], "cap_1");
            Ok(json!({"ok":false,"error":{"code":"stale_capture","message":"window 9 now covers (1, 2)"}}))
        }).unwrap();
        assert_eq!(sent, ["handshake", "click"]);
        assert_eq!(r["error"]["code"], "stale_capture");
        assert_eq!(r["result"]["recovery"]["nextStep"], "observe");
        assert_eq!(r["result"]["recovery"]["automaticRetry"], false);
    }

    #[test]
    fn a_refused_foreground_pixel_fallback_points_to_the_background_path() {
        let r = execute(json!({"id":1,"method":"click","params":{"app":"x","elementIndex":3,"restoreWindow":true}}), |q| {
            if q["method"] == "handshake" { return Ok(json!({"ok":true,"result":{"supports":{"input":{"foregroundRestore":true}}}})); }
            Ok(json!({"ok":false,"error":{"code":"pixel_fallback_needs_background","message":"retry without --restore-window"}}))
        }).unwrap();
        assert_eq!(r["error"]["code"], "pixel_fallback_needs_background");
        assert_eq!(r["result"]["recovery"]["nextStep"], "use_background");
    }
    #[test]
    fn display_zoom_without_grants_points_to_window_capture() {
        let r = execute(request("zoom", json!({"display":1,"x":0,"y":0,"width":10,"height":10})), |q| {
            if q["method"] == "handshake" { return Ok(json!({"ok":true,"result":{"supports":{"observation":{"zoom":true,"displayZoom":false}}}})); }
            Ok(json!({"ok":false,"error":{"code":"needs_grants","message":"display zoom is off","recovery":"window_capture"}}))
        }).unwrap();
        assert_eq!(r["error"]["code"], "needs_grants");
        assert_eq!(r["error"]["recovery"], "window_capture");
        assert_eq!(r["result"]["recovery"]["nextStep"], "window_capture");
    }
    #[test]
    fn a_menu_bar_zoom_goes_only_to_a_helper_that_reports_it() {
        // A helper from before the strip, or a caller whose grant leaves it out (the relay reports false then): the
        // zoom is not sent.
        for surfaces in [json!({}), json!({"menubar":false})] {
            let mut sent = Vec::new();
            let r = execute(request("zoom", json!({"menubar":true})), |q| {
                sent.push(q["method"].as_str().unwrap().to_owned());
                Ok(json!({"ok":true,"result":{"supports":{"observation":{"zoom":true},"surfaces":surfaces}}}))
            }).unwrap();
            assert_eq!((r["error"]["code"].clone(), r["result"]["unsupported"].clone()), (json!("feature_unsupported"), json!("surfaces.menubar")));
            assert_eq!(sent, ["handshake"]);
        }
        let mut sent = Vec::new();
        let r = execute(request("zoom", json!({"menubar":true})), |q| {
            sent.push(q["method"].as_str().unwrap().to_owned());
            if q["method"] == "handshake" { return Ok(json!({"ok":true,"result":{"supports":{"observation":{"zoom":true},"surfaces":{"menubar":true}}}})); }
            assert_eq!(q["params"]["menubar"], true);
            Ok(json!({"ok":true,"result":{"screenshot":{"menubar":true}}}))
        }).unwrap();
        assert_eq!((r["ok"].clone(), sent), (json!(true), vec!["handshake".to_string(), "zoom".to_string()]));
    }
    #[test]
    fn every_read_inside_a_wait_may_be_discarded() {
        // A failed wait returns only an error: none of its reads may become the baseline of what the caller saw.
        let mut seen = Vec::new();
        let r = execute(request("getAppState", json!({"waitFor":"Ready","timeoutMs":250})), |q| {
            if q["method"] == "handshake" { return Ok(json!({"ok":true,"result":{"supports":{}}})); }
            seen.push(q["params"]["mayDiscard"].clone());
            Ok(json!({"ok":true,"result":{"snapshot":{"window":{"id":9},"treeText":"0 AXWindow Busy"}}}))
        }).unwrap();
        assert_eq!(r["error"]["code"], "postcondition_timeout");
        assert!(seen.len() >= 2, "{seen:?}");
        assert!(seen.iter().all(|flag| *flag == json!(true)), "{seen:?}");
        let mut plain = Vec::new();
        execute(request("getAppState", json!({})), |q| {
            if q["method"] != "handshake" { plain.push(q["params"].get("mayDiscard").cloned()); }
            Ok(json!({"ok":true,"result":{"snapshot":{"window":{"id":9},"treeText":""}}}))
        }).unwrap();
        assert_eq!(plain, [None]);
    }
    #[test]
    fn stopped_drag_reports_an_unknown_effect_and_asks_to_observe() {
        let r = execute(request("drag", json!({"fromX":1,"fromY":2,"toX":3,"toY":4,"captureId":"cap_1"})), |q| {
            if q["method"] == "handshake" { return Ok(json!({"ok":true,"result":{"supports":{"actions":{"captureId":true}}}})); }
            Ok(json!({"ok":false,"error":{"code":"stale_capture","message":"released short","effect":"unknown"}}))
        }).unwrap();
        assert_eq!(r["error"]["effect"], "unknown");
        assert_eq!(r["result"]["recovery"]["nextStep"], "observe");
    }
    #[test]
    fn filtered_reads_keep_only_the_frames_of_rows_shown() {
        let r = execute(request("getAppState", json!({"match":"保存"})), |_| {
            let mut s = snapshot("0 window\n\t17 button 保存\n\t28 button 取消");
            s["result"]["snapshot"]["elementFrames"] = json!({"space":"screenshot","frames":{"0":[0,0,10,10],"17":[1,2,3,4],"28":[5,6,7,8]}});
            Ok(s)
        }).unwrap();
        assert_eq!(r["result"]["snapshot"]["elementFrames"]["frames"], json!({"17":[1,2,3,4]}));
        assert_eq!(r["result"]["snapshot"]["elementFrames"]["space"], "screenshot");
    }
    #[test]
    fn element_frames_survive_waiting_polls() {
        let mut calls = 0;
        execute(request("click", json!({"elementIndex":1,"elementFrames":true,"waitFor":"Ready","timeoutMs":1000})), |q| {
            if q["method"] == "handshake" { return Ok(json!({"ok":true,"result":{"supports":{"observation":{"screenshotPixelFrames":true}}}})); }
            calls += 1;
            assert_eq!(q["params"]["elementFrames"], true);
            if calls == 1 { let mut s = snapshot("0 window"); s["result"]["action"] = json!({"targetWindowId":23}); Ok(s) }
            else { Ok(snapshot("0 window\n1 text Ready")) }
        }).unwrap();
        assert_eq!(calls, 2);
    }
    #[test]
    fn rejects_conflicting_text_conditions() {
        assert!(validate("getAppState", &json!({"waitFor":"Ready","waitForGone":"Ready"})).is_err());
    }
    #[test]
    fn recovery_advice_preserves_error_and_never_replays_input() {
        for (code, next) in [("permission_denied", "check_permissions"), ("window_not_focused", "observe"), ("transport_error", "observe"), ("app_blocked", "stop"), ("invalid_argument", "stop"),
            ("display_capture_not_actionable", "observe")] {
            let error = json!({"code":code,"message":"original cause"});
            let mut calls = 0;
            let r = execute(request("click", json!({})), |_| {
                calls += 1;
                Ok(json!({"ok":false,"error":error.clone()}))
            }).unwrap();
            assert_eq!(r["error"], error);
            assert_eq!(r["result"]["recovery"]["automaticRetry"], false);
            assert_eq!(r["result"]["recovery"]["actionReported"], false);
            assert_eq!(r["result"]["recovery"]["nextStep"], next);
            assert_eq!(calls, 1);
        }
        let r = execute(request("click", json!({"waitFor":"Ready","timeoutMs":0})), |_| {
            let mut s = snapshot("0 window");
            s["result"]["action"] = json!({"targetWindowId":23});
            Ok(s)
        }).unwrap();
        assert_eq!(r["error"]["code"], "postcondition_timeout");
        assert_eq!(r["result"]["recovery"]["actionReported"], true);
        assert_eq!(r["result"]["recovery"]["nextStep"], "observe");
        assert_eq!(r["result"]["action"]["targetWindowId"], 23);
        let success = execute(request("getAppState", json!({})), |_| Ok(snapshot("0 window"))).unwrap();
        assert!(success["result"].get("recovery").is_none());
    }
    #[test]
    fn a_grant_refusal_keeps_the_relays_advice_unless_an_action_already_ran() {
        let refusal = json!({"ok":false,"error":{"code":"grant_required","message":"waiting"},
            "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"wait_for_approval","message":"waiting"}}});
        let r = execute(request("getAppState", json!({})), |_| Ok(refusal.clone())).unwrap();
        assert_eq!(r["result"]["recovery"]["nextStep"], "wait_for_approval");
        // The click ran; the grant was revoked before the wait's next poll: the receipt stands.
        let mut calls = 0;
        let r = execute(request("click", json!({"waitFor":"Ready","timeoutMs":1000})), |_| {
            calls += 1;
            if calls == 1 { let mut s = snapshot("0 window"); s["result"]["action"] = json!({"targetWindowId":23}); return Ok(s); }
            Ok(json!({"ok":false,"error":{"code":"grant_revoked","message":"nothing was sent"},
                "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop","message":"nothing was sent"}}}))
        }).unwrap();
        assert_eq!(r["result"]["action"]["targetWindowId"], 23);
        assert_eq!(r["result"]["recovery"]["actionReported"], true, "{r}");
        assert_eq!(r["result"]["recovery"]["nextStep"], "stop");
    }

    #[test]
    fn rejects_invalid_or_ignored_options() {
        for (method, params) in [
            ("getAppState",json!({"limit":0})),
            ("getAppState",json!({"waitFor":""})),
            ("getAppState",json!({"timeoutMs":30001,"waitFor":"x"})),
            ("getAppState",json!({"timeoutMs":100})),
            ("click",json!({"foregroundFallback":true,"waitFor":"x"})),
            ("listApps",json!({"match":"x"})),
            ("getAppState",json!({"expectPath":"relative/path"})),
        ] { assert!(validate(method,&params).is_err(), "{method}: {params}"); }
    }
}
