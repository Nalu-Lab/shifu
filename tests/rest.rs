//! "Done, let it rest" (#542) through the real CLI: a wait ended in the Shifu home is over for `shifu status` (text and
//! `--json`) and `shifu jump`, and a new wait on the same conversation shows as usual. Only tmux is replaced.

mod common;

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Home {
    root: PathBuf,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Home {
    fn new(case: &str) -> Home {
        // A fresh folder made here (`create_dir` refuses one already there), so `drop` removes only what it made.
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = (0..1000)
            .map(|n| common::test_dir::root().join(format!("rest-cli-{case}-{}-{nanos}-{n}", std::process::id())))
            .find(|dir| fs::create_dir(dir).is_ok())
            .expect("a free folder name");
        fs::create_dir_all(root.join("agents")).unwrap();
        fs::write(root.join("system-language"), "en-US").unwrap();
        // Both panes alive (with titles when the list asks for them). `jump` selecting a window is written to
        // `jumped`; anything else tmux is asked (display-message) fails, so the CLI prints instead.
        common::write_script(&root.join("tmux"), concat!("#!/bin/sh\ncase \" $* \" in\n",
            "  *\" list-panes \"*title*) printf '%%1 0 @1 0\\tOne\\n%%2 0 @2 0\\tTwo\\n' ;;\n",
            "  *\" list-panes \"*) printf '%%1 0 @1 0\\n%%2 0 @2 0\\n' ;;\n",
            "  *\" select-window \"*) for a; do last=$a; done; printf '%s\\n' \"$last\" >> \"$(dirname \"$0\")/jumped\" ;;\n",
            "  *\" select-pane \"*) ;;\n",
            "  *) exit 1 ;;\nesac\n"));
        for (name, pane, window) in [("claude-one", "%1", "@1"), ("claude-two", "%2", "@2")] {
            let record = serde_json::json!({"name": name, "kind": "claude", "command": "claude", "cwd": "/test/work",
                "created_at": 100, "status": "running", "status_since": 100, "window_id": window, "pane_id": pane,
                "session_id": format!("session-{name}"), "last_message": null});
            fs::write(root.join(format!("agents/{name}.json")), record.to_string()).unwrap();
        }
        Home { root }
    }

    fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        cmd.args(args)
            .env("SHIFU_HOME", &self.root)
            .env("SHIFU_SOCKET", "rest-cli-test")
            .env("SHIFU_TMUX", self.root.join("tmux"))
            .env_remove("SHIFU_ID")
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn run(&self, args: &[&str]) -> String {
        let out = self.cli(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    /// The Stop hook of `name`, ending its turn on `said`: a new wait.
    fn stop(&self, name: &str, said: &str) {
        let mut child = self.cli(&["hook", "claude", "Stop"]).env("SHIFU_ID", name).stdin(Stdio::piped()).spawn().unwrap();
        let stdin = serde_json::json!({"session_id": format!("session-{name}"), "last_assistant_message": said});
        child.stdin.take().unwrap().write_all(stdin.to_string().as_bytes()).unwrap();
        assert!(child.wait_with_output().unwrap().status.success());
    }

    fn rows(&self) -> Vec<serde_json::Value> {
        serde_json::from_str(&self.run(&["status", "--json"])).unwrap()
    }
}

fn row<'a>(rows: &'a [serde_json::Value], name: &str) -> &'a serde_json::Value {
    rows.iter().find(|r| r["name"] == name).unwrap()
}

fn line_after<'a>(text: &'a str, heading: &str) -> &'a str {
    let at = text.lines().position(|l| l == heading).unwrap_or_else(|| panic!("no {heading} in {text}"));
    text.lines().nth(at + 1).unwrap()
}

/// The one test in this file: it points this process at the test's home, as the app is at its own.
#[test]
fn a_finished_turn_let_rest_is_idle_in_status_until_its_next_wait() {
    let home = Home::new("flow");
    // SAFETY: the only test of this process, and nothing else has started a thread that reads the environment.
    unsafe { std::env::set_var("SHIFU_HOME", &home.root) };
    let panes = shifu::tmux::parse_panes("%1 0 @1 0\n%2 0 @2 0\n");
    home.stop("claude-one", "Merged.");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    home.stop("claude-two", "Docs shipped.");
    let rows = home.rows();
    let wait = |rows: &[serde_json::Value], name: &str| row(rows, name)["wait_id"].as_str().unwrap().to_string();
    let done = wait(&rows, "claude-one");
    assert_eq!((row(&rows, "claude-one")["wait_kind"].as_str(), row(&rows, "claude-one").get("rested")), (Some("turn_done"), None));

    // Two finished turns: `jump` goes to the older one.
    let jumped = || fs::read_to_string(home.root.join("jumped")).unwrap();
    assert_eq!(home.run(&["jump"]), "");
    assert_eq!(jumped(), "@1\n");
    // A wait named for another conversation does not rest.
    assert_eq!(shifu::rest::let_rest("claude-two", &done, &panes).unwrap_err(), "stale_wait");
    assert!(!home.root.join("rested").exists());

    let record = fs::read(home.root.join("agents/claude-one.json")).unwrap();
    shifu::rest::let_rest("claude-one", &done, &panes).unwrap();
    assert_eq!(fs::read(home.root.join("agents/claude-one.json")).unwrap(), record, "the record, all an older Shifu reads, is as it was");
    let rows = home.rows();
    let one = row(&rows, "claude-one");
    assert_eq!((one["status"].as_str(), one["wait_kind"].as_str(), one["rested"].as_bool()), (Some("idle"), Some("none"), Some(true)));
    assert_eq!((one.get("wait_id"), one.get("waiting_for")), (None, None));
    assert_eq!(row(&rows, "claude-two")["status"], "needs_reply");
    let text = home.run(&["status"]);
    assert!(line_after(&text, "Needs reply (1)").ends_with("[claude-two]"), "{text}");
    assert!(line_after(&text, "Idle (1)").ends_with("[claude-one]"), "{text}");
    assert!(text.contains("Done, let it rest: its finished turn no longer waits for you"), "{text}");
    // `jump` passes over it now, though it finished first.
    assert_eq!(home.run(&["jump"]), "");
    assert_eq!(jumped(), "@1\n@2\n");
    // A question does not rest.
    home.stop("claude-two", "Ship the docs?");
    let question = wait(&home.rows(), "claude-two");
    assert_eq!(shifu::rest::let_rest("claude-two", &question, &panes).unwrap_err(), "stale_wait");

    // Its next turn ends: a new wait, shown as usual. The row drawn before it can no longer let it rest.
    home.stop("claude-one", "Tagged.");
    let rows = home.rows();
    assert_eq!((row(&rows, "claude-one")["status"].as_str(), row(&rows, "claude-one").get("rested")), (Some("needs_reply"), None));
    assert_ne!(wait(&rows, "claude-one"), done);
    assert_eq!(shifu::rest::let_rest("claude-one", &done, &panes).unwrap_err(), "stale_wait");
    assert_eq!(row(&home.rows(), "claude-one")["status"], "needs_reply");
}
