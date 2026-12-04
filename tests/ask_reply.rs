//! `shifu ask` / `shifu reply` through the real CLI: a reply is read whole or not at all, and an answer is never
//! lost around the asker's timeout. Only tmux is replaced; nothing pumps the inbox, so queued rows stay on disk.

use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::fs;

struct Home {
    root: PathBuf,
}

/// An executable script, written by a child process and never by this one. The tests here run on several threads,
/// and each starts processes: a process started by one thread while another had the script open for writing keeps a
/// copy of that open file until it has become the command it runs. Linux refuses to run a file open for writing
/// ("Text file busy"), so until then `shifu` cannot run the fake tmux, takes every conversation for ended, and
/// refuses to queue to it.
fn write_script(path: &Path, text: &str) {
    let status = Command::new("/bin/sh").args(["-c", "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path).arg(text).status().unwrap();
    assert!(status.success(), "could not write {}: {status}", path.display());
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Home {
    fn new(case: &str) -> Home {
        let root = std::env::temp_dir().join(format!("shifu-ask-reply-{case}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("agents")).unwrap();
        fs::create_dir_all(root.join("asks")).unwrap();
        fs::write(root.join("system-language"), "en-US").unwrap();
        // Pane %3 is for `peer`. What would type into a pane is written to `tmux.log`, one line per argument.
        write_script(&root.join("tmux"), "#!/bin/sh\ncase \" $* \" in\n  *\" list-panes \"*) printf '%%1 0 @1 0\\tAsker\\n%%2 0 @2 0\\tTarget\\n%%3 0 @3 0\\tPeer\\n' ;;\n  *\" set-buffer \"*|*\" paste-buffer \"*|*\" send-keys \"*) printf '%s\\n' \"$@\" >> \"$(dirname \"$0\")/tmux.log\" ;;\nesac\n");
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
        let ask = json!({"id": id, "asker": asker, "asker_title": "Asker", "target_title": "Target",
            "question": "Which file?", "pid": pid});
        fs::write(self.root.join(format!("asks/{id}.json")), ask.to_string()).unwrap();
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
