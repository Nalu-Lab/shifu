//! `shifu ask` / `shifu reply` through the real CLI: a reply is read whole or not at all, and an answer is never
//! lost around the asker's timeout. Only tmux is replaced; nothing pumps the inbox, so queued rows stay on disk.

mod common;

use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::fs;

struct Home {
    root: PathBuf,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Home {
    fn new(case: &str) -> Home {
        // A fresh folder made here (`create_dir` refuses one already there), so `drop` removes only what it made.
        // Short: it is in this process's own test folder already, and a saved message's path has a length limit.
        let root = (0..1000)
            .map(|n| common::test_dir::root().join(format!("ask-{case}-{n}")))
            .find(|dir| match fs::create_dir(dir) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
                Err(e) => panic!("cannot make {}: {e}", dir.display()),
            })
            .expect("a free folder name");
        fs::create_dir_all(root.join("agents")).unwrap();
        fs::create_dir_all(root.join("asks")).unwrap();
        fs::write(root.join("system-language"), "en-US").unwrap();
        // Pane %3 is for `peer`, and `pid-3` names its process. What would type into a pane is written to `tmux.log`, one
        // line per argument.
        common::write_script(&root.join("tmux"), "#!/bin/sh\ncase \" $* \" in\n  *\" list-panes \"*) printf '%%1 0 @1 0 9000001\\tAsker\\n%%2 0 @2 0 9000002\\tTarget\\n%%3 0 @3 0 %s\\tPeer\\n' \"$(cat \"$(dirname \"$0\")/pid-3\")\" ;;\n  *\" set-buffer \"*|*\" paste-buffer \"*|*\" send-keys \"*) printf '%s\\n' \"$@\" >> \"$(dirname \"$0\")/tmux.log\" ;;\nesac\n");
        fs::write(root.join("pid-3"), "9000003").unwrap();
        for (name, pane, window) in [("claude-asker", "%1", "@1"), ("claude-target", "%2", "@2")] {
            let record = json!({"name": name, "kind": "claude", "command": "claude", "cwd": "/test/work",
                "created_at": 100, "status": "running", "status_since": 100, "window_id": window, "pane_id": pane,
                "session_id": format!("session-{name}"), "last_message": null});
            fs::write(root.join(format!("agents/{name}.json")), record.to_string()).unwrap();
        }
        Home { root }
    }

    fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        cmd.args(args)
            .env("SHIFU_HOME", &self.root)
            .env("SHIFU_SOCKET", "ask-reply-test")
            .env("SHIFU_TMUX", self.root.join("tmux"))
            .env_remove("SHIFU_ID")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    /// A conversation of a kind the queue does not take, in pane %3.
    fn peer(&self, status: &str) {
        let record = json!({"name": "antigravity-peer", "kind": "antigravity", "command": "agy", "cwd": "/test/work",
            "created_at": 100, "status": status, "status_since": 100, "window_id": "@3", "pane_id": "%3",
            "session_id": null, "last_message": null});
        fs::write(self.root.join("agents/antigravity-peer.json"), record.to_string()).unwrap();
    }

    /// Everything the fake tmux was asked to type, paste or press; empty when nothing was.
    fn typed(&self) -> String {
        fs::read_to_string(self.root.join("tmux.log")).unwrap_or_default()
    }

    /// Whether `text` was pasted into pane %3 and Enter pressed there.
    fn sent_to_peer(&self, text: &str) -> bool {
        let typed = self.typed();
        typed.contains(text) && typed.contains("paste-buffer\n-p\n-d\n-b\nshifu-tell-3\n-t\n%3\n") && typed.contains("send-keys\n-t\n%3\nEnter\n")
    }

