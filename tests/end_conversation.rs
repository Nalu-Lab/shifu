//! `shifu end` (#548), run from inside real panes of a private tmux server: who may end which conversation, what is
//! refused, and what stays. The caller is told by its pane, so the command is typed by a process in one.
mod common;
use common::child;
use common::test_dir::{TestDir, TmuxServer};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const SOCKET: &str = "shifu-end";

fn wait_for(path: &Path) -> Option<String> {
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end {
        if let Ok(text) = fs::read_to_string(path) {
            return Some(text);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

/// Writes a file so that whoever waits for it never reads half of it.
fn publish(path: &Path, text: &str) {
    let part = path.with_extension("part");
    fs::write(&part, text).unwrap();
    fs::rename(part, path).unwrap();
}

/// A pane's process in the tests below; does nothing in a normal run. `SHIFU_TEST_END_PANE` is its label. It draws
/// Claude's input box or a bordered Codex prompt, then runs what it finds in `<label>-go<n>` (a JSON list: the
/// arguments of `shifu`, and settings added to its environment) and reports in `<label>-result<n>`.
#[test]
fn pane() {
    let Some(label) = std::env::var_os("SHIFU_TEST_END_PANE") else { return };
    // Only in a pane of its own test's server, in the home that test issued it.
    let (user, label) = child::fake_agent_home(SOCKET, "pane", &label);
    if let Ok(text) = std::env::var("SHIFU_TEST_END_CODEX") {
        let rule = "─".repeat(42);
        print!("\n{rule}\n\x1b[1m›\x1b[0m {text}\n{rule}\n  Codex · project\n  ← for agents · ? for shortcuts");
    } else {
        let rule = "─".repeat(40);
        print!("\n{rule}\n❯ {}\n{rule}\n  ready", std::env::var("SHIFU_TEST_END_DRAFT").unwrap_or_default());
    }
    std::io::Write::flush(&mut std::io::stdout()).unwrap();
    child::write_new(&user.join(format!("{label}-ready")), "");
    let until = Instant::now() + Duration::from_secs(300);
    for step in 1.. {
        let go = user.join(format!("{label}-go{step}"));
        while !go.exists() {
            if Instant::now() > until { return }
            std::thread::sleep(Duration::from_millis(20));
        }
        let (args, env): (Vec<String>, Vec<(String, String)>) = serde_json::from_str(&fs::read_to_string(&go).unwrap()).unwrap();
        // Its input is the pane's terminal, as for a command typed there.
        let out = Command::new(env!("CARGO_BIN_EXE_shifu")).args(args)
            .env("HOME", &user).env("SHIFU_HOME", user.join(".shifu")).env("CODEX_HOME", user.join("codex"))
            // The person's computer-use folder is never read (`computer::record::fixed_dir`).
            .env("SHIFU_COMPUTER_TEST_FIXED_HOME", user.join("computer-fixed")).envs(env)
            .stdin(std::process::Stdio::inherit()).output().unwrap();
        publish(&user.join(format!("{label}-result{step}")), &format!("{} {}", out.status.success(), child::report(&out)));
    }
}

/// A desktop home with its own tmux server, and a second server that stands for a terminal outside Shifu.
struct Desk {
    bin: PathBuf,
    // Dropped in this order: the servers, with every process in their panes, then the folders.
    server: TmuxServer,
    outside: TmuxServer,
    user: TestDir,
    _outside_home: TestDir,
    steps: std::cell::RefCell<std::collections::HashMap<String, u32>>,
}

impl Desk {
    /// Tasks: `lead` with every name in `helpers`; `other` with `stranger`.
    fn new(test: &str, helpers: &[&str]) -> Desk {
        let bin = shifu::tmux::find_tmux_bin();
        let bin = bin.canonicalize().ok().or_else(|| shifu::clis::find_program(&std::env::var("PATH").unwrap(), &["tmux"])).unwrap();
        let (user, server) = child::issue(SOCKET, test, bin.clone());
        let (outside_home, outside) = child::issue(SOCKET, &format!("{test}-outside"), bin.clone());
        let desk = Desk { bin, server, outside, user, _outside_home: outside_home, steps: Default::default() };
        fs::create_dir_all(desk.home().join("agents")).unwrap();
        fs::write(desk.home().join("settings.json"), r#"{"language":"en"}"#).unwrap();
        fs::write(desk.home().join("tmux-origin.json"), json!([desk.bin, desk.server.socket_path()]).to_string()).unwrap();
        let task = |id: &str, agents: Vec<&str>| json!({"id":id,"project":"/w","name":"Same name","created_at":1,"agents":agents});
        fs::write(desk.home().join("tasks.json"), json!({
            "desktop_shares_lock": true,
            "agent_order": {"t-lead": ([&["lead"], helpers].concat())},
            "tasks": [task("t-lead", [&["lead"], helpers].concat()), task("t-other", vec!["stranger"])],
        }).to_string()).unwrap();
        desk
    }

    fn home(&self) -> PathBuf {
        self.user.join(".shifu")
    }

    /// Starts a pane on `server` with the pane test in it, in the session the app would give conversation `label`.
    /// Returns its pane and window.
    fn start(&self, server: &TmuxServer, label: &str, id: Option<&str>, env: &[&str]) -> (String, String) {
        let mut command = server.tmux();
        let width = if env.iter().any(|e| e.starts_with("SHIFU_TEST_END_CODEX=")) { "42" } else { "100" };
        command.args(["-f", "/dev/null", "new-session", "-d", "-x", width, "-y", "20", "-P", "-F", "#{pane_id} #{window_id}", "-s", &shifu::app_session::session_name(label)]);
        // Always the home's server: a person's terminal names it too, or the default, which is the same one.
        for (key, value) in [("SHIFU_HOME", self.user.path().as_os_str()), ("SHIFU_SOCKET", OsStr::new(self.server.name())),
            ("TMUX_TMPDIR", self.server.tmpdir().as_os_str()), ("SHIFU_TMUX", self.bin.as_os_str())] {
            command.args(["-e", &format!("{key}={}", value.to_string_lossy())]);
        }
        command.args(["-e", &format!("SHIFU_TEST_END_PANE={label}")]);
        if let Some(id) = id { command.args(["-e", &format!("SHIFU_ID={id}")]); }
        for e in env { command.args(["-e", e]); }
        let run = format!("exec '{}' --exact pane --nocapture", std::env::current_exe().unwrap().display());
        let out = command.arg(run).env_remove("SHIFU_ID").output().unwrap();
        assert!(out.status.success(), "{}", child::report(&out));
        wait_for(&self.user.join(format!("{label}-ready"))).unwrap_or_else(|| panic!("{label} did not start"));
        let ids = String::from_utf8(out.stdout).unwrap();
        let (pane, window) = ids.trim().split_once(' ').unwrap();
        (pane.into(), window.into())
    }

    /// A Claude conversation at rest: its turn is over and its input box is empty.
    fn conversation(&self, name: &str) -> Value {
        self.conversation_env(name, &[])
    }

    fn conversation_env(&self, name: &str, env: &[&str]) -> Value {
        let (pane, window) = self.start(&self.server, name, Some(name), env);
        let record = json!({
            "name":name,"kind":"claude","command":"claude","cwd":self.user.path(),"created_at":1,"status":"needs_reply",
            "status_since":1,"pane_id":pane,"window_id":window,"session_id":format!("s-{name}"),"turn_done":true,
        });
        self.save(&record);
        record
    }

    fn record(&self, name: &str) -> PathBuf {
        self.home().join("agents").join(format!("{name}.json"))
    }

    fn save(&self, record: &Value) {
        publish(&self.record(record["name"].as_str().unwrap()), &record.to_string());
    }

    /// Tells the pane `label` to run `shifu <args>`, without waiting.
    fn tell(&self, label: &str, args: &[&str], env: &[(&str, &str)]) -> PathBuf {
        let mut steps = self.steps.borrow_mut();
        let step = steps.entry(label.into()).or_insert(0);
        *step += 1;
        publish(&self.user.join(format!("{label}-go{step}")), &json!([args, env]).to_string());
        self.user.join(format!("{label}-result{step}"))
    }

    fn end(&self, label: &str, target: &str) -> String {
        wait_for(&self.tell(label, &["end", target], &[])).expect("the command did not return")
    }

    fn pane_lives(&self, record: &Value) -> bool {
        let out = self.server.tmux().args(["list-panes", "-a", "-F", "#{pane_id}"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).lines().any(|p| p == record["pane_id"].as_str().unwrap())
    }

    fn tasks(&self) -> String {
        fs::read_to_string(self.home().join("tasks.json")).unwrap()
    }

    /// Runs `end`, which must refuse for a reason that holds `why`, and checks that nothing changed.
    fn refused(&self, record: &Value, why: &str, end: impl FnOnce() -> String) {
        let file = self.record(record["name"].as_str().unwrap());
        let before = (fs::read(&file).unwrap(), self.tasks());
        let said = end();
        assert!(said.starts_with("false ") && said.contains(why), "wanted {why:?}: {said}");
        assert!(before == (fs::read(&file).unwrap(), self.tasks()), "something was rewritten: {said}");
        assert!(self.pane_lives(record), "its pane ended: {said}");
        assert!(!self.home().join("sleep.log").exists(), "a refusal was logged as an end");
    }
}

#[test]
fn a_lead_ends_a_helper_of_its_task_and_keeps_its_files() {
    let desk = Desk::new("lead-ends", &["helper", "gone", "failed"]);
    desk.conversation("lead");
    let helper = desk.conversation("helper");
    // Left by a launch that failed before it had a pane.
    desk.save(&json!({"name":"failed","kind":"claude","command":"claude","cwd":"/w","created_at":1,"status":"starting","status_since":1}));
    // One whose process has already ended has only its record and its place in the task left.
    desk.save(&json!({"name":"gone","kind":"claude","command":"claude","cwd":"/w","created_at":1,"status":"exited","status_since":1}));
    let transcript = desk.user.join(".claude/projects/w/s-helper.jsonl");
    fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    fs::write(&transcript, "{}\n").unwrap();

    let said = desk.end("lead", "helper");
    assert!(said.starts_with("true "), "{said}");
    assert!(said.contains("claude --resume s-helper") && said.contains("kept"), "{said}");
    assert!(!desk.record("helper").exists() && !desk.pane_lives(&helper));
    let tasks: Value = serde_json::from_str(&desk.tasks()).unwrap();
    assert_eq!(tasks["tasks"][0]["agents"], json!(["lead", "gone", "failed"]));
    assert_eq!(tasks["tasks"][1]["agents"], json!(["stranger"]));
    assert_eq!(tasks["agent_order"]["t-lead"], json!(["lead", "gone", "failed"]), "a new one of its name must not take its place");
    assert_eq!(tasks["desktop_shares_lock"], true);
    assert!(transcript.exists() && desk.user.path().is_dir());
    let log = fs::read_to_string(desk.home().join("sleep.log")).unwrap();
    assert!(log.contains("ended") && log.contains("helper") && log.contains("by lead"), "{log}");

    let said = desk.end("lead", "gone");
    assert!(said.starts_with("true ") && !said.contains("To resume"), "{said}");
    assert!(!desk.record("gone").exists());
    let said = desk.end("lead", "failed");
    assert!(said.starts_with("true "), "{said}");
    let said = desk.end("lead", "helper");
    assert!(said.starts_with("false "), "ended twice: {said}");
}

/// Whatever still goes by the name of an ended conversation must not reach a new one: the next launch takes another
/// name, until a day later.
#[test]
fn its_name_is_not_given_to_a_new_one_for_a_day() {
    let desk = Desk::new("name", &["sh-w"]);
    desk.conversation("lead");
    desk.conversation("sh-w");
    // As the app's launches leave its server: a conversation started here is the app's.
    let out = desk.server.tmux().args(["set-option", "-g", "@shifu_app", "1"]).output().unwrap();
    assert!(out.status.success(), "{}", child::report(&out));
    let folder = desk.user.join("w");
    fs::create_dir_all(&folder).unwrap();
    let started = |name: &str| {
        let said = wait_for(&desk.tell("lead", &["new", "sh", folder.to_str().unwrap()], &[])).expect("the command did not return");
        assert!(said.starts_with("true ") && said.contains(&format!("Started {name};")), "wanted {name}: {said}");
    };
    // As if it had ended then. The file has been there since its launch.
    let ended = |at: std::time::SystemTime| {
        let lock = desk.home().join("agents/.launch-sh-w.lock");
        fs::File::options().create(true).append(true).open(lock).unwrap().set_modified(at).unwrap();
    };
    let (now, hour) = (std::time::SystemTime::now(), Duration::from_secs(3600));
    ended(now - 72 * hour);
    let said = desk.end("lead", "sh-w");
    assert!(said.starts_with("true "), "{said}");
    started("sh-w-2");
    ended(now - 23 * hour);
    started("sh-w-3");
    // The clock was set back since.
    ended(now + hour);
    started("sh-w-4");
    ended(now - 25 * hour);
    started("sh-w");
}

#[test]
fn only_a_conversation_of_the_same_task_or_a_person_ends_one() {
    let desk = Desk::new("who", &["helper"]);
    let (lead, helper) = (desk.conversation("lead"), desk.conversation("helper"));
    desk.conversation("stranger");
    desk.refused(&lead, "cannot end itself", || desk.end("lead", "lead"));
    desk.refused(&helper, "not in stranger's task", || desk.end("stranger", "helper"));
    // Its pane says who it is, whatever its SHIFU_ID claims.
    desk.refused(&helper, "not in stranger's task", || {
        wait_for(&desk.tell("stranger", &["end", "helper"], &[("SHIFU_ID", "lead")])).unwrap()
    });
    // A pane of the server that no record names, claiming to be the lead.
    desk.start(&desk.server, "impostor", Some("lead"), &[]);
    desk.refused(&helper, "could not be verified", || desk.end("impostor", "helper"));
    // An agent outside Shifu runs commands without a terminal; claiming to be the lead makes it no better.
    let outside = |id: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_shifu"));
        common::clean_env(&mut command, desk.user.path()).args(["end", "helper"]).env("SHIFU_HOME", desk.home())
            .env("SHIFU_COMPUTER_TEST_FIXED_HOME", desk.user.join("computer-fixed")).env("SHIFU_SOCKET", desk.server.name()).env("TMUX_TMPDIR", desk.server.tmpdir()).stdin(std::process::Stdio::null());
        if let Some(id) = id { command.env("SHIFU_ID", id); }
        let out = command.output().unwrap();
        format!("{} {}", out.status.success(), child::report(&out))
    };
    desk.refused(&helper, "nothing was ended", || outside(None));
    desk.refused(&helper, "nothing was ended", || outside(Some("lead")));
    // Another server than the one the conversations are on would show the helper as ended.
    desk.refused(&helper, "is not the one", || {
        wait_for(&desk.tell("lead", &["end", "helper"], &[("SHIFU_SOCKET", "unrelated")])).unwrap()
    });
    // A home that does not say which server is its own proves nothing.
    let origin = desk.home().join("tmux-origin.json");
    let kept = fs::read(&origin).unwrap();
    fs::remove_file(&origin).unwrap();
    desk.refused(&helper, "nothing was ended", || desk.end("lead", "helper"));
    fs::write(&origin, kept).unwrap();
    // A name in another case is another name, also where the file system ignores case.
    desk.refused(&helper, "Helper", || desk.end("lead", "Helper"));
    // No force, and no other words.
    desk.refused(&helper, "usage", || wait_for(&desk.tell("lead", &["end", "helper", "--force"], &[])).unwrap());

    // A person at a terminal of their own: a pane of a server that is not Shifu's.
    desk.start(&desk.outside, "person", None, &[]);
    let said = desk.end("person", "helper");
    assert!(said.starts_with("true "), "{said}");
    assert!(!desk.pane_lives(&helper));
    let log = fs::read_to_string(desk.home().join("sleep.log")).unwrap();
    assert!(log.contains("by the person"), "{log}");
}

#[test]
fn one_that_works_waits_or_holds_something_is_left_open() {
    let desk = Desk::new("refusals", &["helper", "drafting"]);
    desk.conversation("lead");
    let helper = desk.conversation("helper");
    let with = |changes: Value| {
        let mut record = helper.clone();
        for (key, value) in changes.as_object().unwrap() { record[key] = value.clone(); }
        desk.save(&record);
        record
    };
    let wait = |kind: &str| json!({"wait":{"current":{"id":"w-1","kind":kind,"event":"Stop","key":"k"}}});
    for (changes, why) in [
        (json!({"status":"running","turn_done":false}), "still working"),
        (json!({"status":"starting","turn_done":false}), "still starting"),
        (json!({"status":"needs_approval","turn_done":false}), "waiting on an approval"),
        (json!({"turn_done":false}), "no finished turn"),
        (wait("turn_question"), "ended its last turn on a question"),
        (json!({"waiting_for":"Shall I go on?"}), "ended its last turn on a question"),
        (json!({"pending_work":true}), "background tasks"),
    ] {
        desk.refused(&with(changes), why, || desk.end("lead", "helper"));
    }
    let helper = with(json!({}));

    // `shifu ask --you`, asked in its last turn.
    let asks = desk.home().join("asks");
    fs::create_dir_all(&asks).unwrap();
    let ask = asks.join("ask-you-1.json");
    fs::write(&ask, json!({"id":"ask-you-1","asker":"helper","asker_title":"helper","target_title":"","question":"Which one?","pid":1,"at":1,"you":true,"session":"s-helper"}).to_string()).unwrap();
    desk.refused(&helper, "ask-you-1", || desk.end("lead", "helper"));
    // Asked in the turn whose end is on the record and not counted yet.
    let mut asked: Value = serde_json::from_str(&fs::read_to_string(&ask).unwrap()).unwrap();
    asked["turns"] = json!(0);
    fs::write(&ask, asked.to_string()).unwrap();
    desk.refused(&helper, "ask-you-1", || desk.end("lead", "helper"));
    fs::remove_file(&ask).unwrap();

    // A message on its way to it, and one that cannot be read.
    let inbox = desk.home().join("inbox/helper");
    fs::create_dir_all(&inbox).unwrap();
    let message = |phase: &str| json!({"id":"m-1","agent":"helper","session_id":"s-helper","pane":helper["pane_id"],"cwd":helper["cwd"],
        "agent_created_at":1,"created_at":1,"text":"Next step","phase":phase,"reason":null}).to_string();
    for phase in ["queued", "delivering", "written"] {
        fs::write(inbox.join("m-1.json"), message(phase)).unwrap();
        desk.refused(&helper, "have not reached it", || desk.end("lead", "helper"));
        // Written with no turn ended since. Without a count, above, that is not known either.
        if phase == "written" {
            let mut row: Value = serde_json::from_str(&message(phase)).unwrap();
            row["turns_ended"] = json!(0);
            fs::write(inbox.join("m-1.json"), row.to_string()).unwrap();
            desk.refused(&helper, "have not reached it", || desk.end("lead", "helper"));
        }
    }
    fs::write(inbox.join("m-1.json"), "{").unwrap();
    desk.refused(&helper, "could not be read", || desk.end("lead", "helper"));
    fs::remove_file(inbox.join("m-1.json")).unwrap();

    let drafting = desk.conversation_env("drafting", &["SHIFU_TEST_END_DRAFT=half a reply"]);
    desk.refused(&drafting, "unsent text", || desk.end("lead", "drafting"));

    // A Codex whose transcript holds a question nobody answered, or cannot be found.
    let codex = with(json!({"kind":"codex","command":"codex"}));
    desk.refused(&codex, "could not be confirmed", || desk.end("lead", "helper"));
    let sessions = desk.user.join("codex/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(sessions.join("rollout-1-s-helper.jsonl"), format!("{}\n", json!({"type":"response_item","payload":{"type":"function_call",
        "name":"request_user_input","call_id":"c-1","arguments":json!({"questions":[{"id":"q","question":"Which one?"}]}).to_string()}}))).unwrap();
    desk.refused(&codex, "an answer to its question", || desk.end("lead", "helper"));

    // Kinds whose input box Shifu cannot read, one it does not know included.
    for kind in ["kimi", "codebuddy", "antigravity", "stepfun", "qwen", "opencode", "pi"] {
        desk.refused(&with(json!({"kind":kind,"command":kind})), "use End in the app", || desk.end("lead", "helper"));
    }
    desk.refused(&with(json!({"kind":"other","command":"something"})), "use End in the app", || desk.end("lead", "helper"));

    // With all of it out of the way, the same conversation ends.
    let helper = with(json!({}));
    let said = desk.end("lead", "helper");
    assert!(said.starts_with("true "), "{said}");
    assert!(!desk.pane_lives(&helper));
}

