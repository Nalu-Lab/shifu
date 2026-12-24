use super::*;
use crate::status::WaitKind;

/// A home this test makes itself: `create_dir` refuses one already there, so cleanup removes only what it created.
fn fresh_home(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = (0..1000)
        .map(|n| crate::test_common::test_dir::root().join(format!("dq3-ask-you-{tag}-{}-{nanos}-{n}", std::process::id())))
        .find(|dir| match std::fs::create_dir(dir) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => panic!("cannot make {}: {e}", dir.display()),
        })
        .expect("a free folder name");
    std::fs::create_dir(dir.join("agents")).unwrap();
    dir
}

/// A Claude conversation `demo` in the middle of a turn, session `s`, pane `%1`.
fn running() -> Agent {
    serde_json::from_value(serde_json::json!({
        "name": "demo", "kind": "claude", "command": "claude", "status": "running", "status_since": 1,
        "cwd": "/work", "created_at": 1, "session_id": "s", "pane_id": "%1"
    })).unwrap()
}

fn store(home: &Path, a: &Agent) {
    std::fs::write(home.join("agents/demo.json"), serde_json::to_vec(a).unwrap()).unwrap();
}

/// `a`'s turn ends (as the Stop hook records it): it waits on the person with wait `wait`.
fn ends_turn(home: &Path, a: &mut Agent, wait: &str) {
    a.status = Status::NeedsReply;
    a.status_since = now_secs();
    a.waiting_for = Some("Merge it?".into());
    a.wait.current = Some(crate::agent::Wait { id: wait.into(), kind: WaitKind::TurnQuestion, event: "Stop".into(), key: wait.into(), call: None });
    store(home, a);
    inbox::turn_ended(home, a).unwrap();
}

/// A question whose asker's pane said who asks (`cmd_ask`).
fn record(home: &Path, a: &Agent, title: &str, options: Vec<String>, question: &str) -> Res<String> {
    super::record(home, a, title, options, question, true)
}

fn asked(home: &Path, a: &Agent) -> String {
    record(home, a, "Demo", vec!["Yes, merge".into(), "Not yet".into()], "Merge PR 12?").unwrap()
}

fn no_wake() -> Res<Agent> {
    panic!("an awake conversation is not woken")
}

fn reply(home: &Path, id: &str, text: &str, a: &Agent) -> Res<Input> {
    answer(home, id, text, a, false, None, no_wake)
}

/// The queued messages to `demo`, as the inbox keeps them.
fn queued(home: &Path) -> Vec<inbox::ReceiptSummary> {
    inbox::recent(home, "demo").unwrap_or_default()
}

