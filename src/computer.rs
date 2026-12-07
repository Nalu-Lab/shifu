//! CLI boundary for Shifu's independent macOS computer-use helper.
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::Read;

#[cfg(target_os = "macos")]
mod runtime;
mod guide;
mod observation;
pub(crate) mod foreground;

pub const HELP: &str = "shifu computer — 操作本机窗口，不依赖 Orca

  doctor [--json]               检查辅助程序、签名和系统权限，不打开授权框
  guide [--json]
  install                       把 Shifu 自带的辅助程序装到 ~/Applications（首次操作时也会自动装）
  capabilities / list-apps / permissions / stop
  list-windows --app <bundle-id|pid:PID|应用名>
  get-app-state --app <应用> [--window-id ID] [--no-screenshot]
    [--match 文字] [--role 类型[,类型]] [--within 控件索引] [--ancestors] [--limit 数量] [--wait-for 控件文字] [--wait-for-gone 控件文字] [--timeout-ms 5000]
    [--wait-for-enabled 控件文字] [--wait-for-window 窗口标题]
    [--screenshot-format png|jpeg] [--screenshot-scale 比例] [--screenshot-max-edge 像素]
    [--foreground-fallback]
  get-desktop-state [--display ID] [--no-screenshot] [截图选项]   各显示器、前台应用和在屏窗口（不含密码管理器；显示器截图暂未开放）
  zoom --app <应用> --window-id ID --x X --y Y --width 宽 --height 高 [--screenshot-format png|jpeg]
                                窗口局部点的区域，按原生分辨率裁图
  zoom --display ID --x X --y Y --width 宽 --height 高   显示器上的区域（暂未开放，返回 needs_grants）
  click --app <应用> --element-index N
  click --app <应用> --x X --y Y [--capture-id 截图的 captureId]
  set-value --app <应用> --element-index N --value <文字>
  type-text / paste-text --app <应用> --text <文字>
  press-key / hotkey --app <应用> --key <Return|CmdOrCtrl+A>
  scroll --app <应用> --element-index N --direction <up|down|left|right>
  drag --app <应用> --from-element-index N --to-element-index N

所有操作返回 JSON；截图保存为本地文件。先读窗口再使用返回的控件索引。
--text-stdin / --value-stdin 从标准输入读文字。--session 指定独立操作上下文。
--full-tree 要求动作返回完整控件树；默认可返回基于上次完整快照的变化。
--element-frames 给每个控件附上它在本次截图里的像素框 [x,y,宽,高]（snapshot.elementFrames）。
坐标点击、滚动、拖拽加 --capture-id：截图 60 秒内只能用一次；窗口移动或被新窗口挡住时不发送，返回 stale_capture。
--match / --limit 缩小控件输出，保留原索引。--role 只留某类控件（如 button，或 'text field,link'）；
--within 只读某个控件及其下级；--ancestors 给命中的控件带上所在的上级。--wait-for 等待控件文字出现。
--wait-for-gone 等待控件文字消失；控件树截断时不会据缺失判成功。
--wait-for-enabled 核对匹配控件的辅助功能可用状态。
--wait-for-window 读取时等匹配的窗口；动作后等刚出现的匹配窗口。
--expect-path / --expect-missing-path 核对绝对路径；超时报告失败，不重做动作。
--foreground-fallback 只在等待读取超时前短暂前台读取一次，再还原原应用；本人在用电脑时跳过。
--background-only 强制只读或对文本框 AXSetValue；拒绝前台恢复、点击、合成输入和剪贴板。
默认后台操作，不切前台、不动鼠标和剪贴板。--restore-window 和 paste-text 会占用前台或剪贴板：
只在本人已有 10 秒没碰键盘鼠标时执行：默认最多等 90 秒（--idle-wait-ms 可改，上限 600000；只给 --timeout-ms 时按它），仍在用才返回 user_active；结束后还原原应用、窗口和鼠标位置。
多步前台流程的中间一步可加 --keep-foreground，暂不还原前台（鼠标仍还原）。
SHIFU_COMPUTER_FOREGROUND=never 或 settings.json 的 \"computer_foreground\": \"never\" 完全禁止前台；
SHIFU_COMPUTER_IDLE_SECONDS / \"computer_idle_seconds\" 调整空闲秒数。
首次使用运行 permissions，由本人在系统设置给 Shifu Computer Use 授权。";

