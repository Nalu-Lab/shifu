//! Exercise the actual status/tell commands; only the external tmux boundary is replaced.

mod common;

use serde_json::{Value, json};
use std::{fs, process::Command};

const WELCOME: &str = "  >_ OpenAI Codex (v0.169.0)\n  To get started, describe a task or try one of these commands:\n\n› Ask Codex to do anything\n  GPT-6.1-Sol max\n  ← for agents · ? for shortcuts\n";

#[test]
fn only_a_fresh_codex_at_its_empty_welcome_prompt_accepts_the_first_message() {
    let root = common::test_dir::root().join(format!("shifu-bridge-startup-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let tmux = root.join("tmux");
    common::write_script(&tmux, r#"#!/bin/sh
case " $* " in
  *" list-panes "*)
    printf 'listed\n' >> "$SHIFU_HOME/queries"
    case " $* " in
      *pane_dead*pane_title*) printf '%%1 %s @1 0\tReview draft\n' "$SHIFU_TEST_DEAD" ;;
      *pane_dead*) printf '%%1 %s @1 0\n' "$SHIFU_TEST_DEAD" ;;
      *) printf '%%1 Codex\n' ;;
    esac ;;
  *" capture-pane "*)
    [ "$SHIFU_TEST_CAPTURE_FAIL" = 1 ] && exit 1
    cat "$SHIFU_HOME/screen.txt" ;;
  *" set-buffer "*|*" paste-buffer "*|*" send-keys "*)
    printf '%s\n' "$*" >> "$SHIFU_HOME/sent.txt" ;;
esac
"#);
    for (case, kind, status, screen, dead, capture_fail, expected) in [
        ("ready", "codex", "starting", WELCOME.to_string(), false, false, "idle"),
        ("draft", "codex", "starting", WELCOME.replace("Ask Codex to do anything", "unfinished user draft"), false, false, "starting"),
        ("trust", "codex", "starting", format!("{WELCOME}\nDo you trust the files in this folder?\nEnter to confirm"), false, false, "starting"),
        ("approval", "codex", "starting", format!("{WELCOME}\nWould you like to run this command?\n› 1. Yes"), false, false, "starting"),
        ("busy", "codex", "starting", format!("{WELCOME}\nesc to interrupt"), false, false, "starting"),
        ("running", "codex", "running", WELCOME.to_string(), false, false, "running"),
        ("other-kind", "codebuddy", "starting", WELCOME.to_string(), false, false, "starting"),
        ("dead", "codex", "starting", WELCOME.to_string(), true, false, "exited"),
        ("unknown", "codex", "starting", "Loading…".into(), false, false, "starting"),
        ("unreadable", "codex", "starting", WELCOME.to_string(), false, true, "starting"),
    ] {
        let home = root.join(case);
        fs::create_dir_all(home.join("agents")).unwrap();
        let record = json!({"name":"codex-daily", "kind":kind, "command":kind, "cwd":"/test/daily",
            "created_at":100, "status":status, "status_since":100, "window_id":"@1", "pane_id":"%1",
            "session_id":null, "last_message":null});
        let record_text = serde_json::to_string(&record).unwrap();
        fs::write(home.join("agents/codex-daily.json"), &record_text).unwrap();
        fs::write(home.join("screen.txt"), screen).unwrap();
        let cli = || {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
            cmd.env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "isolated-test").env("SHIFU_TMUX", &tmux)
                .env("SHIFU_TEST_DEAD", if dead { "1" } else { "0" })
                .env("SHIFU_TEST_CAPTURE_FAIL", if capture_fail { "1" } else { "0" });
            cmd
        };
        let out = cli().args(["status", "--json"]).output().unwrap();
        assert!(out.status.success(), "{case}: {:?}", out);
        let rows: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(rows[0]["status"], expected, "{case}");
        assert_eq!(rows[0]["title"], "Review draft");
        assert_eq!(fs::read_to_string(home.join("queries")).unwrap().lines().count(), 1);
        let sent = cli().args(["tell", "codex-daily", "--from", "test", "start analysis"]).output().unwrap();
        assert_eq!(sent.status.success(), expected == "idle", "{case}: {:?}", sent);
        assert_eq!(home.join("sent.txt").exists(), expected == "idle", "{case}");
        assert_eq!(fs::read_to_string(home.join("agents/codex-daily.json")).unwrap(), record_text);
    }
    fs::remove_dir_all(root).unwrap();
}