    /// An ask record as `shifu ask` leaves it, with the given waiting PID and no asker of ours holding it.
    fn record(&self, id: &str, asker: Option<&str>, pid: u32) {
        // The peer never reports a session; the others have the one `new` gives them.
        let session = asker.filter(|name| *name != "antigravity-peer").map(|name| format!("session-{name}"));
        let ask = json!({"id": id, "asker": asker, "asker_title": "Asker", "target_title": "Target",
            "question": "Which file?", "pid": pid, "session": session, "created": asker.map(|_| 100),
            "pane_pid": asker.map(|name| if name == "antigravity-peer" { 9000003 } else { 9000001 })});
        fs::write(self.root.join(format!("asks/{id}.json")), ask.to_string()).unwrap();
    }

    /// Changes one field of conversation `name`'s record.
    fn change(&self, name: &str, field: &str, value: serde_json::Value) {
        let path = self.root.join(format!("agents/{name}.json"));
        let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        record[field] = value;
        fs::write(path, record.to_string()).unwrap();
    }

    fn reply_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("asks/{id}.reply"))
    }

    /// Whether a row queued to `name` carries `text`.
    fn queued_to(&self, name: &str, text: &str) -> bool {
        self.times_queued(name, text) > 0
    }

    /// How many files under `name`'s inbox carry `text`.
    fn times_queued(&self, name: &str, text: &str) -> usize {
        fn walk(dir: &Path, text: &str) -> usize {
            fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| {
                let path = entry.path();
                if path.is_dir() { walk(&path, text) } else { usize::from(fs::read_to_string(&path).is_ok_and(|s| s.contains(text))) }
            }).sum()
        }
        walk(&self.root.join("inbox").join(name), text)
    }

    /// The original text of every row queued to `name`, read the way the app reads it.
    fn queued_texts(&self, name: &str) -> Vec<String> {
        fs::read_dir(self.root.join("inbox").join(name)).into_iter().flatten().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .map(|e| shifu::inbox::original_text(&serde_json::from_slice(&fs::read(e.path()).unwrap()).unwrap()).unwrap())
            .collect()
    }

    /// The single ask the target was sent.
    fn asked_id(&self) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let ids: Vec<String> = fs::read_dir(self.root.join("asks")).unwrap().flatten()
                .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_string)).collect();
            if let [id] = ids.as_slice() { return id.clone(); }
            assert!(Instant::now() < deadline, "no ask record appeared");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The standard output of a command that must succeed. A failure names the command (`what`) and shows how it ended