pub const HELP_EN: &str = "shifu computer — operate windows on this Mac, without Orca

  doctor [--json]               check the helper, its signature and system permissions; opens no permission prompt
  guide [--json]
  install                       install the helper Shifu ships into ~/Applications (also done on first use)
  capabilities / list-apps / permissions / stop
  list-windows --app <bundle-id|pid:PID|app name>
  get-app-state --app <app> [--window-id ID] [--no-screenshot]
    [--match text] [--role type[,type]] [--within element-index] [--ancestors] [--limit count] [--wait-for element text] [--wait-for-gone element text] [--timeout-ms 5000]
    [--wait-for-enabled element text] [--wait-for-window window title]
    [--screenshot-format png|jpeg] [--screenshot-scale ratio] [--screenshot-max-edge pixels]
    [--foreground-fallback]
  get-desktop-state [--display ID] [--no-screenshot] [screenshot options]   displays, the frontmost app and on-screen windows (password managers left out; display screenshots are not open yet)
  zoom --app <app> --window-id ID --x X --y Y --width W --height H [--screenshot-format png|jpeg]
                                a region in window points, cropped at native resolution
  zoom --display ID --x X --y Y --width W --height H   a region of a display (not open yet: answers needs_grants)
  click --app <app> --element-index N
  click --app <app> --x X --y Y [--capture-id the screenshot's captureId]
  set-value --app <app> --element-index N --value <text>
  type-text / paste-text --app <app> --text <text>
  press-key / hotkey --app <app> --key <Return|CmdOrCtrl+A>
  scroll --app <app> --element-index N --direction <up|down|left|right>
  drag --app <app> --from-element-index N --to-element-index N

Every action returns JSON; screenshots are saved as local files. Read the window first, then use the element indexes it returns.
--text-stdin / --value-stdin read the text from standard input. --session picks a separate operation context.
--full-tree makes an action return the full element tree; by default it may return the changes since the last full snapshot.
--element-frames adds each element's box in this screenshot's pixels, [x,y,width,height] (snapshot.elementFrames).
Add --capture-id to a coordinate click, scroll or drag: good once, within 60 s of the screenshot; if the window moved or a new window covers the point, nothing is sent and stale_capture is returned.
--match / --limit narrow the element output and keep the original indexes. --role keeps one kind of element (e.g. button, or 'text field,link');
--within reads one element and what is under it; --ancestors adds the parents of matched elements. --wait-for waits for element text to appear.
--wait-for-gone waits for element text to disappear; a truncated element tree never counts as gone.
--wait-for-enabled checks the accessibility enabled state of the matched element.
--wait-for-window waits for a matching window when reading; after an action, for a newly opened matching window.
--expect-path / --expect-missing-path check an absolute path; a timeout reports failure and the action is not repeated.
--foreground-fallback reads once briefly in the foreground just before a waiting read times out, then restores the previous app; skipped while the person is using the computer.
--background-only allows only reads and AXSetValue on text fields; refuses foreground restore, clicks, synthetic input and the clipboard.
Actions run in the background by default: no switching apps, no moving the mouse, no clipboard. --restore-window and paste-text take the foreground or the clipboard:
they run only once the person has not touched keyboard or mouse for 10 seconds: by default wait up to 90 seconds (--idle-wait-ms changes it, up to 600000; with only --timeout-ms, that is used), and return user_active if they are still busy; afterwards the previous app, window and mouse position are restored.
A middle step of a multi-step foreground flow may add --keep-foreground to keep the foreground for now (the mouse is still restored).
SHIFU_COMPUTER_FOREGROUND=never or \"computer_foreground\": \"never\" in settings.json forbids the foreground entirely;
SHIFU_COMPUTER_IDLE_SECONDS / \"computer_idle_seconds\" sets the idle seconds.
On first use run permissions, and the person grants Shifu Computer Use access in System Settings.";

pub fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        println!("{}", crate::lang::tr(HELP, HELP_EN));
        return Ok(());
    }
    if args[0] == "guide" { return guide::run(&args[1..]); }
    #[cfg(target_os = "macos")]
    {
        if args[0] == "doctor" {
            if !args[1..].iter().all(|arg| arg == "--json") { return Err(crate::lang::tr("computer doctor 只接受 --json", "computer doctor only takes --json").into()); }
            let response = runtime::doctor()?;
            println!("{}", serde_json::to_string_pretty(&response).map_err(|e| e.to_string())?);
            if response["ok"] != true { return Err(crate::lang::tr("Computer Use 尚未就绪，下一步见上方 JSON", "Computer Use is not ready yet; see the next step in the JSON above").into()); }
            return Ok(());
        }
        if args[0] == "_serve" { return runtime::serve(); }
        if args[0] == "install" {
            let response = runtime::install()?;
            println!("{}", serde_json::to_string_pretty(&response).map_err(|e| e.to_string())?);
            return Ok(());
        }
        if args[0] == "permissions" {
            if args.iter().any(|arg| arg == "--background-only") {
                return Err(crate::lang::tr("--background-only 不会打开权限窗口；请由本人单独处理权限", "--background-only does not open the permissions window; the person should handle permissions separately").into());
            }
            return runtime::permissions();
        }
        let namespace = std::env::var("SHIFU_ID").unwrap_or_else(|_| "default".into());
        let r = request(args, &namespace)?;
        let gate = foreground::Gate::from_environment(runtime::home()?)?;
        let mut response = observation::execute_gated(r, &gate, runtime::call)?;
        runtime::persist_screenshot(&mut response);
        println!("{}", serde_json::to_string_pretty(&response).map_err(|e| e.to_string())?);
        if response["ok"] == false { return Err(crate::lang::tr("操作未完成，原因见上方 error", "The action did not complete; see error above").into()); }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    Err(crate::lang::tr("computer use 目前只支持 macOS", "computer use only supports macOS for now").into())
}

