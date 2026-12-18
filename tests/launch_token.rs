//! A conversation's computer-use launch secret (`SHIFU_COMPUTER_TOKEN`) belongs to the agent Shifu started and what
//! it starts, nothing else. It never goes through tmux: not the server's environment (a conversation that starts the
//! server leaves it neither its token nor its `SHIFU_ID`), not a session's (`new-session -e` would give it to every
//! later pane), not an argument. The agent's start reads it from a one-shot file that is gone once read.
//! Covers every launch path, the workbench's (`shifu new`, `shifu act resume`) and the desktop app's (`shifu new`
//! inside the app, `shifu resume`), each on an isolated tmux server on a private socket in a temporary Shifu home.
mod common;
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
    let tag = format!("{}-{variable}-{}", pane.trim_start_matches('%'), rand_tag());
    let (file, done) = (dir.join(format!("env-{tag}")), dir.join(format!("done-{tag}")));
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

fn rand_tag() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
}

fn shifu(args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_shifu")).args(args).output().unwrap();
    assert!(out.status.success(), "shifu {args:?}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

fn assert_fresh_token(token: &str, other: &str) {
    assert!(token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()), "{token:?}");
    assert_ne!(token, PARENT_TOKEN);
    assert_ne!(token, other);
}

/// No one-shot token file is left once the agents have started.
/// The launch Shifu registered for `token`: the conversation and Shifu home its grants are attributed to. Debug
/// builds only: a release CLI honours no test override and registers no launch of a temporary home.
#[cfg(all(target_os = "macos", debug_assertions))]
fn launch_of(token: &str) -> Option<(String, std::path::PathBuf)> {
    use shifu::computer::grants;
    let fixed = std::path::PathBuf::from(std::env::var_os("SHIFU_COMPUTER_TEST_FIXED_HOME").unwrap());
    grants::launch_of(&fixed, &grants::sha256_hex(token), std::time::SystemTime::now()).map(|l| (l.conversation, l.home))
}

fn no_token_files(home: &Path) {
    let left: Vec<_> = fs::read_dir(home.join("launch-tokens")).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

/// Runs `test` again as a child in a granted conversation's environment, against the private `server`, which it is
/// given with the server's own folder (`TMUX_TMPDIR`).
fn as_child(test: &str, server: &common::test_dir::TmuxServer, app: bool) {
    let dir = common::test_dir::root().join(format!("shifu-launch-token-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("project")).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", test, "--nocapture"])
        .env("SHIFU_LAUNCH_TOKEN_TEST_CHILD", "1")
        .env("SHIFU_HOME", &dir)
        .env("SHIFU_COMPUTER_TEST_FIXED_HOME", dir.join("fixed"))
        .env("SHIFU_SOCKET", server.name())
        // As inside a granted conversation.
        .env("SHIFU_ID", "claude-parent")
        .env("SHIFU_COMPUTER_TOKEN", PARENT_TOKEN)
        // A plain shell in every pane: no person's shell startup files.
        .env("SHELL", "/bin/sh");
    server.env(&mut child);
    if app { child.env("SHIFU_APP_SHIFU", env!("CARGO_BIN_EXE_shifu")); }
    let output = child.output().unwrap();
    let _ = server.tmux().arg("kill-server").output();
    let _ = fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
    assert!(stdout.contains("1 passed"), "the child ran nothing: {stdout}");
}

/// Waits until `pane` is dead (its shell exited; remain-on-exit keeps it).
fn wait_dead(socket: &str, pane: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while tmux(socket, &["display-message", "-p", "-t", pane, "#{pane_dead}"]) != "1" {
        assert!(Instant::now() < deadline, "{pane} did not exit");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn started_terminal() -> shifu::agent::Agent {
    shifu::agent::list().0.into_iter().find(|a| a.command == "terminal").expect("a record for the new conversation")
}

#[test]
fn the_workbench_and_its_other_panes_never_get_a_conversations_token() {
    if std::env::var_os("SHIFU_LAUNCH_TOKEN_TEST_CHILD").is_none() {
        // Stopped, and its folder removed, when the test ends, passed or not.
        let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), format!("shifu-token-test-{}", std::process::id()));
        return as_child("the_workbench_and_its_other_panes_never_get_a_conversations_token", &server, false);
    }
    // The server its parent handed it, which it starts: refused, before anything is done, unless the folder is a
    // guard's and holds nothing of that name yet (a run by hand, say). Ended when the test ends, passed or not.
    let _server = common::test_dir::handed_from_env(shifu::tmux::find_tmux_bin()).unwrap_or_else(|why| panic!("refusing to run: {why}"));
    let home = shifu::agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    let project = home.join("project").canonicalize().unwrap();
    shifu(&["new", "terminal", project.to_str().unwrap()]);

    // The server's environment, which every pane starts from: neither the parent's token nor its name.
    let global = tmux(&socket, &["show-environment", "-g"]);
    assert!(!global.contains(PARENT_TOKEN), "{global}");
    assert!(!global.lines().any(|l| l.starts_with("SHIFU_COMPUTER_TOKEN=") || l.starts_with("SHIFU_ID=")), "{global}");
    // Nor the session's.
    let session = tmux(&socket, &["show-environment", "-t", "=shifu"]);
    assert!(!session.contains("SHIFU_COMPUTER_TOKEN"), "{session}");

    // The workbench's home shell (the window's pane that is not the sidebar) has neither.
    let home_pane = tmux(&socket, &["list-panes", "-t", "=shifu:home", "-F", "#{pane_id} #{pane_start_command}"])
        .lines().find(|l| !l.contains("sidebar")).and_then(|l| l.split(' ').next()).expect("the home shell").to_string();
    assert_eq!(shell_env(&socket, &home_pane, "SHIFU_COMPUTER_TOKEN", &home), "");
    assert_eq!(shell_env(&socket, &home_pane, "SHIFU_ID", &home), "");

    // The new agent's pane has its own name and a fresh token, which no tmux argument carried.
    let started = started_terminal();
    let pane = started.pane_id.clone().expect("its pane");
    let token = shell_env(&socket, &pane, "SHIFU_COMPUTER_TOKEN", &home);
    assert_fresh_token(&token, "");
    assert_eq!(shell_env(&socket, &pane, "SHIFU_ID", &home), started.name);
    assert!(!tmux(&socket, &["display-message", "-p", "-t", &pane, "#{pane_start_command}"]).contains(&token));
    no_token_files(&home);
    // Registered as this conversation's launch in this Shifu home: who the token is comes from that record.
    #[cfg(all(target_os = "macos", debug_assertions))]
    assert_eq!(launch_of(&token), Some((started.name.clone(), std::path::absolute(&home).unwrap())));

    // Another window or a split beside the agent gets none.
    let window = tmux(&socket, &["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "=shifu:"]);
    assert_eq!(shell_env(&socket, &window, "SHIFU_COMPUTER_TOKEN", &home), "");
    let split = tmux(&socket, &["split-window", "-d", "-P", "-F", "#{pane_id}", "-t", &pane]);
    assert_eq!(shell_env(&socket, &split, "SHIFU_COMPUTER_TOKEN", &home), "");

    // Restarted in place (`shifu act resume`): a new token, again only in the agent's pane.
    tmux(&socket, &["send-keys", "-t", &pane, "exit", "Enter"]);
    wait_dead(&socket, &pane);
    shifu(&["act", "resume", &started.name]);
    let again = shell_env(&socket, &pane, "SHIFU_COMPUTER_TOKEN", &home);
    assert_fresh_token(&again, &token);
    assert_eq!(shell_env(&socket, &split, "SHIFU_COMPUTER_TOKEN", &home), "");
    no_token_files(&home);
    // The relaunch replaces the launch: the old token stands for no one now.
    #[cfg(all(target_os = "macos", debug_assertions))]
    assert_eq!((launch_of(&token), launch_of(&again).map(|l| l.0)), (None, Some(started.name.clone())));
}

#[test]
fn an_app_conversations_session_gives_its_token_to_the_agent_alone() {
    if std::env::var_os("SHIFU_LAUNCH_TOKEN_TEST_CHILD").is_none() {
        // Stopped, and its folder removed, when the test ends, passed or not.
        let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), format!("shifu-app-token-test-{}", std::process::id()));
        return as_child("an_app_conversations_session_gives_its_token_to_the_agent_alone", &server, true);
    }
    // The server its parent handed it, which it starts: refused, before anything is done, unless the folder is a
    // guard's and holds nothing of that name yet (a run by hand, say). Ended when the test ends, passed or not.
    let _server = common::test_dir::handed_from_env(shifu::tmux::find_tmux_bin()).unwrap_or_else(|why| panic!("refusing to run: {why}"));
    let home = shifu::agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    let project = home.join("project").canonicalize().unwrap();
    // Inside the app, `shifu new` starts the conversation in a session of its own (`new-session`).
    shifu(&["new", "terminal", project.to_str().unwrap()]);
    let started = started_terminal();
    let pane = started.pane_id.clone().expect("its pane");
    let session = format!("={}", tmux(&socket, &["display-message", "-p", "-t", &pane, "#{session_name}"]));

    // Neither the server's nor the session's environment holds a token: later panes would inherit it.
    for scope in [vec!["show-environment", "-g"], vec!["show-environment", "-t", session.as_str()]] {
        let env = tmux(&socket, &scope);
        assert!(!env.contains("SHIFU_COMPUTER_TOKEN") && !env.contains(PARENT_TOKEN), "{scope:?}: {env}");
    }
    let token = shell_env(&socket, &pane, "SHIFU_COMPUTER_TOKEN", &home);
    assert_fresh_token(&token, "");
    no_token_files(&home);

    // A sibling pane and another window of that session get none.
    let split = tmux(&socket, &["split-window", "-d", "-P", "-F", "#{pane_id}", "-t", &pane]);
    assert_eq!(shell_env(&socket, &split, "SHIFU_COMPUTER_TOKEN", &home), "");
    let window = tmux(&socket, &["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", &format!("{session}:")]);
    assert_eq!(shell_env(&socket, &window, "SHIFU_COMPUTER_TOKEN", &home), "");

    // Resumed in place (`shifu resume`, as the app does): a new token for the agent alone.
    tmux(&socket, &["send-keys", "-t", &pane, "exit", "Enter"]);
    wait_dead(&socket, &pane);
    shifu(&["resume", &started.name]);
    let again = shell_env(&socket, &pane, "SHIFU_COMPUTER_TOKEN", &home);
    assert_fresh_token(&again, &token);
    assert_eq!(shell_env(&socket, &split, "SHIFU_COMPUTER_TOKEN", &home), "");
    let env = tmux(&socket, &["show-environment", "-t", session.as_str()]);
    assert!(!env.contains("SHIFU_COMPUTER_TOKEN"), "{env}");
    no_token_files(&home);
}

/// `shifu _with-token` takes only a launch-token ID: given a path to someone's file, it refuses to start and leaves
/// the file alone.
#[test]
fn the_launch_wrapper_never_deletes_a_file_it_is_pointed_at() {
    let dir = common::test_dir::root().join(format!("shifu-with-token-victim-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("home")).unwrap();
    let victim = dir.join("important.txt");
    fs::write(&victim, "keep me").unwrap();
    let ran = dir.join("ran");
    for named in [victim.to_str().unwrap(), "../important.txt"] {
        let out = Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", dir.join("home")).env_remove("SHIFU_COMPUTER_TOKEN")
            .args(["_with-token", named, &format!("touch '{}'", ran.display())]).output().unwrap();
        assert!(!out.status.success(), "{named}");
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me");
        assert!(!ran.exists(), "the command ran for {named}");
    }
    // A missing secret (another Shifu home) starts the agent without one.
    let out = Command::new(env!("CARGO_BIN_EXE_shifu")).env("SHIFU_HOME", dir.join("home")).env_remove("SHIFU_COMPUTER_TOKEN")
        .args(["_with-token", "0123456789abcdef", &format!("printenv SHIFU_COMPUTER_TOKEN; touch '{}'", ran.display())]).output().unwrap();
    assert!(ran.exists(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty());
    let _ = fs::remove_dir_all(&dir);
}
