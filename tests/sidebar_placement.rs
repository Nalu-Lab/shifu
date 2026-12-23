//! Drive the real CLI against a private desktop home and tmux server.
mod common;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Desktop {
    home: PathBuf,
    socket: String,
    /// Stops the server again after `drop` and removes its folder, which everything that reaches it is given.
    server: common::test_dir::TmuxServer,
}

impl Desktop {
    fn new(tag: &str) -> Self {
        let socket = format!("shifu-app-placement-{}-{tag}", std::process::id());
        let home = common::test_dir::root().join(&socket);
        fs::create_dir_all(home.join("Workspace/game")).unwrap();
        // As the desktop app leaves it (`TaskFile::desktop_shares_lock`): placements need it.
        fs::write(home.join("tasks.json"), r#"{"desktop_shares_lock": true}"#).unwrap();
        let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), socket.clone());
        Self { home: home.canonicalize().unwrap(), socket, server }
    }

    fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        cmd.current_dir(&self.home).args(args)
            .env("SHIFU_HOME", &self.home).env("SHIFU_SOCKET", &self.socket)
            .env("SHIFU_APP_SHIFU", env!("CARGO_BIN_EXE_shifu"))
            .env_remove("SHIFU_ID")
            // A debug build would otherwise keep computer-use launch records there, outside this fixture.
            .env_remove("SHIFU_COMPUTER_TEST_FIXED_HOME");
        self.server.env(&mut cmd);
        cmd
    }

    fn json(&self, args: &[&str]) -> Value {
        json(self.cli(args).arg("--json").output().unwrap())
    }
}

fn json(out: Output) -> Value {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = self.server.tmux().arg("kill-server").output();
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn placement_survives_a_different_cwd_and_a_live_move() {
    let d = Desktop::new("live");
    let create = ["task", "create", "游戏", "--project", "./Workspace"];
    let games = d.json(&create);
    assert_eq!(games, d.json(&create));
    let other = d.json(&["task", "create", "Research", "--project", "Workspace"]);
    let out = d.cli(&["new", "sh", "--cwd", "Workspace/game", "--task", "游戏", "--json", "--", "-c",
        r#""$SHIFU_APP_SHIFU" where --json > first.tmp && mv first.tmp first.json && exec sleep 60"#]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let receipt = json(out);
    let tree = d.json(&["tree"]);
    assert_eq!(tree["tasks"].as_array().unwrap().len(), 2);
    let name = tree["tasks"][0]["agents"][0].as_str().unwrap();
    let here = json(d.cli(&["where", "--json"]).env("SHIFU_ID", name).output().unwrap());
    let first = d.home.join("Workspace/game/first.json");
    for _ in 0..100 {
        if first.exists() { break; }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(first).unwrap()).unwrap(), here);
    assert_eq!(receipt, here);
    assert_eq!(tree["pending_cli_tabs"][name], games["task_id"]);
    assert_eq!(here["task_id"], games["task_id"]);
    assert_eq!(here["project"], d.home.join("Workspace").to_str().unwrap());
    assert_eq!(here["cwd"], d.home.join("Workspace/game").to_str().unwrap());
    let moved = d.json(&["move", name, "--task", other["task_id"].as_str().unwrap()]);
    assert_eq!(moved["task"], "Research");
    assert_eq!(d.json(&["tree"])["pending_cli_tabs"][name], other["task_id"]);
    assert_eq!(moved["cwd"], here["cwd"]);
    assert_eq!(moved, d.json(&["where", name]));
    assert_eq!(d.json(&["tree"])["tasks"][0]["agents"], serde_json::json!([]));
    let session = shifu::app_session::session_name(name);
    assert!(d.server.tmux().args(["has-session", "-t", &session]).status().unwrap().success());
}

#[test]
fn ambiguity_fails_before_launch_and_concurrent_creates_keep_every_task() {
    let d = Desktop::new("parallel");
    let mut children = vec![];
    for i in 0..8 {
        children.push(d.cli(&["task", "create", &format!("group-{i}"), "--project", "./Workspace"])
            .stdout(std::process::Stdio::null()).spawn().unwrap());
    }
    for mut child in children { assert!(child.wait().unwrap().success()); }
    d.json(&["task", "create", "group-0", "--project", "Workspace/game"]);
    let before = d.json(&["tree"]);
    assert_eq!(before["tasks"].as_array().unwrap().len(), 9);
    for args in [
        vec!["new", "terminal", "--task", "group-0"],
        vec!["new", "terminal", "--task", "missing"],
        vec!["new", "terminal", "--project", "Workspace"],
        vec!["move", "unknown", "--task", "group-1"],
    ] {
        assert!(!d.cli(&args).output().unwrap().status.success());
    }
    assert_eq!(before, d.json(&["tree"]));
    assert!(!d.home.join("agents").exists());
}

#[test]
fn a_failed_launch_releases_both_the_record_and_membership() {
    let d = Desktop::new("rollback");
    d.json(&["task", "create", "Games", "--project", "./Workspace"]);
    fs::create_dir(d.home.join("tmux.conf")).unwrap();
    let out = d.cli(&["new", "terminal", "--task", "Games"]).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("tmux.conf"));
    assert_eq!(d.json(&["tree"])["tasks"][0]["agents"], serde_json::json!([]));
    assert!(d.json(&["tree"])["pending_cli_tabs"].is_null());
    assert!(!fs::read_dir(d.home.join("agents")).unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "json")));
}

