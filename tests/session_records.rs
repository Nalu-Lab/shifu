//! Records of live agents survive a tmux query that failed, and simultaneous launches each get their own name.
//! Only tmux is replaced: a script that answers like tmux and counts what it was asked.

use shifu::{agent::{self, Agent, Kind}, app_session::{self, Config}, status::Status};
use std::{fs, os::unix::fs::PermissionsExt, path::{Path, PathBuf}, process::Command};

const TEST: &str = "session_records";

fn config(home: &Path) -> Config {
    Config { home: home.to_path_buf(), socket: "isolated-test".into(), shifu_bin: env!("CARGO_BIN_EXE_shifu").into(), user_statusline: None }
}

fn live(home: &Path, name: &str, pane: &str) -> Agent {
    Agent {
        name: name.into(), kind: Kind::Claude, command: "claude".into(), cwd: home.to_string_lossy().into(), created_at: 100,
        status: Status::Running, status_since: 100, pane_id: Some(pane.into()), window_id: Some("@1".into()),
        session_id: Some("first-conversation".into()), last_message: None, waiting_for: None, approval: None,
        model: None, effort: None, label: None,
    }
}

/// One scenario, run in a child process with its own `SHIFU_HOME` and fake tmux.
fn scenario(name: &str) {
    let home = agent::shifu_home();
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let cfg = config(&home);
    let first = live(&home, "claude-first", "%1");
    match name {
        // list-panes fails every time with something other than "no server": nothing may be rewritten.
        "query-fails" => {
            agent::save(&first).unwrap();
            let err = app_session::create_agent(&cfg, "claude", project.to_str().unwrap(), None, None).unwrap_err();
            assert!(err.contains("could not list panes"), "{err}");
            assert_eq!(agent::load("claude-first").unwrap().unwrap(), first);
            assert_eq!(agent::list().0.len(), 1, "the failed launch left its record behind");
            // Resume of the live agent must not treat the unanswered query as "exited".
            let err = app_session::resume_agent(&cfg, "claude-first").unwrap_err();
            assert!(err.contains("could not list panes"), "{err}");
            assert_eq!(agent::load("claude-first").unwrap().unwrap(), first);
            assert!(!home.join("new-session.log").exists(), "a session was started");
        }
        // One failed query, then tmux answers again and lists the first agent's pane.
        "query-fails-once" => {
            agent::save(&first).unwrap();
            let second = app_session::create_agent(&cfg, "claude", project.to_str().unwrap(), None, None).unwrap();
            assert_eq!(agent::load("claude-first").unwrap().unwrap(), first);
            assert_eq!(agent::load(&second).unwrap().unwrap().pane_id.as_deref(), Some("%new"));
        }
        // tmux says no server runs: the old ids are stale and are cleared, as before.
        "no-server" => {
            agent::save(&first).unwrap();
            app_session::create_agent(&cfg, "claude", project.to_str().unwrap(), None, None).unwrap();
            let lost = agent::load("claude-first").unwrap().unwrap();
            assert_eq!((lost.pane_id, lost.status), (None, Status::Exited));
            assert_eq!(lost.session_id.as_deref(), Some("first-conversation"));
        }
        // Several launches at once in one folder (see `concurrent_launches_get_distinct_names`).
        "launch" => {
            let created = app_session::create_agent(&cfg, "claude", project.to_str().unwrap(), None, None);
            fs::write(home.join(format!("result-{}", std::process::id())), format!("{created:?}")).unwrap();
            created.unwrap();
        }
        // A failed launch takes back only its own reservation.
        "release-own" => {
            let fresh = |n: String| Agent { name: n, pane_id: None, window_id: None, ..live(&home, "", "") };
            let record = agent::reserve(&[], "claude", &project, fresh).unwrap();
            assert_eq!(record.name, "claude-proj");
            // The name is already taken: the next reservation moves on.
            let next = agent::reserve(&[], "claude", &project, fresh).unwrap();
            assert_eq!(next.name, "claude-proj-2");
            // Someone else's successful start now owns claude-proj (a pane is recorded): release leaves it.
            let other = Agent { pane_id: Some("%7".into()), ..record.clone() };
            agent::save(&other).unwrap();
            agent::release(&record).unwrap();
            assert_eq!(agent::load("claude-proj").unwrap(), Some(other));
            // Still this launch's own: released.
            agent::release(&next).unwrap();
            assert_eq!(agent::load("claude-proj-2").unwrap(), None);
        }
        other => panic!("unknown scenario {other}"),
    }
}

