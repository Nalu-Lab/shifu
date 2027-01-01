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

/// The box shows the reply late, and by then its wait is over: the next look ends it, whatever the box holds.
#[test]
fn a_reply_waiting_for_a_late_box_ends_with_its_wait() {
    if let Some(dir) = std::env::var_os("SHIFU_REPLY_TEST_CHILD") {
        let home = PathBuf::from(dir);
        let a = current_conversation(&home, "demo").unwrap();
        let (tmux, mut pump) = (Tmux::from_env(), InboxPump::default());
        let mut tick = || pump.tick(&home, std::slice::from_ref(&a), &tmux, |_| Some(())).unwrap();
        for (id, over) in [("drawn", false), ("stale", true)] {
            fs::write(home.join("box"), "").unwrap();
            reply(&home, &a, id, "A").unwrap();
            tick();
            assert_eq!(receipt(&home, "demo", id).unwrap().phase, Phase::Delivering);
            if over { fs::copy(home.join("next"), home.join("agents/demo.json")).unwrap(); }
            fs::write(home.join("box"), "Yes").unwrap();
            tick();
            if over { break }
            std::thread::sleep(FIRST_LOOK);
            tick();
            assert_eq!(receipt(&home, "demo", id).unwrap().phase, Phase::Written);
            fs::remove_file(path(&home, "demo", id).unwrap()).unwrap();
        }
        let old = receipt(&home, "demo", "stale").unwrap();
        assert_eq!((old.phase, old.reason.as_deref()), (Phase::Unknown, Some("stale_wait")));
        assert_eq!(fs::read_to_string(home.join("entered")).unwrap(), "Enter\n", "only the one whose wait went on");
        return;
    }
    let (home, mut b) = fixture("late");
    b.wait.current.as_mut().unwrap().id = "B".into();
    fs::write(home.join("next"), serde_json::to_vec(&b).unwrap()).unwrap();
    let bin = home.join("tmux");
    fs::write(&bin, r##"#!/bin/sh
cd "$SHIFU_HOME" || exit 1
case "$5" in
    list-panes) echo '%1 0 @1 0';;
    capture-pane) printf '› %s\n' "$(cat box)";;
    display-message) case "$9" in '#{pane_pid}') echo "$PPID";; '#{cursor_x} #{cursor_y}') echo '5 0';; esac;;
    send-keys) echo Enter >> entered;;
esac
"##).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .env("SHIFU_REPLY_TEST_CHILD", &home).env("SHIFU_ID", "demo").env("SHIFU_HOME", &home).env("SHIFU_TMUX", bin)
        .args(["--exact", "inbox::reply_tests::a_reply_waiting_for_a_late_box_ends_with_its_wait"])
        .status().unwrap();
    assert!(status.success() && home.join("entered").exists());
    fs::remove_dir_all(home).unwrap();
}

/// A fake tmux for one Codex conversation in pane `%1`, whose text box shows what was pasted. The record in `next` takes
/// the conversation's place at the moment `at` names: `looked` (the box was seen empty), `set` (just before the paste)
/// or `pasted`. Its hook has then saved it, and still waits for the queue's lock to count the turn.
const TURN_BEGINS: &str = r#"#!/bin/sh
cd "$SHIFU_HOME" || exit 1
moment() {
    [ "$(cat at 2>/dev/null)" = "$1" ] || return 0
    rm at; cp next agents/demo.json
}
case "$5" in
    list-panes) echo '%1 0 @1 0';;
    capture-pane) if [ "$6" = -J ]; then printf '› %s\n' "$(cat buffer)"; else echo '› '; moment looked; fi;;
    display-message) if [ "$9" = '#{pane_pid}' ] && [ ! -e unowned ]; then echo "$PPID"; fi;;
    set-buffer) printf '%s' "$9" > buffer; moment set;;
    paste-buffer) printf '%s\n' "$(cat buffer)" >> pasted; moment pasted;;
    send-keys) echo Enter >> entered;;
esac
"#;

/// What happens in the asking conversation while an answer is on its way to it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Meanwhile {
    /// A turn the person did not begin.
    Turn,
    /// The person writes there.
    Person,
    Approval,
    /// A question tool's menu comes up, and the box still looks empty.
    Menu,
    Ended,
    /// Its transcript goes on, and its record does not say so.
    Transcript,
    /// Its pane turns out to be another's.
    Unowned,
}