#[test]
fn codex_end_distinguishes_a_draft_from_an_unrecognized_box() {
    let desk = Desk::new("codex-end", &["draft", "typed", "unknown", "empty"]);
    desk.conversation("lead");
    let sessions = desk.user.join("codex/sessions");
    fs::create_dir_all(&sessions).unwrap();
    let codex = |name: &str, text: &str| {
        let mut record = desk.conversation_env(name, &[&format!("SHIFU_TEST_END_CODEX={text}")]);
        record["kind"] = json!("codex");
        record["command"] = json!("codex");
        desk.save(&record);
        fs::write(sessions.join(format!("rollout-1-s-{name}.jsonl")), "{}\n").unwrap();
        record
    };
    for (name, text, reason) in [
        ("draft", "private draft", "unsent text"),
        ("typed", "Ask Codex to do anything", "unsent text"),
        ("unknown", "\x1b[2mAsk Codex to do\x1b[0m", "could not confirm that the input box was empty"),
    ] {
        let record = codex(name, text);
        desk.refused(&record, reason, || {
            let said = desk.end("lead", name);
            assert!(!said.contains("private draft") && !said.contains("Ask Codex"), "{said}");
            assert_eq!(said.contains("unsent text"), name != "unknown", "{said}");
            said
        });
    }

    // Same words as the typed draft, now the real dim placeholder between matching rules (#607).
    let empty = codex("empty", "\x1b[2mAsk Codex to do anything\x1b[0m");
    // Keep the real server and its ownership checks. Fail only the read, without exposing tmux's error.
    use std::os::unix::fs::PermissionsExt;
    let wrapper = desk.user.join("no-capture");
    fs::write(&wrapper, r#"#!/bin/sh
for arg do
    if [ "$arg" = capture-pane ]; then echo "private error" >&2; exit 1; fi
done
exec "$REAL_TMUX" "$@"
"#).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    desk.refused(&empty, "could not read the terminal pane", || {
        let env = [("SHIFU_TMUX", wrapper.to_str().unwrap()), ("REAL_TMUX", desk.bin.to_str().unwrap())];
        let said = wait_for(&desk.tell("lead", &["end", "empty"], &env)).unwrap();
        assert!(!said.contains("private error") && !said.contains("unsent text"), "{said}");
        said
    });

    let said = desk.end("lead", "empty");
    assert!(said.starts_with("true ") && said.contains("codex resume s-empty"), "{said}");
    assert!(!desk.record("empty").exists() && !desk.pane_lives(&empty));
    assert_eq!(serde_json::from_str::<Value>(&desk.tasks()).unwrap()["tasks"][0]["agents"], json!(["lead", "draft", "typed", "unknown"]));
    assert!(sessions.join("rollout-1-s-empty.jsonl").is_file());
}