pub fn request(args: &[String], namespace: &str) -> Result<Value, String> {
    let command = args.first().ok_or(crate::lang::tr("缺少 computer 子命令", "Missing computer subcommand"))?.as_str();
    let method = match command {
        "capabilities" => "handshake", "list-apps" => "listApps", "list-windows" => "listWindows",
        "get-app-state" => "getAppState", "click" => "click", "set-value" => "setValue",
        "type-text" => "typeText", "paste-text" => "pasteText", "press-key" => "pressKey",
        "hotkey" => "hotkey", "scroll" => "scroll", "drag" => "drag",
        "perform-secondary-action" => "performSecondaryAction", "stop" => "stop",
        "get-desktop-state" => "getDesktopState", "zoom" => "zoom",
        _ => return Err(crate::trf!("不认识的 computer 子命令 {command}", "Unknown computer subcommand {command}")),
    };
    let mut params = json!({"session": namespace});
    let mut seen = HashSet::new();
    let mut words = args[1..].iter();
    while let Some(flag) = words.next() {
        let (key, kind) = match flag.as_str() {
            "--json" => continue,
            "--app" => ("app", "text"), "--session" => ("session", "text"),
            "--window-id" => ("windowId", "integer"), "--window-index" => ("windowIndex", "integer"),
            "--element-index" => ("elementIndex", "integer"),
            "--from-element-index" => ("fromElementIndex", "integer"), "--to-element-index" => ("toElementIndex", "integer"),
            // A zoom region may start left of or above the window; the helper clips it.
            "--x" if command == "zoom" => ("x", "signed"), "--y" if command == "zoom" => ("y", "signed"),
            "--x" => ("x", "number"), "--y" => ("y", "number"),
            "--width" => ("width", "number"), "--height" => ("height", "number"),
            "--display" => ("display", "integer"), "--capture-id" => ("captureId", "text"),
            "--element-frames" => ("elementFrames", "bool"),
            "--from-x" => ("fromX", "number"), "--from-y" => ("fromY", "number"),
            "--to-x" => ("toX", "number"), "--to-y" => ("toY", "number"),
            "--direction" => ("direction", "text"), "--pages" => ("pages", "number"),
            "--text" => ("text", "text"), "--value" => ("value", "text"), "--key" => ("key", "text"),
            "--action" => ("action", "text"), "--mouse-button" => ("mouseButton", "text"),
            "--modifiers" => ("modifiers", "text"), "--click-count" => ("clickCount", "integer"),
            "--no-screenshot" => ("noScreenshot", "bool"), "--restore-window" => ("restoreWindow", "bool"),
            "--keep-foreground" => ("keepForeground", "bool"),
            "--screenshot-format" => ("screenshotFormat", "text"),
            "--screenshot-scale" => ("screenshotScale", "number"),
            "--screenshot-max-edge" => ("screenshotMaxEdge", "integer"),
            "--full-tree" => ("fullTree", "bool"),
            "--background-only" => ("backgroundOnly", "bool"),
            "--match" => ("match", "text"), "--limit" => ("limit", "integer"),
            "--role" => ("role", "text"), "--within" => ("within", "integer"), "--ancestors" => ("ancestors", "bool"),
            "--wait-for" => ("waitFor", "text"), "--timeout-ms" => ("timeoutMs", "integer"),
            "--idle-wait-ms" => ("idleWaitMs", "integer"),
            "--wait-for-gone" => ("waitForGone", "text"),
            "--wait-for-enabled" => ("waitForEnabled", "text"),
            "--wait-for-window" => ("waitForWindow", "text"),
            "--expect-path" => ("expectPath", "text"), "--expect-missing-path" => ("expectMissingPath", "text"),
            "--foreground-fallback" => ("foregroundFallback", "bool"),
            "--text-stdin" => ("text", "stdin"), "--value-stdin" => ("value", "stdin"),
            _ => return Err(crate::trf!("不认识的选项 {flag}", "Unknown option {flag}")),
        };
        if !seen.insert(key) { return Err(crate::trf!("选项重复：{flag}", "Repeated option: {flag}")); }
        let value = match kind {
            "bool" => json!(true),
            "stdin" => {
                let mut text = String::new();
                std::io::stdin().take(1024 * 1024 + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
                if text.len() > 1024 * 1024 { return Err(crate::lang::tr("输入文字超过 1 MB", "Input text is over 1 MB").into()); }
                json!(text)
            }
            _ => {
                let text = words.next().ok_or_else(|| crate::trf!("{flag} 缺少值", "{flag} needs a value"))?;
                match kind {
                    "integer" => json!(text.parse::<u32>().map_err(|_| crate::trf!("{flag} 需要非负整数", "{flag} needs a non-negative integer"))?),
                    "signed" => {
                        let n = text.parse::<f64>().map_err(|_| crate::trf!("{flag} 需要数字", "{flag} needs a number"))?;
                        if !n.is_finite() { return Err(crate::trf!("{flag} 需要有限数字", "{flag} needs a finite number")); }
                        json!(n)
                    }
                    "number" => {
                        let n = text.parse::<f64>().map_err(|_| crate::trf!("{flag} 需要数字", "{flag} needs a number"))?;
                        if !n.is_finite() || n < 0.0 { return Err(crate::trf!("{flag} 需要非负有限数字", "{flag} needs a non-negative finite number")); }
                        json!(n)
                    }
                    _ => json!(text),
                }
            }
        };
        params[key] = value;
    }
    let display_zoom = command == "zoom" && !params["display"].is_null();
    if !matches!(command, "capabilities" | "list-apps" | "stop" | "get-desktop-state") && !display_zoom && params["app"].as_str().is_none_or(|s| s.trim().is_empty()) {
        return Err(crate::lang::tr("请用 --app 明确要操作的应用", "Name the app to operate with --app").into());
    }
    if seen.contains("windowId") && seen.contains("windowIndex") {
        return Err(crate::lang::tr("--window-id 和 --window-index 只能选一个", "Use either --window-id or --window-index, not both").into());
    }
    observation::validate(method, &params)?;
    Ok(json!({"id": 1, "method": method, "params": params}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(words: &[&str]) -> Vec<String> { words.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn window_observation_preserves_target_and_agent_namespace() {
        let r = request(&args(&["get-app-state", "--app", "pid:123", "--window-id", "42", "--no-screenshot"]), "agent-a").unwrap();
        assert_eq!(r["method"], "getAppState");
        assert_eq!(r["params"], json!({"app":"pid:123", "windowId":42, "noScreenshot":true, "session":"agent-a"}));
    }

    #[test]
    fn semantic_action_preserves_literal_text() {
        let r = request(&args(&["set-value", "--app", "TextEdit", "--element-index", "7", "--value", "中文\n$(not-a-shell)" ]), "a").unwrap();
        assert_eq!(r["params"]["value"], "中文\n$(not-a-shell)");
        assert_eq!(r["params"]["elementIndex"], 7);
        assert_eq!(r["method"], "setValue");
    }

    #[test]
    fn rejects_ambiguous_or_invalid_targets_before_starting_helper() {
        for words in [
            vec!["click", "--element-index", "3"],
            vec!["click", "--app", "x", "--element-index", "-1"],
            vec!["click", "--app", "x", "--window-id", "3", "--window-index", "0"],
            vec!["click", "--app", "x", "--x", "nan", "--y", "2"],
            vec!["click", "--app", "x", "--typo"],
            vec!["click", "--app", "x", "--app", "y"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
    }

    #[test]
    fn global_reads_do_not_need_a_target() {
        assert_eq!(request(&args(&["capabilities", "--json"]), "a").unwrap()["method"], "handshake");
        assert_eq!(request(&args(&["list-apps"]), "a").unwrap()["method"], "listApps");
    }

    #[test]
    fn disappearance_wait_is_passed_to_observation() {
        let r = request(&args(&["get-app-state", "--app", "test", "--wait-for-gone", "正在保存", "--timeout-ms", "2500"]), "a").unwrap();
        assert_eq!(r["params"]["waitForGone"], "正在保存");
        assert_eq!(r["params"]["timeoutMs"], 2500);
        assert!(request(&args(&["list-apps", "--wait-for-gone", "x"]), "a").is_err());
    }

    #[test]
    fn screenshot_options_use_positive_caps_and_cannot_be_silently_ignored() {
        let request_args = args(&["get-app-state", "--app", "test", "--screenshot-format", "jpeg",
            "--screenshot-scale", "0.5", "--screenshot-max-edge", "800"]);
        let r = request(&request_args, "a").unwrap();
        assert_eq!(r["params"]["screenshotFormat"], "jpeg");
        assert_eq!(r["params"]["screenshotScale"], 0.5);
        assert_eq!(r["params"]["screenshotMaxEdge"], 800);
        for options in [
            vec!["--screenshot-format", "webp"],
            vec!["--screenshot-max-edge", "0"],
            vec!["--screenshot-scale", "0"],
            vec!["--no-screenshot", "--screenshot-format", "jpeg"],
        ] {
            let all = [&["get-app-state", "--app", "test"][..], &options].concat();
            assert!(request(&args(&all), "a").is_err(), "{all:?}");
        }
    }

    #[test]
    fn full_tree_can_be_requested_for_window_actions() {
        let r = request(&args(&["click", "--app", "test", "--element-index", "7", "--full-tree"]), "a").unwrap();
        assert_eq!(r["params"]["fullTree"], true);
        assert!(request(&args(&["list-apps", "--full-tree"]), "a").is_err());
    }

    #[test]
    fn desktop_state_needs_no_app_and_takes_a_display() {
        let r = request(&args(&["get-desktop-state", "--display", "69733382", "--screenshot-format", "jpeg"]), "a").unwrap();
        assert_eq!(r["method"], "getDesktopState");
        assert_eq!(r["params"], json!({"display":69733382u32, "screenshotFormat":"jpeg", "session":"a"}));
        for words in [
            vec!["get-desktop-state", "--app", "x"],
            vec!["get-desktop-state", "--match", "x"],
            vec!["get-desktop-state", "--element-frames"],
            vec!["get-desktop-state", "--capture-id", "cap_1"],
            vec!["get-app-state", "--app", "x", "--display", "1"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
        assert_eq!(request(&args(&["get-desktop-state", "--background-only"]), "a").unwrap()["params"]["backgroundOnly"], true);
    }

    #[test]
    fn zoom_needs_a_window_and_a_region() {
        let r = request(&args(&["zoom", "--app", "TextEdit", "--window-id", "7", "--x", "10", "--y", "20", "--width", "100.5", "--height", "40"]), "a").unwrap();
        assert_eq!(r["method"], "zoom");
        assert_eq!(r["params"]["width"], 100.5);
        for words in [
            vec!["zoom", "--app", "x", "--x", "1", "--y", "1", "--width", "1", "--height", "1"],
            vec!["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "1"],
            vec!["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "0", "--height", "1"],
            vec!["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "1", "--height", "1", "--screenshot-scale", "0.5"],
            vec!["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "1", "--height", "1", "--no-screenshot"],
            vec!["click", "--app", "x", "--width", "1"],
            vec!["zoom", "--display", "1", "--app", "x", "--x", "1", "--y", "1", "--width", "1", "--height", "1"],
            vec!["zoom", "--display", "1", "--window-id", "7", "--x", "1", "--y", "1", "--width", "1", "--height", "1"],
            vec!["zoom", "--display", "1", "--x", "1", "--y", "1", "--width", "1"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
    }

    #[test]
    fn a_zoom_region_may_start_outside_the_window_but_a_click_may_not() {
        let r = request(&args(&["zoom", "--app", "x", "--window-id", "7", "--x", "-5", "--y", "-2.5", "--width", "10", "--height", "10"]), "a").unwrap();
        assert_eq!((r["params"]["x"].as_f64(), r["params"]["y"].as_f64()), (Some(-5.0), Some(-2.5)));
        assert!(request(&args(&["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "-1", "--height", "1"]), "a").is_err());
        assert!(request(&args(&["click", "--app", "x", "--x", "-5", "--y", "1"]), "a").is_err());
    }

    #[test]
    fn display_zoom_needs_no_app_and_goes_to_the_helper() {
        // The helper answers needs_grants while display capture is off; the CLI only shapes the request.
        let r = request(&args(&["zoom", "--display", "69733382", "--x", "0", "--y", "0", "--width", "200", "--height", "100"]), "a").unwrap();
        assert_eq!(r["params"], json!({"display":69733382u32, "x":0.0, "y":0.0, "width":200.0, "height":100.0, "session":"a"}));
    }

    #[test]
    fn capture_ids_go_only_with_coordinate_actions() {
        for words in [
            vec!["click", "--app", "x", "--x", "1", "--y", "2", "--capture-id", "cap_1"],
            vec!["scroll", "--app", "x", "--x", "1", "--y", "2", "--direction", "down", "--capture-id", "cap_1"],
            vec!["drag", "--app", "x", "--from-x", "1", "--from-y", "2", "--to-x", "3", "--to-y", "4", "--capture-id", "cap_1"],
        ] { assert_eq!(request(&args(&words), "a").unwrap()["params"]["captureId"], "cap_1", "{words:?}"); }
        for words in [
            vec!["click", "--app", "x", "--element-index", "3", "--capture-id", "cap_1"],
            vec!["click", "--app", "x", "--x", "1", "--y", "2", "--capture-id", " "],
            vec!["click", "--app", "x", "--capture-id", "cap_1"],
            vec!["drag", "--app", "x", "--from-element-index", "1", "--to-element-index", "2", "--capture-id", "cap_1"],
            vec!["type-text", "--app", "x", "--text", "a", "--capture-id", "cap_1"],
            vec!["get-app-state", "--app", "x", "--capture-id", "cap_1"],
            // Guarded coordinate actions run in the background only.
            vec!["click", "--app", "x", "--x", "1", "--y", "2", "--capture-id", "cap_1", "--restore-window"],
            vec!["drag", "--app", "x", "--from-x", "1", "--from-y", "2", "--to-x", "3", "--to-y", "4", "--capture-id", "cap_1", "--restore-window"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
    }

    #[test]
    fn element_frames_go_with_window_snapshots() {
        assert_eq!(request(&args(&["get-app-state", "--app", "x", "--element-frames"]), "a").unwrap()["params"]["elementFrames"], true);
        assert_eq!(request(&args(&["click", "--app", "x", "--element-index", "1", "--element-frames"]), "a").unwrap()["params"]["elementFrames"], true);
        assert!(request(&args(&["list-windows", "--app", "x", "--element-frames"]), "a").is_err());
        assert!(request(&args(&["zoom", "--app", "x", "--window-id", "1", "--x", "0", "--y", "0", "--width", "1", "--height", "1", "--element-frames"]), "a").is_err());
    }

    #[test]
    fn background_only_rejects_intrusive_requests_before_starting_helper() {
        for command in ["click", "type-text", "paste-text", "press-key", "hotkey", "scroll", "drag", "perform-secondary-action", "stop"] {
            assert!(request(&args(&[command, "--app", "test", "--background-only"]), "a").is_err(), "{command}");
        }
        for option in ["--restore-window", "--foreground-fallback"] {
            assert!(request(&args(&["get-app-state", "--app", "test", "--background-only", option]), "a").is_err());
        }
        let r = request(&args(&["set-value", "--app", "test", "--element-index", "7", "--value", "hello", "--background-only"]), "a").unwrap();
        assert_eq!(r["params"]["backgroundOnly"], true);
    }
}
