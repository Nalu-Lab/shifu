//! `scripts/dev/isolated-test.sh` is how agents run the test suites beside a running Shifu (AGENTS.md rule 5,
//! docs/DEV-TEAM.md). If it stopped removing the live session's variables, a test run from inside a Shifu
//! conversation would talk to the real app; if it stopped deleting its temporary home, every run would leave one.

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
        .args(["sh", "-c", r#"
            for v in SHIFU_SOCKET TMUX TMUX_PANE SHIFU_ID SHIFU_COMPUTER_TOKEN; do
              eval "[ -z \"\${$v+set}\" ]" || { echo "$v is still set"; exit 1; }
            done
            printf '%s\n%s\n' "$SHIFU_HOME" "$SHIFU_COMPUTER_HOME"
            exit 7
        "#])
        .output()
        .expect("run the wrapper");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(7), "the command's own exit status comes back; output: {stdout}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "output: {stdout}");
    let (home, computer) = (Path::new(lines[0]), Path::new(lines[1]));
    assert!(!home.starts_with("/live") && !computer.starts_with("/live"), "the live homes were passed through");
    let temp = home.parent().expect("the home sits in a temporary folder");
    assert_eq!(computer.parent(), Some(temp), "both homes sit in the same temporary folder");
    assert!(temp.file_name().unwrap().to_string_lossy().starts_with("shifu-iso."), "{}", temp.display());
    assert!(!temp.exists(), "the temporary folder is deleted when the command ends: {}", temp.display());
}

#[test]
fn the_wrapper_refuses_to_run_without_a_command() {
    let out = wrapper().output().expect("run the wrapper");
    assert_eq!(out.status.code(), Some(2));
}