/// Ending a conversation ends its whole tmux session: nothing else may be in it.
#[test]
fn one_whose_session_holds_another_pane_or_window_is_left_open() {
    let desk = Desk::new("shared-session", &["helper", "moved"]);
    desk.conversation("lead");
    let (helper, moved) = (desk.conversation("helper"), desk.conversation("moved"));
    let session = shifu::app_session::session_name("helper");
    let tmux = |args: &[&str]| {
        let out = desk.server.tmux().args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", child::report(&out));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    for (add, target) in [("split-window", helper["pane_id"].as_str().unwrap().to_string()), ("new-window", format!("={session}:"))] {
        let other = tmux(&[add, "-d", "-P", "-F", "#{pane_id}", "-t", &target, "sleep 600"]);
        // Said plainly, as End in the app does not refuse.
        desk.refused(&helper, "other panes or windows, which would close with it, so it was left open. End in the app closes those as well", || desk.end("lead", "helper"));
        assert!(tmux(&["list-panes", "-a", "-F", "#{pane_id}"]).lines().any(|p| p == other), "the other pane ended");
        tmux(&["kill-pane", "-t", &other]);
    }
    // One whose pane is in another session: End in the app refuses that as well, so it is another reason.
    tmux(&["new-session", "-d", "-s", "elsewhere", "sleep 600"]);
    tmux(&["join-pane", "-d", "-s", moved["pane_id"].as_str().unwrap(), "-t", "=elsewhere:"]);
    desk.refused(&moved, "not in its own session; nothing was closed", || desk.end("lead", "moved"));
    let said = desk.end("lead", "helper");
    assert!(said.starts_with("true "), "{said}");
}