/// and everything it printed, as text.
fn output(what: &str, child: Child) -> String {
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{what} failed: {}\nstdout: {}\nstderr: {}", out.status,
        String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// A finished, reaped process: its PID names nobody (until the system hands it out again).
fn gone_pid() -> u32 {
    let mut child = Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

#[test]
fn a_reader_polling_while_the_reply_is_written_never_sees_part_of_it() {
    let home = Home::new("whole");
    let answer = "the whole answer ".repeat(4000);
    for round in 0..40 {
        let id = format!("ask-1-{round}");
        home.record(&id, None, gone_pid());
        let reply = home.reply_path(&id);
        let mut child = home.cli(&["reply", &id, &answer]).spawn().unwrap();
        // Read as fast as the asker could, until the reply is there.
        loop {
            if let Ok(text) = fs::read_to_string(&reply) {
                assert_eq!(text.len(), answer.len(), "round {round}: read part of the reply");
                break;
            }
            if child.try_wait().unwrap().is_some() && !reply.exists() {
                panic!("round {round}: reply was not saved: {:?}", child.wait_with_output());
            }
        }
        output(&format!("round {round}: reply"), child);
    }
}

#[test]
fn a_late_reply_reaches_the_asker_even_when_its_pid_now_belongs_to_another_process() {
    let home = Home::new("reused");
    // The asker has stopped waiting, and its PID was handed to a live process (here, this test).
    home.record("ask-2-1", Some("claude-asker"), std::process::id());
    let mut child = home.cli(&["reply", "ask-2-1", "use the blue file"]).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !home.queued_to("claude-asker", "use the blue file") {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("reply finished ({status}) without queueing the answer to the asker: {:?}", child.wait_with_output());
        }
        assert!(Instant::now() < deadline, "answer never queued to the asker");
        std::thread::sleep(Duration::from_millis(50));
    }
    // It now waits for the app to deliver it; nothing runs the app here.
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn a_waiting_asker_gets_the_reply_as_its_result() {
    let home = Home::new("waiting");
    let ask = home.cli(&["ask", "claude-target", "--wait", "3", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap();
    let id = home.asked_id();
    let reply = output("reply", home.cli(&["reply", &id, "use the blue file"]).spawn().unwrap());
    assert!(reply.contains("it is waiting"), "{reply}");
    let asked = output("ask", ask);
    assert!(asked.contains("replied:\nuse the blue file"), "{asked}");
    assert!(!home.queued_to("claude-asker", "use the blue file"));
}

#[test]
fn a_reply_around_the_asker_deadline_is_taken_once_never_dropped() {
    // The asker spends --wait seconds on delivery (nothing delivers here), then --wait seconds waiting for the
    // answer; replies land before, at and after that deadline.
    let offsets = [1500u64, 1900, 2000, 2050, 2100, 2200, 2300, 2400, 2500, 2600, 3000];
    let runs: Vec<_> = offsets.iter().map(|&offset| std::thread::spawn(move || {
        let home = Home::new(&format!("deadline-{offset}"));
        let start = Instant::now();
        let ask = home.cli(&["ask", "claude-target", "--wait", "1", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap();
        let id = home.asked_id();
        std::thread::sleep(Duration::from_millis(offset).saturating_sub(start.elapsed()));
        let mut reply = home.cli(&["reply", &id, "use the blue file"]).spawn().unwrap();
        let asked = output(&format!("offset {offset}: ask"), ask);
        let printed = asked.contains("replied:\nuse the blue file");
        let deadline = Instant::now() + Duration::from_secs(15);
        let queued = loop {
            if home.queued_to("claude-asker", "use the blue file") { break true; }
            if reply.try_wait().unwrap().is_some() { break home.queued_to("claude-asker", "use the blue file"); }
            assert!(Instant::now() < deadline, "offset {offset}: reply never finished");
            std::thread::sleep(Duration::from_millis(20));
        };
        let _ = reply.kill();
        let said = String::from_utf8(reply.wait_with_output().unwrap().stdout).unwrap();
        assert!(printed != queued, "offset {offset}: printed by ask {printed}, queued {queued}\nask: {asked}\nreply: {said}");
        if printed { assert!(said.contains("it is waiting"), "offset {offset}: {said}"); }
    })).collect();
    for run in runs { run.join().unwrap(); }
}

/// Wait for `child` to exit, killing it after `seconds`; `None` when it had to be killed.
fn finish_within(mut child: Child, seconds: u64) -> Option<std::process::Output> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Some(child.wait_with_output().unwrap())
}

#[test]
fn a_reply_returns_even_while_nobody_reads_the_askers_output_yet() {
    let home = Home::new("undrained");
    // Longer than a pipe holds, so the asker's print waits for its reader.
    let answer = "x".repeat(100_000);
    let mut ask = home.cli(&["ask", "claude-target", "--wait", "3", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap();
    let id = home.asked_id();
    // A caller that reads the answer only after `shifu reply` returns.
    let reply = finish_within(home.cli(&["reply", &id, &answer]).spawn().unwrap(), 20);
    let mut printed = String::new();
    std::io::Read::read_to_string(&mut ask.stdout.take().unwrap(), &mut printed).unwrap();
    assert!(ask.wait().unwrap().success());
    let reply = reply.expect("shifu reply blocked until the asker's output was read");
    assert!(String::from_utf8_lossy(&reply.stdout).contains("it is waiting"), "{reply:?}");
    assert!(printed.contains(&answer), "the asker did not print the whole answer");
    assert!(!home.queued_to("claude-asker", "xxxxxxxxxx"));
}

#[test]
fn an_asker_that_cannot_print_the_answer_still_gets_it_once_in_its_conversation() {
    let home = Home::new("closed");
    let mut ask = home.cli(&["ask", "claude-target", "--wait", "3", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap();
    drop(ask.stdout.take()); // Whoever ran `shifu ask` stopped reading: printing fails with a broken pipe.
    let id = home.asked_id();
    let reply = finish_within(home.cli(&["reply", &id, "use the blue file"]).spawn().unwrap(), 20).expect("reply hung");
    assert!(reply.status.success(), "{reply:?}");
    let ask = finish_within(ask, 20).expect("ask hung");
    assert!(!ask.status.success(), "ask could not print, yet reported success: {ask:?}");
    assert_eq!(home.times_queued("claude-asker", "use the blue file"), 1, "reply: {reply:?}\nask: {ask:?}");
}

/// Only an asker that is proven to be the same conversation gets a late answer. For any other the answer stays saved,
/// nothing of it or of the question goes there, and `shifu reply` says where it is and how to send it on.
#[test]
fn a_late_answer_stays_saved_unless_the_asker_is_proven_to_be_the_conversation_that_asked() {
    let other = || json!("session-other");
    let (claude, peer) = ("claude-asker", "antigravity-peer");
    // Who asked, what an older `shifu` left out of the question's record, and what has changed since: in the asker's
    // record, or its pane's process (`pid-3`).
    let cases: Vec<(&str, &[&str], Option<(&str, serde_json::Value)>)> = vec![
        // Another conversation is open there, or another member took the name.
        (claude, &[], Some(("session_id", other()))),
        (claude, &[], Some(("session_id", json!(null)))),
        (claude, &[], Some(("created_at", json!(200)))),
        (peer, &[], Some(("session_id", other()))),
        (peer, &[], Some(("created_at", json!(200)))),
        // It reports no session, and its program was started again, or tmux does not say which one runs there.
        (peer, &[], Some(("pid-3", json!("9000004")))),
        (peer, &[], Some(("pid-3", json!("")))),
        (peer, &["pane_pid"], None),
        (peer, &["pane_pid"], Some(("pid-3", json!("")))),
        // A record without the fields proves nothing, whoever is there now.
        (claude, &["session", "created"], Some(("session_id", other()))),
        (claude, &["session", "created"], Some(("created_at", json!(200)))),
        (claude, &["session", "created"], None),
        (peer, &["created"], None),
        (claude, &["session"], None),
        (claude, &["created"], None),
    ];
    for (n, (asker, left_out, change)) in cases.into_iter().enumerate() {
        let what = format!("{asker}, without {left_out:?}, then {change:?}");
        let home = Home::new(&format!("moved-{n}"));
        home.peer("idle");
        let asked = output("ask", home.cli(&["ask", "claude-target", "--wait", "0", "Which file?"]).env("SHIFU_ID", asker).spawn().unwrap());
        assert!(asked.contains("has not answered yet"), "{what}: {asked}");
        let id = home.asked_id();
        let path = home.root.join(format!("asks/{id}.json"));
        let mut ask: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for field in left_out { ask.as_object_mut().unwrap().remove(*field).unwrap(); }
        fs::write(&path, ask.to_string()).unwrap();
        match change {
            Some(("pid-3", pid)) => fs::write(home.root.join("pid-3"), pid.as_str().unwrap()).unwrap(),
            Some((field, value)) => home.change(asker, field, value),
            None => {}
        }
        let reply = finish_within(home.cli(&["reply", &id, "use the blue file"]).spawn().unwrap(), 10);
        assert_eq!((home.queued_texts(asker).len(), home.typed()), (0, String::new()), "{what}");
        let reply = reply.unwrap_or_else(|| panic!("{what}: reply hung"));
        let told = String::from_utf8_lossy(&reply.stdout);
        assert!(reply.status.success(), "{what}: {reply:?}");
        assert!(told.contains(&home.reply_path(&id).display().to_string()) && told.contains(&format!("shifu tell {asker}")), "{what}: {told}");
        assert_eq!(fs::read_to_string(home.reply_path(&id)).unwrap(), "use the blue file", "{what}");
    }
}

#[test]
fn a_late_answer_reaches_the_conversation_that_asked() {
    let home = Home::new("same");
    output("ask", home.cli(&["ask", "claude-target", "--wait", "0", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap());
    let id = home.asked_id();
    let ask: serde_json::Value = serde_json::from_slice(&fs::read(home.root.join(format!("asks/{id}.json"))).unwrap()).unwrap();
    assert_eq!((&ask["session"], &ask["created"]), (&json!("session-claude-asker"), &json!(100)));
    let mut reply = home.cli(&["reply", &id, "use the blue file"]).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !home.queued_to("claude-asker", "use the blue file") {
        assert!(Instant::now() < deadline && reply.try_wait().unwrap().is_none(), "nothing queued to the asker");
        std::thread::sleep(Duration::from_millis(50));
    }
    reply.kill().unwrap();
    reply.wait().unwrap();
}

#[test]
fn an_answer_the_asker_cannot_print_does_not_go_to_another_conversation() {
    let home = Home::new("closed-moved");
    let mut ask = home.cli(&["ask", "claude-target", "--wait", "3", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap();
    drop(ask.stdout.take());
    let id = home.asked_id();
    home.change("claude-asker", "session_id", json!("session-other"));
    let reply = finish_within(home.cli(&["reply", &id, "use the blue file"]).spawn().unwrap(), 20).expect("reply hung");
    assert!(reply.status.success(), "{reply:?}");
    let ask = finish_within(ask, 20).expect("ask hung");
    let why = String::from_utf8_lossy(&ask.stderr);
    assert!(!ask.status.success() && why.contains("not queued") && why.contains(&home.reply_path(&id).display().to_string()), "{ask:?}");
    assert_eq!(home.times_queued("claude-asker", "use the blue file"), 0);
}

/// A long answer cannot go through the queue whole; the asking conversation gets one note pointing at the reply file,
/// which holds all of it.
fn assert_pointed_once(home: &Home, id: &str, answer: &str) {
    let reply = home.reply_path(id);
    assert_eq!(fs::read_to_string(&reply).unwrap(), answer);
    let texts = home.queued_texts("claude-asker");
    assert_eq!(texts.len(), 1, "{texts:?}");
    assert!(texts[0].contains(&reply.display().to_string()) && texts[0].contains("Which file?"), "{}", texts[0]);
}

#[test]
fn a_long_answer_the_asker_cannot_print_reaches_its_conversation_as_a_pointer() {
    let home = Home::new("closed-long");
    let answer = "y".repeat(20 * 1024);
    let mut ask = home.cli(&["ask", "claude-target", "--wait", "3", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap();
    drop(ask.stdout.take());
    let id = home.asked_id();
    let reply = finish_within(home.cli(&["reply", &id, &answer]).spawn().unwrap(), 20).expect("reply hung");
    assert!(reply.status.success(), "{reply:?}");
    let ask = finish_within(ask, 20).expect("ask hung");
    assert!(!ask.status.success(), "{ask:?}");
    assert_pointed_once(&home, &id, &answer);
}

#[test]
fn a_long_late_answer_reaches_the_asker_as_a_pointer() {
    let home = Home::new("late-long");
    let answer = "z".repeat(20 * 1024);
    home.record("ask-3-1", Some("claude-asker"), gone_pid());
    let mut child = home.cli(&["reply", "ask-3-1", &answer]).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while home.queued_texts("claude-asker").is_empty() {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("reply finished ({status}) without queueing anything: {:?}", child.wait_with_output());
        }
        assert!(Instant::now() < deadline, "nothing queued to the asker");
        std::thread::sleep(Duration::from_millis(50));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert_pointed_once(&home, "ask-3-1", &answer);
}

#[test]
fn asking_a_stopped_conversation_outside_the_queue_pastes_the_question_and_returns_its_reply() {
    let home = Home::new("direct");
    home.peer("idle");
    let ask = home.cli(&["ask", "antigravity-peer", "--wait", "10", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap();
    let id = home.asked_id();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !home.sent_to_peer("Which file?") {
        assert!(Instant::now() < deadline, "the question never reached the pane: {}", home.typed());
        std::thread::sleep(Duration::from_millis(20));
    }
    // The pasted question carries the id and how to answer; nothing went through the queue.
    let typed = home.typed();
    assert!(typed.contains(&format!("id {id}")) && typed.contains(&format!("reply {id}")), "{typed}");
    assert!(!home.root.join("inbox/antigravity-peer").exists());
    let reply = output("reply", home.cli(&["reply", &id, "use the blue file"]).env("SHIFU_ID", "antigravity-peer").spawn().unwrap());
    assert!(reply.contains("it is waiting"), "{reply}");
    let asked = output("ask", ask);
    assert!(asked.contains("replied:\nuse the blue file"), "{asked}");
}

#[test]
fn asking_a_working_conversation_outside_the_queue_is_refused_before_anything_is_recorded() {
    let home = Home::new("direct-busy");
    home.peer("running");
    let out = home.cli(&["ask", "antigravity-peer", "--wait", "1", "Which file?"]).env("SHIFU_ID", "claude-asker").output().unwrap();
    assert!(!out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("still working"), "{out:?}");
    assert_eq!(fs::read_dir(home.root.join("asks")).unwrap().count(), 0);
    assert_eq!(home.typed(), "");
}

#[test]
fn a_late_reply_is_pasted_into_a_stopped_asker_outside_the_queue() {
    let home = Home::new("late-direct");
    home.peer("idle");
    home.record("ask-5-1", Some("antigravity-peer"), gone_pid());
    let reply = output("reply", home.cli(&["reply", "ask-5-1", "use the blue file"]).spawn().unwrap());
    assert!(reply.contains("Sent to"), "{reply}");
    assert!(home.sent_to_peer("use the blue file"), "{}", home.typed());
    assert!(home.typed().contains("Which file?"), "the late answer says what it answers: {}", home.typed());
    assert!(!home.root.join("inbox/antigravity-peer").exists());
}

#[test]
fn a_late_reply_for_a_working_asker_outside_the_queue_stays_saved_and_says_where() {
    let home = Home::new("late-direct-busy");
    home.peer("running");
    home.record("ask-6-1", Some("antigravity-peer"), gone_pid());
    let reply_file = home.reply_path("ask-6-1");
    // The answer is recorded, so this is not a failed reply; the answerer is told it was not sent in.
    let reply = output("reply", home.cli(&["reply", "ask-6-1", "use the blue file"]).spawn().unwrap());
    assert!(reply.contains("still working") && reply.contains(&reply_file.display().to_string()), "{reply}");
    assert!(reply.contains("shifu tell antigravity-peer"), "{reply}");
    assert_eq!(fs::read_to_string(&reply_file).unwrap(), "use the blue file");
    assert_eq!(home.typed(), "");
    // Answered once: a second answer is still refused.
    let again = home.cli(&["reply", "ask-6-1", "use the red file"]).output().unwrap();
    assert!(!again.status.success() && String::from_utf8_lossy(&again.stderr).contains("already answered"), "{again:?}");
    assert_eq!(fs::read_to_string(&reply_file).unwrap(), "use the blue file");
}

#[test]
fn an_asker_outside_the_queue_whose_wait_ran_out_is_told_where_the_answer_will_be() {
    let home = Home::new("timeout-direct");
    home.peer("running");
    let asked = output("ask", home.cli(&["ask", "claude-target", "--wait", "1", "Which file?"]).env("SHIFU_ID", "antigravity-peer").spawn().unwrap());
    let id = home.asked_id();
    assert!(asked.contains("has not answered yet") && !asked.contains("by itself"), "{asked}");
    assert!(asked.contains(&home.reply_path(&id).display().to_string()), "{asked}");
    // A Claude asker still gets the promise the queue keeps.
    let other = Home::new("timeout-queued");
    let asked = output("ask", other.cli(&["ask", "claude-target", "--wait", "1", "Which file?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap());
    assert!(asked.contains("by itself"), "{asked}");
}

/// `shifu ask --you`, then `shifu status --json` once the asking turn has ended, then a reply from inside a Shifu
/// conversation (refused: only the person answers such a question).
#[test]
fn a_question_to_the_person_is_shown_in_status_and_cannot_be_answered_from_a_conversation() {
    let home = Home::new("dq3-you");
    // Outside a conversation of this Shifu there is no asker.
    let out = home.cli(&["ask", "--you", "Merge it?"]).output().unwrap();
    assert!(!out.status.success());
    let asked = output("ask --you", home.cli(&["ask", "--you", "--option", "Yes, merge", "--option", "Not yet", "Merge PR 12?"])
        .env("SHIFU_ID", "claude-asker").spawn().unwrap());
    let id = home.asked_id();
    assert!(id.starts_with("ask-you-") && asked.contains(&id), "{asked}");
    // It does not block and sends nothing anywhere.
    assert!(home.typed().is_empty() && !home.root.join("inbox/claude-target").exists());
    let record: serde_json::Value = serde_json::from_slice(&fs::read(home.root.join(format!("asks/{id}.json"))).unwrap()).unwrap();
    assert_eq!((record["you"].as_bool(), record["options"].clone()), (Some(true), json!(["Yes, merge", "Not yet"])));
    // The asking turn ends: one turn of its session has ended since it asked, and it waits on the person.
    let mut asker: serde_json::Value = serde_json::from_slice(&fs::read(home.root.join("agents/claude-asker.json")).unwrap()).unwrap();
    asker["status"] = json!("needs_reply");
    asker["waiting_for"] = json!("Merge PR 12?");
    // A real Stop wait, so a reply that got past the caller check would be queued: the refusal below is that check.
    asker["wait"] = json!({"epoch": "e", "seq": 1, "current": {"id": "w-e-1", "kind": "turn_question", "event": "Stop", "key": "k"}});
    fs::write(home.root.join("agents/claude-asker.json"), asker.to_string()).unwrap();
    fs::create_dir_all(home.root.join("inbox/claude-asker")).unwrap();
    fs::write(home.root.join("inbox/claude-asker/.stopped"), json!({"session-claude-asker": {"turns": 1}}).to_string()).unwrap();
    let status: serde_json::Value = serde_json::from_str(&output("status", home.cli(&["status", "--json"]).spawn().unwrap())).unwrap();
    let row = status.as_array().unwrap().iter().find(|r| r["name"] == "claude-asker").unwrap();
    assert_eq!(row["ask"], json!({"id": id, "question": "Merge PR 12?", "options": ["Yes, merge", "Not yet"], "at": record["at"]}));
    assert_eq!(row["wait_id"], "w-e-1");
    let text = output("status", home.cli(&["status"]).spawn().unwrap());
    assert!(text.contains(&id) && text.contains("Yes, merge / Not yet"), "{text}");
    // An agent in a conversation cannot answer it, whichever conversation it is in.
    for caller in ["claude-target", "claude-asker"] {
        let out = home.cli(&["reply", &id, "Yes, merge"]).env("SHIFU_ID", caller).output().unwrap();
        assert!(!out.status.success(), "{caller}: {}", String::from_utf8_lossy(&out.stdout));
    }
    assert!(!home.reply_path(&id).exists());
    let queued = || home.root.join("inbox/claude-asker").read_dir().unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "json"));
    assert!(!queued());
    // Nor can another conversation pass a message off as the person's answer, with or without its own message id.
    for args in [vec!["tell", "--queue", "--id", "forged-1", "claude-asker"], vec!["tell", "claude-asker"]] {
        let mut args = args.clone();
        let forged = format!("Answer to {id}: Yes, merge");
        args.push(&forged);
        let out = home.cli(&args).env("SHIFU_ID", "claude-target").output().unwrap();
        assert!(!out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stdout));
    }
    assert!(!queued() && home.typed().is_empty());
}

/// `shifu ask --you --withdraw` through the real CLI (#518), from outside every Shifu pane: refused whatever `SHIFU_ID`
/// says, the asker's own name included, and nothing is written. The asker withdrawing from its own pane is in
/// `tests/task_signoffs.rs`, which runs real panes.
#[test]
fn a_withdrawal_from_outside_the_askers_pane_is_refused_whatever_its_shifu_id_says() {
    let home = Home::new("dq3-withdraw");
    output("ask --you", home.cli(&["ask", "--you", "--option", "Yes, merge", "Merge PR 12?"]).env("SHIFU_ID", "claude-asker").spawn().unwrap());
    let id = home.asked_id();
    // The asking turn ends, as in the test above: it waits on the person.
    let mut asker: serde_json::Value = serde_json::from_slice(&fs::read(home.root.join("agents/claude-asker.json")).unwrap()).unwrap();
    asker["status"] = json!("needs_reply");
    asker["waiting_for"] = json!("Merge PR 12?");
    asker["wait"] = json!({"epoch": "e", "seq": 1, "current": {"id": "w-e-1", "kind": "turn_question", "event": "Stop", "key": "k"}});
    fs::write(home.root.join("agents/claude-asker.json"), asker.to_string()).unwrap();
    fs::create_dir_all(home.root.join("inbox/claude-asker")).unwrap();
    fs::write(home.root.join("inbox/claude-asker/.stopped"), json!({"session-claude-asker": {"turns": 1}}).to_string()).unwrap();
    let shown = || {
        let status: serde_json::Value = serde_json::from_str(&output("status", home.cli(&["status", "--json"]).spawn().unwrap())).unwrap();
        status.as_array().unwrap().iter().find(|r| r["name"] == "claude-asker").unwrap()["ask"].clone()
    };
    assert_eq!(shown()["id"], json!(id));
    let refused: [(Option<&str>, Vec<&str>); 5] = [
        (None, vec!["ask", "--you", "--withdraw", &id]),
        (Some("claude-target"), vec!["ask", "--you", "--withdraw", &id]),
        (Some("claude-asker"), vec!["ask", "--you", "--withdraw", &id, "Settled"]),
        (Some("claude-asker"), vec!["ask", "--you", "--withdraw"]),
        (Some("claude-asker"), vec!["ask", "--you", "--withdraw", "ask-you-0-0"]),
    ];
    for (caller, args) in refused {
        let mut cmd = home.cli(&args);
        if let Some(caller) = caller { cmd.env("SHIFU_ID", caller); }
        let out = cmd.output().unwrap();
        assert!(!out.status.success(), "{caller:?} {args:?}: {}", String::from_utf8_lossy(&out.stdout));
    }
    assert_eq!(shown()["id"], json!(id));
    assert!(!home.root.join(format!("asks/{id}.withdrawn")).exists() && !home.root.join("asks/ask-you-0-0.lock").exists());
    let queued = home.root.join("inbox/claude-asker").read_dir().unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "json"));
    assert!(!queued && home.typed().is_empty() && !home.reply_path(&id).exists());
    // `--withdraw` as an option's value is still a question.
    let asked = output("ask --you --option --withdraw", home.cli(&["ask", "--you", "--option", "--withdraw", "Which flag?"])
        .env("SHIFU_ID", "claude-asker").spawn().unwrap());
    assert!(asked.contains("ask-you-"), "{asked}");
}
