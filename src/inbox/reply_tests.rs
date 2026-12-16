use super::*;
use crate::status::WaitKind;
use std::os::unix::fs::PermissionsExt;

fn fixture(label: &str) -> (PathBuf, Agent) {
    let home = std::env::temp_dir().join(format!("shifu-reply-{label}-{}", std::process::id()));
    fs::create_dir_all(home.join("agents")).unwrap();
    let mut agent: Agent = serde_json::from_value(serde_json::json!({
        "name":"demo", "kind":"codex", "command":"codex", "status":"needs_reply", "status_since":1,
        "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
    }))
    .unwrap();
    agent.wait.current = Some(crate::agent::Wait {
        id: "A".into(),
        kind: WaitKind::TurnQuestion,
        key: "first".into(),
        event: "Stop".into(),
        call: None,
    });
    store(&home, &agent);
    (home, agent)
}

fn store(home: &Path, a: &Agent) {
    fs::write(
        home.join("agents/demo.json"),
        serde_json::to_vec(a).unwrap(),
    )
    .unwrap();
}

fn reply(home: &Path, a: &Agent, id: &str, wait: &str) -> Res<Input> {
    enqueue_reply(home, a, id, "Yes", "s", "%1", wait)
}

#[test]
fn only_one_claim_and_retries_survive_the_end_of_the_wait() {
    let (home, mut a) = fixture("claim");
    let (x, y) = std::thread::scope(|scope| {
        let first = scope.spawn(|| reply(&home, &a, "one", "A"));
        let second = scope.spawn(|| enqueue_reply(&home, &a, "two", "No", "s", "%1", "A"));
        (first.join().unwrap(), second.join().unwrap())
    });
    let row = match (x, y) {
        (Ok(row), Err(e)) | (Err(e), Ok(row)) if e == "already_answered" => row,
        other => panic!("{other:?}"),
    };
    a.status = Status::Running;
    a.wait.current = None;
    store(&home, &a);
    let retry = || enqueue_reply(&home, &a, &row.id, &row.text, "s", "%1", "A");
    assert_eq!(retry().unwrap().phase, Phase::Queued);
    assert!(enqueue_reply(&home, &a, &row.id, "different", "s", "%1", "A").is_err());
    assert!(enqueue(&home, &a, &row.id, &row.text, None, None).is_err());
    assert!(reply(&home, &a, &row.id, "B").is_err());
    a.created_at += 1;
    store(&home, &a);
    assert!(enqueue_reply(&home, &a, &row.id, &row.text, "s", "%1", "A").is_err());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn only_current_turn_waits_accept_replies() {
    let (home, a) = fixture("stale");
    let mut changed = a.clone();
    for kind in [WaitKind::QuestionTool, WaitKind::Approval] {
        changed.wait.current.as_mut().unwrap().kind = kind;
        store(&home, &changed);
        assert_eq!(reply(&home, &a, "one", "A").unwrap_err(), "stale_wait");
    }
    store(&home, &a);
    reply(&home, &a, "one", "A").unwrap();
    let wait = changed.wait.current.as_mut().unwrap();
    wait.kind = WaitKind::TurnDone;
    wait.id = "B".into();
    store(&home, &changed);
    assert_eq!(reply(&home, &a, "two", "A").unwrap_err(), "stale_wait");
    pump_one(&home, &[a], &Tmux::from_env()).unwrap();
    let old = receipt(&home, "demo", "one").unwrap();
    assert_eq!(old.phase, Phase::Cancelled);
    assert_eq!(old.reason.as_deref(), Some("stale_wait"));
    reply(&home, &changed, "two", "B").unwrap();
    fs::remove_dir_all(home).unwrap();
}

// Run in a child so no other test can inherit the fake tmux or home.
#[test]
fn replacement_during_paste_never_gets_enter() {
    if let Some(dir) = std::env::var_os("SHIFU_REPLY_TEST_CHILD") {
        let home = PathBuf::from(dir);
        let a = current_conversation(&home, "demo").unwrap();
        reply(&home, &a, "one", "A").unwrap();
        pump_one(&home, &[a], &Tmux::from_env()).unwrap();
        let old = receipt(&home, "demo", "one").unwrap();
        assert_eq!(old.phase, Phase::Unknown, "{old:?}");
        assert_eq!(old.reason.as_deref(), Some("stale_wait"));
        assert!(!home.join("entered").exists());
        let b = current_conversation(&home, "demo").unwrap();
        assert_eq!(reply(&home, &b, "one", "A").unwrap().phase, Phase::Unknown);
        reply(&home, &b, "two", "B").unwrap();
        pump_one(&home, &[b], &Tmux::from_env()).unwrap();
        assert_eq!(fs::read_to_string(home.join("entered")).unwrap(), "Enter\n");
        return;
    }
    let (home, mut b) = fixture("paste");
    b.wait.current.as_mut().unwrap().id = "B".into();
    fs::write(home.join("next"), serde_json::to_vec(&b).unwrap()).unwrap();
    let bin = home.join("tmux");
    fs::write(
        &bin,
        r#"#!/bin/sh
cd "$SHIFU_HOME" || exit 1
case "$5" in
    list-panes) echo '%1 0 @1 0';;
    capture-pane) if [ "$6" = -J ]; then echo '› Yes'; else echo '› '; fi;;
    paste-buffer) cp next agents/demo.json;;
    send-keys) echo Enter >> entered;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .env("SHIFU_REPLY_TEST_CHILD", &home)
        .env("SHIFU_HOME", &home)
        .env("SHIFU_TMUX", bin)
        .args([
            "--exact",
            "inbox::reply_tests::replacement_during_paste_never_gets_enter",
        ])
        .status()
        .unwrap();
    assert!(status.success() && home.join("entered").exists());
    fs::remove_dir_all(home).unwrap();
}
