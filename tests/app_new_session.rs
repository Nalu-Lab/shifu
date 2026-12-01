//! Conversations started on the desktop app's tmux server live in sessions of their own name, which is how the app
//! opens them. `shifu new` run inside the app used to put them in the terminal workbench's `shifu` session instead,
//! where the app failed with "can't find session". Runs against an isolated `shifu-app-…` server.
use shifu::{agent, app_session, tmux::Tmux};
use std::fs;
use std::process::Command;

fn tmux(socket: &str, args: &[&str]) -> String {
    let out = Command::new(shifu::tmux::find_tmux_bin()).arg("-L").arg(socket).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn has_session(socket: &str, name: &str) -> bool {
    Command::new(shifu::tmux::find_tmux_bin())
        .args(["-L", socket, "has-session", "-t", &format!("={name}")])
        .status()
        .unwrap()
        .success()
}

#[test]
fn app_conversations_get_their_own_session() {
    if std::env::var_os("SHIFU_APP_NEW_TEST_CHILD").is_none() {
        let dir = std::env::temp_dir().join(format!("shifu-app-new-{}", std::process::id()));
        fs::create_dir_all(dir.join("project")).unwrap();
        let socket = format!("shifu-app-test-{}", std::process::id());
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "app_conversations_get_their_own_session", "--nocapture"])
            .env("SHIFU_APP_NEW_TEST_CHILD", "1")
            .env("SHIFU_HOME", &dir)
            .env("SHIFU_SOCKET", &socket)
            .env("SHIFU_APP_SHIFU", env!("CARGO_BIN_EXE_shifu"))
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .output()
            .unwrap();
        let _ = Command::new(shifu::tmux::find_tmux_bin()).args(["-L", &socket, "kill-server"]).output();
        fs::remove_dir_all(&dir).unwrap();
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        return;
    }

    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    let project = home.join("project").canonicalize().unwrap();
    let project = project.to_str().unwrap();
    // The workbench's session is already on this server, as it was on the Mac where this went wrong.
    tmux(&socket, &["-f", "/dev/null", "new-session", "-d", "-s", "shifu", "-n", "home", "sleep 600"]);

    // 1. `shifu new` from inside the app: its own session, not a window in `shifu`.
    let out = Command::new(env!("CARGO_BIN_EXE_shifu")).args(["new", "terminal", project]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let started = agent::list().0.into_iter().find(|a| a.command == "terminal").expect("a record for the new conversation");
    assert!(has_session(&socket, &started.name), "no session named {}", started.name);
    assert_eq!(tmux(&socket, &["list-windows", "-t", "=shifu", "-F", "#{window_name}"]), "home");
    let tmux_here = Tmux::from_env();
    let (_, pane) = app_session::attachment_target(&tmux_here, &started).unwrap();
    assert_eq!(Some(&pane), started.pane_id.as_ref());

    // 2. One already in the workbench's session (made by an older `shifu new`), with its sidebar beside it.
    let created = tmux(&socket, &["new-window", "-d", "-P", "-F", "#{window_id} #{pane_id}", "-t", "=shifu:", "-n", "moved", "sleep 601"]);
    let (old_window, moved_pane) = created.split_once(' ').unwrap();
    tmux(&socket, &["split-window", "-h", "-b", "-t", moved_pane, "sh -c 'sleep 602' sidebar"]);
    let mut moved = started.clone();
    moved.name = "moved".into();
    moved.pane_id = Some(moved_pane.to_string());
    moved.window_id = Some(old_window.to_string());
    agent::save(&moved).unwrap();
    let (_, pane) = app_session::attachment_target(&tmux_here, &moved).unwrap();
    assert_eq!(pane, moved_pane);
    assert!(has_session(&socket, "moved"));
    assert_eq!(tmux(&socket, &["list-windows", "-t", "=moved", "-F", "#{window_id}"]).lines().count(), 1, "placeholder window left");
    assert_eq!(tmux(&socket, &["list-windows", "-t", "=shifu", "-F", "#{window_name}"]), "home", "sidebar-only window left behind");
    let saved = agent::load("moved").unwrap().unwrap();
    assert_eq!(saved.window_id.unwrap(), tmux(&socket, &["display-message", "-p", "-t", moved_pane, "#{window_id}"]));

    // 3. A record naming another conversation's pane does not take it.
    let mut stale = started.clone();
    stale.name = "stale".into();
    assert!(app_session::attachment_target(&tmux_here, &stale).is_err());
    assert!(!has_session(&socket, "stale"));
    assert!(has_session(&socket, &started.name));
}
