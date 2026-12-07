//! A conversation's computer-use launch secret (`SHIFU_COMPUTER_TOKEN`) stays with the agent Shifu started it for.
//! When a conversation starts the workbench's tmux server (`shifu new` run inside it), the server and so the
//! workbench's `home` shell get neither its token nor its `SHIFU_ID`; the new agent's pane gets a fresh token of its
//! own. Runs against an isolated tmux server on a private socket, in a temporary Shifu home.
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const PARENT_TOKEN: &str = "a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf";

fn tmux(socket: &str, args: &[&str]) -> String {
    let out = Command::new(shifu::tmux::find_tmux_bin()).arg("-L").arg(socket).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// What `variable` is in the shell of `pane`, asked by typing into it (`printenv`, written to a file).
fn shell_env(socket: &str, pane: &str, variable: &str, dir: &Path) -> String {
    let file = dir.join(format!("env-{}-{variable}", pane.trim_start_matches('%')));
    let done = dir.join(format!("done-{}-{variable}", pane.trim_start_matches('%')));
    let line = format!("printenv {variable} > '{}'; touch '{}'", file.display(), done.display());
    tmux(socket, &["send-keys", "-t", pane, "-l", &line]);
    tmux(socket, &["send-keys", "-t", pane, "Enter"]);
    let deadline = Instant::now() + Duration::from_secs(15);
    while !done.exists() {
        assert!(Instant::now() < deadline, "the shell in {pane} did not answer");
        std::thread::sleep(Duration::from_millis(20));
    }
    fs::read_to_string(&file).unwrap_or_default().trim().to_string()
}

#[test]
fn a_conversation_starting_the_workbench_leaves_it_neither_its_token_nor_its_name() {
    if std::env::var_os("SHIFU_LAUNCH_TOKEN_TEST_CHILD").is_none() {
        let dir = std::env::temp_dir().join(format!("shifu-launch-token-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("project")).unwrap();
        let socket = format!("shifu-token-test-{}", std::process::id());
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_conversation_starting_the_workbench_leaves_it_neither_its_token_nor_its_name", "--nocapture"])
            .env("SHIFU_LAUNCH_TOKEN_TEST_CHILD", "1")
            .env("SHIFU_HOME", &dir)
            .env("SHIFU_SOCKET", &socket)
            // As inside a granted conversation.
            .env("SHIFU_ID", "claude-parent")
            .env("SHIFU_COMPUTER_TOKEN", PARENT_TOKEN)
            // A plain shell in every pane: no person's shell startup files.
            .env("SHELL", "/bin/sh")
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .output()
            .unwrap();
        let _ = Command::new(shifu::tmux::find_tmux_bin()).args(["-L", &socket, "kill-server"]).output();
        let _ = fs::remove_dir_all(&dir);
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        return;
    }

    let home = shifu::agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    let project = home.join("project").canonicalize().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_shifu")).args(["new", "terminal", project.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));

    // The server's environment, which every pane starts from: neither the parent's token nor its name.
    let global = tmux(&socket, &["show-environment", "-g"]);
    assert!(!global.contains(PARENT_TOKEN), "{global}");
    assert!(!global.lines().any(|l| l.starts_with("SHIFU_COMPUTER_TOKEN=") || l.starts_with("SHIFU_ID=")), "{global}");

    // The workbench's home shell (the window's pane that is not the sidebar) has neither.
    let home_pane = tmux(&socket, &["list-panes", "-t", "=shifu:home", "-F", "#{pane_id} #{pane_start_command}"])
        .lines().find(|l| !l.contains("sidebar")).and_then(|l| l.split(' ').next()).expect("the home shell").to_string();
    assert_eq!(shell_env(&socket, &home_pane, "SHIFU_COMPUTER_TOKEN", &home), "");
    assert_eq!(shell_env(&socket, &home_pane, "SHIFU_ID", &home), "");

    // The new agent's pane has its own name and a fresh token of its own.
    let started = shifu::agent::list().0.into_iter().find(|a| a.command == "terminal").expect("a record for the new conversation");
    let pane = started.pane_id.clone().expect("its pane");
    let token = shell_env(&socket, &pane, "SHIFU_COMPUTER_TOKEN", &home);
    assert!(token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()), "{token:?}");
    assert_ne!(token, PARENT_TOKEN);
    assert_eq!(shell_env(&socket, &pane, "SHIFU_ID", &home), started.name);
}