#[test]
fn a_question_is_recorded_with_its_options_and_shown_only_while_its_turn_waits() {
    let home = fresh_home("record");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    assert!(id.starts_with(PREFIX), "{id}");
    let open = open_asks(&home);
    assert_eq!(open.len(), 1);
    assert_eq!((open[0].options.as_slice(), open[0].question.as_str()), (&["Yes, merge".to_string(), "Not yet".into()][..], "Merge PR 12?"));
    // Still in the turn that asked: nothing waits on the person yet, and nothing is sent anywhere.
    assert_eq!(current(&home, &open, &a, Status::Running), None);
    assert!(queued(&home).is_empty());
    ends_turn(&home, &mut a, "A");
    let shown = current(&home, &open_asks(&home), &a, Status::NeedsReply).unwrap();
    let at = open[0].at;
    assert_eq!(shown, Pending { id: id.clone(), question: "Merge PR 12?".into(), options: vec!["Yes, merge".into(), "Not yet".into()], at });
    assert_eq!(serde_json::to_value(&shown).unwrap(),
        serde_json::json!({"id": id, "question": "Merge PR 12?", "options": ["Yes, merge", "Not yet"], "at": at}));
    assert!(status_lines(&shown).contains("Yes, merge / Not yet") && status_lines(&shown).contains(&id));
    // The app's list reads the same question through `OpenAsks`.
    assert_eq!(OpenAsks::load(&home).of(&a, Status::NeedsReply), Some(shown.clone()));
    assert_eq!(OpenAsks::load(&home).of(&a, Status::Running), None);
    // Put to sleep (#361), it still waits on the question.
    let mut asleep = a.clone();
    asleep.asleep = true;
    assert!(current(&home, &open_asks(&home), &asleep, Status::Exited).is_some());
    // Another conversation's row does not show it, nor does a new session of this one.
    let mut other = a.clone();
    other.name = "other".into();
    assert_eq!(current(&home, &open_asks(&home), &other, Status::NeedsReply), None);
    let mut restarted = a.clone();
    restarted.session_id = Some("s2".into());
    assert_eq!(current(&home, &open_asks(&home), &restarted, Status::NeedsReply), None);
    // The person typed something else in its terminal and that turn ended too: it no longer waits on the question.
    ends_turn(&home, &mut a, "B");
    assert_eq!(current(&home, &open_asks(&home), &a, Status::NeedsReply), None);
    assert!(reply(&home, &id, "Yes, merge", &a).is_err());
    assert!(!home.join(format!("asks/{id}.reply")).exists());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn bad_questions_are_refused_before_anything_is_recorded() {
    let home = fresh_home("check");
    let a = running();
    for (options, question) in [
        (vec![], ""),
        (vec!["two\nlines".to_string()], "Q?"),
        (vec!["".to_string()], "Q?"),
        (vec!["Yes".to_string(), "Yes".into()], "Q?"),
        ((0..10).map(|n| n.to_string()).collect(), "Q?"),
    ] {
        assert!(record(&home, &a, "Demo", options, question).is_err());
    }
    assert!(record(&home, &a, "Demo", vec![], &"x".repeat(MAX_QUESTION + 1)).is_err());
    assert!(open_asks(&home).is_empty());
    assert_eq!(parse(&["--you".into(), "--option".into(), " Yes ".into(), "Go".into(), "on?".into()]).unwrap(), (vec!["Yes".into()], "Go on?".into()));
    assert!(parse(&["--you".into(), "--wait".into(), "5".into(), "Q".into()]).is_err());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn the_first_answer_wins_and_goes_through_the_guard_to_the_wait_it_answers() {
    let home = fresh_home("first");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    // Before the asking turn ends there is no wait to answer: refused, and nothing is claimed.
    assert!(reply(&home, &id, "Yes, merge", &a).is_err());
    assert!(!home.join(format!("asks/{id}.reply")).exists());
    ends_turn(&home, &mut a, "A");
    let (x, y) = std::thread::scope(|s| {
        let one = s.spawn(|| reply(&home, &id, "Yes, merge", &a));
        let two = s.spawn(|| reply(&home, &id, "Not yet", &a));
        (one.join().unwrap(), two.join().unwrap())
    });
    let input = match (x, y) {
        (Ok(input), Err(_)) | (Err(_), Ok(input)) => input,
        other => panic!("{other:?}"),
    };
    assert_eq!(input.phase, Phase::Queued);
    assert_eq!(input.wait_id.as_deref(), Some("A"), "bound to the wait the question left on screen");
    assert!(input.text == "Answer to ".to_string() + &id + ": Yes, merge" || input.text == "Answer to ".to_string() + &id + ": Not yet");
    assert_eq!(queued(&home).len(), 1);
    assert!(open_asks(&home).is_empty());
    assert!(answered(&home, &home.join("asks"), &id));
    assert_eq!(current(&home, &open_asks(&home), &a, Status::NeedsReply), None);
    assert!(reply(&home, &id, "again", &a).is_err());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_delivery_the_guard_cancels_gives_the_question_back() {
    let home = fresh_home("guard");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    // The wait on screen changed after the person read the row (same turn count): refused, not claimed.
    let mut changed = a.clone();
    changed.wait.current.as_mut().unwrap().id = "A2".into();
    store(&home, &changed);
    assert!(reply(&home, &id, "Yes, merge", &a).is_err());
    assert!(!answered(&home, &home.join("asks"), &id));
    // Queued while the wait was the same, then the wait changed before it went in: the inbox cancels it ...
    store(&home, &a);
    let first = reply(&home, &id, "Yes, merge", &a).unwrap();
    store(&home, &changed);
    inbox::pump_one(&home, std::slice::from_ref(&a), &crate::tmux::Tmux::from_env()).unwrap();
    let cancelled = inbox::receipt(&home, "demo", &first.id).unwrap();
    assert_eq!((cancelled.phase, cancelled.reason.as_deref()), (Phase::Cancelled, Some("stale_wait")));
    // ... and the question is open again: shown on the row, and answerable once more.
    assert!(!answered(&home, &home.join("asks"), &id));
    assert_eq!(current(&home, &open_asks(&home), &changed, Status::NeedsReply).map(|p| p.id), Some(id.clone()));
    let second = reply(&home, &id, "Not yet", &changed).unwrap();
    assert_ne!(second.id, first.id);
    assert_eq!((second.wait_id.as_deref(), second.phase), (Some("A2"), Phase::Queued));
    assert_eq!(std::fs::read_to_string(home.join(format!("asks/{id}.reply"))).unwrap(), "Not yet");
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn an_answer_after_sleep_wakes_the_conversation_and_is_then_delivered() {
    let home = fresh_home("sleep");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    // Put to sleep: its process ended and its wait with it.
    let mut asleep = a.clone();
    asleep.status = Status::Exited;
    asleep.asleep = true;
    asleep.wait.current = None;
    store(&home, &asleep);
    let woken = std::cell::Cell::new(false);
    let wake = || {
        woken.set(true);
        let mut back = asleep.clone();
        back.asleep = false;
        back.status = Status::Idle;
        back.pane_id = Some("%7".into());
        store(&home, &back);
        Ok(back)
    };
    let input = answer(&home, &id, "Yes, merge", &asleep, true, None, wake).unwrap();
    assert!(woken.get());
    assert_eq!((input.phase, input.pane.as_str(), input.text.as_str()), (Phase::Queued, "%7", &*format!("Answer to {id}: Yes, merge")));
    assert!(answered(&home, &home.join("asks"), &id));
    // A wake that fails gives the question back.
    let home2 = fresh_home("sleep-fail");
    let mut b = running();
    store(&home2, &b);
    let id2 = asked(&home2, &b);
    ends_turn(&home2, &mut b, "A");
    assert!(answer(&home2, &id2, "Yes", &b, true, None, || Err("could not wake".into())).is_err());
    assert!(!answered(&home2, &home2.join("asks"), &id2));
    std::fs::remove_dir_all(&home).unwrap();
    std::fs::remove_dir_all(&home2).unwrap();
}

#[test]
fn only_claude_and_codex_get_answers_and_a_codex_answer_checks_its_transcript() {
    let home = fresh_home("kinds");
    let mut a = running();
    a.kind = agent::Kind::Kimi;
    store(&home, &a);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    assert!(current(&home, &open_asks(&home), &a, Status::NeedsReply).is_some(), "every kind may ask");
    assert!(reply(&home, &id, "Yes", &a).is_err());
    assert!(!answered(&home, &home.join("asks"), &id));
    // Codex: without its transcript checked, the guard refuses; with it, the answer is queued.
    a.kind = agent::Kind::Codex;
    store(&home, &a);
    assert!(reply(&home, &id, "Yes", &a).is_err());
    let log = home.join("codex.jsonl");
    std::fs::write(&log, "").unwrap();
    let stamp = FileStamp::read(&log).unwrap();
    let input = answer(&home, &id, "Yes", &a, false, Some((log, stamp)), no_wake).unwrap();
    assert_eq!(input.phase, Phase::Queued);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn the_record_has_one_asked_and_one_answered_event_and_no_told() {
    let home = fresh_home("events");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    let first = reply(&home, &id, "Yes, merge", &a).unwrap();
    // The delivery went in (as the app's pump would mark it).
    let mut written = inbox::receipt(&home, "demo", &first.id).unwrap();
    written.phase = Phase::Received;
    std::fs::write(home.join(format!("inbox/demo/{}.json", first.id)), serde_json::to_vec(&written).unwrap()).unwrap();
    let names = vec!["demo".to_string()];
    let events = crate::record::events(&home, "t-1", &names).unwrap();
    let kinds: Vec<_> = events.iter().map(|e| (e.kind, e.from.as_deref(), e.to.as_deref(), e.text.as_str())).collect();
    assert_eq!(kinds, [
        (crate::record::Kind::Asked, Some("demo"), None, "Merge PR 12?"),
        (crate::record::Kind::Answered, None, Some("demo"), "Yes, merge"),
    ]);
    // A cancelled delivery is no answer in the record either.
    written.phase = Phase::Cancelled;
    std::fs::write(home.join(format!("inbox/demo/{}.json", first.id)), serde_json::to_vec(&written).unwrap()).unwrap();
    let events = crate::record::events(&home, "t-1", &names).unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [crate::record::Kind::Asked]);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_question_cannot_carry_terminal_control_characters_and_old_ones_print_harmlessly() {
    let home = fresh_home("escape");
    let mut a = running();
    store(&home, &a);
    let osc52 = "Merge?\u{1b}]52;c;ZWNobyBoaQ==\u{7}";
    for question in [osc52, "a\u{1b}[2Jb", "a\u{9b}31mb", "a\u{202E}b"] {
        assert!(record(&home, &a, "Demo", vec![], question).is_err(), "{question:?}");
    }
    assert!(open_asks(&home).is_empty());
    // Line breaks and tabs are text.
    assert!(record(&home, &a, "Demo", vec![], "Merge?\n\tPR 12").is_ok());
    // A record that carries one anyway (written by hand, or by an older Shifu) prints without it.
    let id = asked(&home, &a);
    let path = home.join(format!("asks/{id}.json"));
    let mut raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    raw["question"] = serde_json::json!(osc52);
    std::fs::write(&path, raw.to_string()).unwrap();
    ends_turn(&home, &mut a, "A");
    let shown = current(&home, &open_asks(&home), &a, Status::NeedsReply).unwrap();
    assert!(!status_lines(&shown).contains('\u{1b}') && !status_lines(&shown).contains('\u{7}'));
    let events = crate::record::events(&home, "t-1", &["demo".to_string()]).unwrap();
    assert!(events.iter().any(|e| e.text.starts_with("Merge?")) && events.iter().all(|e| !e.text.contains('\u{1b}')));
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn only_the_reply_path_sends_the_person_s_answer_form() {
    assert!(looks_like_answer(&answer_text("ask-you-1-2", "Yes")));
    assert!(looks_like_answer("  Answer to ask-you-1-2: Yes"));
    assert!(!looks_like_answer("(from codex-a) Answer to ask-you-1-2: Yes"));
}

fn shown<'a>(wait: &'a str) -> ShownWait<'a> {
    ShownWait { session_id: "s", pane: "%1", wait_id: wait }
}

#[test]
fn a_button_answers_only_the_question_and_wait_its_press_began_on() {
    let home = fresh_home("button");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    // Pressed before the asking turn ended: no wait to answer.
    assert_eq!(answer_shown(&home, &id, "Yes, merge", &a, shown("A"), None).unwrap_err(), "stale_wait");
    ends_turn(&home, &mut a, "A");
    // Pressed on wait A, but the conversation now shows wait B (same session, pane and question): nothing claimed.
    let mut b = a.clone();
    b.wait.current.as_mut().unwrap().id = "B".into();
    store(&home, &b);
    assert_eq!(answer_shown(&home, &id, "Yes, merge", &b, shown("A"), None).unwrap_err(), "stale_wait");
    // Another pane or session than the row showed: nothing claimed.
    assert_eq!(answer_shown(&home, &id, "Yes, merge", &b, ShownWait { pane: "%9", ..shown("B") }, None).unwrap_err(), "stale_wait");
    assert_eq!(answer_shown(&home, &id, "Yes, merge", &b, ShownWait { session_id: "s2", ..shown("B") }, None).unwrap_err(), "stale_wait");
    // A question id the row did not show for this wait.
    assert_eq!(answer_shown(&home, "ask-you-other", "Yes", &b, shown("B"), None).unwrap_err(), "stale_wait");
    assert!(!answered(&home, &home.join("asks"), &id) && queued(&home).is_empty());
    // Pressed on the wait on screen: the answer goes through `shifu reply`'s path, bound to that wait.
    let input = answer_shown(&home, &id, "Yes, merge", &b, shown("B"), None).unwrap();
    assert_eq!((input.phase, input.wait_id.as_deref()), (Phase::Queued, Some("B")));
    assert_eq!(input.text, format!("Answer to {id}: Yes, merge"));
    assert!(answered(&home, &home.join("asks"), &id));
    // A second press (the drawer, after the row) finds it answered: nothing more is queued.
    assert_eq!(answer_shown(&home, &id, "Not yet", &b, shown("B"), None).unwrap_err(), "already_answered");
    assert_eq!(queued(&home).len(), 1);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_button_answer_the_guard_cancels_gives_the_question_back_to_the_buttons() {
    let home = fresh_home("button-cancel");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    let first = answer_shown(&home, &id, "Yes, merge", &a, shown("A"), None).unwrap();
    let mut changed = a.clone();
    changed.wait.current.as_mut().unwrap().id = "A2".into();
    store(&home, &changed);
    inbox::pump_one(&home, std::slice::from_ref(&a), &crate::tmux::Tmux::from_env()).unwrap();
    assert_eq!(inbox::reply_status(&home, "demo", &first.id).unwrap(), Phase::Cancelled);
    // Open again, and answerable from the wait now on screen.
    assert_eq!(current(&home, &open_asks(&home), &changed, Status::NeedsReply).map(|p| p.id), Some(id.clone()));
    assert_eq!(answer_shown(&home, &id, "Not yet", &changed, shown("A2"), None).unwrap().wait_id.as_deref(), Some("A2"));
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_button_cannot_answer_a_kind_shifu_does_not_deliver_to_or_an_asleep_conversation() {
    let home = fresh_home("button-kinds");
    let mut a = running();
    a.kind = agent::Kind::Kimi;
    store(&home, &a);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    assert_eq!(answer_shown(&home, &id, "Yes", &a, shown("A"), None).unwrap_err(), "stale_wait");
    a.kind = agent::Kind::Claude;
    a.status = Status::Exited;
    a.asleep = true;
    store(&home, &a);
    assert_eq!(answer_shown(&home, &id, "Yes", &a, shown("A"), None).unwrap_err(), "stale_wait");
    assert!(!answered(&home, &home.join("asks"), &id));
    std::fs::remove_dir_all(&home).unwrap();
}

/// Codex's Stop hook as Codex 0.178.0-alpha.5 (gpt-6-luna, low effort) sent it in the real-agent smoke test (#456,
/// scenario 4) when the turn ended right after `shifu ask --you`, with no closing message; only the folder names are
/// made generic.
const CODEX_STOP_AFTER_ASK: &str = r#"{"session_id":"01a27fa7-a8cc-79f3-b1da-d3b35e14c7ea","turn_id":"01a27fa7-b31c-74e2-8913-ee487387162b","transcript_path":"/home/someone/.codex/sessions/2026/12/16/rollout-2026-12-16T08-20-23-01a27fa7-a8cc-79f3-b1da-d3b35e14c7ea.jsonl","cwd":"/work","hook_event_name":"Stop","model":"gpt-6-luna","permission_mode":"bypassPermissions","stop_hook_active":false,"last_assistant_message":null}"#;
const CODEX_SESSION: &str = "01a27fa7-a8cc-79f3-b1da-d3b35e14c7ea";

/// A Codex conversation `demo` in a turn of session `CODEX_SESSION`, pane `%1`.
fn codex_running() -> Agent {
    let mut a = running();
    a.kind = agent::Kind::Codex;
    a.session_id = Some(CODEX_SESSION.into());
    a
}

/// The Stop hook on `a` as `hook::handle` runs it for a Stop with no closing line: what was asked this turn is read
/// first, the turn is counted after.
fn stop_hook(home: &Path, a: &Agent, payload: &str) -> Agent {
    let mut input = crate::hook::parse_input(payload);
    input.asked_you = asked_this_turn(home, &a.name, input.session_id.as_deref()).filter(|_| a.status == Status::Running);
    let next = crate::hook::apply_event(a, "Stop", &input, now_secs());
    store(home, &next);
    inbox::turn_ended(home, &next).unwrap();
    next
}

/// A Codex transcript as it stands, for the Codex guard.
fn codex_log(home: &Path) -> Option<(PathBuf, FileStamp)> {
    let log = home.join("codex.jsonl");
    if !log.exists() { std::fs::write(&log, "").unwrap(); }
    let stamp = FileStamp::read(&log).unwrap();
    Some((log, stamp))
}

#[test]
fn a_codex_turn_that_ends_on_its_question_with_no_closing_message_can_be_answered() {
    // #459: Codex ran `shifu ask --you` and ended its turn saying nothing; its Stop has `last_assistant_message: null`.
    let home = fresh_home("codex-silent");
    let mut a = codex_running();
    a.last_message = Some("The previous turn's reply.".into());
    store(&home, &a);
    let id = record(&home, &a, "Demo", vec!["red".into(), "blue".into()], "Smoke test: which color?").unwrap();
    let a = stop_hook(&home, &a, CODEX_STOP_AFTER_ASK);
    // The turn waits on the question. Its last message stays what the agent last said: nothing is made up for it.
    assert_eq!(a.status, Status::NeedsReply);
    assert_eq!(a.waiting_for.as_deref(), Some("Smoke test: which color?"));
    assert_eq!(a.last_message.as_deref(), Some("The previous turn's reply."));
    let wait = a.wait.current.clone().expect("the turn's wait");
    assert_eq!((wait.kind, wait.event.as_str()), (WaitKind::TurnQuestion, "Stop"));
    assert!(inbox::active_reply(&a, &wait.id), "the reply path's guard takes this wait");
    assert_eq!(current(&home, &open_asks(&home), &a, Status::NeedsReply).map(|p| p.id), Some(id.clone()));
    // Both answer paths reach it: a button pressed on this wait, and `shifu reply`.
    let shown = ShownWait { session_id: CODEX_SESSION, pane: "%1", wait_id: &wait.id };
    let input = answer_shown(&home, &id, "blue", &a, shown, codex_log(&home)).unwrap();
    assert_eq!((input.phase, input.wait_id.as_deref()), (Phase::Queued, Some(wait.id.as_str())));
    assert_eq!(input.text, format!("Answer to {id}: blue"));
    std::fs::remove_dir_all(&home).unwrap();

    let home = fresh_home("codex-silent-cli");
    let a = codex_running();
    store(&home, &a);
    let id = record(&home, &a, "Demo", vec!["red".into(), "blue".into()], "Smoke test: which color?").unwrap();
    let a = stop_hook(&home, &a, CODEX_STOP_AFTER_ASK);
    assert_eq!(answer(&home, &id, "blue", &a, false, codex_log(&home), no_wake).unwrap().phase, Phase::Queued);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn only_the_turn_that_asked_and_an_open_question_give_a_silent_stop_its_wait() {
    let home = fresh_home("codex-silent-guard");
    let a = codex_running();
    store(&home, &a);
    let id = record(&home, &a, "Demo", vec![], "Which color?").unwrap();
    assert_eq!(asked_this_turn(&home, "demo", Some(CODEX_SESSION)).as_deref(), Some("Which color?"));
    // Another conversation, another session, or none: nothing.
    assert_eq!(asked_this_turn(&home, "other", Some(CODEX_SESSION)), None);
    assert_eq!(asked_this_turn(&home, "demo", Some("s2")), None);
    assert_eq!(asked_this_turn(&home, "demo", None), None);
    // The asking turn ends; the next turn (the person typed something else) ends silently too: it does not wait on
    // the question, and the reply path still refuses it.
    let ended = stop_hook(&home, &a, CODEX_STOP_AFTER_ASK);
    let mut next_turn = crate::hook::apply_event(&ended, "UserPromptSubmit", &crate::hook::parse_input("{}"), now_secs());
    next_turn.status = Status::Running;
    store(&home, &next_turn);
    inbox::turn_started(&home, &next_turn).unwrap();
    assert_eq!(asked_this_turn(&home, "demo", Some(CODEX_SESSION)), None);
    let silent = CODEX_STOP_AFTER_ASK.replace("01a27fa7-b31c", "01a27fa8-0000");
    let later = stop_hook(&home, &next_turn, &silent);
    assert_eq!(later.waiting_for, None);
    assert!(!inbox::active_reply(&later, &later.wait.current.clone().unwrap().id));
    assert!(answer(&home, &id, "blue", &later, false, codex_log(&home), no_wake).is_err());
    assert!(!answered(&home, &home.join("asks"), &id));
    std::fs::remove_dir_all(&home).unwrap();

    // The asking turn never reported its end (the session ended, then was resumed) and the person started another
    // turn: that turn's silent Stop does not get the old question, and the reply path still refuses.
    let home = fresh_home("codex-silent-resumed");
    let mut a = codex_running();
    store(&home, &a);
    inbox::turn_started(&home, &a).unwrap();
    let id = record(&home, &a, "Demo", vec![], "Which color?").unwrap();
    assert_eq!(asked_this_turn(&home, "demo", Some(CODEX_SESSION)).as_deref(), Some("Which color?"));
    starts_turn(&home, &mut a, true);
    assert_eq!(asked_this_turn(&home, "demo", Some(CODEX_SESSION)), None);
    let later = stop_hook(&home, &a, CODEX_STOP_AFTER_ASK);
    assert_eq!(later.waiting_for, None);
    assert!(!inbox::active_reply(&later, &later.wait.current.clone().unwrap().id));
    assert!(answer(&home, &id, "blue", &later, false, codex_log(&home), no_wake).is_err());
    // A question that later turn asked is the one it waits on; the older one is neither shown nor answerable.
    let home2 = fresh_home("codex-silent-resumed-two");
    let mut a = codex_running();
    store(&home2, &a);
    inbox::turn_started(&home2, &a).unwrap();
    let old = record(&home2, &a, "Demo", vec![], "Which color?").unwrap();
    starts_turn(&home2, &mut a, true);
    let new = record(&home2, &a, "Demo", vec![], "Which shape?").unwrap();
    let waits = stop_hook(&home2, &a, CODEX_STOP_AFTER_ASK);
    assert_eq!(waits.waiting_for.as_deref(), Some("Which shape?"));
    assert_eq!(current(&home2, &open_asks(&home2), &waits, Status::NeedsReply).map(|p| p.id), Some(new.clone()));
    assert!(answer(&home2, &old, "blue", &waits, false, codex_log(&home2), no_wake).is_err());
    assert!(!answered(&home2, &home2.join("asks"), &old));
    assert_eq!(answer(&home2, &new, "round", &waits, false, codex_log(&home2), no_wake).unwrap().phase, Phase::Queued);
    std::fs::remove_dir_all(&home2).unwrap();
    std::fs::remove_dir_all(&home).unwrap();

    // A question recorded before turn starts were counted is never taken for the ending turn's.
    let home = fresh_home("codex-silent-old-record");
    let a = codex_running();
    store(&home, &a);
    let id = record(&home, &a, "Demo", vec![], "Which color?").unwrap();
    let path = home.join(format!("asks/{id}.json"));
    let mut old: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("started");
    std::fs::write(&path, old.to_string()).unwrap();
    assert_eq!(asked_this_turn(&home, "demo", Some(CODEX_SESSION)), None);
    std::fs::remove_dir_all(&home).unwrap();

    // A question already answered is not waited on again.
    let home = fresh_home("codex-silent-answered");
    let a = codex_running();
    store(&home, &a);
    let id = record(&home, &a, "Demo", vec![], "Which color?").unwrap();
    std::fs::write(home.join(format!("asks/{id}.reply")), "blue").unwrap();
    assert_eq!(asked_this_turn(&home, "demo", Some(CODEX_SESSION)), None);
    assert_eq!(stop_hook(&home, &a, CODEX_STOP_AFTER_ASK).waiting_for, None);
    std::fs::remove_dir_all(&home).unwrap();

    // A record written before questions were checked is shown the way `shifu status` shows it.
    let home = fresh_home("codex-silent-legacy");
    let a = codex_running();
    store(&home, &a);
    let id = record(&home, &a, "Demo", vec![], "Which color?").unwrap();
    let path = home.join(format!("asks/{id}.json"));
    let raw = std::fs::read_to_string(&path).unwrap().replace("Which color?", "Which\\u001b]52;c;x\\u0007 color?");
    std::fs::write(&path, raw).unwrap();
    assert_eq!(asked_this_turn(&home, "demo", Some(CODEX_SESSION)).as_deref(), Some("Which\u{FFFD}]52;c;x\u{FFFD} color?"));
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn the_asker_can_withdraw_its_question_and_then_nobody_can_answer_it() {
    let home = fresh_home("withdraw");
    let dir = home.join("asks");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    assert_eq!(asked_this_turn(&home, "demo", Some("s")).as_deref(), Some("Merge PR 12?"));
    // Refused, with nothing recorded: another conversation, an unknown or malformed id, a reason a terminal could act on.
    let mut other = a.clone();
    other.name = "other".into();
    assert!(withdraw(&home, &other, None, &id, None).unwrap_err().contains(&id));
    // Nor a later conversation that was given the asker's name once the asker was gone; another session of the asker
    // itself may.
    let mut namesake = a.clone();
    namesake.created_at = now_secs() + 1;
    assert!(withdraw(&home, &namesake, None, &id, None).is_err());
    let mut resumed = a.clone();
    resumed.session_id = Some("s2".into());
    assert!(withdraw(&home, &a, None, "ask-you-1-2", None).is_err());
    assert!(!dir.join("ask-you-1-2.lock").exists(), "an unknown id leaves nothing behind");
    for bad in ["../ask-you-1", "ask-you-1/../x", "tell-1"] {
        assert!(withdraw(&home, &a, None, bad, None).is_err(), "{bad}");
    }
    let long = "x".repeat(MAX_REASON + 1);
    for reason in ["two\nlines", "a\u{1b}[2Jb", "a\u{202E}b", long.as_str()] {
        assert!(withdraw(&home, &a, None, &id, Some(reason)).is_err(), "{reason:?}");
    }
    assert!(!withdrawn(&dir, &id));
    assert_eq!(open_asks(&home).len(), 1);
    // The asker takes it back, here in the turn that asked: the Stop hook no longer takes it for what the turn waits on.
    withdraw(&home, &resumed, None, &id, Some("Settled in #510")).unwrap();
    assert!(open_asks(&home).is_empty());
    assert_eq!(asked_this_turn(&home, "demo", Some("s")), None);
    ends_turn(&home, &mut a, "A");
    assert_eq!(current(&home, &open_asks(&home), &a, Status::NeedsReply), None);
    assert_eq!(OpenAsks::load(&home).of(&a, Status::NeedsReply), None);
    // `shifu reply` is told it was withdrawn and why, and the buttons find nothing to answer; nothing is claimed or queued.
    let refused = reply(&home, &id, "Yes, merge", &a).unwrap_err();
    assert!(refused.contains(&id) && refused.contains("Settled in #510"), "{refused}");
    assert_eq!(refuse_withdrawn(&dir, &id).unwrap_err(), refused);
    assert_eq!(answer_shown(&home, &id, "Yes, merge", &a, shown("A"), None).unwrap_err(), "stale_wait");
    assert!(!dir.join(format!("{id}.reply")).exists() && !dir.join(format!("{id}.delivery")).exists());
    assert!(queued(&home).is_empty());
    // Once is enough.
    assert!(withdraw(&home, &a, None, &id, None).is_err());
    std::fs::remove_dir_all(&home).unwrap();
}

/// A terminal conversation's pane is told by its record alone, which a pane a restarted tmux server gave the same id
/// shares (#537): only a shell that was already running when the question was asked may withdraw it.
#[test]
fn a_shell_pane_withdraws_only_a_question_asked_since_its_shell_started() {
    let home = fresh_home("withdraw-shell");
    let dir = home.join("asks");
    let a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    let at = serde_json::from_str::<Ask>(&std::fs::read_to_string(dir.join(format!("{id}.json"))).unwrap()).unwrap().at;
    let refused = withdraw(&home, &a, Some(at + 1), &id, None).unwrap_err();
    assert!(refused.contains(&id), "{refused}");
    assert!(!withdrawn(&dir, &id));
    // A question recorded before its time was kept says nothing to hold the shell against.
    let path = dir.join(format!("{id}.json"));
    let kept = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, kept.replace(&format!("\"at\":{at}"), "\"at\":0")).unwrap();
    assert!(withdraw(&home, &a, Some(at - 60), &id, None).is_err());
    assert!(!withdrawn(&dir, &id));
    std::fs::write(&path, kept).unwrap();
    // Started in the second it asked: the second cannot tell it from a shell started just after, so it is refused.
    let same = withdraw(&home, &a, Some(at), &id, None).unwrap_err();
    assert!(same.contains(&id), "{same}");
    assert!(!withdrawn(&dir, &id));
    // Started in an earlier second: the shell it was asked in.
    withdraw(&home, &a, Some(at - 1), &id, None).unwrap();
    assert!(withdrawn(&dir, &id));
    let other = asked(&home, &a);
    withdraw(&home, &a, Some(at - 3600), &other, None).unwrap();
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn an_answered_question_cannot_be_withdrawn_but_one_whose_answer_never_went_in_can() {
    let home = fresh_home("withdraw-answered");
    let dir = home.join("asks");
    let mut a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    let first = reply(&home, &id, "Yes, merge", &a).unwrap();
    assert!(withdraw(&home, &a, None, &id, Some("too late")).is_err());
    assert!(!withdrawn(&dir, &id) && answered(&home, &dir, &id));
    // The guard cancels that answer (the wait changed before it went in): open again, so the asker may take it back.
    let mut changed = a.clone();
    changed.wait.current.as_mut().unwrap().id = "A2".into();
    store(&home, &changed);
    inbox::pump_one(&home, std::slice::from_ref(&a), &crate::tmux::Tmux::from_env()).unwrap();
    assert_eq!(inbox::receipt(&home, "demo", &first.id).unwrap().phase, Phase::Cancelled);
    withdraw(&home, &a, None, &id, None).unwrap();
    assert!(open_asks(&home).is_empty());
    let refused = reply(&home, &id, "Not yet", &changed).unwrap_err();
    assert!(refused.contains(&id), "{refused}");
    assert_eq!(std::fs::read_to_string(dir.join(format!("{id}.reply"))).unwrap(), "Yes, merge", "the cancelled answer is left as it was");
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn an_answer_and_a_withdrawal_at_the_same_time_never_both_win() {
    for n in 0..8 {
        let home = fresh_home(&format!("withdraw-race-{n}"));
        let dir = home.join("asks");
        let mut a = running();
        store(&home, &a);
        let id = asked(&home, &a);
        ends_turn(&home, &mut a, "A");
        let (answer_won, withdrawal_won) = std::thread::scope(|s| {
            let one = s.spawn(|| reply(&home, &id, "Yes, merge", &a).is_ok());
            let two = s.spawn(|| withdraw(&home, &a, None, &id, None).is_ok());
            (one.join().unwrap(), two.join().unwrap())
        });
        assert!(answer_won != withdrawal_won, "answer {answer_won}, withdrawal {withdrawal_won}");
        assert_eq!((answered(&home, &dir, &id), withdrawn(&dir, &id)), (answer_won, withdrawal_won));
        assert_eq!(queued(&home).len(), usize::from(answer_won));
        std::fs::remove_dir_all(&home).unwrap();
    }
}

#[test]
fn the_record_shows_a_withdrawal_by_its_asker_with_the_reason_or_else_the_question() {
    let home = fresh_home("withdraw-record");
    let a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    withdraw(&home, &a, None, &id, Some("Settled in #510")).unwrap();
    let other = record(&home, &a, "Demo", vec![], "Ship 0.4.33?").unwrap();
    withdraw(&home, &a, None, &other, None).unwrap();
    let events = crate::record::events(&home, "t-1", &["demo".to_string()]).unwrap();
    let got: Vec<_> = events.iter().map(|e| (e.kind, e.from.as_deref(), e.to.as_deref(), e.text.as_str())).collect();
    assert_eq!(got.len(), 4, "{got:?}");
    for want in [
        (crate::record::Kind::Asked, Some("demo"), None, "Merge PR 12?"),
        (crate::record::Kind::Withdrawn, Some("demo"), None, "Settled in #510"),
        (crate::record::Kind::Asked, Some("demo"), None, "Ship 0.4.33?"),
        (crate::record::Kind::Withdrawn, Some("demo"), None, "Ship 0.4.33?"),
    ] {
        assert!(got.contains(&want), "{want:?} in {got:?}");
    }
    // The app reads the kind by this name.
    assert_eq!(serde_json::to_value(crate::record::Kind::Withdrawn).unwrap(), serde_json::json!("withdrawn"));
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn withdraw_takes_an_id_and_the_rest_as_its_reason() {
    let args = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    assert_eq!(parse_withdraw(&args(&["--you", "--withdraw", "ask-you-1", "Settled", "in", "#510"])).unwrap(),
        ("ask-you-1".to_string(), Some("Settled in #510".to_string())));
    assert_eq!(parse_withdraw(&args(&["--withdraw", "ask-you-1", "--you"])).unwrap(), ("ask-you-1".to_string(), None));
    assert!(parse_withdraw(&args(&["--you", "--withdraw"])).is_err());
    assert!(parse_withdraw(&args(&["--you", "--option", "Yes", "--withdraw", "ask-you-1"])).is_err());
    // A question whose option or text says `--withdraw` is still a question.
    assert_eq!(parse(&args(&["--you", "--option", "--withdraw", "Which", "flag?"])).unwrap(), (vec!["--withdraw".to_string()], "Which flag?".to_string()));
}

/// A conversation `demo` in a turn of its own, as the prompt hook counts it: only where turn starts are counted does a
/// question outlive its wait (`Ask::person`, #563). The tests above ask with no turn counted: they are the records from
/// before it.
fn counted(home: &Path) -> Agent {
    let mut a = running();
    starts_turn(home, &mut a, true);
    a
}

/// A turn of `a` begins (as the UserPromptSubmit hook records it), with a prompt the person wrote or did not.
fn starts_turn(home: &Path, a: &mut Agent, by_person: bool) {
    a.status = Status::Running;
    a.status_since = now_secs();
    a.waiting_for = None;
    a.wait.current = None;
    a.wait.person += u64::from(by_person);
    store(home, a);
    inbox::turn_started(home, a).unwrap();
}

/// The id of the question the row of `a` shows.
fn on_row(home: &Path, a: &Agent) -> Option<String> {
    OpenAsks::load(home).of(a, a.status).map(|p| p.id)
}

fn with_status(a: &Agent, status: Status) -> Agent {
    Agent { status, ..a.clone() }
}

#[test]
fn a_question_stays_through_turns_the_person_did_not_begin_and_ends_with_one_they_did() {
    let home = fresh_home("stays");
    let mut a = counted(&home);
    let id = asked(&home, &a);
    assert_eq!(on_row(&home, &a), None, "the turn that asked is still at work");
    ends_turn(&home, &mut a, "A");
    assert_eq!(on_row(&home, &a), Some(id.clone()));
    // A background task that finished, another conversation's message, then the same again: each a turn of its own.
    for wait in ["B", "C"] {
        starts_turn(&home, &mut a, false);
        // Whatever the conversation does in that turn, and when it was opened again and does nothing yet.
        for status in [Status::Running, Status::NeedsApproval, Status::Starting, Status::Idle] {
            assert_eq!(on_row(&home, &with_status(&a, status)), Some(id.clone()), "{status:?}");
        }
        ends_turn(&home, &mut a, wait);
        assert_eq!(on_row(&home, &a), Some(id.clone()));
    }
    // Ended: no row asks. Asleep, it still does; in a new session, never again.
    let mut ended = with_status(&a, Status::Exited);
    assert_eq!(on_row(&home, &ended), None);
    ended.asleep = true;
    assert_eq!(on_row(&home, &ended), Some(id.clone()));
    let cleared = Agent { session_id: Some("s2".into()), ..a.clone() };
    assert_eq!(on_row(&home, &cleared), None);
    assert!(reply(&home, &id, "Yes, merge", &cleared).is_err());
    // The person writes there: closed, and an answer says so.
    starts_turn(&home, &mut a, true);
    assert_eq!(on_row(&home, &a), None);
    ends_turn(&home, &mut a, "D");
    assert_eq!(on_row(&home, &a), None);
    let refused = reply(&home, &id, "Yes, merge", &a).unwrap_err();
    assert!(refused.contains("你自己已经在「Demo」里说过话了"), "{refused}");
    assert!(!home.join(format!("asks/{id}.reply")).exists() && queued(&home).is_empty());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_question_is_as_old_as_when_it_was_asked_whatever_turns_ended_since() {
    let home = fresh_home("age");
    let mut a = counted(&home);
    let id = asked(&home, &a);
    let path = home.join(format!("asks/{id}.json"));
    let mut record: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let five_days_ago = now_secs() - 5 * 86400;
    record["at"] = five_days_ago.into();
    std::fs::write(&path, record.to_string()).unwrap();
    for wait in ["A", "B"] {
        ends_turn(&home, &mut a, wait);
        assert!(a.status_since > five_days_ago);
        assert_eq!(OpenAsks::load(&home).of(&a, a.status).unwrap().at, five_days_ago, "{wait}");
        starts_turn(&home, &mut a, false);
        assert_eq!(OpenAsks::load(&home).of(&a, a.status).unwrap().at, five_days_ago, "at work after {wait}");
    }
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn an_answer_goes_in_the_way_the_conversation_allows_now() {
    // Between turns: bound to the wait on screen, as ever, whichever turn ended last.
    let home = fresh_home("way-wait");
    let mut a = counted(&home);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    starts_turn(&home, &mut a, false);
    ends_turn(&home, &mut a, "B");
    let input = reply(&home, &id, "Yes, merge", &a).unwrap();
    assert_eq!((input.wait_id.as_deref(), input.phase), (Some("B"), Phase::Queued));
    std::fs::remove_dir_all(&home).unwrap();

    // Without such a wait: an ordinary message, once, that names its question.
    let silent = |a: &Agent| Agent { waiting_for: None, ..with_status(a, Status::NeedsReply) };
    let states: [(&str, &dyn Fn(&Agent) -> Agent); 5] = [
        ("at work", &|a| with_status(a, Status::Running)),
        ("at an approval", &|a| with_status(a, Status::NeedsApproval)),
        ("starting", &|a| with_status(a, Status::Starting)),
        ("idle", &|a| with_status(a, Status::Idle)),
        ("a later turn ended without a word", &silent),
    ];
    for (n, (what, state)) in states.iter().enumerate() {
        let home = fresh_home(&format!("way-{n}"));
        let mut a = counted(&home);
        let id = asked(&home, &a);
        ends_turn(&home, &mut a, "A");
        starts_turn(&home, &mut a, false);
        let now = state(&a);
        store(&home, &now);
        let input = reply(&home, &id, "Yes, merge", &now).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!((input.wait_id.as_deref(), input.phase), (None, Phase::Queued), "{what}");
        assert_eq!(input.text, format!("Answer to {id}: Yes, merge"), "{what}");
        assert_eq!(inbox::reply_status(&home, "demo", &input.id), Ok(Phase::Queued), "the window can follow it: {what}");
        assert_eq!(on_row(&home, &now), None, "answered: {what}");
        assert!(reply(&home, &id, "Not yet", &now).is_err() && queued(&home).len() == 1, "only once: {what}");
        std::fs::remove_dir_all(&home).unwrap();
    }

    // It does wait, and only its Codex transcript could not be checked (a menu of Codex's own may be on, #459): refused
    // as any reply is, not queued without that check, and the question can be answered again.
    let home = fresh_home("way-transcript");
    let mut a = Agent { kind: agent::Kind::Codex, ..counted(&home) };
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    assert!(reply(&home, &id, "Yes, merge", &a).unwrap_err().contains("stale_wait"));
    assert!(queued(&home).is_empty() && on_row(&home, &a).as_deref() == Some(id.as_str()));
    std::fs::remove_dir_all(&home).unwrap();

    // Its next turn began since the row was read: the answer is not refused, it waits its turn.
    let home = fresh_home("way-moment");
    let mut a = counted(&home);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    let read = a.clone();
    starts_turn(&home, &mut a, false);
    assert_eq!(reply(&home, &id, "Yes, merge", &read).unwrap().wait_id, None);
    std::fs::remove_dir_all(&home).unwrap();

    // Ended, and not by Shifu's sleep: refused, and the question can be answered once the conversation is back.
    let home = fresh_home("way-ended");
    let mut a = counted(&home);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    let ended = with_status(&a, Status::Exited);
    store(&home, &ended);
    assert!(reply(&home, &id, "Yes, merge", &ended).is_err());
    assert!(!answered(&home, &home.join("asks"), &id) && queued(&home).is_empty());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_newer_question_takes_the_older_one_back_for_good() {
    let home = fresh_home("newer");
    let mut a = counted(&home);
    let first = asked(&home, &a);
    assert!(replace_older(&home, &a, None, &first).is_empty());
    ends_turn(&home, &mut a, "A");
    starts_turn(&home, &mut a, false);
    let second = record(&home, &a, "Demo", vec![], "Merge PR 12, and close issue 7?").unwrap();
    assert_eq!(replace_older(&home, &a, None, &second), [first.clone()], "the asker is told which one it replaced");
    ends_turn(&home, &mut a, "B");
    assert_eq!(on_row(&home, &a), Some(second.clone()));
    let refused = reply(&home, &first, "Yes, merge", &a).unwrap_err();
    assert!(refused.contains(&second), "says which question replaced it: {refused}");
    // Answered, the newer one is gone, and the older one does not come back.
    reply(&home, &second, "Both", &a).unwrap();
    assert_eq!(on_row(&home, &a), None);
    // One the person has answered is not taken back: its answer is on its way.
    let mut third = a.clone();
    starts_turn(&home, &mut third, false);
    let last = asked(&home, &third);
    assert!(replace_older(&home, &third, None, &last).is_empty());
    assert!(!withdrawn(&home.join("asks"), &second));
    // Nor are another conversation's questions.
    let other = Agent { name: "other".into(), ..third.clone() };
    std::fs::write(home.join("agents/other.json"), serde_json::to_vec(&other).unwrap()).unwrap();
    let theirs = record(&home, &other, "Other", vec![], "Ship it?").unwrap();
    assert!(replace_older(&home, &other, None, &theirs).is_empty());
    assert!(!withdrawn(&home.join("asks"), &last));
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn of_two_questions_asked_at_once_exactly_one_stays() {
    // An agent may run both commands side by side: each then finds the other's question.
    let home = fresh_home("at-once");
    let mut a = counted(&home);
    let (x, y) = (asked(&home, &a), asked(&home, &a));
    let (first, second) = (replace_older(&home, &a, None, &x), replace_older(&home, &a, None, &y));
    assert_eq!((first, second), (vec![], vec![x.clone()]));
    ends_turn(&home, &mut a, "A");
    assert_eq!(on_row(&home, &a), Some(y));
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_question_from_before_the_person_s_prompts_were_counted_is_read_as_it_was() {
    let home = fresh_home("before");
    let mut a = counted(&home);
    let id = asked(&home, &a);
    let path = home.join(format!("asks/{id}.json"));
    let mut old: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(old.as_object_mut().unwrap().remove("person"), Some(serde_json::json!(1)));
    std::fs::write(&path, old.to_string()).unwrap();
    ends_turn(&home, &mut a, "A");
    assert_eq!(on_row(&home, &a), Some(id.clone()));
    assert_eq!(on_row(&home, &with_status(&a, Status::Idle)), None);
    // Any other turn ends it, and a delivery for its wait is cancelled once that wait is over.
    let input = reply(&home, &id, "Yes, merge", &a).unwrap();
    starts_turn(&home, &mut a, false);
    inbox::pump_one(&home, std::slice::from_ref(&a), &crate::tmux::Tmux::from_env()).unwrap();
    assert_eq!(inbox::receipt(&home, "demo", &input.id).unwrap().phase, Phase::Cancelled);
    ends_turn(&home, &mut a, "B");
    assert_eq!(on_row(&home, &a), None);
    let refused = reply(&home, &id, "Yes, merge", &a).unwrap_err();
    assert!(refused.contains("已经又做了别的"), "{refused}");
    std::fs::remove_dir_all(&home).unwrap();

    // So is a question whose conversation was removed since and resumed from its history: its new record counts from zero.
    let home = fresh_home("anew");
    let mut a = counted(&home);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    let mut anew = Agent { created_at: now_secs() + 1, wait: Default::default(), ..with_status(&a, Status::Idle) };
    assert_eq!(on_row(&home, &anew), Some(id));
    for by_person in [false, true, true] {
        starts_turn(&home, &mut anew, by_person);
        ends_turn(&home, &mut anew, "B");
        assert_eq!(on_row(&home, &anew), None, "nor is it back once the new count reaches the old one");
    }
    std::fs::remove_dir_all(&home).unwrap();

    // A kind whose turn starts are not reported (Antigravity) keeps that reading: nothing the person wrote could close it.
    let home = fresh_home("uncounted");
    let a = running();
    store(&home, &a);
    let id = asked(&home, &a);
    let kept: Ask = load(&home.join("asks"), &id).unwrap();
    assert_eq!((kept.turns, kept.started, kept.person), (Some(0), Some(0), None));
    std::fs::remove_dir_all(&home).unwrap();

    // And so is one whose asker's pane did not say who asks: it may be another home's conversation of the same name.
    let home = fresh_home("unproven");
    let a = counted(&home);
    let id = super::record(&home, &a, "Demo", vec![], "Merge PR 12?", false).unwrap();
    let kept: Ask = load(&home.join("asks"), &id).unwrap();
    assert_eq!((kept.turns, kept.started, kept.person), (Some(0), Some(1), None));
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_silent_turn_whose_question_was_taken_back_asks_nothing_and_stays_the_same_wait() {
    // #459's turn: it ended on the question with no words of its own, so the row took the question for what it waits on.
    let home = fresh_home("taken-back");
    let mut a = codex_running();
    starts_turn(&home, &mut a, true);
    let id = record(&home, &a, "Demo", vec![], "Smoke test: which color?").unwrap();
    a = stop_hook(&home, &a, CODEX_STOP_AFTER_ASK);
    let wait = a.wait.current.clone().unwrap();
    assert_eq!((a.waiting_for.as_deref(), wait.kind), (Some("Smoke test: which color?"), WaitKind::TurnQuestion));
    withdraw(&home, &a, None, &id, None).unwrap();
    let settled = asks_nothing(&a, "Smoke test: which color?").expect("its row said the question");
    assert_eq!(settled.waiting_for, None);
    assert_eq!(settled.wait.current, Some(crate::agent::Wait { kind: WaitKind::TurnDone, ..wait }));
    assert_eq!((settled.status, settled.status_since, settled.turn_done), (a.status, a.status_since, true));
    assert!(!inbox::active_reply(&settled, &settled.wait.current.clone().unwrap().id), "no quick reply goes in");
    // The same Stop reported again does not make it a new wait.
    let again = crate::hook::apply_event(&settled, "Stop", &crate::hook::parse_input(CODEX_STOP_AFTER_ASK), now_secs());
    assert_eq!((again.waiting_for.clone(), &again.wait), (None, &settled.wait));
    // Nothing to do when the row says something else: words of its own, another prompt, or a turn at work.
    let words = Agent { waiting_for: Some("I asked you which color.".into()), ..a.clone() };
    let approval = with_status(&a, Status::NeedsApproval);
    for other in [&words, &approval, &with_status(&a, Status::Running), &settled] {
        assert!(asks_nothing(other, "Smoke test: which color?").is_none(), "{:?}", other.status);
    }
    // A long question is on the record whole; one recorded by 0.4.36 or earlier has its last 200 characters.
    let long = format!("{}Ship it?", "The tests passed. ".repeat(14));
    let says = |line: &str| Agent { waiting_for: Some(line.into()), ..a.clone() };
    for line in [&long[..], &long[long.len() - 200..]] {
        assert_eq!(asks_nothing(&says(line), &long).expect(line).waiting_for, None);
    }
    for line in ["Ship it?", &long[long.len() - 199..], &long[..200]] {
        assert!(asks_nothing(&says(line), &long).is_none(), "{line}");
    }
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_button_answers_the_question_whatever_the_conversation_does_by_then() {
    let home = fresh_home("button-busy");
    let mut a = counted(&home);
    let old = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    starts_turn(&home, &mut a, false);
    // The row of a conversation at work shows no wait and no pane.
    let bare = ShownWait { session_id: "s", pane: "", wait_id: "" };
    let press = |id: &str, a: &Agent, shown: ShownWait<'_>| answer_shown(&home, id, "Yes, merge", a, shown, None);
    // Another session than the row showed, asleep, a kind Shifu does not deliver to, or a question the row does not show.
    assert_eq!(press(&old, &a, ShownWait { session_id: "s2", ..bare }).unwrap_err(), "stale_wait");
    let asleep = Agent { asleep: true, ..with_status(&a, Status::Exited) };
    assert_eq!(press(&old, &asleep, ShownWait { ..bare }).unwrap_err(), "stale_wait");
    let kimi = Agent { kind: agent::Kind::Kimi, ..a.clone() };
    assert_eq!(press(&old, &kimi, ShownWait { ..bare }).unwrap_err(), "stale_wait");
    let id = asked(&home, &a);
    replace_older(&home, &a, None, &id);
    ends_turn(&home, &mut a, "B");
    assert_eq!(press(&old, &a, shown("B")).unwrap_err(), "stale_wait");
    // Pressed on a wait that a later turn has replaced: the question is the same, and so is the answer.
    let input = press(&id, &a, shown("A")).unwrap();
    assert_eq!((input.wait_id.as_deref(), input.text), (Some("B"), format!("Answer to {id}: Yes, merge")));
    assert_eq!(press(&id, &a, shown("B")).unwrap_err(), "already_answered");
    std::fs::remove_dir_all(&home).unwrap();
    // And while it works.
    let home = fresh_home("button-at-work");
    let mut a = counted(&home);
    let id = asked(&home, &a);
    ends_turn(&home, &mut a, "A");
    starts_turn(&home, &mut a, false);
    let input = answer_shown(&home, &id, "Yes, merge", &a, bare, None).unwrap();
    assert_eq!((input.wait_id, input.phase), (None, Phase::Queued));
    std::fs::remove_dir_all(&home).unwrap();
}
