//! A question an agent asks the person (`shifu ask --you`) stays until they answer it or write something there
//! themselves (#563), through the real CLI, hooks and queue. Only the terminal is replaced: a fake tmux with a Claude
//! conversation in pane %1 and another in %2. The hooks are given what Claude Code sends.
mod common;

use serde_json::{Value, json};
use shifu::agent::Agent;
use shifu::ask_you::{ShownWait, answer_shown};
use shifu::inbox::{self, Phase};
use shifu::status::Status;
use shifu::tmux::Tmux;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};

const ME: &str = "claude-asker";

/// The text box is empty until something is pasted, and again after Enter. Pane %1 is `ME`'s: its process is the one in
/// `pane-pid` (`Home::pane`), and a command that looks for the pane it runs in is told that one, unless `elsewhere` is there.
const TMUX: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
case " $* " in
  *" #{pane_id} #{pane_pid} #{pane_dead} "*) [ -e elsewhere ] || echo "%1 $PPID 0" ;;
  *" #{pane_pid} "*) cat pane-pid ;;
  *" list-panes "*) printf '%%1 0 @1 0\n%%2 0 @2 0\n' ;;
  *" #{pane_in_mode} "*) echo 0 ;;
  *" capture-pane "*) printf '────────\n❯ %s\n────────\n  bypass permissions on\n' "$(cat box 2>/dev/null)" ;;
  *" set-buffer "*) for last; do :; done; printf '%s' "$last" > buffer ;;
  *" paste-buffer "*) cp buffer box; cat buffer >> typed; echo >> typed ;;
  *" send-keys "*) rm -f box; echo '<Enter>' >> typed ;;
esac
"#;

/// One test at a time: the queue's own calls find the home through this process's environment.
static TURN: Mutex<()> = Mutex::new(());

struct Home {
    root: PathBuf,
    /// Pane %1's process, started as `ME` is: what tells whose pane it is. It waits for input that never comes, and ends
    /// with this test, however that ends.
    pane: Child,
    _turn: MutexGuard<'static, ()>,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.pane.kill();
        let _ = self.pane.wait();
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Home {
    /// Two idle conversations; `ME` is then given a prompt by the person, asks `question` and ends its turn.
    fn asking(case: &str, question: &str) -> (Home, String) {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = common::test_dir::root().join(format!("stays-{case}"));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("agents")).unwrap();
        fs::write(root.join("system-language"), "en-US").unwrap();
        common::write_script(&root.join("tmux"), TMUX);
        for (name, pane, window) in [(ME, "%1", "@1"), ("claude-other", "%2", "@2")] {
            let record = json!({"name": name, "kind": "claude", "command": "claude", "cwd": "/test/work", "created_at": 100,
                "status": "idle", "status_since": 100, "window_id": window, "pane_id": pane, "session_id": format!("s-{name}")});
            fs::write(root.join(format!("agents/{name}.json")), record.to_string()).unwrap();
        }
        // SAFETY: the tests of this binary take turns, and none of them reads the environment on another thread.
        unsafe {
            std::env::set_var("SHIFU_HOME", &root);
            std::env::set_var("SHIFU_SOCKET", "question-stays-test");
            std::env::set_var("SHIFU_TMUX", root.join("tmux"));
        }
        fs::write(root.join("tmux-origin.json"), json!([root.join("tmux"), root.join("tmux-socket")]).to_string()).unwrap();
        let pane = Command::new(env!("CARGO_BIN_EXE_shifu")).args(["hook", "claude", "Waits"]).env("SHIFU_ID", ME)
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        fs::write(root.join("pane-pid"), pane.id().to_string()).unwrap();
        let home = Home { root, pane, _turn };
        home.prompt(json!({"prompt": "get PR 12 ready", "source": "user"}));
        assert_eq!(home.agent().wait.person, 1, "counted before its first wait");
        let (id, _) = home.ask(question);
        assert_eq!(home.row()["ask"], Value::Null, "the turn that asked is still at work");
        home.stop("I asked you about it.");
        assert_eq!(home.row()["ask"]["id"], json!(id));
        (home, id)
    }

    fn start(&self, who: Option<&str>, args: &[&str], stdin: &str) -> Child {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        cmd.args(args).env_remove("SHIFU_ID").env_remove("TMUX").env_remove("TMUX_PANE")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(who) = who { cmd.env("SHIFU_ID", who); }
        let mut child = cmd.spawn().unwrap();
        // A command that reads no input may be gone already.
        let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
        child
    }

