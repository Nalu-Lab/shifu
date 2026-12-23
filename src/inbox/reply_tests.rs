use super::*;
use crate::status::WaitKind;
use std::os::unix::fs::PermissionsExt;

fn fixture(label: &str) -> (PathBuf, Agent) {
    let home = crate::test_common::test_dir::root().join(format!("shifu-reply-{label}-{}", std::process::id()));
    fs::create_dir_all(home.join("agents")).unwrap();
    fs::write(home.join("log.jsonl"), "").unwrap();
    let agent = fixture_agent();
    store(&home, &agent);
    (home, agent)
}

/// A Codex conversation `demo` in pane `%1` whose turn has ended, on wait `A`.
fn fixture_agent() -> Agent {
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
    agent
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

/// A fake tmux for one Codex conversation in pane `%1`, whose text box shows what was pasted. The record in `next` (and
/// the turn counts in `next-stopped`) take their place at the moment `at` names: `looked` (the box was seen empty),
/// `set` (just before the paste) or `pasted`.
const TURN_BEGINS: &str = r#"#!/bin/sh
cd "$SHIFU_HOME" || exit 1
moment() {
    [ "$(cat at 2>/dev/null)" = "$1" ] || return 0
    rm at; cp next agents/demo.json
    [ ! -e next-stopped ] || cp next-stopped inbox/demo/.stopped
}
case "$5" in
    list-panes) echo '%1 0 @1 0';;
    capture-pane) if [ "$6" = -J ]; then printf '› %s\n' "$(cat buffer)"; else echo '› '; moment looked; fi;;
    display-message) if [ "$9" = '#{pane_pid}' ]; then echo "$PPID"; fi;;
    set-buffer) printf '%s' "$9" > buffer; moment set;;
    paste-buffer) printf '%s\n' "$(cat buffer)" >> pasted; moment pasted;;
    send-keys) echo Enter >> entered;;
esac
"#;

/// #563: the answer to a question asked with `shifu ask --you` was queued for the wait on screen, and the agent's next
/// turn begins before it is in, at each moment of the way. The question stands unless the person began that turn.
// Run in a child, as above.
#[test]
fn an_answer_outlives_the_wait_it_was_queued_for_while_its_question_stands() {
    if let Some(dir) = std::env::var_os("SHIFU_REPLY_TEST_CHILD") {
        let home = PathBuf::from(dir);
        for (moment, by_person, during, phase, typed) in [
            ("queued", false, Status::Running, Phase::Written, (1, 1)),
            ("looked", false, Status::Running, Phase::Written, (1, 1)),
            ("set", false, Status::Running, Phase::Written, (1, 1)),
            ("pasted", false, Status::Running, Phase::Written, (1, 1)),
            // The person wrote there meanwhile: as for any reply whose wait is over.
            ("queued", true, Status::Running, Phase::Cancelled, (0, 0)),
            ("looked", true, Status::Running, Phase::Cancelled, (0, 0)),
            ("set", true, Status::Running, Phase::Cancelled, (0, 0)),
            ("pasted", true, Status::Running, Phase::Unknown, (1, 0)),
            // Nothing is typed into an approval: held until it is over, or given back when it came up at the last moment.
            ("queued", false, Status::NeedsApproval, Phase::Queued, (0, 0)),
            ("looked", false, Status::NeedsApproval, Phase::Queued, (0, 0)),
            ("set", false, Status::NeedsApproval, Phase::Cancelled, (0, 0)),
            // Ended: given back too, for when it is reopened.
            ("queued", false, Status::Exited, Phase::Cancelled, (0, 0)),
        ] {
            let what = format!("{moment} by_person={by_person} {during:?}");
            answer_as_a_turn_begins(&home, moment, by_person, during, phase, typed, &what);
        }
        return;
    }
    let (home, _) = fixture("answer");
    let bin = home.join("tmux");
    fs::write(&bin, TURN_BEGINS).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .env("SHIFU_REPLY_TEST_CHILD", &home)
        .env("SHIFU_ID", "demo")
        .env("SHIFU_HOME", &home)
        .env("SHIFU_TMUX", bin)
        .args(["--exact", "inbox::reply_tests::an_answer_outlives_the_wait_it_was_queued_for_while_its_question_stands"])
        .status()
        .unwrap();
    assert!(status.success());
    fs::remove_dir_all(home).unwrap();
}

/// One round of the test above, in `home`: `typed` is how often the answer was pasted and Enter pressed after one pass
/// of the pump.
fn answer_as_a_turn_begins(home: &Path, moment: &str, by_person: bool, during: Status, phase: Phase, typed: (usize, usize), what: &str) {
    for left in ["pasted", "entered", "next-stopped"] { let _ = fs::remove_file(home.join(left)); }
    let _ = fs::remove_dir_all(home.join("inbox"));
    let _ = fs::remove_dir_all(home.join("asks"));
    let mut a = fixture_agent();
    store(home, &a);
    turn_started(home, &a, true).unwrap();
    let ask = crate::ask_you::record(home, &a, "Demo", vec![], "Merge?").unwrap();
    turn_ended(home, &a).unwrap();
    let id = format!("answer-{ask}-1");
    enqueue_reply(home, &a, &id, &format!("Answer to {ask}: Yes"), target(home, "A")).unwrap();
    let waiting = a.clone();
    // The turn that begins: its record, and its counts as the prompt hook leaves them.
    a.status = during;
    a.waiting_for = None;
    a.wait.current = None;
    let stopped = home.join("inbox/demo/.stopped");
    let before = fs::read(&stopped).unwrap();
    turn_started(home, &a, by_person).unwrap();
    if moment == "queued" {
        store(home, &a);
    } else {
        fs::rename(&stopped, home.join("next-stopped")).unwrap();
        fs::write(&stopped, before).unwrap();
        fs::write(home.join("next"), serde_json::to_vec(&a).unwrap()).unwrap();
        fs::write(home.join("at"), moment).unwrap();
    }
    let lines = |file: &str| fs::read_to_string(home.join(file)).unwrap_or_default().lines().count();
    pump_one(home, &[waiting], &Tmux::from_env()).unwrap();
    let row = receipt(home, "demo", &id).unwrap();
    assert_eq!((&row.phase, lines("pasted"), lines("entered")), (&phase, typed.0, typed.1), "{what}: {row:?}");
    // Answered, or given back to be answered again.
    assert_eq!(crate::ask_you::stands(home, &ask, &a), !by_person, "{what}");
    if row.phase != Phase::Queued { return; }
    // Held at the approval as any message is, and in once it is over.
    assert_eq!(row.wait_id, None, "{what}");
    pump_one(home, &[a.clone()], &Tmux::from_env()).unwrap();
    let held = receipt(home, "demo", &id).unwrap();
    assert_eq!((held.phase, held.queue_wait, lines("pasted")), (Phase::Queued, Some(QueueWait::Approval), 0), "{what}");
    a.status = Status::Running;
    store(home, &a);
    for _ in 0..2 { pump_one(home, &[a.clone()], &Tmux::from_env()).unwrap(); }
    assert_eq!((receipt(home, "demo", &id).unwrap().phase, lines("pasted"), lines("entered")), (Phase::Written, 1, 1), "{what}");
}
