//! A newcomer's first CLI minutes (#282): starting an agent that is not installed, and `status` right after `new`.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// `shifu new <agent>` with the agent's CLI not installed: it used to create the conversation, fail with "The agent
/// window was not set up … no such pane" and leave an exited entry in `shifu ls`. Now it stops first, names the
/// command and how to install it, and leaves nothing behind. Real binary; PATH lacks the agent; tmux is a stub that
/// records any call, so nothing reaches a real tmux server.
#[test]
fn new_with_an_uninstalled_agent_says_how_to_install_it_and_creates_nothing() {
    let root = std::env::temp_dir().join(format!("shifu-missing-agent-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, bin, project) = (root.join("home"), root.join("bin"), root.join("project"));
    for dir in [&home, &bin, &project] {
        fs::create_dir_all(dir).unwrap();
    }
    let tmux = root.join("tmux");
    fs::write(&tmux, "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$SHIFU_HOME/../tmux-calls\"\nexit 1\n").unwrap();
    fs::set_permissions(&tmux, fs::Permissions::from_mode(0o755)).unwrap();
    let new = |agent: &str| {
        Command::new(env!("CARGO_BIN_EXE_shifu")).args(["new", agent, project.to_str().unwrap()])
            .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "isolated-missing-agent").env("SHIFU_TMUX", &tmux)
            .env("HOME", &root).env("PATH", &bin).env_remove("TMUX").env_remove("TMUX_PANE").env_remove("SHIFU_INSTALL_CODEX")
            .output().unwrap()
    };

    let out = new("codex");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(err.contains("codex") && err.contains("npm install -g") && err.contains("@openai/codex"), "{err}");
    let out = new("no-such-agent-xyz");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("no-such-agent-xyz"), "{err}");

    // Only looked at (whether this is the app's tmux server), never asked to start anything.
    let calls = fs::read_to_string(root.join("tmux-calls")).unwrap_or_default();
    assert!(calls.lines().all(|l| l.contains("show-options")), "{calls}");
    let left: Vec<_> = fs::read_dir(&home).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
    assert!(left.is_empty(), "something was written into the home: {left:?}");
    let ls = Command::new(env!("CARGO_BIN_EXE_shifu")).arg("ls").env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "isolated-missing-agent")
        .env("SHIFU_TMUX", &tmux).env("HOME", &root).env("PATH", &bin).output().unwrap();
    let listed = String::from_utf8_lossy(&ls.stdout);
    assert!(!listed.contains("codex") && !listed.contains("no-such-agent"), "{listed}");
    fs::remove_dir_all(&root).unwrap();
}

/// #282: `shifu status` reads the app's home when SHIFU_HOME is unset, while `shifu new` outside the app starts
/// conversations in the terminal workbench's (`~/.shifu`). Right after `shifu new` it said "No conversations in
/// Shifu"; now the terminal's conversations follow under their own heading. HOME is a temporary folder.
#[test]
fn status_right_after_new_shows_the_terminal_workbench_s_conversation() {
    let root = std::env::temp_dir().join(format!("shifu-status-terminal-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (terminal, app) = (root.join(".shifu"), root.join(".shifu/app"));
    fs::create_dir_all(terminal.join("agents")).unwrap();
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("settings.json"), r#"{"language":"en"}"#).unwrap();
    fs::write(terminal.join("agents/codex-project.json"), serde_json::json!({
        "name":"codex-project", "kind":"codex", "command":"codex", "cwd":"/tmp/project", "created_at":100,
        "status":"starting", "status_since":100, "window_id":null, "pane_id":null, "session_id":null, "last_message":null
    }).to_string()).unwrap();
    let tmux = root.join("tmux");
    fs::write(&tmux, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&tmux, fs::Permissions::from_mode(0o755)).unwrap();
    let status = |shifu_home: Option<&std::path::Path>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        cmd.arg("status").env("HOME", &root).env("SHIFU_TMUX", &tmux).env_remove("SHIFU_HOME").env_remove("SHIFU_SOCKET")
            .env_remove("TMUX").env_remove("TMUX_PANE");
        if let Some(home) = shifu_home { cmd.env("SHIFU_HOME", home); }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let text = status(None);
    assert!(text.starts_with("In the terminal workbench") && text.contains("[codex-project]"), "{text}");
    assert!(!text.contains("No conversations"), "{text}");
    // A home set on purpose (an agent inside the app) answers for itself.
    let text = status(Some(&app));
    assert!(text.contains("No conversations") && !text.contains("codex-project"), "{text}");
    fs::remove_dir_all(&root).unwrap();
}
