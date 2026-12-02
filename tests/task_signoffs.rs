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
