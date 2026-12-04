//! Sign from a process launched inside a real isolated tmux pane. Its child's environment is not proof of authorship.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[test]
fn sign_from_pane() {
    let Some(dir) = std::env::var_os("SHIFU_TEST_SIGN_WORKER") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let deadline = Instant::now() + Duration::from_secs(15);
    while !dir.join("go").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let binary = env!("CARGO_BIN_EXE_shifu");
    let run = |args: &[&str]| {
        Command::new(binary)
            .args(args)
            .env_remove("SHIFU_HOME")
            .env("HOME", dir.parent().unwrap())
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
    let fake_user = std::env::temp_dir().join(format!("shifu-sign-live-{}", std::process::id()));
    let root = fake_user.join(".shifu");
    fs::create_dir_all(root.join("agents")).unwrap();
    let bin = env!("CARGO_BIN_EXE_shifu");
    let tmux = shifu::tmux::find_tmux_bin()
        .canonicalize()
        .or_else(|_| {
            let path = std::env::var("PATH").unwrap();
            shifu::clis::find_program(&path, &["tmux"])
                .ok_or(std::io::Error::from(std::io::ErrorKind::NotFound))
        })
        .unwrap();
    let socket = root.join("server");
    let out = Command::new(&tmux)
        .arg("-S")
        .arg(&socket)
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
        ])
        .arg("-e")
        .arg(format!("SHIFU_TEST_SIGN_WORKER={}", root.display()))
        .arg("-e")
        .arg(format!("SHIFU_HOME={}", root.display()))
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "sign_from_pane", "--nocapture"])
        .output()
        .unwrap();
    struct Server<'a>(&'a Path, &'a Path);
    impl Drop for Server<'_> {
        fn drop(&mut self) {
            let _ = Command::new(self.0)
                .arg("-S")
                .arg(self.1)
                .arg("kill-server")
                .output();
        }
    }
    let _server = Server(&tmux, &socket);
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
    let extra = Command::new(bin)
        .env("SHIFU_HOME", &root)
        .args(["signs", "Game", "extra"])
        .output()
        .unwrap();
    assert!(!extra.status.success());
    fs::remove_dir_all(fake_user).unwrap();
}