#[test]
fn creating_a_task_in_a_home_the_app_never_opened_keeps_the_permission_question() {
    let root = common::test_dir::root().join(format!("shifu-placement-fresh-{}", std::process::id()));
    let (home, project) = (root.join("home"), root.join("project"));
    fs::create_dir_all(&project).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .current_dir(&root).args(["task", "create", "Games", "--project"]).arg(&project)
        .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", format!("shifu-app-placement-fresh-{}", std::process::id()))
        .env_remove("SHIFU_ID").env_remove("TMUX").env_remove("TMUX_PANE").env_remove("SHIFU_COMPUTER_TEST_FIXED_HOME")
        .output().unwrap();
    let settings = fs::read_to_string(home.join("settings.json")).unwrap_or_default();
    let wrote = home.join("tasks.json").exists();
    fs::remove_dir_all(&root).unwrap();
    // The app never wrote this home's task list, so nothing is placed there (`placement::require_desktop`)...
    assert!(!out.status.success() && !wrote, "{}", String::from_utf8_lossy(&out.stdout));
    // ...and the attempt still left it settled as a fresh install (asks on first launch), not as an earlier version's home (Bypass).
    let settings: Value = serde_json::from_str(&settings).unwrap();
    assert_eq!(settings["permissions_ask"], Value::Bool(true), "{settings}");
    assert!(settings.get("agent_permissions").is_none(), "{settings}");
}