/// tmux stand-in. `list-panes` follows `$SHIFU_HOME/list-panes` (fail, fail-once, none, or a pane table);
/// `new-session` refuses a session name that already exists, like tmux, after a pause that lets launches overlap.
const FAKE_TMUX: &str = r#"#!/bin/sh
state="$SHIFU_HOME/list-panes"
case " $* " in
  *" list-panes "*)
    mode=$(cat "$state" 2>/dev/null)
    case "$mode" in
      fail) echo "server exited unexpectedly" >&2; exit 1 ;;
      fail-once) echo "%1 0 @1 0" > "$state"; echo "lost server" >&2; exit 1 ;;
      none) echo "no server running on /private/tmp/tmux-501/isolated-test" >&2; exit 1 ;;
      *) printf '%s\n' "$mode" ;;
    esac ;;
  *" new-session "*)
    session=""; prev=""
    for a do [ "$prev" = "-s" ] && session="$a"; prev="$a"; done
    sleep 0.2
    mkdir "$SHIFU_HOME/sessions/$session" 2>/dev/null || { echo "duplicate session: $session" >&2; exit 1; }
    echo "$session" >> "$SHIFU_HOME/new-session.log"
    printf '%%new @new\n' ;;
esac
"#;

struct Fixture { root: PathBuf, tmux: PathBuf }

impl Fixture {
    fn new(tag: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("shifu-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let tmux = root.join("tmux");
        fs::write(&tmux, FAKE_TMUX).unwrap();
        fs::set_permissions(&tmux, fs::Permissions::from_mode(0o755)).unwrap();
        Fixture { root, tmux }
    }

    fn home(&self, scenario: &str, list_panes: &str) -> PathBuf {
        let home = self.root.join(scenario);
        fs::create_dir_all(home.join("sessions")).unwrap();
        fs::write(home.join("list-panes"), list_panes).unwrap();
        home
    }

    fn child(&self, scenario: &str, home: &Path) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", TEST, "--nocapture"])
            .env("SHIFU_TEST_SESSION_RECORDS", scenario).env("SHIFU_HOME", home).env("SHIFU_SOCKET", "isolated-test")
            .env("SHIFU_TMUX", &self.tmux).env_remove("TMUX").env_remove("TMUX_PANE").env_remove("SHIFU_ID");
        cmd
    }
}

impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); }
}

#[test]
fn session_records() {
    if let Ok(name) = std::env::var("SHIFU_TEST_SESSION_RECORDS") {
        return scenario(&name);
    }
    let fx = Fixture::new("session-records");
    for (name, list_panes) in [("query-fails", "fail"), ("query-fails-once", "fail-once"), ("no-server", "none"), ("release-own", "")] {
        let home = fx.home(name, list_panes);
        let out = fx.child(name, &home).output().unwrap();
        assert!(out.status.success(), "{name}: {}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn concurrent_launches_get_distinct_names() {
    if std::env::var_os("SHIFU_TEST_SESSION_RECORDS").is_some() {
        return;
    }
    let fx = Fixture::new("concurrent-launch");
    let home = fx.home("launch", "%0 0 @0 0");
    let children: Vec<_> = (0..4).map(|_| {
        let mut cmd = fx.child("launch", &home);
        cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap()
    }).collect();
    for child in children {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    let mut started: Vec<String> = fs::read_to_string(home.join("new-session.log")).unwrap().lines().map(String::from).collect();
    started.sort();
    assert_eq!(started, ["claude-proj", "claude-proj-2", "claude-proj-3", "claude-proj-4"]);
    // Every started session still has its record, with the pane it was given.
    let records: Vec<Agent> = fs::read_dir(home.join("agents")).unwrap().flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .map(|e| serde_json::from_str(&fs::read_to_string(e.path()).unwrap()).unwrap()).collect();
    assert_eq!(records.len(), 4);
    assert!(records.iter().all(|r| r.pane_id.as_deref() == Some("%new")));
}
