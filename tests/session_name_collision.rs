//! tmux turns `.` into `_` in session names, so conversations in folders `my.proj` and `my_proj` used to get one
//! session name between them: the second failed to start ("duplicate session"), and keys meant for one could reach
//! the other. Runs against an isolated `shifu-app-…` server.
mod common;

use shifu::{agent, app_session};
use std::fs;
use std::process::Command;
use std::time::Duration;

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
fn folders_differing_only_by_dot_and_underscore_get_separate_sessions() {
    if std::env::var_os("SHIFU_COLLISION_TEST_CHILD").is_none() {
        let socket = format!("shifu-app-collision-{}", std::process::id());
        // Stopped, its folder removed and the home with it, when the test ends, passed or not.
        let socket_server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), socket.clone());
        let dir = common::test_dir::issue(&format!("shifu-collision-{}", std::process::id()), &socket_server).unwrap();
        fs::create_dir_all(dir.join("bin")).unwrap();
        // The "terminal" conversations run this instead of a login shell: it echoes what is typed into it.
        let shell = dir.join("bin/echo-shell");
        common::write_script(&shell, "#!/bin/sh\nexec cat\n");
        let mut child = Command::new(std::env::current_exe().unwrap());
        // The server's own folder, `TMUX_TMPDIR`, with the variables of an enclosing tmux gone.
        let output = socket_server
            .env(&mut child)
            .args(["--exact", "folders_differing_only_by_dot_and_underscore_get_separate_sessions", "--nocapture"])
            .env("SHIFU_COLLISION_TEST_CHILD", "1")
            .env("SHIFU_HOME", dir.path())
            .env("SHIFU_SOCKET", &socket)
            .env("SHIFU_APP_SHIFU", env!("CARGO_BIN_EXE_shifu"))
            .env("SHELL", &shell)
            .output()
            .unwrap();
        drop(socket_server);
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        return;
    }

    // Only with the server and home its parent issued it: refused, before anything is done, otherwise (a run by hand,
    // say). The server, started here in the parent guard's folder, is ended by that guard once this child has ended.
    // SAFETY: getppid cannot fail.
    common::test_dir::issued(unsafe { libc::getppid() }).unwrap_or_else(|why| panic!("refusing to run: {why}"));
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    let cfg = app_session::cli_config();
    let dotted = home.join("a/my.proj");
    let underscored = home.join("b/my_proj");
    fs::create_dir_all(&dotted).unwrap();
    fs::create_dir_all(&underscored).unwrap();

    // 1. Both start, each in a session of its own.
    let first = app_session::create_agent(&cfg, "terminal", dotted.to_str().unwrap(), None, None).unwrap();
    let second = app_session::create_agent(&cfg, "terminal", underscored.to_str().unwrap(), None, None)
        .expect("the second conversation could not start");
    assert_eq!(first, "terminal-my.proj");
    assert_eq!(second, "terminal-my_proj-2");
    assert_ne!(app_session::session_name(&first), app_session::session_name(&second));
    let first_pane = agent::load(&first).unwrap().unwrap().pane_id.unwrap();
    let second_pane = agent::load(&second).unwrap().unwrap().pane_id.unwrap();
    assert_ne!(first_pane, second_pane);
    assert!(has_session(&socket, &app_session::session_name(&first)));
    assert!(has_session(&socket, &app_session::session_name(&second)));

    // 2. Two records that already share a session name (made before names were kept apart): `old.x` has exited,
    // its pane is gone, while `old_x` lives in session `old_x`. Keys for `old.x` must not reach `old_x`.
    let mut exited = agent::load(&first).unwrap().unwrap();
    exited.name = "terminal-old.x".into();
    exited.pane_id = Some("%9999".into());
    agent::save(&exited).unwrap();
    let bystander = tmux(&socket, &["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "terminal-old_x", "cat"]);
    assert!(bystander.starts_with('%'), "{bystander}");
    assert!(app_session::send_shift_enter("terminal-old.x").is_err(), "keys sent into another conversation's session");
    assert!(app_session::leave_scroll("terminal-old.x").is_err());
    // An unsafe name is refused before tmux is asked anything.
    assert!(app_session::send_shift_enter("..").is_err());
    assert!(app_session::leave_scroll("../x").is_err());

    // 3. A conversation in its own session still gets its keys.
    app_session::send_shift_enter(&first).unwrap();
    app_session::leave_scroll(&first).unwrap();
    let screen = |pane: &str| tmux(&socket, &["capture-pane", "-p", "-t", pane]);
    let mut got = String::new();
    for _ in 0..50 {
        got = screen(&first_pane);
        if got.contains("13;2u") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(got.contains("13;2u"), "Shift+Enter did not reach {first}: {got:?}");
    assert!(!screen(&bystander).contains("13;2u"), "Shift+Enter reached the other conversation");
    assert!(!screen(&second_pane).contains("13;2u"));
}
