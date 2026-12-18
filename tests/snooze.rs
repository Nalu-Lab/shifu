//! "Not now" (decision queue step 5) through the real CLI: a snooze kept in the Shifu home is seen by `shifu status`
//! (text and `--json`) and `shifu jump`, and a new wait on the same conversation ends it. Only tmux is replaced.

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
            .map(|n| common::test_dir::root().join(format!("dq5-snooze-cli-{case}-{}-{nanos}-{n}", std::process::id())))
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
            .env("SHIFU_SOCKET", "dq5-snooze-test")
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

    fn record(&self, name: &str) -> shifu::agent::Agent {
        serde_json::from_slice(&fs::read(self.root.join(format!("agents/{name}.json"))).unwrap()).unwrap()
    }

    fn rows(&self) -> Vec<serde_json::Value> {
        serde_json::from_str(&self.run(&["status", "--json"])).unwrap()
    }
}

fn row<'a>(rows: &'a [serde_json::Value], name: &str) -> &'a serde_json::Value {
    rows.iter().find(|r| r["name"] == name).unwrap()
}

#[test]
fn a_snoozed_wait_leaves_jump_and_shows_as_snoozed_in_status_until_a_new_wait() {
    let home = Home::new("flow");
    // The older wait is the first `jump` would take.
    home.stop("claude-one", "Merge it?");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    home.stop("claude-two", "Ship the docs?");
    let rows = home.rows();
    let wait = row(&rows, "claude-one")["wait_id"].as_str().unwrap().to_string();
    assert_eq!(row(&rows, "claude-one").get("snoozed_until"), None);

    let now = shifu::agent::now_secs();
    shifu::snooze::set(&home.root, &home.record("claude-one"), &wait, now + 3600, now).unwrap();
    let rows = home.rows();
    assert_eq!(row(&rows, "claude-one")["status"], "needs_reply");
    assert_eq!(row(&rows, "claude-one")["snoozed_until"].as_u64(), Some(now + 3600));
    assert_eq!(row(&rows, "claude-two").get("snoozed_until"), None);
    let text = home.run(&["status"]);
    let snoozed = text.lines().position(|l| l.starts_with("Snoozed (1)")).unwrap_or_else(|| panic!("{text}"));
    assert!(text.lines().nth(snoozed + 1).unwrap().ends_with("[claude-one]"), "{text}");
    assert!(text.contains("Snoozed: back in Waiting for you in"), "{text}");
    assert!(text.lines().any(|l| l == "Needs reply (1)"), "{text}");

    // `jump` skips the snoozed wait for the other one; with that one snoozed too, nothing is waiting.
    let jumped = || fs::read_to_string(home.root.join("jumped")).unwrap_or_default();
    assert_eq!(home.run(&["jump"]), "");
    assert_eq!(jumped(), "@2\n");
    let other = row(&rows, "claude-two")["wait_id"].as_str().unwrap().to_string();
    shifu::snooze::set(&home.root, &home.record("claude-two"), &other, now + 3600, now).unwrap();
    assert_eq!(home.run(&["jump"]).trim(), "No agent is waiting for you");

    assert_eq!(jumped(), "@2\n");

    // A new wait on claude-one ends its snooze: it is waiting again, and `jump` goes to it.
    home.stop("claude-one", "And the tag?");
    let rows = home.rows();
    assert_ne!(row(&rows, "claude-one")["wait_id"].as_str(), Some(wait.as_str()));
    assert_eq!(row(&rows, "claude-one").get("snoozed_until"), None);
    assert_eq!(row(&rows, "claude-two")["snoozed_until"].as_u64(), Some(now + 3600));
    assert_eq!(home.run(&["jump"]), "");
    assert_eq!(jumped(), "@2\n@1\n");
    let text = home.run(&["status"]);
    assert!(text.lines().any(|l| l == "Needs reply (1)") && text.lines().any(|l| l == "Snoozed (1)"), "{text}");
}
