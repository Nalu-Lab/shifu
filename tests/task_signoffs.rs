//! Sign from a process launched inside a real isolated tmux pane. Its child's environment is not proof of authorship.
mod common;
use common::child;
use common::test_dir::{TestDir, TmuxServer};
use shifu::agent::Agent;
use shifu::ask_you::{OpenAsks, ShownWait, answer_shown};
use std::{
    ffi::OsStr,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// The names of the tmux servers these tests start begin with this, then the test's process id (`common::child`), by
/// which the tests in their panes find the test that issued them their home.
const SOCKET: &str = "shifu-sign";

/// The tmux that runs these tests' servers, by its absolute path, as a home's `tmux-origin.json` records it.
fn tmux_bin() -> PathBuf {
    shifu::tmux::find_tmux_bin()
        .canonicalize()
        .or_else(|_| {
            let path = std::env::var("PATH").unwrap();
            shifu::clis::find_program(&path, &["tmux"])
                .ok_or(std::io::Error::from(std::io::ErrorKind::NotFound))
        })
        .unwrap()
}

/// `-e` settings for a pane that runs one of this file's pane tests: the home its test issued it (`SHIFU_HOME`), the
/// server's name (`SHIFU_SOCKET`) and folder (`TMUX_TMPDIR`), which the pane test checks before anything else.
fn issued_env(home: &Path, server: &TmuxServer) -> Vec<String> {
    let settings = [("SHIFU_HOME", home.as_os_str()), ("SHIFU_SOCKET", OsStr::new(server.name())), ("TMUX_TMPDIR", server.tmpdir().as_os_str())];
    settings.iter().flat_map(|(key, value)| ["-e".to_owned(), format!("{key}={}", value.to_string_lossy())]).collect()
}

/// Runs in a pane of `only_the_verified_pane_can_sign_its_task_and_display_the_result` only. Its home there is the
/// fake user's folder, with the Shifu home `.shifu` in it.
#[test]
fn sign_from_pane() {
    if std::env::var_os("SHIFU_TEST_SIGN_WORKER").is_none() {
        return;
    }
    // Only in a pane of its own test's server, in the home that test issued it: refused, before anything is written,
    // otherwise (a run by hand, say, where `SHIFU_HOME` names the running Shifu's home). Its parent is the tmux
    // server, so the test is found by the server's name.
    let (_, user) = child::issued(SOCKET, None).unwrap_or_else(|why| child::refuse("sign_from_pane", why));
    let dir = user.join(".shifu");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !dir.join("go").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let binary = env!("CARGO_BIN_EXE_shifu");
    let run = |args: &[&str]| {
        Command::new(binary)
            .args(args)
            .env_remove("SHIFU_HOME")
            .env("HOME", &user)
            .env("SHIFU_TMUX", "/does/not/exist")
            .env("SHIFU_SOCKET", "unrelated")
            .env("SHIFU_ID", "wrong")
            .output()
            .unwrap()
    };
    let master = run(&["sign", "--master", "--task", "t-mine", "checked"]);
    assert!(!master.status.success());
    let explicit = Command::new(binary)
        .env("SHIFU_HOME", &dir)
        .args(["sign", "--task", "t-mine", "Private home"])
        .output()
        .unwrap();
    assert!(
        explicit.status.success(),
        "{}",
        String::from_utf8_lossy(&explicit.stderr)
    );
    let invalid = run(&["sign", "--task", "t-other", "checked"]);
    // Asking for usage, in any of these forms, prints it and records nothing, though this pane may sign (#442).
    let usage: Vec<String> = [
        &["sign", "help"][..],
        &["sign", "-h"],
        &["sign", "--help"],
        &["sign", "--task", "t-mine", "Usage"],
    ]
    .iter()
    .map(|args| {
        let out = run(args);
        let printed = String::from_utf8_lossy(&out.stdout);
        format!("{} {}", out.status.success(), printed.contains("shifu sign [--task"))
    })
    .collect();
    fs::write(dir.join("usage"), usage.join("\n")).unwrap();
    let valid = run(&[
        "sign", "--task", "t-mine", "--commit", "12abcde", "Checked", "the", "game",
    ]);
    fs::write(
        dir.join("result"),
        format!(
            "{} {} {}",
            invalid.status.success(),
            valid.status.success(),
            String::from_utf8_lossy(&valid.stderr)
        ),
    )
    .unwrap();
}

#[test]
fn only_the_verified_pane_can_sign_its_task_and_display_the_result() {
    let tmux = tmux_bin();
    // The fake user's folder, issued to the pane's test; the server is ended, then the folder removed, when the test
    // ends, passed or not.
    let (fake_user, server) = child::issue(SOCKET, "verified-pane", tmux.clone());
    let root = fake_user.join(".shifu");
    fs::create_dir_all(root.join("agents")).unwrap();
    let bin = env!("CARGO_BIN_EXE_shifu");
    let socket = server.socket_path();
    let out = server
        .tmux()
        .args([
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-P",
            "-F",
            "#{pane_id} #{window_id}",
            "-e",
            "SHIFU_ID=worker",
            "-e",
            "SHIFU_TEST_SIGN_WORKER=1",
        ])
        .args(issued_env(&fake_user, &server))
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "sign_from_pane", "--nocapture"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ids = String::from_utf8(out.stdout).unwrap();
    let (pane, window) = ids.trim().split_once(' ').unwrap();
    fs::write(
        root.join("tmux-origin.json"),
        serde_json::to_vec(&(&tmux, &socket)).unwrap(),
    )
    .unwrap();
    fs::write(root.join("agents/worker.json"),serde_json::to_vec(&serde_json::json!({
        "name":"worker","kind":"other","command":"worker","cwd":"/tmp","created_at":1,"status":"idle","status_since":1,"pane_id":pane,"window_id":window
    })).unwrap()).unwrap();
    fs::write(root.join("tasks.json"),r#"{"tasks":[{"id":"t-mine","name":"Game","auto_name":false,"agents":["worker"]},{"id":"t-other","name":"Other","auto_name":false,"agents":["wrong"]}]}"#).unwrap();
    let external = Command::new(bin)
        .env("SHIFU_HOME", &root)
        .env("SHIFU_ID", "worker")
        .args(["sign", "--task", "t-mine", "checked"])
        .output()
        .unwrap();
    assert!(!external.status.success());
    fs::write(root.join("go"), "").unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while !root.join("result").exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    let result = fs::read_to_string(root.join("result")).unwrap();
    assert!(result.starts_with("false true "), "{result}");
    let report = Command::new(bin)
        .env("SHIFU_HOME", &root)
        .args(["signs", "Game"])
        .output()
        .unwrap();
    assert!(report.status.success());
    let text = String::from_utf8(report.stdout).unwrap();
    assert!(
        text.contains("worker") && text.contains("Checked the game") && text.contains("@12abcde")
    );
    let usage = fs::read_to_string(root.join("usage")).unwrap();
    assert_eq!(usage, ["true true"; 4].join("\n"), "help printed usage and succeeded");
    // Only "Private home" and "Checked the game": nothing from asking for help.
    assert_eq!(text.matches("worker").count(), 2, "{text}");
    assert!(!text.contains("help") && !text.contains("Usage"), "{text}");
    let extra = Command::new(bin)
        .env("SHIFU_HOME", &root)
        .args(["signs", "Game", "extra"])
        .output()
        .unwrap();
    assert!(!extra.status.success());
}

/// A private tmux server of the test's own (`common::child::issue`), and the fake user's folder issued to the tests in
/// its panes: the server is ended, with every process in its panes, then the folder removed, when the test ends.
struct PrivateTmux {
    bin: PathBuf,
    socket: PathBuf,
    // Dropped in this order.
    server: TmuxServer,
    user: TestDir,
}
impl PrivateTmux {
    fn new(test: &str) -> Self {
        let bin = tmux_bin();
        let (user, server) = child::issue(SOCKET, test, bin.clone());
        Self { bin, socket: server.socket_path(), server, user }
    }
    fn run(&self, args: &[&str]) -> String {
        let out = self
            .server
            .tmux()
            .args(["-f", "/dev/null"])
            .args(args)
            // The server, and so every pane, starts from this environment: it must not look like a conversation.
            .env_remove("SHIFU_ID")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "tmux {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
    /// The arguments that start this test binary's `worker` test as a pane's process, in the fake user's folder,
    /// taking its orders from the folder `steps-<steps>` there.
    fn worker(&self, worker: &str, steps: &str, id: Option<&str>) -> Vec<String> {
        let mut args = vec!["-P".to_owned(), "-F".into(), "#{pane_id} #{window_id}".into()];
        args.extend(["-e".into(), format!("SHIFU_TEST_SIGN_STEPS={steps}")]);
        args.extend(issued_env(&self.user, &self.server));
        if let Some(id) = id {
            args.extend(["-e".into(), format!("SHIFU_ID={id}")]);
        }
        args.push(format!(
            "exec '{}' --exact {worker} --nocapture",
            std::env::current_exe().unwrap().display()
        ));
        args
    }
    /// `worker`, run by a shell that stays the pane's root, as a Shifu terminal conversation's `'/bin/zsh' -l` does:
    /// `/bin/sh`, whose environment macOS does not show (#537). `; true` keeps it from replacing itself with the test.
    fn shell_worker(&self, worker: &str, steps: &str, id: Option<&str>) -> Vec<String> {
        let mut args = self.worker(worker, steps, id);
        let test = args.pop().unwrap();
        args.push(format!("exec /bin/sh -c \"{}; true\"", test.strip_prefix("exec ").unwrap()));
        args
    }
}

fn wait_for(path: &Path) -> Option<String> {
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end {
        if let Ok(text) = fs::read_to_string(path) {
            return Some(text);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    None
}

/// Tells the worker whose orders are in `steps` to run step `n` (`order`: what to run, then the `SHIFU_HOME` to
/// name), and returns what it reported: whether the command succeeded, a space, and what it printed as its error.
fn ask(steps: &Path, n: u32, order: &str) -> String {
    publish(&steps.join(format!("go{n}")), order);
    wait_for(&steps.join(format!("result{n}"))).unwrap_or_else(|| panic!("no result for step {n}"))
}

/// Writes a file so that whoever waits for it never reads half of it.
fn publish(path: &Path, text: &str) {
    let part = path.with_extension("part");
    fs::write(&part, text).unwrap();
    fs::rename(part, path).unwrap();
}

/// Runs inside a pane, once each time the test asks:
/// - `sign`: a conversation's sign-off, with an environment that proves nothing;
/// - `master <home>`: a master sign-off typed at the pane's terminal, naming `home` and hiding `SHIFU_ID`;
/// - `orphan <home>`: the same from a child left in the background, which pid 1 adopts;
/// - `withdraw <id>`: `shifu ask --you --withdraw <id>` as `claude-same`, with no `SHIFU_HOME` (#518);
/// - `question <text>`: `shifu ask --you <text>`, the same way (#563).
///
/// Its home is the fake user's folder, and its orders are in the folder `steps-<label>` there, `<label>` being
/// `SHIFU_TEST_SIGN_STEPS`. No master sign-off here can put a dialog on screen: `SHIFU_SIGN_NO_PROMPT` fails it where
/// the dialog would be.
#[test]
fn sign_when_asked() {
    let Some(label) = std::env::var_os("SHIFU_TEST_SIGN_STEPS") else {
        return;
    };
    // Only in a pane of its own test's server, in the home that test issued it, with a plain label: refused, before
    // anything is written, otherwise (a run by hand, say). No variable names a path.
    let (user, label) = child::fake_agent_home(SOCKET, "sign_when_asked", &label);
    let steps = user.join(format!("steps-{label}"));
    let binary = env!("CARGO_BIN_EXE_shifu");
    for step in 1.. {
        let Some(order) = wait_for(&steps.join(format!("go{step}"))) else {
            return;
        };
        let (kind, home) = order.split_once(' ').unwrap_or((&order, ""));
        let mut master = Command::new(if kind == "orphan" { "/bin/sh" } else { binary });
        master
            .env("SHIFU_HOME", home)
            .env("HOME", &user)
            .env("SHIFU_SIGN_NO_PROMPT", "1")
            .env_remove("SHIFU_ID")
            .stdin(Stdio::inherit());
        let report = match kind {
            "sign" => {
                let out = Command::new(binary)
                    .args(["sign", "--task", "t-mine", &format!("Step {step}")])
                    .env_remove("SHIFU_HOME")
                    .env("HOME", &user)
                    .env("SHIFU_TMUX", "/does/not/exist")
                    .env("SHIFU_SOCKET", "unrelated")
                    .env("SHIFU_ID", "worker")
                    .output()
                    .unwrap();
                format!("{} {}", out.status.success(), String::from_utf8_lossy(&out.stderr))
            }
            "master" => {
                let out = master.args(["sign", "--master", "--task", "t-mine", "Typed in a pane"]).output().unwrap();
                format!("{} {}", out.status.success(), String::from_utf8_lossy(&out.stderr))
            }
            "orphan" => {
                // The subshell leaves at once, so what it started is adopted by pid 1. Input comes from the
                // terminal the orphan still has: the pane's.
                let script = r#"( { "$0" sign --master --task t-mine Left behind </dev/tty >"$1.part" 2>&1; echo "status=$?" >>"$1.part"; mv "$1.part" "$1"; } & )"#;
                let said = steps.join(format!("orphan{step}"));
                assert!(master.args(["-c", script, binary]).arg(&said).status().unwrap().success());
                let said = wait_for(&said).unwrap_or_default();
                format!("{} {said}", said.contains("status=0"))
            }
            "withdraw" | "question" => {
                // The rest of the order is the question's id, or its text. No SHIFU_HOME: the CLI picks the app's home.
                let args: &[&str] = if kind == "question" { &[home] } else { &["--withdraw", home, "Settled", "in", "#510"] };
                let out = Command::new(binary)
                    .args(["ask", "--you"])
                    .args(args)
                    .env_remove("SHIFU_HOME")
                    .env("HOME", &user)
                    .env("SHIFU_TMUX", "/does/not/exist")
                    .env("SHIFU_SOCKET", "unrelated")
                    .env("SHIFU_ID", "claude-same")
                    .output()
                    .unwrap();
                format!("{} {}", out.status.success(), child::report(&out))
            }
            other => panic!("unknown order {other}"),
        };
        publish(&steps.join(format!("result{step}")), &report);
    }
}

#[test]
fn a_conversation_still_signs_after_its_pane_moves_to_another_page_and_nobody_else_can() {
    let tmux = PrivateTmux::new("pane-moves");
    let user = tmux.user.path();
    let root = user.join(".shifu");
    let (mine, theirs) = (user.join("steps-mine"), user.join("steps-theirs"));
    for dir in [&root.join("agents"), &mine, &theirs] {
        fs::create_dir_all(dir).unwrap();
    }
    let text = |args: Vec<String>| tmux.run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let mut start = vec!["new-session".to_owned(), "-d".into()];
    start.extend(tmux.worker("sign_when_asked", "mine", Some("worker")));
    let ids = text(start);
    let (pane, first_page) = ids.split_once(' ').unwrap();
    // Another page, whose pane also claims to be `worker` but is not the pane in the conversation's record.
    let mut other = vec!["new-window".to_owned(), "-d".into()];
    other.extend(tmux.worker("sign_when_asked", "theirs", Some("worker")));
    let ids = text(other);
    let (impostor, second_page) = ids.split_once(' ').unwrap();
    fs::write(
        root.join("tmux-origin.json"),
        serde_json::to_vec(&(&tmux.bin, &tmux.socket)).unwrap(),
    )
    .unwrap();
    // The record keeps the page the conversation was created on, as `shifu act` leaves it.
    fs::write(root.join("agents/worker.json"), serde_json::json!({
        "name":"worker","kind":"other","command":"worker","cwd":"/tmp","created_at":1,"status":"idle","status_since":1,"pane_id":pane,"window_id":first_page
    }).to_string()).unwrap();
    fs::write(root.join("tasks.json"), r#"{"tasks":[{"id":"t-mine","name":"Game","auto_name":false,"agents":["worker"]}]}"#).unwrap();
    let page = || tmux.run(&["display-message", "-p", "-t", pane, "#{window_id}"]);

    assert!(ask(&mine, 1, "sign").starts_with("true "), "where it was created");

    // `shifu act right`: the pane joins another page (src/actions.rs `join`).
    tmux.run(&["join-pane", "-h", "-d", "-s", pane, "-t", impostor]);
    assert_eq!(page(), second_page);
    assert_ne!(first_page, second_page);
    let joined = ask(&mine, 2, "sign");
    assert!(joined.starts_with("true "), "after joining another page: {joined}");

    // Sharing a page with the conversation is not being it: the neighbour's pane root names `worker` too.
    let neighbour = ask(&theirs, 1, "sign");
    assert!(neighbour.starts_with("false "), "a neighbouring pane signed: {neighbour}");
    let outside = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .env("SHIFU_HOME", &root)
        .env("SHIFU_ID", "worker")
        .args(["sign", "--task", "t-mine", "From outside"])
        .output()
        .unwrap();
    assert!(!outside.status.success(), "a process outside every pane signed");

    // `shifu act own`: the pane breaks out to a page of its own (src/actions.rs `own`).
    let third_page = tmux.run(&["break-pane", "-d", "-P", "-F", "#{window_id}", "-s", pane]);
    assert_eq!(page(), third_page);
    assert!(third_page != first_page && third_page != second_page);
    let broken_out = ask(&mine, 3, "sign");
    assert!(broken_out.starts_with("true "), "on its own page: {broken_out}");

    let report = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .env("SHIFU_HOME", &root)
        .args(["signs", "Game"])
        .output()
        .unwrap();
    let report = String::from_utf8(report.stdout).unwrap();
    assert_eq!(report.matches("worker").count(), 3, "{report}");
    assert!(["Step 1", "Step 2", "Step 3"].iter().all(|step| report.contains(step)), "{report}");
    assert!(!report.contains("From outside"), "{report}");
}

/// `shifu ask --you --withdraw` is told who runs it the way a conversation's sign-off is (#518). Two homes, as Shifu
/// has them once the desktop app is installed: the terminal workbench's `~/.shifu` and the app's `~/.shifu/app`, each
/// with a conversation named `claude-same`, and the app's has asked a question. Neither a process outside every pane
/// that calls itself `claude-same` nor the workbench's `claude-same`, from the pane its own home records for it, can
/// withdraw the question: with no SHIFU_HOME the CLI picks the app's home, where that pane is not the asker's. The
/// asker can, from its own pane.
#[test]
fn only_the_askers_own_pane_withdraws_its_question_not_a_namesake_of_the_other_home() {
    let TwoHomes { tmux, workbench, app, desk, work, .. } = &two_homes("withdraw-homes");
    let user = tmux.user.path();
    let row = |home: &Path| {
        let record: serde_json::Value = serde_json::from_slice(&fs::read(home.join("agents/claude-same.json")).unwrap()).unwrap();
        let wait = &record["wait"]["current"];
        (record["waiting_for"].clone(), wait["id"].as_str().unwrap().to_owned(), wait["kind"].as_str().unwrap().to_owned())
    };
    let shifu = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        cmd.args(args).env("HOME", user).env("SHIFU_ID", "claude-same").env("SHIFU_TMUX", "/does/not/exist")
            .env("SHIFU_SOCKET", "unrelated").stdin(Stdio::null());
        cmd
    };
    // The app's conversation asks.
    let asked = shifu(&["ask", "--you", "Merge PR 12?"]).env("SHIFU_HOME", app).output().unwrap();
    assert!(asked.status.success(), "{}", child::report(&asked));
    let id = fs::read_dir(app.join("asks")).unwrap().flatten()
        .find_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_owned)).unwrap();
    let withdrawn = app.join("asks").join(format!("{id}.withdrawn"));
    let outside = shifu(&["ask", "--you", "--withdraw", &id]).env_remove("SHIFU_HOME").output().unwrap();
    assert!(!outside.status.success(), "a process outside every pane withdrew it: {}", child::report(&outside));
    let namesake = ask(work, 1, &format!("withdraw {id}"));
    assert!(namesake.starts_with("false "), "the other home's namesake withdrew it: {namesake}");
    assert!(!withdrawn.exists());
    let on_question = ("Merge PR 12?".into(), "w-e-1".to_owned(), "turn_question".to_owned());
    assert_eq!(row(app), on_question);
    let own = ask(desk, 1, &format!("withdraw {id}"));
    assert!(own.starts_with("true "), "the asker could not withdraw it from its own pane: {own}");
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&withdrawn).unwrap()).unwrap();
    assert_eq!(saved["reason"], "Settled in #510");
    // Its row no longer waits on the question (#563): a finished turn that asks nothing, the same wait as before.
    assert_eq!(row(app), (serde_json::Value::Null, "w-e-1".to_owned(), "turn_done".to_owned()));
    assert!(!workbench.join("asks").exists() && row(workbench) == on_question, "nothing was written in the workbench's home");
}

/// The same two homes (#563). The workbench's `claude-same` asks, and the CLI takes the question for the app's
/// `claude-same`: only the name says so, not the pane. So the next turn there ends it, whoever begins that, and an answer
/// goes to neither conversation. The same for one that the app's `claude-other` asks under that name. What the app's own
/// `claude-same` asks from its own pane stays through such a turn, and the answer is on its way to that pane.
#[test]
fn a_question_from_the_other_homes_namesake_ends_with_the_next_turn_and_no_answer_goes_out() {
    let TwoHomes { tmux, workbench, app, desk, work, other } = &two_homes("ask-homes");
    // What Claude Code tells the app's conversation.
    let hook = |event: &str, input: serde_json::Value| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        let mut hook = tmux.server.env(&mut cmd).args(["hook", "claude", event]).env("HOME", tmux.user.path()).env("SHIFU_HOME", app)
            .env("SHIFU_ID", "claude-same").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        hook.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        assert!(hook.wait().unwrap().success());
    };
    let begins = |prompt: &str, source: &str| hook("UserPromptSubmit", serde_json::json!({"session_id":"s","prompt":prompt,"source":source}));
    let ends = || hook("Stop", serde_json::json!({"session_id":"s","last_assistant_message":"Done."}));
    let queued = |home: &Path| fs::read_dir(home.join("inbox/claude-same")).into_iter().flatten().flatten()
        .filter(|file| file.path().extension().is_some_and(|end| end == "json")).count();
    for (steps, own) in [(work, false), (other, false), (desk, true)] {
        begins("Get PR 12 ready.", "user");
        let said = ask(steps, 1, "question Merge PR 12?");
        assert!(said.starts_with("true "), "{said}");
        let id: String = said[said.find("ask-you-").unwrap()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        ends();
        begins("<task-notification>", "system");
        ends();
        let now: Agent = serde_json::from_slice(&fs::read(app.join("agents/claude-same.json")).unwrap()).unwrap();
        let shown = OpenAsks::load(app).of(&now, now.status).map(|ask| ask.id);
        assert_eq!(shown, own.then(|| id.clone()), "asked from its own pane: {own}");
        let wait = now.wait.current.as_ref().unwrap();
        let on_row = ShownWait { session_id: "s", pane: now.pane_id.as_deref().unwrap(), wait_id: &wait.id };
        let answer = answer_shown(app, &id, "Yes", &now, on_row, None).map(|input| input.pane);
        assert_eq!(answer, if own { Ok(now.pane_id.clone().unwrap()) } else { Err("stale_wait".to_owned()) });
        assert_eq!((queued(app), queued(workbench)), (usize::from(own), 0));
    }
}

/// The app's home and the terminal workbench's, of one user, each with a conversation `claude-same` whose pane takes
/// orders (`ask`): the app's from the folder `desk`, the workbench's from `work`. The app's `claude-other` takes them from
/// `other`. Both homes record this test's one server; real homes have one each, which only puts the workbench's pane
/// further from the app's home.
struct TwoHomes {
    tmux: PrivateTmux,
    workbench: PathBuf,
    app: PathBuf,
    desk: PathBuf,
    work: PathBuf,
    other: PathBuf,
}

fn two_homes(test: &str) -> TwoHomes {
    let tmux = PrivateTmux::new(test);
    let user = tmux.user.path();
    let workbench = user.join(".shifu");
    let app = workbench.join("app");
    let [desk, work, other] = ["desk", "work", "other"].map(|steps| user.join(format!("steps-{steps}")));
    for dir in [&workbench.join("agents"), &app.join("agents"), &desk, &work, &other] {
        fs::create_dir_all(dir).unwrap();
    }
    for (home, name, command, steps) in [(&app, "claude-same", "new-session", "desk"),
        (&workbench, "claude-same", "new-window", "work"), (&app, "claude-other", "new-window", "other")] {
        let mut start = vec![command.to_owned(), "-d".into()];
        start.extend(tmux.worker("sign_when_asked", steps, Some(name)));
        let ids = tmux.run(&start.iter().map(String::as_str).collect::<Vec<_>>());
        let (pane, page) = ids.split_once(' ').unwrap();
        fs::write(home.join("tmux-origin.json"), serde_json::to_vec(&(&tmux.bin, &tmux.socket)).unwrap()).unwrap();
        // As after a turn that ended on the question without a word of its own (#459): the row says the question.
        fs::write(home.join(format!("agents/{name}.json")), serde_json::json!({
            "name":name,"kind":"claude","command":"claude","cwd":"/tmp","created_at":1,"status":"needs_reply",
            "status_since":1,"pane_id":pane,"window_id":page,"session_id":"s","turn_done":true,"waiting_for":"Merge PR 12?",
            "wait":{"epoch":"e","seq":1,"current":{"id":"w-e-1","kind":"turn_question","event":"Stop","key":"k"}}
        }).to_string()).unwrap();
    }
    TwoHomes { tmux, workbench, app, desk, work, other }
}

/// Whether this Mac keeps the environment of its own binaries to itself: with System Integrity Protection on, as Macs
/// come. GitHub's have it off, and there the pane's root tells whose the pane is, as on Linux.
fn macos_hides_environments() -> bool {
    cfg!(target_os = "macos")
        && !Command::new("/usr/bin/csrutil").arg("status").output()
            .is_ok_and(|said| String::from_utf8_lossy(&said.stdout).contains("status: disabled"))
}

/// The same two homes, with every pane's root a shell, as in a Shifu terminal conversation (#537): macOS shows no
/// environment for its own binaries (`/bin/zsh`, `/bin/sh`), so there the pane's root does not say whose the pane is,
/// and the one record of the home that names the pane does. The asker withdraws from its own shell pane; the other
/// home's namesake, from the shell pane its own home records for it, and another conversation of the asker's home,
/// from a shell pane of its own, cannot. Where the pane's root is hidden, a pane two records name tells nobody. Nor
/// can a shell a restarted server put in a pane of the id the asker's record still holds withdraw a question asked
/// before it started (from the Codex review of 4f42105).
#[test]
fn a_terminal_conversation_withdraws_its_question_from_its_own_shell_pane_and_nobody_else_does() {
    let tmux = PrivateTmux::new("withdraw-shell");
    let user = tmux.user.path();
    let workbench = user.join(".shifu");
    let app = workbench.join("app");
    let (desk, work, other) = (user.join("steps-desk"), user.join("steps-work"), user.join("steps-other"));
    for dir in [&workbench.join("agents"), &app.join("agents"), &desk, &work, &other] {
        fs::create_dir_all(dir).unwrap();
    }
    let text = |args: Vec<String>| tmux.run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let mut start = vec!["new-session".to_owned(), "-d".into()];
    start.extend(tmux.shell_worker("sign_when_asked", "desk", Some("claude-same")));
    let ids = text(start);
    let (desk_pane, desk_page) = ids.split_once(' ').unwrap();
    let mut namesake = vec!["new-window".to_owned(), "-d".into()];
    namesake.extend(tmux.shell_worker("sign_when_asked", "work", Some("claude-same")));
    let ids = text(namesake);
    let (work_pane, work_page) = ids.split_once(' ').unwrap();
    let mut neighbour = vec!["new-window".to_owned(), "-d".into()];
    neighbour.extend(tmux.shell_worker("sign_when_asked", "other", Some("terminal-b")));
    let ids = text(neighbour);
    let (other_pane, other_page) = ids.split_once(' ').unwrap();
    let conversation = |home: &Path, name: &str, pane: &str, page: &str| {
        fs::write(home.join("agents").join(format!("{name}.json")), serde_json::json!({
            "name":name,"kind":"other","command":"terminal","cwd":"/tmp","created_at":1,"status":"idle",
            "status_since":1,"pane_id":pane,"window_id":page
        }).to_string()).unwrap();
    };
    for home in [&app, &workbench] {
        fs::write(home.join("tmux-origin.json"), serde_json::to_vec(&(&tmux.bin, &tmux.socket)).unwrap()).unwrap();
    }
    conversation(&app, "claude-same", desk_pane, desk_page);
    conversation(&workbench, "claude-same", work_pane, work_page);
    conversation(&app, "terminal-b", other_pane, other_page);
    // The shells above started in this second at the earliest: a question asked in the same second would refuse them.
    std::thread::sleep(Duration::from_millis(1100));
    let asked = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .args(["ask", "--you", "Merge PR 12?"])
        .env("SHIFU_HOME", &app).env("HOME", user).env("SHIFU_ID", "claude-same").env("SHIFU_TMUX", "/does/not/exist")
        .env("SHIFU_SOCKET", "unrelated").stdin(Stdio::null()).output().unwrap();
    assert!(asked.status.success(), "{}", child::report(&asked));
    let id = fs::read_dir(app.join("asks")).unwrap().flatten()
        .find_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_owned)).unwrap();
    let withdrawn = app.join("asks").join(format!("{id}.withdrawn"));

    let namesake = ask(&work, 1, &format!("withdraw {id}"));
    assert!(namesake.starts_with("false "), "the other home's namesake withdrew it: {namesake}");
    // Told apart as `terminal-b`, then refused as not the asker.
    let neighbour = ask(&other, 1, &format!("withdraw {id}"));
    assert!(neighbour.starts_with("false ") && (neighbour.contains("asked by another conversation") || neighbour.contains("别的对话问的")),
        "another conversation of the home: {neighbour}");
    assert!(!withdrawn.exists());
    let mut step = 1;
    if macos_hides_environments() {
        // What this test is about: the shell at the root of the pane shows macOS no environment, `SHIFU_ID` included.
        let root = tmux.run(&["display-message", "-p", "-t", desk_pane, "#{pane_pid}"]);
        let shown = Command::new("/bin/ps").args(["-E", "-ww", "-o", "command=", "-p", &root]).output().unwrap();
        let shown = String::from_utf8_lossy(&shown.stdout);
        // Its arguments only: printing more could put the inherited environment in the test's log.
        let (shell, hidden) = (shown.starts_with("/bin/sh"), !shown.contains("SHIFU_ID="));
        assert!(shell && hidden, "the pane's root: /bin/sh {shell}, environment hidden {hidden}");
        conversation(&app, "terminal-c", desk_pane, desk_page);
        let shared = ask(&desk, step, &format!("withdraw {id}"));
        assert!(shared.starts_with("false "), "withdrew from a pane two records name: {shared}");
        assert!(!withdrawn.exists());
        fs::remove_file(app.join("agents/terminal-c.json")).unwrap();
        step += 1;
    }
    let own = ask(&desk, step, &format!("withdraw {id}"));
    assert!(own.starts_with("true "), "the asker could not withdraw it from its own shell pane: {own}");
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&withdrawn).unwrap()).unwrap();
    assert_eq!(saved["reason"], "Settled in #510");
    assert!(!workbench.join("asks").exists(), "nothing was written in the workbench's home");

    // Another question, then the server starts again (nothing clears the records here) a second later, and its first
    // pane, a shell of nobody's, gets the id the asker's record still holds.
    let asked = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .args(["ask", "--you", "Close issue 7?"])
        .env("SHIFU_HOME", &app).env("HOME", user).env("SHIFU_ID", "claude-same").env("SHIFU_TMUX", "/does/not/exist")
        .env("SHIFU_SOCKET", "unrelated").stdin(Stdio::null()).output().unwrap();
    assert!(asked.status.success(), "{}", child::report(&asked));
    let later = fs::read_dir(app.join("asks")).unwrap().flatten()
        .find_map(|e| e.file_name().to_str()?.strip_suffix(".json").filter(|q| *q != id).map(str::to_owned)).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    tmux.run(&["kill-server"]);
    let stale = user.join("steps-stale");
    fs::create_dir(&stale).unwrap();
    let mut again = vec!["new-session".to_owned(), "-d".into()];
    again.extend(tmux.shell_worker("sign_when_asked", "stale", None));
    let ids = text(again);
    assert_eq!(ids.split_once(' ').unwrap().0, desk_pane, "the new server's first pane has the asker's old id");
    let taken = ask(&stale, 1, &format!("withdraw {later}"));
    assert!(taken.starts_with("false "), "a shell started after the question withdrew it: {taken}");
    assert!(!app.join("asks").join(format!("{later}.withdrawn")).exists());
}

