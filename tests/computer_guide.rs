mod common;
use std::process::Command;

/// A home of its own for the CLI: the shell running the tests may point SHIFU_HOME at a real one, whose recorded
/// language would change the text these tests read.
fn own_home() -> std::path::PathBuf {
    let home = common::test_dir::root().join(format!("shifu-test-home-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    home
}

#[test]
fn common_guide_is_available_without_a_native_helper() {
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", own_home().join("computer-fixed"))
            .args(["computer", "guide"])
            .args(extra)
            .env("SHIFU_COMPUTER_HELPER", "/nonexistent/shifu-guide-helper")
            .output().unwrap()
    };
    let plain = run(&[]);
    assert!(plain.status.success(), "{}", String::from_utf8_lossy(&plain.stderr));
    let json = run(&["--json"]);
    assert!(json.status.success(), "{}", String::from_utf8_lossy(&json.stderr));
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(value["version"], 1);
    let guide = value["guide"].as_str().unwrap();
    assert_eq!(String::from_utf8(plain.stdout).unwrap().trim(), guide.trim());
    for command in ["capabilities", "list-windows", "get-app-state", "--window-id", "--session", "--wait-for", "--expect-path", "--restore-window", "observation_failed", "screenshot", "treeDiff", "baselineSnapshotId", "--full-tree", "--background-only", "grant_wait_timeout"] {
        assert!(guide.contains(command), "guide must explain {command}");
    }
    assert!(!run(&["--app", "unused"]).status.success());
}

#[test]
// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would read the person's computer folder.
#[cfg(all(target_os = "macos", debug_assertions))]
fn background_only_rejects_foreground_routes_without_starting_a_helper() {
    for args in [
        vec!["permissions", "--background-only"],
        vec!["click", "--app", "test", "--element-index", "1", "--background-only"],
        vec!["paste-text", "--app", "test", "--text", "hello", "--background-only"],
        vec!["get-app-state", "--app", "test", "--restore-window", "--background-only"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", own_home().join("computer-fixed"))
            .arg("computer").args(&args)
            .env("SHIFU_COMPUTER_HELPER", "/nonexistent/strict-background-helper")
            .output().unwrap();
        assert!(!output.status.success(), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("--background-only"), "{args:?}: {stderr}");
        assert!(!stderr.contains("还没安装"), "request reached helper startup: {stderr}");
    }
}

#[test]
// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would use the person's grants.
#[cfg(all(target_os = "macos", debug_assertions))]
fn background_only_stops_after_the_real_cli_sees_an_old_helper() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let home = std::path::PathBuf::from(format!("/tmp/shifu-bg-{}-{nonce}", std::process::id()));
    // In /tmp for a short socket path, and removed when the test ends, passed or not.
    let _home = common::test_dir::TestDir::create(home.clone()).unwrap();
    let socket = home.join("bridge.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        loop {
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < Duration::from_secs(5) => std::thread::sleep(Duration::from_millis(10)),
                    Err(e) => panic!("CLI did not connect: {e}"),
                }
            };
            // On macOS an accepted socket inherits the listener's O_NONBLOCK: a read before the CLI has written its
            // handshake failed with WouldBlock. Read blocking, bounded by the timeout.
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            let request: serde_json::Value = serde_json::from_str(&line).unwrap();
            // The CLI first checks that it talks to a current relay (one that keeps the stop switch and record).
            if request["method"] == "relayInfo" {
                writeln!(stream, "{}", serde_json::json!({"ok":true,"result":{"relay":1,"grants":true,"actionControl":true,"helperCurrent":true,"preparing":true}})).unwrap();
                continue;
            }
            assert_eq!(request["method"], "handshake", "an action was sent before capability negotiation");
            writeln!(stream, "{}", serde_json::json!({"ok":true,"result":{"supports":{"input":{"background":true}}}})).unwrap();
            break;
        }
    });
    // A grant for this session, as the person's approval in the app would write it: without one nothing is sent.
    use shifu::computer::grants;
    let fixed = own_home().join("computer-fixed");
    let me = grants::caller(None, Some("bg-session"), &own_home(), None).unwrap();
    let ask = grants::Ask { apps: vec!["dev.example.test".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "test".into() };
    // The process's launch secret, as Shifu puts it in a conversation's environment.
    let token = grants::new_token().unwrap();
    grants::register_launch(&fixed, &token, &own_home(), "bg-session", None, SystemTime::now()).unwrap();
    let asked = grants::request(&fixed, &me, &token, None, &ask, SystemTime::now()).unwrap();
    grants::approve(&fixed, asked["result"]["requestId"].as_str().unwrap(), SystemTime::now()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed)
        .env_remove("SHIFU_ID").env(grants::ENV_TOKEN, &token)
        .args(["computer", "set-value", "--app", "test", "--element-index", "1", "--value", "hello", "--background-only", "--session", "bg-session"])
        .env("SHIFU_COMPUTER_HOME", &home).env("SHIFU_COMPUTER_TEST_SCREEN_LOCKED", "0")
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/strict-background-helper")
        .output().unwrap();
    server.join().unwrap();
    std::fs::remove_file(&socket).unwrap();
    std::fs::remove_dir(&home).unwrap();
    assert!(!output.status.success());
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["error"]["code"], "background_only_unsupported");
    assert_eq!(response["result"]["recovery"]["actionReported"], false);
}