/// A copy of a record someone kept is no conversation: what is asked of its name is not done to the one it speaks of.
#[test]
fn a_copy_of_a_record_is_not_acted_on_as_the_conversation_it_names() {
    let root = common::test_dir::root().join(format!("shifu-record-copy-{}", std::process::id()));
    fs::create_dir_all(root.join("agents")).unwrap();
    let tmux = root.join("tmux");
    common::write_script_mode(&tmux, "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$SHIFU_HOME/called.txt\"\nexit 1\n", 0o700);
    let record = serde_json::to_string(&json!({"name":"build", "kind":"claude", "command":"claude", "cwd":"/test/build",
        "created_at":100, "status":"exited", "status_since":100, "window_id":"@1", "pane_id":"%1",
        "session_id":"0a0a0a0a-0000-4000-8000-000000000001", "last_message":null})).unwrap();
    let files = [root.join("agents/build.json"), root.join("agents/build-backup.json")];
    for file in &files { fs::write(file, &record).unwrap(); }
    for args in [&["act", "close", "build-backup", "@7"][..], &["act", "resume", "build-backup", "@7"], &["resume", "build-backup"],
        &["tell", "build-backup", "--from", "test", "hello"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_shifu")).args(args)
            .env("HOME", &root).env("SHIFU_HOME", &root).env("SHIFU_SOCKET", "isolated-test").env("SHIFU_TMUX", &tmux).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains("build-backup"), "{args:?}: {out:?}");
        for file in &files { assert_eq!(fs::read_to_string(file).unwrap(), record, "{args:?}: {}", file.display()); }
    }
    let called = fs::read_to_string(root.join("called.txt")).unwrap_or_default();
    assert!(!called.contains("kill") && !called.contains("new-") && !called.contains("respawn"), "{called}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_empty_status_report_does_not_launch_tmux() {
    let root = common::test_dir::root().join(format!("shifu-empty-status-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let tmux = root.join("tmux");
    common::write_script_mode(&tmux, "#!/bin/sh\ntouch \"$SHIFU_HOME/called\"\nexit 1\n", 0o700);
    let out = Command::new(env!("CARGO_BIN_EXE_shifu")).args(["status", "--json"])
        .env("SHIFU_HOME", &root).env("SHIFU_TMUX", &tmux).output().unwrap();
    assert!(out.status.success());
    assert_eq!(serde_json::from_slice::<Value>(&out.stdout).unwrap(), json!([]));
    assert!(!root.join("called").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn reports_finish_quietly_when_the_pipe_reader_leaves() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    let root = common::test_dir::root().join(format!("shifu-closed-report-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    for args in [&["ls"][..], &["status"], &["status", "--json"], &["added"], &["added", "--json"], &["added", "--help"]] {
        let (reader, writer) = UnixStream::pair().unwrap();
        drop(reader);
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_shifu")).args(args)
            .env("HOME", &root).env_remove("KIMI_CODE_HOME").env("SHIFU_HOME", &root).env("SHIFU_TMUX", "/usr/bin/false")
            .stdout(OwnedFd::from(writer)).output().unwrap();
        assert!(result.status.success(), "{args:?}: {}", String::from_utf8_lossy(&result.stderr));
        assert!(result.stderr.is_empty());
    }
    std::fs::remove_dir(root).unwrap();
}