/// Given while the question's wait was on screen, or while the agent worked on another turn; when what happens happens
/// (`queued`: before the queue looks); and how far the answer comes in one pass: pasted, and Enter pressed, how often.
type Round = (bool, &'static str, Meanwhile, Phase, (usize, usize));

const WAITS: bool = true;
const WORKS: bool = false;

const ROUNDS: [Round; 25] = [
    (WAITS, "queued", Meanwhile::Turn, Phase::Written, (1, 1)),
    (WAITS, "looked", Meanwhile::Turn, Phase::Written, (1, 1)),
    (WAITS, "set", Meanwhile::Turn, Phase::Written, (1, 1)),
    (WAITS, "pasted", Meanwhile::Turn, Phase::Written, (1, 1)),
    (WORKS, "queued", Meanwhile::Turn, Phase::Written, (1, 1)),
    // The person wrote there meanwhile: as for any reply whose wait is over.
    (WAITS, "queued", Meanwhile::Person, Phase::Cancelled, (0, 0)),
    (WAITS, "looked", Meanwhile::Person, Phase::Cancelled, (0, 0)),
    (WAITS, "set", Meanwhile::Person, Phase::Cancelled, (0, 0)),
    (WAITS, "pasted", Meanwhile::Person, Phase::Unknown, (1, 0)),
    (WORKS, "queued", Meanwhile::Person, Phase::Cancelled, (0, 0)),
    (WORKS, "set", Meanwhile::Person, Phase::Cancelled, (0, 0)),
    (WORKS, "pasted", Meanwhile::Person, Phase::Unknown, (1, 0)),
    // Nothing is typed into an approval: held until it is over, or given back when it came up at the last moment.
    (WAITS, "queued", Meanwhile::Approval, Phase::Queued, (0, 0)),
    (WAITS, "looked", Meanwhile::Approval, Phase::Queued, (0, 0)),
    (WAITS, "set", Meanwhile::Approval, Phase::Cancelled, (0, 0)),
    (WORKS, "set", Meanwhile::Approval, Phase::Cancelled, (0, 0)),
    // Nor into a question tool's menu, whatever the screen shows, and no Enter once the answer is pasted.
    (WAITS, "queued", Meanwhile::Menu, Phase::Queued, (0, 0)),
    (WORKS, "queued", Meanwhile::Menu, Phase::Queued, (0, 0)),
    (WORKS, "looked", Meanwhile::Menu, Phase::Queued, (0, 0)),
    (WORKS, "set", Meanwhile::Menu, Phase::Cancelled, (0, 0)),
    (WORKS, "pasted", Meanwhile::Menu, Phase::Unknown, (1, 0)),
    // Ended: given back too, for when it is reopened.
    (WAITS, "queued", Meanwhile::Ended, Phase::Cancelled, (0, 0)),
    // What cancels any reply cancels this one: a menu of Codex's own may be on, and a pane number can be another's.
    (WAITS, "queued", Meanwhile::Transcript, Phase::Cancelled, (0, 0)),
    (WAITS, "queued", Meanwhile::Unowned, Phase::Cancelled, (0, 0)),
    (WORKS, "queued", Meanwhile::Unowned, Phase::Cancelled, (0, 0)),
];

/// #563: the answer to a question asked with `shifu ask --you` goes in while the question stands, whatever became of the
/// wait it was queued for, and not once the person has written there. A child process for each round, in a home of its
/// own, so no other test can inherit the fake tmux.
#[test]
fn an_answer_outlives_the_wait_it_was_queued_for_while_its_question_stands() {
    use crate::test_common::{test_dir, write_script};
    if let Ok(round) = std::env::var("SHIFU_ANSWER_ROUND") {
        // SAFETY: getppid cannot fail.
        let (_, home) = test_dir::issued(unsafe { libc::getppid() }).unwrap_or_else(|why| panic!("refusing to run: {why}"));
        return answer_on_its_way(&home, &ROUNDS[round.parse::<usize>().unwrap()]);
    }
    let server = test_dir::TmuxServer::new(crate::tmux::find_tmux_bin(), "answer-rounds");
    let children: Vec<_> = ROUNDS.iter().enumerate().map(|(n, round)| {
        let home = test_dir::issue(&format!("shifu-answer-{}-{n}", std::process::id()), &server).unwrap();
        write_script(&home.join("tmux"), TURN_BEGINS);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        server.env(&mut child).env("SHIFU_ANSWER_ROUND", n.to_string()).env("SHIFU_ID", "demo").env("SHIFU_HOME", home.path())
            .env("SHIFU_SOCKET", server.name()).env("SHIFU_TMUX", home.join("tmux"))
            .args(["--exact", "inbox::reply_tests::an_answer_outlives_the_wait_it_was_queued_for_while_its_question_stands"]);
        (child.spawn().unwrap(), home, round)
    }).collect();
    let failed: Vec<_> = children.into_iter().filter_map(|(mut child, _home, round)| (!child.wait().unwrap().success()).then_some(round)).collect();
    assert!(failed.is_empty(), "{failed:?}");
}

/// One round of the test above, in the new `home`.
fn answer_on_its_way(home: &Path, round: &Round) {
    let &(waits, moment, meanwhile, ref phase, typed) = round;
    fs::create_dir(home.join("agents")).unwrap();
    fs::write(home.join("log.jsonl"), "").unwrap();
    // A turn begins: the record as its prompt hook saves it.
    let works = |a: &mut Agent, by_person: bool| {
        a.status = Status::Running;
        a.waiting_for = None;
        a.wait.current = None;
        a.wait.person += u64::from(by_person);
    };
    let mut a = fixture_agent();
    a.wait.person = 1;
    store(home, &a);
    turn_started(home, &a).unwrap();
    let ask = crate::ask_you::record(home, &a, "Demo", vec![], "Merge?", true).unwrap();
    turn_ended(home, &a).unwrap();
    let (id, text) = (format!("answer-{ask}-1"), format!("Answer to {ask}: Yes"));
    if waits {
        enqueue_reply(home, &a, &id, &text, target(home, "A")).unwrap();
    } else {
        works(&mut a, false);
        store(home, &a);
        turn_started(home, &a).unwrap();
        enqueue(home, &a, &id, &text, None, None).unwrap();
    }
    let before = a.clone();
    match meanwhile {
        Meanwhile::Turn | Meanwhile::Person => works(&mut a, meanwhile == Meanwhile::Person),
        Meanwhile::Approval | Meanwhile::Ended => {
            works(&mut a, false);
            a.status = if meanwhile == Meanwhile::Approval { Status::NeedsApproval } else { Status::Exited };
        }
        Meanwhile::Menu => at_menu(&mut a),
        Meanwhile::Transcript => fs::write(home.join("log.jsonl"), "{\"name\":\"request_user_input\"}\n").unwrap(),
        Meanwhile::Unowned => fs::write(home.join("unowned"), "").unwrap(),
    }
    if moment == "queued" {
        store(home, &a);
    } else {
        fs::write(home.join("next"), serde_json::to_vec(&a).unwrap()).unwrap();
        fs::write(home.join("at"), moment).unwrap();
    }
    let lines = |file: &str| fs::read_to_string(home.join(file)).unwrap_or_default().lines().count();
    pump_one(home, &[before], &Tmux::from_env()).unwrap();
    let row = receipt(home, "demo", &id).unwrap();
    assert_eq!((&row.phase, lines("pasted"), lines("entered")), (phase, typed.0, typed.1), "{round:?}: {row:?}");
    assert!(!home.join("at").exists(), "{round:?}: that moment never came");
    // Answered, or given back to be answered again.
    assert_eq!(crate::ask_you::stands(home, &ask, &a), Some(meanwhile != Meanwhile::Person), "{round:?}");
    if row.phase != Phase::Queued { return; }
    // Held at the approval as any message is, or at the menu, and in once that is over.
    assert_eq!(row.wait_id, None, "{round:?}");
    pump_one(home, &[a.clone()], &Tmux::from_env()).unwrap();
    let held = receipt(home, "demo", &id).unwrap();
    let why = if meanwhile == Meanwhile::Menu { QueueWait::Target } else { QueueWait::Approval };
    assert_eq!((held.phase, held.queue_wait, lines("pasted")), (Phase::Queued, Some(why), 0), "{round:?}");
    works(&mut a, false);
    store(home, &a);
    for _ in 0..2 { pump_one(home, &[a.clone()], &Tmux::from_env()).unwrap(); }
    assert_eq!((receipt(home, "demo", &id).unwrap().phase, lines("pasted"), lines("entered")), (Phase::Written, 1, 1), "{round:?}");
}

/// A question tool of the agent's own puts its menu up.
fn at_menu(a: &mut Agent) {
    a.status = Status::NeedsReply;
    a.waiting_for = Some("Which one?".into());
    a.wait.current = Some(crate::agent::Wait { id: "M".into(), kind: WaitKind::QuestionTool, key: "menu".into(), event: "PreToolUse".into(), call: None });
}

#[test]
fn only_an_answer_waits_for_a_menu_by_the_record_any_other_message_goes_by_the_screen() {
    let (home, mut a) = fixture("menu");
    at_menu(&mut a);
    let takes = |id: &str| takes_typing(&enqueue(&home, &a, id, "Yes", None, None).unwrap(), &a, a.status);
    assert_eq!((takes("answer-ask-you-1-2-3"), takes("tell-1-2")), (false, true));
    fs::remove_dir_all(home).unwrap();
}
