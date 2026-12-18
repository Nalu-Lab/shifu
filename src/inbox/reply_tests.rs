use super::*;
use crate::status::WaitKind;
use std::os::unix::fs::PermissionsExt;

fn fixture(label: &str) -> (PathBuf, Agent) {
    let home = crate::test_common::test_dir::root().join(format!("shifu-reply-{label}-{}", std::process::id()));
    fs::create_dir_all(home.join("agents")).unwrap();
    fs::write(home.join("log.jsonl"), "").unwrap();
    let mut agent: Agent = serde_json::from_value(serde_json::json!({
        "name":"demo", "kind":"codex", "command":"codex", "status":"needs_reply", "status_since":1,
        "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1", "waiting_for":"Continue?"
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

fn target<'a>(home: &Path, wait: &'a str) -> ReplyTarget<'a> {
    let path = home.join("log.jsonl");
    let stamp = FileStamp::read(&path).unwrap();
    ReplyTarget { session_id: "s", pane: "%1", wait_id: wait, codex_log: Some((path, stamp)) }
}

fn reply(home: &Path, a: &Agent, id: &str, wait: &str) -> Res<Input> {
    enqueue_reply(home, a, id, "Yes", target(home, wait))
}

#[test]
fn only_one_claim_and_retries_survive_the_end_of_the_wait() {
    let (home, mut a) = fixture("claim");
    let (x, y) = std::thread::scope(|scope| {
        let first = scope.spawn(|| reply(&home, &a, "one", "A"));
        let second = scope.spawn(|| enqueue_reply(&home, &a, "two", "No", target(&home, "A")));
        (first.join().unwrap(), second.join().unwrap())
    });
    let row = match (x, y) {
        (Ok(row), Err(e)) | (Err(e), Ok(row)) if e == "already_answered" => row,
        other => panic!("{other:?}"),
    };
    a.status = Status::Running;
    a.wait.current = None;
    store(&home, &a);
    let retry = || enqueue_reply(&home, &a, &row.id, &row.text, target(&home, "A"));
    assert_eq!(retry().unwrap().phase, Phase::Queued);
    assert!(enqueue_reply(&home, &a, &row.id, "different", target(&home, "A")).is_err());
    assert!(enqueue(&home, &a, &row.id, &row.text, None, None).is_err());
    assert!(reply(&home, &a, &row.id, "B").is_err());
    a.created_at += 1;
    store(&home, &a);
    assert!(enqueue_reply(&home, &a, &row.id, &row.text, target(&home, "A")).is_err());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn orphaned_replies_stop_waiting_without_claiming_delivery() {
    let (home, a) = fixture("orphan");
    let row = reply(&home, &a, "one", "A").unwrap();
    assert_eq!(reply_status(&home, "demo", "one"), Ok(Phase::Queued));
    fs::remove_file(home.join("agents/demo.json")).unwrap();
    assert_eq!(reply_status(&home, "demo", "one"), Ok(Phase::Cancelled));
    let mut written = row;
    written.phase = Phase::Written;
    save(&path(&home, "demo", "one").unwrap(), &written).unwrap();
    assert_eq!(reply_status(&home, "demo", "one"), Ok(Phase::Unknown));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn transcript_changes_and_interrupted_turns_do_not_accept_replies() {
    let (home, mut a) = fixture("native");
    let mut missing = target(&home, "A");
    missing.codex_log = None;
    assert_eq!(enqueue_reply(&home, &a, "missing", "Yes", missing).unwrap_err(), "stale_wait");
    reply(&home, &a, "one", "A").unwrap();
    fs::write(home.join("log.jsonl"), "{\"name\":\"request_user_input\"}\n").unwrap();
    pump_one(&home, &[a.clone()], &Tmux::from_env()).unwrap();
    assert_eq!(receipt(&home, "demo", "one").unwrap().phase, Phase::Cancelled);
    for event in ["Interrupt", "StopFailure"] {
        a.wait.current.as_mut().unwrap().event = event.into();
        store(&home, &a);
        assert_eq!(reply(&home, &a, "two", "A").unwrap_err(), "stale_wait");
    }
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
        // The pane is live and looks like Codex, but its owner cannot be verified.
        fs::write(home.join("unowned"), "").unwrap();
        reply(&home, &a, "unowned", "A").unwrap();
        pump_one(&home, std::slice::from_ref(&a), &Tmux::from_env()).unwrap();
        assert_eq!(receipt(&home, "demo", "unowned").unwrap().phase, Phase::Cancelled);
        assert!(!home.join("entered").exists() && !home.join("pasted").exists());
        fs::remove_file(home.join("unowned")).unwrap();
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
    display-message) if [ "$9" = '#{pane_pid}' ] && [ ! -e unowned ]; then echo "$PPID"; fi;;
    paste-buffer) touch pasted; cp next agents/demo.json;;
    send-keys) echo Enter >> entered;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .env("SHIFU_REPLY_TEST_CHILD", &home)
        .env("SHIFU_ID", "demo")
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