#[test]
fn a_master_sign_off_from_a_shifu_pane_is_refused_whichever_home_the_caller_names() {
    let refused = |said: &str| {
        said.starts_with("false ")
            && (said.contains("Use your own terminal for a master sign-off") || said.contains("请从自己的终端进行师傅签字"))
    };
    let tmux = PrivateTmux::new("master-refused");
    let user = tmux.user.path();
    let workbench = user.join(".shifu");
    let app = workbench.join("app");
    let elsewhere = user.join("elsewhere");
    let steps = user.join("steps-master");
    for dir in [&app, &elsewhere, &steps] {
        fs::create_dir_all(dir).unwrap();
    }
    for home in [&workbench, &app, &elsewhere] {
        fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-mine","name":"Game","auto_name":false,"agents":[]}]}"#).unwrap();
    }
    // A pane with nothing in its environment that names a conversation, as an agent could arrange for its child.
    let mut start = vec!["new-session".to_owned(), "-d".into()];
    start.extend(tmux.worker("sign_when_asked", "master", None));
    tmux.run(&start.iter().map(String::as_str).collect::<Vec<_>>());

    // While no Shifu home records this server it is anybody's terminal, and the same command gets as far as
    // authentication (which fails without a dialog here). So what refuses below is the pane being Shifu's.
    let own = ask(&steps, 1, &format!("master {}", workbench.display()));
    assert!(own.starts_with("false ") && !refused(&own), "{own}");

    // The server belongs to the app's home; the caller names the workbench's, then a home of its own making.
    fs::write(app.join("tmux-origin.json"), serde_json::to_vec(&(&tmux.bin, &tmux.socket)).unwrap()).unwrap();
    let other_home = ask(&steps, 2, &format!("master {}", workbench.display()));
    assert!(refused(&other_home), "named the other Shifu home: {other_home}");
    let made_up = ask(&steps, 3, &format!("master {}", elsewhere.display()));
    assert!(refused(&made_up), "named a home of its own: {made_up}");
    // Left in the background and adopted by pid 1, it is still on the pane's terminal.
    let orphan = ask(&steps, 4, &format!("orphan {}", workbench.display()));
    assert!(refused(&orphan), "left in the background: {orphan}");

    // Outside every pane but with no terminal (this test's own child): not a person typing either. Which of the
    // two refusals it gets depends on whether the test run itself was started by an agent in a conversation.
    let piped = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .env("SHIFU_HOME", &workbench)
        .env("HOME", user)
        .env("SHIFU_SIGN_NO_PROMPT", "1")
        .env_remove("SHIFU_ID")
        .stdin(Stdio::null())
        .args(["sign", "--master", "--task", "t-mine", "Piped"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&piped.stderr);
    assert!(
        !piped.status.success()
            && (said.contains("terminal window of your own") || said.contains("自己的终端") || refused(&format!("false {said}"))),
        "{said}"
    );
    for home in [&workbench, &app, &elsewhere] {
        assert!(!home.join("signoffs").exists(), "a sign-off was recorded in {}", home.display());
    }
}

/// The pane tests run by hand, not in a pane of their own test's server (#484): their environment could name the
/// running Shifu's home, as a Shifu terminal's does, or someone's folder. Each refuses before it writes anything: here
/// a home of the test's own, named by its real path, with a file in it and the orders a pane test would act on at once
/// (`.shifu/go`, the folder `SHIFU_TEST_SIGN_WORKER` once named, and `steps-mine/go1`), all left as they were.
#[test]
fn the_pane_tests_run_by_hand_write_nothing() {
    let dir = TestDir::new("sign-by-hand");
    let user = dir.join("user");
    fs::create_dir(&user).unwrap();
    fs::create_dir(dir.join("home")).unwrap();
    let home = dir.join("home").canonicalize().unwrap();
    fs::write(home.join("sentinel"), "not the test's").unwrap();
    let (shifu, steps) = (home.join(".shifu"), home.join("steps-mine"));
    for (folder, order) in [(&shifu, "go"), (&steps, "go1")] {
        fs::create_dir(folder).unwrap();
        fs::write(folder.join(order), "sign").unwrap();
    }
    let listed = || [&home, &shifu, &steps].map(|folder| child::entries(folder));
    let before = listed();
    // Named as this file names its servers, after this process, but with no note from it in the home.
    let socket = format!("{SOCKET}-{}-{}", std::process::id(), usize::MAX);
    let given = [("SHIFU_HOME", home.as_os_str()), ("SHIFU_SOCKET", OsStr::new(&socket)), ("TMUX_TMPDIR", dir.as_os_str())];
    for (test, setting) in [("sign_from_pane", ("SHIFU_TEST_SIGN_WORKER", shifu.as_os_str())), ("sign_when_asked", ("SHIFU_TEST_SIGN_STEPS", OsStr::new("mine")))] {
        let env: Vec<(&str, &OsStr)> = given.iter().copied().chain([setting]).collect();
        let (ended, report) = child::run_fake_agent(test, &user, &env);
        assert_eq!(fs::read_to_string(home.join("sentinel")).unwrap(), "not the test's", "{test}: {report}");
        assert_eq!(listed(), before, "{test} wrote in the home: {report}");
        assert!(ended.is_some_and(|s| !s.success()) && report.contains("refusing"), "{test} ran: {report}");
    }
}

#[test]
fn default_status_includes_signatures_from_both_homes_without_live_conversations() {
    let root = common::test_dir::root().join(format!("shifu-sign-both-{}", std::process::id()));
    let terminal = root.join(".shifu");
    let app = terminal.join("app");
    for (home, name) in [(&terminal, "Terminal game"), (&app, "App game")] {
        fs::create_dir_all(home.join("signoffs")).unwrap();
        fs::write(
            home.join("tasks.json"),
            serde_json::json!({"tasks":[{"id":"t-1","name":name,"auto_name":false,"agents":[]}]})
                .to_string(),
        )
        .unwrap();
        let sign = serde_json::json!({"at": 1, "by": "worker", "task_id":"t-1","task":name,"verdict":"approved","checked":format!("Checked {name}"),"commit":null});
        fs::write(home.join("signoffs/t-1.jsonl"), format!("{sign}\n")).unwrap();
    }
    fs::write(app.join("tasks.json"),r#"{"tasks":[{"id":"t-1","name":"App game","auto_name":false,"agents":[]},{"id":"broken","name":"Broken","auto_name":false,"agents":[]}]}"#).unwrap();
    fs::write(app.join("signoffs/broken.jsonl"), "{broken").unwrap();
    let histories = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .env("SHIFU_HOME", &app)
        .arg("signs")
        .output()
        .unwrap();
    let histories = String::from_utf8(histories.stdout).unwrap();
    assert!(
        histories.contains("Checked App game") && histories.contains("broken"),
        "{histories}"
    );
    let output = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .env("HOME", &root)
        .env_remove("SHIFU_HOME")
        .env_remove("SHIFU_SOCKET")
        .args(["status"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(
        report.contains("Checked App game")
            && report.contains("Checked Terminal game")
            && report.contains("broken"),
        "{report}"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn automatic_task_names_use_the_first_display_title_or_the_saved_task_name() {
    let root = common::test_dir::root().join(format!("shifu-sign-titles-{}", std::process::id()));
    fs::create_dir_all(root.join("agents")).unwrap();
    for (name, label) in [("plain", None), ("titled", Some("Design review"))] {
        let row = serde_json::json!({"name":name,"label":label,"kind":"other","command":"echo","cwd":"/tmp","created_at":1,"status":"idle","status_since":1});
        fs::write(
            root.join("agents").join(format!("{name}.json")),
            row.to_string(),
        )
        .unwrap();
    }
    let tasks = serde_json::json!({"tasks":[
        {"id":"t-a","name":"Project A","auto_name":true,"agents":["plain","titled"]},
        {"id":"t-b","name":"Project B","auto_name":true,"agents":["plain"]}]});
    fs::write(root.join("tasks.json"), tasks.to_string()).unwrap();
    let signs = |name| {
        Command::new(env!("CARGO_BIN_EXE_shifu"))
            .env("SHIFU_HOME", &root)
            .env("SHIFU_TMUX", "/nonexistent")
            .args(["signs", name])
            .output()
            .unwrap()
    };
    assert!(signs("Design review").status.success());
    assert!(signs("Project B").status.success());
    assert!(!signs("plain").status.success());
    fs::remove_dir_all(root).unwrap();
}
