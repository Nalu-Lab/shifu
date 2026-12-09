//! `scripts/dev/isolated-test.sh` is how agents run the test suites beside a running Shifu (AGENTS.md rule 5,
//! docs/DEV-TEAM.md). If it stopped removing the live session's variables or giving tmux a socket folder of its own, a test run from
//! inside a Shifu conversation could reach the real app and its sessions; if it stopped deleting its temporary home, every run would leave one.

use std::path::Path;
use std::process::Command;

fn wrapper() -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/dev/isolated-test.sh"));
    cmd
}

#[test]
fn the_wrapper_hides_the_running_shifu_and_cleans_up_its_temporary_home() {
    let out = wrapper()
        .env("SHIFU_SOCKET", "/live/bridge.sock")
        .env("TMUX", "/live/tmux,1,0")
        .env("TMUX_PANE", "%9")
        .env("SHIFU_ID", "claude-live")
        .env("SHIFU_COMPUTER_TOKEN", "live-token")
        .env("SHIFU_HOME", "/live/home")
        .env("SHIFU_COMPUTER_HOME", "/live/computer")
        .env("SHIFU_REMOTE_HOME", "/live/remote")
        .env("SHIFU_APP_HOME", "/live/app")
        .env("SHIFU_APP_SOCKET", "shifu")
        .env("SHIFU_BROWSER_HOME", "/live/browser")
        .env("SHIFU_REMOTE_LAUNCH_DIR", "/live/launch")
        .env("SHIFU_REMOTE_LAUNCH_LABEL", "live.label")
        .env("SHIFU_COMPUTER_TEST_FIXED_HOME", "/live/computer-fixed")
        .env("HOME", "/live/user")
        .env_remove("CARGO_HOME")
        .env("RUSTUP_HOME", "/elsewhere/rustup")
        .env("TMUX_TMPDIR", "/live/tmux")
        .args(["sh", "-c", r#"
            for v in SHIFU_SOCKET SHIFU_APP_SOCKET TMUX TMUX_PANE SHIFU_ID SHIFU_COMPUTER_TOKEN SHIFU_REMOTE_LAUNCH_LABEL; do
              eval "[ -z \"\${$v+set}\" ]" || { echo "$v is still set"; exit 1; }
            done
            [ -d "$TMUX_TMPDIR" ] || { echo "TMUX_TMPDIR is not a folder"; exit 1; }
            [ -d "$HOME" ] || { echo "HOME is not a folder"; exit 1; }
            printf '%s\n' "$HOME" "$SHIFU_HOME" "$SHIFU_APP_HOME" "$SHIFU_COMPUTER_HOME" "$SHIFU_BROWSER_HOME" \
              "$SHIFU_REMOTE_HOME" "$SHIFU_REMOTE_LAUNCH_DIR" "$TMUX_TMPDIR" "$CARGO_HOME" "$RUSTUP_HOME" \
              "$SHIFU_COMPUTER_TEST_FIXED_HOME"
            exit 7
        "#])
        .output()
        .expect("run the wrapper");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(7), "the command's own exit status comes back; output: {stdout}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 11, "output: {stdout}");
    // HOME first: parts of Shifu find their folder from it alone, whatever SHIFU_HOME says.
    let homes: Vec<&Path> = lines[..7].iter().map(Path::new).collect();
    let temp = homes[0].parent().expect("the home sits in a temporary folder");
    assert!(temp.file_name().unwrap().to_string_lossy().starts_with("shifu-iso."), "{}", temp.display());
    for home in &homes {
        assert_eq!(home.parent(), Some(temp), "every folder Shifu keeps state in sits in the same temporary folder: {}", home.display());
    }
    // tmux looks for `-L <name>` sockets under TMUX_TMPDIR, and under /tmp without it: that is where the running
    // Shifu's socket is, so unsetting TMUX alone would leave it reachable.
    let sockets = Path::new(lines[7]);
    assert!(sockets.file_name().unwrap().to_string_lossy().starts_with("shifu-tmux."), "{}", sockets.display());
    assert!(sockets.as_os_str().len() <= 30, "the socket folder stays short: {}", sockets.display());
    // The toolchains in the real home stay reachable: named from the caller's HOME unless already set.
    assert_eq!(lines[8], "/live/user/.cargo");
    assert_eq!(lines[9], "/elsewhere/rustup");
    // Computer use's switch and record: a debug build takes this override before anything else, so an inherited one
    // must not survive. It sits where a temporary SHIFU_HOME would put it anyway.
    assert_eq!(Path::new(lines[10]), homes[1].join("computer-fixed"));
    assert!(!temp.exists(), "the temporary home is deleted when the command ends: {}", temp.display());
    assert!(!sockets.exists(), "the socket folder is deleted when the command ends: {}", sockets.display());
}

#[test]
fn the_wrapper_refuses_to_run_without_a_command() {
    let out = wrapper().output().expect("run the wrapper");
    assert_eq!(out.status.code(), Some(2));
}