/// A private tmux server on its own socket, killed when the test ends.
struct PrivateTmux {
    bin: PathBuf,
    socket: PathBuf,
}
impl PrivateTmux {
    fn new(socket: PathBuf) -> Self {
        let bin = shifu::tmux::find_tmux_bin()
            .canonicalize()
            .or_else(|_| {
                let path = std::env::var("PATH").unwrap();
                shifu::clis::find_program(&path, &["tmux"])
                    .ok_or(std::io::Error::from(std::io::ErrorKind::NotFound))
            })
            .unwrap();
        Self { bin, socket }
    }
    fn run(&self, args: &[&str]) -> String {
        let out = Command::new(&self.bin)
            .arg("-S")
            .arg(&self.socket)
            .args(["-f", "/dev/null"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "tmux {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
    /// The arguments that start this test binary's `worker` test as a pane's process, taking its orders from `steps`.
    fn worker(&self, worker: &str, steps: &Path, user: &Path, id: Option<&str>) -> Vec<String> {
        let mut args = vec!["-P".to_owned(), "-F".into(), "#{pane_id} #{window_id}".into()];
        for (key, value) in [
            ("SHIFU_TEST_SIGN_STEPS", steps),
            ("SHIFU_TEST_SIGN_USER", user),
        ] {
            args.extend(["-e".into(), format!("{key}={}", value.display())]);
        }
        if let Some(id) = id {
            args.extend(["-e".into(), format!("SHIFU_ID={id}")]);
        }
        args.push(format!(
            "exec '{}' --exact {worker} --nocapture",
            std::env::current_exe().unwrap().display()
        ));
        args
    }
}
impl Drop for PrivateTmux {
    fn drop(&mut self) {
        let _ = Command::new(&self.bin)
            .arg("-S")
            .arg(&self.socket)
            .arg("kill-server")
            .output();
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

/// Tells the worker whose orders are in `steps` to run step `n`, and returns what it reported.
fn ask(steps: &Path, n: u32) -> String {
    fs::write(steps.join(format!("go{n}")), "").unwrap();
    wait_for(&steps.join(format!("result{n}"))).unwrap_or_else(|| panic!("no result for step {n}"))
}

fn publish(steps: &Path, n: u32, text: &str) {
    let part = steps.join(format!("result{n}.part"));
    fs::write(&part, text).unwrap();
    fs::rename(part, steps.join(format!("result{n}"))).unwrap();
}

/// Runs inside a pane: signs once each time the test asks, with an environment that proves nothing.
#[test]
fn sign_when_asked() {
    let (Some(steps), Some(user)) = (
        std::env::var_os("SHIFU_TEST_SIGN_STEPS").map(PathBuf::from),
        std::env::var_os("SHIFU_TEST_SIGN_USER"),
    ) else {
        return;
    };
    for step in 1.. {
        if wait_for(&steps.join(format!("go{step}"))).is_none() {
            return;
        }
        let out = Command::new(env!("CARGO_BIN_EXE_shifu"))
            .args(["sign", "--task", "t-mine", &format!("Step {step}")])
            .env_remove("SHIFU_HOME")
            .env("HOME", &user)
            .env("SHIFU_TMUX", "/does/not/exist")
            .env("SHIFU_SOCKET", "unrelated")
            .env("SHIFU_ID", "worker")
            .output()
            .unwrap();
        publish(
            &steps,
            step,
            &format!("{} {}", out.status.success(), String::from_utf8_lossy(&out.stderr)),
        );
    }
}

#[test]
fn a_conversation_still_signs_after_its_pane_moves_to_another_page_and_nobody_else_can() {
    let user = std::env::temp_dir().join(format!("shifu-sign-moved-{}", std::process::id()));
    let root = user.join(".shifu");
    let (mine, theirs) = (root.join("mine"), root.join("theirs"));
    for dir in [&root.join("agents"), &mine, &theirs] {
        fs::create_dir_all(dir).unwrap();
    }
    let tmux = PrivateTmux::new(root.join("server"));
    let text = |args: Vec<String>| tmux.run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let mut start = vec!["new-session".to_owned(), "-d".into()];
    start.extend(tmux.worker("sign_when_asked", &mine, &user, Some("worker")));
    let ids = text(start);
    let (pane, first_page) = ids.split_once(' ').unwrap();
    // Another page, whose pane also claims to be `worker` but is not the pane in the conversation's record.
    let mut other = vec!["new-window".to_owned(), "-d".into()];
    other.extend(tmux.worker("sign_when_asked", &theirs, &user, Some("worker")));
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

    assert!(ask(&mine, 1).starts_with("true "), "where it was created");

    // `shifu act right`: the pane joins another page (src/actions.rs `join`).
    tmux.run(&["join-pane", "-h", "-d", "-s", pane, "-t", impostor]);
    assert_eq!(page(), second_page);
    assert_ne!(first_page, second_page);
    let joined = ask(&mine, 2);
    assert!(joined.starts_with("true "), "after joining another page: {joined}");

    // Sharing a page with the conversation is not being it: the neighbour's pane root names `worker` too.
    let neighbour = ask(&theirs, 1);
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
    let broken_out = ask(&mine, 3);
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
    drop(tmux);
    fs::remove_dir_all(user).unwrap();
}

#[test]
fn default_status_includes_signatures_from_both_homes_without_live_conversations() {
    let root = std::env::temp_dir().join(format!("shifu-sign-both-{}", std::process::id()));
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
    let root = std::env::temp_dir().join(format!("shifu-sign-titles-{}", std::process::id()));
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