/// A relay that does not echo `preparing` (same protocol) is kept: replacing it would end the helper and the
/// snapshots of every session using it. A refusal it records itself is not recorded by the CLI again. (A relay from
/// before grants, which answers `relayInfo` without `grants`, is replaced: see `runtime`'s tests.)
#[test]
// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would use the person's grants.
#[cfg(all(target_os = "macos", debug_assertions))]
fn a_relay_from_before_preparing_is_kept_and_a_refusal_is_recorded_once() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let home = std::path::PathBuf::from(format!("/tmp/shifu-old-relay-{}-{nonce}", std::process::id()));
    // In /tmp for a short socket path, and removed when the test ends, passed or not.
    let _home = common::test_dir::TestDir::create(home.clone()).unwrap();
    let socket = home.join("bridge.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let mut seen = Vec::new();
        loop {
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < Duration::from_secs(5) => std::thread::sleep(Duration::from_millis(10)),
                    Err(e) => panic!("CLI did not connect: {e}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            let request: serde_json::Value = serde_json::from_str(&line).unwrap();
            seen.push(request.clone());
            match request["method"].as_str().unwrap_or("") {
                "relayInfo" => writeln!(stream, "{}", serde_json::json!({"ok":true,"result":{"relay":1,"grants":true,"actionControl":true,"helperCurrent":true}})).unwrap(),
                "handshake" => writeln!(stream, "{}", serde_json::json!({"ok":true,"result":{"supports":{"windows":{"offscreenDiscovery":true}}}})).unwrap(),
                "typingState" => writeln!(stream, "{}", serde_json::json!({"ok":true,"result":{"pid":45,"typing":false}})).unwrap(),
                // As that relay does with a request from before a Stop: refuses it, and records it itself.
                _ => {
                    writeln!(stream, "{}", serde_json::json!({"ok":false,"error":{"code":"computer_stopped","message":"stopped"},
                        "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop"}}})).unwrap();
                    return seen;
                }
            }
        }
    });
    let fixed = own_home().join("old-relay-fixed");
    let _ = std::fs::remove_dir_all(&fixed);
    // A grant for this process's launch token, so the request gets past the CLI's own grant check.
    use shifu::computer::grants;
    let token = grants::new_token().unwrap();
    grants::register_launch(&fixed, &token, &own_home(), "old-relay", None, SystemTime::now()).unwrap();
    let me = grants::caller(None, Some("old-relay"), &own_home(), None).unwrap();
    let ask = grants::Ask { apps: vec!["dev.example.test".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "test".into() };
    let asked = grants::request(&fixed, &me, &token, None, &ask, SystemTime::now()).unwrap();
    grants::approve(&fixed, asked["result"]["requestId"].as_str().unwrap(), SystemTime::now()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed)
        .env_remove("SHIFU_ID").env(grants::ENV_TOKEN, &token)
        .args(["computer", "click", "--session", "old-relay", "--app", "test", "--x", "1", "--y", "1", "--wait-for-window", "Done", "--timeout-ms", "100"])
        .env("SHIFU_COMPUTER_HOME", &home).env("SHIFU_COMPUTER_TEST_SCREEN_LOCKED", "0")
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/old-relay-helper")
        .output().unwrap();
    let seen = server.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
    let methods: Vec<&str> = seen.iter().map(|r| r["method"].as_str().unwrap_or("")).collect();
    // Not replaced (no `stop`); the typing question comes when the person's settings ask for it (by default).
    let without_question: Vec<&str> = methods.iter().copied().filter(|m| *m != "typingState").collect();
    assert_eq!(without_question, ["relayInfo", "handshake", "listWindows"], "{}", String::from_utf8_lossy(&output.stdout));
    assert!(response_has_no_echo(&output.stdout));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["error"]["code"], "computer_stopped");
    // The old relay holds the one row; the CLI added none.
    let rows = std::fs::read_dir(fixed.join("actions")).map(|days| days.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap().lines().count()).sum::<usize>()).unwrap_or(0);
    assert_eq!(rows, 0);
}