#[test]
fn a_task_is_not_written_when_the_permission_question_cannot_be_saved() {
    let root = common::test_dir::root().join(format!("shifu-placement-nosettle-{}", std::process::id()));
    let (home, project) = (root.join("home"), root.join("project"));
    fs::create_dir_all(&project).unwrap();
    // A folder where the settings lock file goes: saving settings fails, writing the task list would not.
    fs::create_dir_all(home.join(".settings.lock")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .current_dir(&root).args(["task", "create", "Games", "--project"]).arg(&project)
        .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", format!("shifu-app-placement-nosettle-{}", std::process::id()))
        .env_remove("SHIFU_ID").env_remove("TMUX").env_remove("TMUX_PANE").env_remove("SHIFU_COMPUTER_TEST_FIXED_HOME")
        .output().unwrap();
    let wrote = home.join("tasks.json").exists();
    fs::remove_dir_all(&root).unwrap();
    assert!(!out.status.success(), "task create should fail");
    assert!(!wrote, "no task list may be written into a home whose permission choice is unsettled");
}

#[test]
fn placement_waits_for_a_task_list_an_older_app_rewrote() {
    let d = Desktop::new("older");
    let made = d.json(&["task", "create", "Games", "--project", "./Workspace"]);
    // An older app rewrites the whole file without the mark (and without the shared lock).
    let mut file: Value = serde_json::from_str(&fs::read_to_string(d.home.join("tasks.json")).unwrap()).unwrap();
    file.as_object_mut().unwrap().remove("desktop_shares_lock");
    fs::write(d.home.join("tasks.json"), file.to_string()).unwrap();
    let out = d.cli(&["task", "create", "Other", "--project", "./Workspace"]).output().unwrap();
    assert!(!out.status.success(), "placing beside an older app must be refused");
    let tree = d.json(&["tree"]);
    assert_eq!(tree["tasks"].as_array().unwrap().len(), 1, "{tree}");
    assert_eq!(tree["tasks"][0]["id"], made["task_id"]);
}

/// Reports back (#393): `shifu task create` makes a task with them off, stored as `quiet_reports: true`; creating the
/// same task again returns it and keeps the choice the person made since (turned on: no field stored).
#[test]
fn a_task_made_from_the_cli_starts_with_reports_off_and_a_repeat_keeps_the_choice() {
    let d = Desktop::new("quiet");
    let create = ["task", "create", "Reports", "--project", "./Workspace"];
    let made = d.json(&create);
    let id = made["task_id"].as_str().unwrap().to_string();
    let stored = || -> Value { serde_json::from_slice(&fs::read(d.home.join("tasks.json")).unwrap()).unwrap() };
    let task = |file: &Value| file["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).unwrap().clone();
    assert_eq!(task(&stored())["quiet_reports"], Value::Bool(true));
    // Turned on from the team bar, as the app stores it: no field.
    let mut file = stored();
    let entry = file["tasks"].as_array_mut().unwrap().iter_mut().find(|t| t["id"] == id.as_str()).unwrap();
    entry.as_object_mut().unwrap().remove("quiet_reports");
    fs::write(d.home.join("tasks.json"), file.to_string()).unwrap();
    assert_eq!(d.json(&create)["task_id"], made["task_id"]);
    assert_eq!(task(&stored()).get("quiet_reports"), None);
    // And one the person left off stays off.
    let other = d.json(&["task", "create", "Quiet", "--project", "./Workspace"]);
    assert_eq!(d.json(&["task", "create", "Quiet", "--project", "./Workspace"])["task_id"], other["task_id"]);
    let quiet = stored()["tasks"].as_array().unwrap().iter().find(|t| t["id"] == other["task_id"]).unwrap().clone();
    assert_eq!(quiet["quiet_reports"], Value::Bool(true));
}

#[test]
fn a_live_bot_can_move_its_own_tab_out_without_moving_its_siblings() {
    let d = Desktop::new("bot");
    let bot = d.home.join("bots/tabby");
    fs::create_dir_all(&bot).unwrap();
    let dest = d.json(&["task", "create", "Modeling", "--project", "./Workspace"]);
    let launched = json(d.cli(&["new", "sh", "--cwd", "bots/tabby", "--task", "Modeling", "--json",
        "--", "-c", "exec sleep 60"]).output().unwrap());
    let name = launched["name"].as_str().unwrap();
    // Reproduce the desktop's resident task. The selected tab is neither first nor in the focused task.
    let mut file = d.json(&["tree"]);
    file["current"] = dest["task_id"].clone();
    file["tasks"][0]["agents"] = serde_json::json!([]);
    file["tasks"].as_array_mut().unwrap().push(serde_json::json!({
        "id":"t-bot", "project":bot, "name":"Tabby", "created_at":1, "agents":["first", name]
    }));
    file.as_object_mut().unwrap().remove("pending_cli_tabs");
    fs::write(d.home.join("tasks.json"), file.to_string()).unwrap();

    let run = || json(d.cli(&["move", "--task", "Modeling", "--json"]).env("SHIFU_ID", name).output().unwrap());
    assert_eq!(run(), launched);
    let after = d.json(&["tree"]);
    assert_eq!(after["tasks"][1]["agents"], serde_json::json!(["first"]));
    assert_eq!(after["tasks"][0]["agents"], serde_json::json!([name]));
    assert_eq!(after["pending_cli_tabs"][name], dest["task_id"]);
    assert_eq!(after["current"], file["current"]);
    assert_eq!(run(), d.json(&["where", name]));
    assert!(d.server.tmux().args(["has-session", "-t", &shifu::app_session::session_name(name)]).status().unwrap().success());
    for args in [
        vec!["move", "--task", "Modeling"],
        vec!["move", name, "--task", "t-bot"],
        vec!["new", "terminal", "--task", "t-bot"],
        vec!["task", "create", "Other", "--project", "bots/tabby"],
    ] {
        assert!(!d.cli(&args).output().unwrap().status.success(), "{args:?}");
    }
    assert_eq!(after, d.json(&["tree"]));
}

#[test]
fn moving_the_last_conversation_keeps_my_bots_and_protects_setup() {
    let d = Desktop::new("pinned");
    fs::create_dir_all(d.home.join("agents")).unwrap();
    let dest = d.json(&["task", "create", "Work", "--project", "./Workspace"]);
    for role in ["bots/tabby", "pm", "daily"] {
        let dir = d.home.join(role);
        fs::create_dir_all(&dir).unwrap();
        fs::write(d.home.join("agents/chat.json"), serde_json::json!({
            "name":"chat", "kind":"codex", "command":"codex", "cwd":dir, "created_at":1,
            "status":"idle", "status_since":1, "session_id":"original"
        }).to_string()).unwrap();
        let file = serde_json::json!({"desktop_shares_lock":true, "current":"t-role", "tasks":[
            {"id":"t-role", "name":"Bot", "project":dir, "created_at":1, "agents":["chat"]},
            {"id":"t-setup", "name":"Setup", "project":d.home, "created_at":2, "setup":true},
            {"id":dest["task_id"], "name":"Work", "project":dest["project"], "created_at":3}
        ]});
        fs::write(d.home.join("tasks.json"), file.to_string()).unwrap();
        let before = d.json(&["tree"]);
        assert!(!d.cli(&["move", "chat", "--task", "t-setup"]).output().unwrap().status.success());
        assert_eq!(before, d.json(&["tree"]));
        let moved = d.json(&["move", "chat", "--task", "Work"]);
        assert_eq!(moved["task_id"], dest["task_id"]);
        assert_eq!(moved["cwd"], dir.to_str().unwrap());
        let tree = d.json(&["tree"]);
        assert_eq!(tree["current"], "t-role");
        assert_eq!(tree["tasks"][0]["agents"], serde_json::json!([]));
        assert_eq!(tree["tasks"][0]["project"], dir.to_str().unwrap());
        assert!(!d.cli(&["move", "chat", "--task", "t-role"]).output().unwrap().status.success());
        let mut setup = file;
        setup["tasks"][0]["setup"] = true.into();
        fs::write(d.home.join("tasks.json"), setup.to_string()).unwrap();
        assert!(!d.cli(&["move", "chat", "--task", "Work"]).output().unwrap().status.success());
    }
}

/// `shifu task rename <ID> <name>` (#550): the same change as renaming in the sidebar. The name is trimmed and the
/// old and new names are printed; the task stops being auto-named; other tasks and the rest of the file stay.
#[test]
fn renaming_a_task_from_the_cli_changes_only_that_task() {
    let d = Desktop::new("rename");
    let a = d.json(&["task", "create", "Games", "--project", "./Workspace"])["task_id"].as_str().unwrap().to_string();
    let b = d.json(&["task", "create", "Other", "--project", "./Workspace"])["task_id"].as_str().unwrap().to_string();
    let stored = || -> Value { serde_json::from_slice(&fs::read(d.home.join("tasks.json")).unwrap()).unwrap() };
    let mut file = stored();
    file["tasks"][0]["auto_name"] = Value::Bool(true);
    file["project_order"] = serde_json::json!(["/x"]);
    file["pending_cli_tabs"] = serde_json::json!({"c": a.clone()});
    fs::write(d.home.join("tasks.json"), file.to_string()).unwrap();
    let before = stored();
    let out = d.json(&["task", "rename", &a, "  Arcade  "]);
    assert_eq!((out["old_name"].as_str(), out["task"].as_str(), out["task_id"].as_str()), (Some("Games"), Some("Arcade"), Some(a.as_str())));
    let text = String::from_utf8(d.cli(&["task", "rename", &b, "Plain"]).output().unwrap().stdout).unwrap();
    assert!(text.contains("\"Other\"") && text.contains("\"Plain\""), "{text}");
    let mut expected = before;
    expected["tasks"][0]["name"] = "Arcade".into();
    expected["tasks"][0]["auto_name"] = Value::Bool(false);
    expected["tasks"][1]["name"] = "Plain".into();
    assert_eq!(stored(), expected);
}

#[test]
fn renaming_a_task_refuses_bad_input_and_writes_nothing() {
    let d = Desktop::new("rename-bad");
    let id = d.json(&["task", "create", "Games", "--project", "./Workspace"])["task_id"].as_str().unwrap().to_string();
    let before = fs::read(d.home.join("tasks.json")).unwrap();
    for args in [vec!["task", "rename", "t-nope", "X"], vec!["task", "rename", &id, ""], vec!["task", "rename", &id, "   "],
                 vec!["task", "rename", &id, "a\nb"], vec!["task", "rename", &id, "a\u{1b}[31mb"], vec!["task", "rename", &id, "a\u{2028}b"], vec!["task", "rename", &id, "a\u{2029}b"], vec!["task", "rename", &id],
                 vec!["task", "rename", "Games", "X"]] {
        let out = d.cli(&args).output().unwrap();
        assert!(!out.status.success(), "{args:?} must be refused");
        assert_eq!(fs::read(d.home.join("tasks.json")).unwrap(), before, "{args:?} wrote");
    }
}

#[test]
fn renaming_a_task_waits_for_a_task_list_an_older_app_rewrote() {
    let d = Desktop::new("rename-older");
    let id = d.json(&["task", "create", "Games", "--project", "./Workspace"])["task_id"].as_str().unwrap().to_string();
    let mut file: Value = serde_json::from_str(&fs::read_to_string(d.home.join("tasks.json")).unwrap()).unwrap();
    file.as_object_mut().unwrap().remove("desktop_shares_lock");
    fs::write(d.home.join("tasks.json"), file.to_string()).unwrap();
    let before = fs::read(d.home.join("tasks.json")).unwrap();
    assert!(!d.cli(&["task", "rename", &id, "New"]).output().unwrap().status.success());
    assert_eq!(fs::read(d.home.join("tasks.json")).unwrap(), before);
}
