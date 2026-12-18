//! Exercise the same session backend as the desktop in an isolated tmux server.
mod common;

use shifu::{agent, app_session, status::Status, tmux::Tmux};
use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

fn wait_for(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < deadline, "terminal did not become ready");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn terminal_opens_in_project_accepts_input_and_restarts() {
    if std::env::var_os("SHIFU_TERMINAL_TEST_CHILD").is_none() {
        let dir = common::test_dir::root().join(format!("shifu-terminal-{}", std::process::id()));
        fs::create_dir_all(dir.join("project folder")).unwrap();
        let shell = dir.join("login shell's wrapper");
        common::write_script_mode(&shell, "#!/bin/sh\nif [ \"$1\" = -l ]; then printf '%s\\n' \"$@\" >> \"$SHIFU_HOME/shell-args\"; fi\nexec /bin/sh \"$@\"\n", 0o700);
        let socket = format!("shifu-terminal-test-{}", std::process::id());
        let mut child = Command::new(std::env::current_exe().unwrap());
        // The folder the child's guard makes its server's folder in, `TMUX_TMPDIR`, with the variables of an
        // enclosing tmux gone.
        let base = common::test_dir::base_env(&mut child, &socket);
        let output = child
            .args([
                "--exact",
                "terminal_opens_in_project_accepts_input_and_restarts",
                "--nocapture",
            ])
            .env("SHIFU_TERMINAL_TEST_CHILD", "1")
            .env("SHIFU_HOME", &dir)
            .env("SHIFU_SOCKET", &socket)
            .env("SHELL", &shell)
            .output()
            .unwrap();
        // What a child that was killed left: the server it reported in its home.
        let refused = common::test_dir::end_reported(&shifu::tmux::find_tmux_bin(), &base, &dir);
        fs::remove_dir_all(&dir).unwrap();
        assert!(refused.is_empty(), "{refused:?}");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    // The guard of the server it starts, in a folder of its own, which it reports in the home its parent made for it:
    // refused, before anything is done, in any other home (a run by hand, say). Ended when the test ends, passed or
    // not.
    let _server = common::test_dir::TmuxServer::for_child_from_env(shifu::tmux::find_tmux_bin()).unwrap_or_else(|why| panic!("refusing to run: {why}"));
    let home = agent::shifu_home();
    let cwd = home.join("project folder").canonicalize().unwrap();
    let cfg = app_session::Config {
        home: home.clone(),
        socket: std::env::var("SHIFU_SOCKET").unwrap(),
        shifu_bin: env!("CARGO_BIN_EXE_shifu").into(),
        user_statusline: None,
    };
    let name =
        app_session::create_agent(&cfg, "terminal", cwd.to_str().unwrap(), None, None).unwrap();
    let record = agent::load(&name).unwrap().unwrap();
    let tmux = shifu::tmux::Tmux::from_env();
    let (_, attached_pane) = app_session::attachment_target(&tmux, &record).unwrap();
    assert_eq!(Some(&attached_pane), record.pane_id.as_ref());
    let mut stale = record.clone();
    stale.name = "removed-conversation".into();
    assert!(app_session::attachment_target(&tmux, &stale).is_err());
    stale.name = name.clone();
    stale.pane_id = Some("%999999".into());
    assert!(app_session::attachment_target(&tmux, &stale).is_err());
    assert_eq!(record.kind, agent::Kind::Other);
    assert_eq!(record.label.as_deref(), Some("终端"));
    assert!(record.model.is_none() && record.effort.is_none());
    let tmux = Tmux::from_env();
    let pane = record.pane_id.as_deref().unwrap();
    wait_for(|| fs::read_to_string(home.join("shell-args")).is_ok_and(|s| s == "-l\n"));
    assert_eq!(record.effective_status(&tmux.panes()), Status::Running);
    let output = home.join("pwd-result");
    tmux.run([
        "send-keys",
        "-t",
        pane,
        "-l",
        &format!(
            "pwd > {}",
            shifu::launch::sh_quote(output.to_str().unwrap())
        ),
    ])
    .unwrap();
    tmux.run(["send-keys", "-t", pane, "Enter"]).unwrap();
    // The shell creates the file before `pwd` writes into it: wait for the line, not the file.
    wait_for(|| fs::read_to_string(&output).is_ok_and(|s| s.ends_with('\n')));
    assert_eq!(
        fs::read_to_string(&output).unwrap().trim(),
        cwd.to_str().unwrap()
    );
    tmux.run(["send-keys", "-t", pane, "exit", "Enter"])
        .unwrap();
    wait_for(|| record.effective_status(&tmux.panes()) == Status::Exited);
    app_session::resume_agent(&cfg, &name).unwrap();
    wait_for(|| fs::read_to_string(home.join("shell-args")).is_ok_and(|s| s == "-l\n-l\n"));
    assert_eq!(
        agent::load(&name)
            .unwrap()
            .unwrap()
            .effective_status(&tmux.panes()),
        Status::Running
    );
    let second =
        app_session::create_agent(&cfg, "terminal", cwd.to_str().unwrap(), None, None).unwrap();
    assert_ne!(name, second);
}
