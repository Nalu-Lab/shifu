use std::process::Command;

/// A home of its own for the CLI: the shell running the tests may point SHIFU_HOME at a real one, whose recorded
/// language would change the text these tests read.
fn own_home() -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!("shifu-test-home-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    home
}

#[test]
fn common_guide_is_available_without_a_native_helper() {
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", own_home().join("computer-fixed"))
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
    for command in ["capabilities", "list-windows", "get-app-state", "--window-id", "--session", "--wait-for", "--expect-path", "--restore-window", "observation_failed", "screenshot", "treeDiff", "baselineSnapshotId", "--full-tree", "--background-only"] {
        assert!(guide.contains(command), "guide must explain {command}");
    }
    assert!(!run(&["--app", "unused"]).status.success());
}

#[test]
#[cfg(target_os = "macos")]
fn background_only_rejects_foreground_routes_without_starting_a_helper() {
    for args in [
        vec!["permissions", "--background-only"],
        vec!["click", "--app", "test", "--element-index", "1", "--background-only"],
        vec!["paste-text", "--app", "test", "--text", "hello", "--background-only"],
        vec!["get-app-state", "--app", "test", "--restore-window", "--background-only"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", own_home().join("computer-fixed"))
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
#[cfg(target_os = "macos")]
fn background_only_stops_after_the_real_cli_sees_an_old_helper() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let home = std::path::PathBuf::from(format!("/tmp/shifu-bg-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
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
                writeln!(stream, "{}", serde_json::json!({"ok":true,"result":{"relay":1,"helperCurrent":true,"preparing":true}})).unwrap();
                continue;
            }
            assert_eq!(request["method"], "handshake", "an action was sent before capability negotiation");
            writeln!(stream, "{}", serde_json::json!({"ok":true,"result":{"supports":{"input":{"background":true}}}})).unwrap();
            break;
        }
    });
    let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", own_home().join("computer-fixed"))
        .args(["computer", "set-value", "--app", "test", "--element-index", "1", "--value", "hello", "--background-only"])
        .env("SHIFU_COMPUTER_HOME", &home)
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

/// A relay from before `preparing` (same protocol, no `preparing` in relayInfo) is kept: replacing it would end
/// the helper and the snapshots of every session using it. The CLI sends it no `preparing` marks, and a refusal it
/// records itself is not recorded by the CLI again.
#[test]
#[cfg(target_os = "macos")]
fn a_relay_from_before_preparing_is_kept_and_a_refusal_is_recorded_once() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let home = std::path::PathBuf::from(format!("/tmp/shifu-old-relay-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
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
                "relayInfo" => writeln!(stream, "{}", serde_json::json!({"ok":true,"result":{"relay":1,"helperCurrent":true}})).unwrap(),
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
    let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", &fixed)
        .args(["computer", "click", "--app", "test", "--x", "1", "--y", "1", "--wait-for-window", "Done", "--timeout-ms", "100"])
        .env("SHIFU_COMPUTER_HOME", &home)
        .env("SHIFU_COMPUTER_HELPER", "/nonexistent/old-relay-helper")
        .output().unwrap();
    let seen = server.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
    let methods: Vec<&str> = seen.iter().map(|r| r["method"].as_str().unwrap_or("")).collect();
    // The typing question comes when the person's settings ask for it (they do by default).
    let without_question: Vec<&str> = methods.iter().copied().filter(|m| *m != "typingState").collect();
    assert_eq!(without_question, ["relayInfo", "handshake", "listWindows"], "{}", String::from_utf8_lossy(&output.stdout));
    assert!(seen.iter().all(|r| r.get("preparing").is_none()), "{seen:?}");
    // As main sends them: the questions without a stop generation, the window list with one.
    for r in &seen {
        assert_eq!(r.get("stopGeneration").is_some(), r["method"] == "listWindows", "{r}");
    }
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["error"]["code"], "computer_stopped");
    // The old relay holds the one row; the CLI added none.
    let rows = std::fs::read_dir(fixed.join("actions")).map(|days| days.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap().lines().count()).sum::<usize>()).unwrap_or(0);
    assert_eq!(rows, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn doctor_reports_the_missing_helper_without_opening_permissions() {
    let output = Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", own_home()).env("SHIFU_COMPUTER_TEST_FIXED_HOME", own_home().join("computer-fixed"))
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