/// A computer-use approval, live or asked for.
// Debug builds only: a release build does not read the test's own folder.
#[cfg(all(target_os = "macos", debug_assertions))]
#[test]
fn one_with_a_computer_use_approval_is_left_open() {
    use shifu::computer::grants;
    let desk = Desk::new("grants", &["helper"]);
    desk.conversation("lead");
    let helper = desk.conversation("helper");
    let fixed = desk.user.join("computer-fixed");
    let now = std::time::SystemTime::now();
    let token = grants::new_token().unwrap();
    grants::register_launch(&fixed, &token, &std::path::absolute(desk.home()).unwrap(), "helper", None, now).unwrap();
    let held = grants::launch_of(&fixed, &grants::sha256_hex(&token), now).unwrap();
    let ask = grants::Ask { apps: vec!["com.apple.TextEdit".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "fill in the form".into() };
    let card = grants::Card { launch: Some(&held), standalone: false };
    let asked = grants::request_with(&fixed, &held.caller(), &card, &token, None, &ask, now).unwrap();
    desk.refused(&helper, "waits on the person's approval for computer use", || desk.end("lead", "helper"));
    grants::approve(&fixed, asked["result"]["requestId"].as_str().unwrap(), now).unwrap();
    desk.refused(&helper, "still live", || desk.end("lead", "helper"));
    grants::revoke(&fixed, grants::Which::Token(&grants::sha256_hex(&token)), now).unwrap();
    let said = desk.end("lead", "helper");
    assert!(said.starts_with("true "), "{said}");
}

/// The check and the ending are one step to a hook: a turn that starts after the command did, and before it holds the
/// record lock, is seen.
#[test]
fn one_that_starts_working_while_the_command_runs_is_left_open() {
    let desk = Desk::new("race", &["helper"]);
    desk.conversation("lead");
    let helper = desk.conversation("helper");
    let lock = |path: PathBuf| fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    // Held as a hook holds it while it writes the record.
    let hook = lock(desk.home().join("agents/.lock"));
    hook.lock().unwrap();
    let result = desk.tell("lead", &["end", "helper"], &[]);
    // It has got as far as it can without the record lock: it holds the task list's.
    let list = lock(desk.home().join(".tasks.lock"));
    let end = Instant::now() + Duration::from_secs(20);
    while list.try_lock().is_ok() {
        list.unlock().unwrap();
        assert!(Instant::now() < end, "the command did not take the task list lock");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(500));
    assert!(!result.exists(), "it did not wait for the hook");
    let mut running = helper.clone();
    running["status"] = json!("running");
    running["turn_done"] = json!(false);
    desk.save(&running);
    hook.unlock().unwrap();
    desk.refused(&running, "still working", || wait_for(&result).unwrap());
}