    fn run(&self, who: Option<&str>, args: &[&str], stdin: &str) -> String {
        let out = self.start(who, args, stdin).wait_with_output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    fn hook(&self, event: &str, mut input: Value) {
        input["session_id"] = json!(format!("s-{ME}"));
        self.run(Some(ME), &["hook", "claude", event], &input.to_string());
        let errors = fs::read_to_string(self.root.join("hook-errors.log")).unwrap_or_default();
        assert!(errors.is_empty(), "{errors}");
    }

    fn prompt(&self, input: Value) {
        self.hook("UserPromptSubmit", input);
        assert_eq!(self.row()["status"], "running");
    }

    fn stop(&self, closing: &str) {
        self.hook("Stop", json!({"last_assistant_message": closing}));
        assert_eq!(self.row()["status"], "needs_reply");
    }

    /// `ME` asks the person: the question's id, and what the command printed.
    fn ask(&self, question: &str) -> (String, String) {
        let said = self.run(Some(ME), &["ask", "--you", "--option", "Yes", "--option", "Not yet", question], "");
        let id = said.split_once("(id ").and_then(|(_, rest)| rest.split_once(')')).unwrap().0.to_string();
        (id, said)
    }

    /// The row of `ME` in `shifu status`.
    fn row(&self) -> Value {
        let rows: Value = serde_json::from_str(&self.run(None, &["status", "--json"], "")).unwrap();
        rows.as_array().unwrap().iter().find(|r| r["name"] == ME).unwrap().clone()
    }

    /// What the row of `ME` says it asked earlier, at the end of a reply.
    fn earlier(&self) -> Option<(String, String)> {
        self.agent().earlier.shown().map(|question| (question.id.clone(), question.text.clone()))
    }

    fn agent(&self) -> Agent {
        serde_json::from_slice(&fs::read(self.root.join(format!("agents/{ME}.json"))).unwrap()).unwrap()
    }

    /// The person presses "Yes" on question `id` in the window.
    fn press_yes(&self, id: &str) -> Result<inbox::Input, String> {
        answer_shown(&self.root, id, "Yes", &self.agent(), ShownWait { session_id: &format!("s-{ME}"), pane: "%1", wait_id: "" }, None)
    }

    /// One pass of the desktop's delivery, then all that was ever typed into the pane.
    fn deliver(&self) -> String {
        inbox::pump_one(&self.root, &[self.agent()], &Tmux::from_env()).unwrap();
        fs::read_to_string(self.root.join("typed")).unwrap_or_default()
    }
}

#[test]
fn a_question_stays_through_every_turn_the_person_did_not_begin_and_its_answer_goes_in_once() {
    let (home, id) = Home::asking("machine", "Merge PR 12?");
    // Another conversation's message, typed in by Shifu: to Claude Code it looks like the person's.
    home.run(Some("claude-other"), &["tell", ME, "--queue", "--id", "from-other", "PR 13 is ready too"], "");
    let told = home.deliver();
    let told = told.strip_suffix("\n<Enter>\n").unwrap();
    assert!(told.contains("PR 13 is ready too"), "{told}");
    let asked = home.row()["ask"].clone();
    assert_eq!(asked, json!({"id": id, "question": "Merge PR 12?", "options": ["Yes", "Not yet"], "at": asked["at"].as_u64().unwrap()}));
    // A compaction, after which it goes on by itself with no prompt event; a job in the background can wake it so too.
    home.hook("SessionStart", json!({"source": "compact"}));
    home.hook("PreToolUse", json!({"tool_name": "Bash", "tool_input": {"command": "true"}}));
    assert_eq!((home.row()["status"].as_str(), &home.row()["ask"]), (Some("running"), &asked));
    home.stop("Done with that.");
    assert_eq!(home.row()["ask"], asked);
    for (what, prompt) in [
        ("a message", json!({"prompt": told, "source": "user"})),
        ("a background task", json!({"prompt": "<task-notification>\n<task-id>b1</task-id>", "source": "system"})),
        ("a background task, from a build that names no source", json!({"prompt": "<task-notification>\n<task-id>b2</task-id>"})),
        ("going on after a compaction", json!({"prompt": "Continue from where you left off.", "source": "system"})),
        ("a wakeup it scheduled", json!({"prompt": "check the build", "source": "schedule_wakeup"})),
    ] {
        home.prompt(prompt);
        assert_eq!(home.row()["ask"], asked, "{what}");
        home.stop("Done with that.");
        assert_eq!(home.row()["ask"], asked, "{what}, over");
    }
    // The text lists a conversation at work under Working, its question with it.
    home.prompt(json!({"prompt": "<task-notification>\n<task-id>b3</task-id>", "source": "system"}));
    let text = home.run(None, &["status"], "");
    let (_, working) = text.split_once("Working (1)").unwrap_or_else(|| panic!("{text}"));
    assert!(working.contains(&format!("Asks you ({id}): Merge PR 12?")) && working.contains("Options: Yes / Not yet"), "{text}");

    // Answered while it works: queued, typed in once, and gone from the row.
    let before = home.deliver();
    let input = home.press_yes(&id).unwrap();
    assert_eq!((&input.phase, &input.wait_id), (&Phase::Queued, &None));
    assert_eq!(home.row()["ask"], Value::Null);
    assert_eq!(home.press_yes(&id).unwrap_err(), "already_answered");
    // Not while a menu of the agent's own question tool is up, though the box looks empty: a menu takes digits.
    let menu = json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": [{"question": "Which branch?"}]}});
    home.hook("PreToolUse", menu.clone());
    assert_eq!((home.row()["wait_kind"].as_str(), home.deliver()), (Some("question_tool"), before.clone()));
    home.hook("PostToolUse", menu);
    let answer = format!("Answer to {id}: Yes");
    assert_eq!(home.deliver(), format!("{before}{answer}\n<Enter>\n"));
    home.stop("Now for your answer.");
    home.prompt(json!({"prompt": answer, "source": "user"}));
    assert_eq!(inbox::receipt(&home.root, ME, &input.id).unwrap().phase, Phase::Received);
    home.stop("Merged.");
    assert_eq!(home.deliver(), format!("{before}{answer}\n<Enter>\n"), "never a second time");
    assert_eq!(home.row()["ask"], Value::Null);
}

#[test]
fn what_the_person_writes_there_closes_the_question() {
    let (home, id) = Home::asking("typed", "Merge PR 12?");
    // Through a turn of the agent's own, so that only the person's prompt can be what closes it.
    home.prompt(json!({"prompt": "<task-notification>\n<task-id>b1</task-id>", "source": "system"}));
    home.stop("Noted.");
    assert_eq!(home.row()["ask"]["id"], json!(id));
    home.prompt(json!({"prompt": "leave PR 12, look at issue 7 first", "source": "user"}));
    assert_eq!(home.row()["ask"], Value::Null);
    home.stop("Looked at it.");
    assert_eq!(home.row()["ask"], Value::Null);
    assert_eq!(home.press_yes(&id).unwrap_err(), "stale_wait");
    assert!(home.deliver().is_empty());

    // An answer that is not in yet goes with it: it would be read after what the person wrote since.
    home.prompt(json!({"prompt": "<task-notification>\n<task-id>b2</task-id>", "source": "system"}));
    let (id, _) = home.ask("Close issue 7?");
    home.stop("I asked you about issue 7.");
    home.prompt(json!({"prompt": "<task-notification>\n<task-id>b3</task-id>", "source": "system"}));
    let input = home.press_yes(&id).unwrap();
    home.prompt(json!({"prompt": "leave issue 7 open", "source": "user"}));
    assert!(home.deliver().is_empty());
    assert_eq!(inbox::receipt(&home.root, ME, &input.id).unwrap().phase, Phase::Cancelled);
    home.stop("I leave it open.");
    assert_eq!(home.row()["ask"], Value::Null);
}

/// A delivery holds the queue's lock until Enter is pressed, and the prompt hook waits for that lock to count the turn. So
/// the record alone has to say whose turn it is, from the moment it says that one began.
#[test]
fn a_delivery_sees_whose_turn_has_just_begun() {
    let (home, _) = Home::asking("held", "Merge PR 12?");
    assert_eq!((home.agent().status, home.agent().wait.person), (Status::NeedsReply, 1));
    let queue = fs::OpenOptions::new().write(true).open(home.root.join(format!("inbox/{ME}/.lock"))).unwrap();
    queue.lock().unwrap();
    let prompt = json!({"session_id": format!("s-{ME}"), "prompt": "leave PR 12", "source": "user"}).to_string();
    let mut hook = home.start(Some(ME), &["hook", "claude", "UserPromptSubmit"], &prompt);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while home.agent().status == Status::NeedsReply && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let seen = (home.agent().status, home.agent().wait.person);
    let waits = hook.try_wait().unwrap().is_none();
    drop(queue);
    assert!(hook.wait().unwrap().success());
    assert_eq!((seen, waits), ((Status::Running, 2), true));
}

#[test]
fn a_newer_question_replaces_the_older_one_and_its_asker_is_told() {
    let (home, first) = Home::asking("newer", "Merge PR 12?");
    home.prompt(json!({"prompt": "<task-notification>\n<task-id>b1</task-id>", "source": "system"}));
    let (second, said) = home.ask("Close issue 7?");
    assert!(said.contains(&format!("It replaces {first}, which had no answer yet")), "{said}");
    home.stop("I asked you about issue 7.");
    assert_eq!(home.row()["ask"]["id"], json!(second));
    assert_eq!(home.press_yes(&first).unwrap_err(), "stale_wait");
    home.press_yes(&second).unwrap();
    assert_eq!(home.row()["ask"], Value::Null, "the older one does not come back");
    // The first question of a conversation replaces nothing, and nor does one asked after an answered one.
    home.prompt(json!({"prompt": "<task-notification>\n<task-id>b2</task-id>", "source": "system"}));
    let (third, said) = home.ask("Ship it?");
    assert!(!said.contains("It replaces"), "{said}");
    home.stop("I asked you whether to ship it.");
    // Asked under its name but not from its pane (a conversation of another home can have the same name): nothing is taken
    // back, and the next turn ends the question, whoever begins it. The older one was only behind it.
    fs::write(home.root.join("elsewhere"), "").unwrap();
    home.prompt(json!({"prompt": "<task-notification>\n<task-id>b3</task-id>", "source": "system"}));
    let (fourth, said) = home.ask("Tag it?");
    assert!(!said.contains("It replaces"), "{said}");
    home.stop("I asked you about the tag.");
    home.prompt(json!({"prompt": "<task-notification>\n<task-id>b4</task-id>", "source": "system"}));
    home.stop("Noted.");
    assert_eq!(home.press_yes(&fourth).unwrap_err(), "stale_wait");
    assert_eq!(home.row()["ask"]["id"], json!(third));
}

/// The question a reply ends on, asked in no other way: the record keeps it once a turn that is not the person's covers it.
#[test]
fn a_question_that_ended_a_reply_is_kept_until_the_person_writes_or_dismisses_it() {
    let (home, _) = Home::asking("closing", "Merge PR 12?");
    let notice = |n: u32| home.prompt(json!({"prompt": format!("<task-notification>\n<task-id>b{n}</task-id>"), "source": "system"}));
    let closing = |line: &str| { home.stop(line); home.agent().wait.current.unwrap().id };
    let kept = |id: &str, line: &str| Some((id.to_string(), line.to_string()));
    // While a question of `shifu ask --you` is open, the closing line is taken for the same one.
    notice(1);
    closing("Shall I merge it?");
    notice(2);
    assert_eq!(home.earlier(), None);
    home.stop("Noted.");
    // The person writes there, which closes that one, and the reply asks them something.
    home.prompt(json!({"prompt": "leave PR 12", "source": "user"}));
    let id = closing("Shall I close it instead?");
    assert_eq!(home.earlier(), None, "it still waits on that question");
    notice(3);
    assert_eq!(home.earlier(), kept(&id, "Shall I close it instead?"));
    home.stop("The build is green.");
    // Another conversation tells it something, typed in by Shifu, and gets no reply: what that turn ends on is the person's.
    home.run(Some("claude-other"), &["tell", ME, "--queue", "--id", "from-other", "PR 13 is ready too"], "");
    let told = home.deliver();
    home.prompt(json!({"prompt": told.strip_suffix("\n<Enter>\n").unwrap(), "source": "user"}));
    assert_eq!(home.earlier(), kept(&id, "Shall I close it instead?"));
    let id = closing("PR 13 is ready. Shall I merge that one?");
    notice(4);
    assert_eq!(home.earlier(), kept(&id, "PR 13 is ready. Shall I merge that one?"));
    home.stop("Noted.");
    // It asks, and waits for the reply: what that turn ends on is for it.
    let asking = home.start(Some("claude-other"), &["ask", ME, "--wait", "0", "Is PR 12 yours?"], "");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut typed = home.deliver();
    while typed == told && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
        typed = home.deliver();
    }
    assert!(asking.wait_with_output().unwrap().status.success());
    let asked = typed.strip_prefix(&told).and_then(|new| new.strip_suffix("\n<Enter>\n")).unwrap();
    home.prompt(json!({"prompt": asked, "source": "user"}));
    let other = closing("Which PR do you mean?");
    notice(6);
    assert_eq!(home.earlier(), kept(&id, "PR 13 is ready. Shall I merge that one?"));
    // Dismissed as the question the row showed, once, and not by a press meant for another one.
    assert_eq!(shifu::earlier::dismiss(ME, &other), Ok(false));
    assert_eq!(shifu::earlier::dismiss("claude-other", &id), Ok(false));
    assert_eq!(shifu::earlier::dismiss(ME, &id), Ok(true));
    assert_eq!((home.earlier(), shifu::earlier::dismiss(ME, &id)), (None, Ok(false)));
    // A turn of its own asks the person, and what they write settles it.
    let id = closing("Shall I tag it?");
    notice(5);
    assert_eq!(home.earlier(), kept(&id, "Shall I tag it?"));
    home.prompt(json!({"prompt": "yes, tag it", "source": "user"}));
    assert_eq!(home.earlier(), None);
}