/// On a locked screen the real CLI refuses a granted read and action itself: the relay listening on its socket is
/// never asked anything (not even `relayInfo`), and the action is recorded once.
#[test]
// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and SHIFU_COMPUTER_TEST_SCREEN_LOCKED.
#[cfg(all(target_os = "macos", debug_assertions))]
fn a_locked_screen_is_refused_by_the_cli_without_asking_the_relay() {
    use std::os::unix::net::UnixListener;
    use std::time::{SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let home = std::path::PathBuf::from(format!("/tmp/shifu-locked-{}-{nonce}", std::process::id()));
    // In /tmp for a short socket path, and removed when the test ends, passed or not.
    let _home = common::test_dir::TestDir::create(home.clone()).unwrap();
    let listener = UnixListener::bind(home.join("bridge.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let fixed = own_home().join("locked-fixed");
    let _ = std::fs::remove_dir_all(&fixed);
    use shifu::computer::grants;
    let token = grants::new_token().unwrap();
    grants::register_launch(&fixed, &token, &own_home(), "locked", None, SystemTime::now()).unwrap();
    let me = grants::caller(None, Some("locked"), &own_home(), None).unwrap();
    let ask = grants::Ask { apps: vec!["dev.example.test".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "test".into() };
    let asked = grants::request(&fixed, &me, &token, None, &ask, SystemTime::now()).unwrap();
    grants::approve(&fixed, asked["result"]["requestId"].as_str().unwrap(), SystemTime::now()).unwrap();
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home())
        .env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed).env_remove("SHIFU_ID").env(grants::ENV_TOKEN, &token)
        .env("SHIFU_COMPUTER_HOME", &home).env("SHIFU_COMPUTER_HELPER", "/nonexistent/locked-helper")
        .env("SHIFU_COMPUTER_TEST_SCREEN_LOCKED", "1").arg("computer").args(args).output().unwrap();
    for args in [&["get-app-state", "--app", "test", "--session", "locked"][..], &["click", "--app", "test", "--element-index", "1", "--session", "locked"]] {
        let output = run(args);
        assert!(!output.status.success(), "{args:?}");
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["error"]["code"], "screen_locked", "{args:?}: {response}");
        assert_eq!(response["result"]["recovery"]["nextStep"], "wait");
    }
    assert!(listener.accept().is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock), "the relay was asked");
    let rows: Vec<serde_json::Value> = std::fs::read_dir(fixed.join("actions")).unwrap().flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .flat_map(|e| std::fs::read_to_string(e.path()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<_>>()).collect();
    assert_eq!(rows.len(), 1, "only the click is recorded: {rows:?}");
    assert_eq!((&rows[0]["kind"], &rows[0]["error"]), (&serde_json::json!("click"), &serde_json::json!({"code":"screen_locked"})));
    let _ = std::fs::remove_dir_all(&fixed);
}

#[cfg(all(target_os = "macos", debug_assertions))]
fn response_has_no_echo(stdout: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(stdout).is_ok_and(|v| v.get("preparing").is_none())
}

/// `stop` with no relay running answers at once: it starts no relay and sets up no helper (the probe for an older
/// relay only asks one that is already listening).
#[test]
// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would read the person's computer folder.
#[cfg(all(target_os = "macos", debug_assertions))]
fn a_cold_stop_starts_no_relay_and_sets_up_no_helper() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let home = std::path::PathBuf::from(format!("/tmp/shifu-cold-stop-{}-{nonce}", std::process::id()));
    // In /tmp for a short socket path, and removed when the test ends, passed or not.
    let _home = common::test_dir::TestDir::create(home.clone()).unwrap();
    // A stand-in helper that is present (so nothing would be installed) but does nothing, and a HOME with no
    // Shifu.app to install one from: anything that starts a relay leaves its log here.
    let helper = home.join("stand-in-helper");
    std::fs::write(&helper, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&helper, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let state = home.join("state");
    std::fs::create_dir(&state).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", own_home().join("cold-stop-fixed"))
        .args(["computer", "stop"])
        .env("HOME", &home)
        .env("SHIFU_COMPUTER_HOME", &state)
        .env("SHIFU_COMPUTER_HELPER", &helper)
        .output().unwrap();
    let left: Vec<String> = std::fs::read_dir(&state).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let _ = std::fs::remove_dir_all(&home);
    assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["result"]["stopped"], true, "{response}");
    assert!(!left.iter().any(|name| name == "bridge.sock" || name == "runtime.log"), "a relay was started: {left:?}");
}

// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would read the person's computer folder.
#[cfg(all(target_os = "macos", debug_assertions))]
#[test]
fn doctor_reports_the_missing_helper_without_opening_permissions() {
    let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", own_home().join("computer-fixed"))
        .args(["computer", "doctor", "--json"])
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/shifu-doctor-helper")
        .output().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(!output.status.success());
    assert_eq!(value["result"]["installed"], false);
    // Where to get it: from the Shifu.app on this Mac when there is one, else the repo script.
    let next = value["result"]["nextStep"].as_str().unwrap();
    assert!(next.contains("install-computer.sh") || next.contains("shifu computer install"), "{next}");
}

// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would use the person's grants.
#[cfg(all(target_os = "macos", debug_assertions))]
#[test]
fn a_caller_without_a_grant_starts_no_helper_and_is_told_how_to_ask() {
    let fixed = own_home().join("computer-fixed-tokenless");
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed)
        .env("SHIFU_COMPUTER_HOME", own_home().join("computer-tokenless")).env_remove("SHIFU_ID")
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/tokenless-helper")
        .arg("computer").args(args).output().unwrap();
    for args in [vec!["list-apps"], vec!["get-desktop-state", "--no-screenshot"], vec!["list-windows", "--app", "com.apple.TextEdit", "--session", "s"]] {
        let output = run(&args);
        assert!(!output.status.success(), "{args:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["error"]["code"], "grant_required", "{args:?}");
        assert!(value["error"]["message"].as_str().unwrap().contains("shifu computer request"), "{value}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("nonexistent") && !stderr.contains("not installed") && !stderr.contains("还没安装"), "a helper was looked for: {stderr}");
    }
    // Asking needs the launch secret Shifu gives a conversation's process: without one nothing is asked.
    let output = run(&["request", "--app", "com.apple.TextEdit", "--reason", "fill in the form", "--session", "s"]);
    assert!(!output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "grant_needs_launch_token", "{value}");
    assert!(!fixed.join("grant-requests").exists() || std::fs::read_dir(fixed.join("grant-requests")).unwrap().count() == 0);
    // With one (and a name), it writes a request and says to wait.
    let token = shifu::computer::grants::new_token().unwrap();
    let with_token = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_shifu")).env_remove("SHIFU_COMPUTER_TOKEN").env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed)
        .env("SHIFU_COMPUTER_HOME", own_home().join("computer-tokenless")).env_remove("SHIFU_ID")
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/tokenless-helper").env("SHIFU_COMPUTER_TOKEN", &token)
        .arg("computer").args(args).output().unwrap();
    // A token Shifu has no launch record of stands for no one: nothing is asked, whatever --session says.
    let output = with_token(&["request", "--app", "com.apple.TextEdit", "--reason", "fill in the form", "--session", "s"]);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!((&value["error"]["code"], &value["result"]["recovery"]["nextStep"]), (&serde_json::json!("grant_required"), &serde_json::json!("stop")), "{value}");
    assert!(shifu::computer::grants::list_requests(&fixed, std::time::SystemTime::now()).is_empty());
    // Launched by Shifu as conversation "s": it asks as that conversation.
    shifu::computer::grants::register_launch(&fixed, &token, &own_home(), "s", None, std::time::SystemTime::now()).unwrap();
    let output = with_token(&["request", "--app", "com.apple.TextEdit", "--reason", "fill in the form", "--session", "s"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["result"]["state"], "waiting");
    let output = with_token(&["list-windows", "--app", "com.apple.TextEdit", "--session", "s"]);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["result"]["recovery"]["nextStep"], "wait_for_approval", "{value}");
    // Approved, it works for that process; another process with the same --session but not the token gets nothing.
    let id = shifu::computer::grants::list_requests(&fixed, std::time::SystemTime::now())[0]["id"].as_str().unwrap().to_string();
    shifu::computer::grants::approve(&fixed, &id, std::time::SystemTime::now()).unwrap();
    let output = run(&["list-windows", "--app", "com.apple.TextEdit", "--session", "s"]);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "grant_required", "{value}");
    // The holder hands its own grant back with a bare revoke.
    let output = with_token(&["revoke"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let output = with_token(&["list-windows", "--app", "com.apple.TextEdit", "--session", "s"]);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "grant_revoked", "{value}");
    let output = run(&["revoke", "--all"]);
    assert!(output.status.success());
    let _ = std::fs::remove_dir_all(&fixed);
}

/// The default two homes: a workbench agent of `~/.shifu` (no SHIFU_HOME) once the desktop app is installed, whose
/// `shifu computer` commands pick `~/.shifu/app` for their settings, and a desktop conversation of the same name in
/// another task. Each asks and is checked as the conversation its token was launched as, in that launch's home.
// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would use the person's grants.
#[cfg(all(target_os = "macos", debug_assertions))]
#[test]
fn grants_follow_the_launch_of_the_token() {
    use shifu::computer::grants;
    use std::time::SystemTime;
    let root = own_home().join("two-homes");
    let _ = std::fs::remove_dir_all(&root);
    let (workbench, app) = (root.join(".shifu"), root.join(".shifu/app"));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("settings.json"), "{}").unwrap();
    std::fs::write(workbench.join("tasks.json"), r#"{"tasks":[{"id":"t-work","name":"Work","agents":["claude-same"]}]}"#).unwrap();
    std::fs::write(app.join("tasks.json"), r#"{"tasks":[{"id":"t-app","name":"App","agents":["claude-same"]}]}"#).unwrap();
    let fixed = root.join("fixed");
    let (work_token, app_token) = (grants::new_token().unwrap(), grants::new_token().unwrap());
    // As Shifu registers them when it launches each agent.
    grants::register_launch(&fixed, &work_token, &workbench, "claude-same", Some("Workbench chat"), SystemTime::now()).unwrap();
    grants::register_launch(&fixed, &app_token, &app, "claude-same", Some("Desktop chat"), SystemTime::now()).unwrap();
    // Both run with no SHIFU_HOME: the CLI picks `~/.shifu/app` (the app is installed) for its own settings.
    let run = |token: &str, args: &[&str]| Command::new(env!("CARGO_BIN_EXE_shifu"))
        .env("HOME", &root).env_remove("SHIFU_HOME").env_remove("SHIFU_SOCKET")
        .env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed).env("SHIFU_COMPUTER_HOME", root.join("computer"))
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/two-homes-helper")
        .env("SHIFU_ID", "claude-same").env("SHIFU_COMPUTER_TOKEN", token)
        .arg("computer").args(args).output().unwrap();
    for token in [&work_token, &app_token] {
        let asked = run(token, &["request", "--app", "com.apple.TextEdit", "--reason", "edit"]);
        assert!(asked.status.success(), "{}{}", String::from_utf8_lossy(&asked.stdout), String::from_utf8_lossy(&asked.stderr));
    }
    // Both cards together, each with its own launch's task, title and home.
    let waiting = grants::list_requests(&fixed, SystemTime::now());
    let cards: Vec<_> = waiting.iter().map(|r| (r["conversation"].clone(), r["task"].clone(), r["title"].clone(), r["home"].clone())).collect();
    let at = |home: &std::path::Path| serde_json::json!(home.to_string_lossy());
    assert_eq!(cards, [
        (serde_json::json!("claude-same"), serde_json::json!("t-work"), serde_json::json!("Workbench chat"), at(&workbench)),
        (serde_json::json!("claude-same"), serde_json::json!("t-app"), serde_json::json!("Desktop chat"), at(&app)),
    ]);
    // Only the workbench's is approved: the desktop namesake still has nothing.
    grants::approve(&fixed, waiting[0]["id"].as_str().unwrap(), SystemTime::now()).unwrap();
    let code = |token: &str| serde_json::from_slice::<serde_json::Value>(&run(token, &["list-windows", "--app", "com.apple.TextEdit", "--session", "s"]).stdout).unwrap()["error"]["code"].clone();
    assert_eq!(code(&app_token), "grant_required");
    // The workbench agent's grant holds in the workbench task (its call gets past the grant check to the missing
    // helper); moved there to another task, it no longer does, whatever the desktop home's list says.
    assert_ne!(code(&work_token), "grant_scope");
    assert_ne!(code(&work_token), "grant_required");
    std::fs::write(workbench.join("tasks.json"), r#"{"tasks":[{"id":"t-work","name":"Work","agents":[]},{"id":"t-new","name":"New","agents":["claude-same"]}]}"#).unwrap();
    assert_eq!(code(&work_token), "grant_scope");
    let _ = std::fs::remove_dir_all(&root);
}

/// `request --wait` through the real CLI: it files the request as without it, then returns only once the person has
/// answered, with the grant or with the denial, having started nothing (no relay, no helper).
// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would use the person's grants.
#[cfg(all(target_os = "macos", debug_assertions))]
#[test]
fn request_wait_returns_with_the_persons_answer() {
    use shifu::computer::grants;
    use std::io::Read;
    use std::time::{Duration, Instant, SystemTime};
    /// The waiting CLI, ended if the test gives up on it.
    struct Waiting(std::process::Child);
    impl Drop for Waiting {
        fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
    }
    let fixed = own_home().join("computer-fixed-wait");
    let _ = std::fs::remove_dir_all(&fixed);
    let token = grants::new_token().unwrap();
    grants::register_launch(&fixed, &token, &own_home(), "waiter", None, SystemTime::now()).unwrap();
    let request = |extra: &[&str]| Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed)
        .env("SHIFU_COMPUTER_HOME", own_home().join("computer-wait")).env_remove("SHIFU_ID")
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/wait-helper").env("SHIFU_COMPUTER_TOKEN", &token)
        .args(["computer", "request", "--app", "com.apple.TextEdit", "--reason", "fill in the form"]).args(extra)
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    // Starts `request --wait`, answers the request it files once it is waiting, and reads what it printed.
    let answered = |answer: &dyn Fn(&str)| -> (bool, serde_json::Value, String, String) {
        let mut child = Waiting(request(&["--wait", "--timeout", "1m"]));
        let deadline = Instant::now() + Duration::from_secs(30);
        let id = loop {
            if let Some(waiting) = grants::list_requests(&fixed, SystemTime::now()).first() { break waiting["id"].as_str().unwrap().to_string(); }
            assert!(Instant::now() < deadline && child.0.try_wait().unwrap().is_none(), "no request was filed");
            std::thread::sleep(Duration::from_millis(20));
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.0.try_wait().unwrap().is_none(), "it returned before the person answered");
        answer(&id);
        let status = loop {
            if let Some(status) = child.0.try_wait().unwrap() { break status; }
            assert!(Instant::now() < deadline, "it did not return once the person answered");
            std::thread::sleep(Duration::from_millis(20));
        };
        let (mut out, mut err) = (String::new(), String::new());
        child.0.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        child.0.stderr.take().unwrap().read_to_string(&mut err).unwrap();
        (status.success(), serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}")), err, id)
    };
    let (ok, value, stderr, id) = answered(&|id| { grants::approve(&fixed, id, SystemTime::now()).unwrap(); });
    assert!(ok, "{value} {stderr}");
    assert_eq!((&value["result"]["state"], &value["result"]["requestId"], &value["result"]["apps"]),
        (&serde_json::json!("approved"), &serde_json::json!(id), &serde_json::json!(["com.apple.TextEdit"])), "{value}");
    assert!(stderr.contains(&id), "it says what it waits for: {stderr}");
    assert!(!stderr.contains("nonexistent") && !stderr.contains("not installed") && !stderr.contains("还没安装"), "a helper was looked for: {stderr}");
    // Asking again and being turned down: the grant it already holds is not taken for the answer.
    let (ok, value, _, id) = answered(&|id| { grants::deny(&fixed, id, SystemTime::now()).unwrap(); });
    assert!(!ok, "{value}");
    assert_eq!((&value["error"]["code"], &value["result"]["requestId"]), (&serde_json::json!("grant_denied"), &serde_json::json!(id)), "{value}");
    // --timeout without --wait asks nothing.
    let output = request(&["--timeout", "5m"]).wait_with_output().unwrap();
    assert!(!output.status.success() && String::from_utf8_lossy(&output.stderr).contains("--timeout"), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(grants::list_requests(&fixed, SystemTime::now()).is_empty());
    let _ = std::fs::remove_dir_all(&fixed);
}

/// #536: `request --wait` through the real CLI heeds Stop. A Stop while it waits ends the wait at once (well inside
/// its timeout), and asking with `--wait` while stopped files nothing; without `--wait` a request is filed as ever.
// Debug builds only: a release CLI ignores SHIFU_COMPUTER_TEST_FIXED_HOME and would use the person's grants.
#[cfg(all(target_os = "macos", debug_assertions))]
#[test]
fn request_wait_ends_at_a_stop_and_asks_nothing_while_stopped() {
    use shifu::computer::{grants, record};
    use std::io::Read;
    use std::time::{Duration, Instant, SystemTime};
    /// The waiting CLI, ended if the test gives up on it.
    struct Waiting(std::process::Child);
    impl Drop for Waiting {
        fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
    }
    let fixed = own_home().join("computer-fixed-wait-stop");
    let _ = std::fs::remove_dir_all(&fixed);
    let token = grants::new_token().unwrap();
    grants::register_launch(&fixed, &token, &own_home(), "stopped-waiter", None, SystemTime::now()).unwrap();
    let request = |extra: &[&str]| Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed)
        .env("SHIFU_COMPUTER_HOME", own_home().join("computer-wait-stop")).env_remove("SHIFU_ID")
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/wait-helper").env("SHIFU_COMPUTER_TOKEN", &token)
        .args(["computer", "request", "--app", "com.apple.TextEdit", "--reason", "fill in the form"]).args(extra)
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let printed = |stdout: &[u8]| -> serde_json::Value {
        let out = String::from_utf8_lossy(stdout);
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"))
    };
    // Waiting for the person with a minute to go; Stop is pressed meanwhile.
    let mut child = Waiting(request(&["--wait", "--timeout", "1m"]));
    let deadline = Instant::now() + Duration::from_secs(30);
    let id = loop {
        if let Some(waiting) = grants::list_requests(&fixed, SystemTime::now()).first() { break waiting["id"].as_str().unwrap().to_string(); }
        assert!(Instant::now() < deadline && child.0.try_wait().unwrap().is_none(), "no request was filed");
        std::thread::sleep(Duration::from_millis(20));
    };
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.0.try_wait().unwrap().is_none(), "it returned before Stop");
    record::stop_all(&fixed, SystemTime::now()).unwrap();
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() { break status; }
        assert!(Instant::now() < deadline, "it kept waiting after Stop");
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut out = Vec::new();
    child.0.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    let value = printed(&out);
    assert!(!status.success(), "{value}");
    assert_eq!((&value["error"]["code"], &value["result"]["requestId"], &value["result"]["recovery"]["nextStep"]),
        (&serde_json::json!("computer_stopped"), &serde_json::json!(id), &serde_json::json!("stop")), "{value}");
    let waiting = |fixed: &std::path::Path| grants::list_requests(fixed, SystemTime::now()).iter().map(|r| r["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(waiting(&fixed), [id.clone()], "the card stays");
    // While stopped, --wait asks nothing: the earlier card is not even replaced.
    let output = request(&["--wait"]).wait_with_output().unwrap();
    let value = printed(&output.stdout);
    assert!(!output.status.success(), "{value}");
    assert_eq!((&value["error"]["code"], &value["result"]["recovery"]["nextStep"]), (&serde_json::json!("computer_stopped"), &serde_json::json!("stop")), "{value}");
    assert!(value["result"]["requestId"].is_null(), "{value}");
    assert_eq!(waiting(&fixed), [id.clone()], "a request was filed while stopped");
    // Without --wait, as before: filed, replacing that token's earlier card.
    let output = request(&[]).wait_with_output().unwrap();
    let value = printed(&output.stdout);
    assert!(output.status.success(), "{value}");
    assert_eq!(value["result"]["state"], "waiting", "{value}");
    assert_eq!(waiting(&fixed), [value["result"]["requestId"].as_str().unwrap().to_string()]);
    let _ = std::fs::remove_dir_all(&fixed);
}
