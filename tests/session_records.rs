//! Records of live agents survive a tmux query that failed, and simultaneous launches each get their own name.
//! Only tmux is replaced: a script that answers like tmux and counts what it was asked.

mod common;

use shifu::{actions::{self, Action}, agent::{self, Agent, Kind}, app_session::{self, Config}, status::Status, tmux::Tmux};
use common::test_dir::{TestDir, TmuxServer};
use std::{fs, path::{Path, PathBuf}, process::Command};

const TEST: &str = "session_records";

fn config(home: &Path) -> Config {
    Config { home: home.to_path_buf(), socket: "isolated-test".into(), shifu_bin: env!("CARGO_BIN_EXE_shifu").into(), user_statusline: None }
}

fn live(home: &Path, name: &str, pane: &str) -> Agent {
    Agent {
        name: name.into(), kind: Kind::Claude, command: "claude".into(), cwd: home.to_string_lossy().into(), created_at: 100,
        status: Status::Running, status_since: 100, pane_id: Some(pane.into()), window_id: Some("@1".into()),
        session_id: Some("first-conversation".into()), last_message: None, waiting_for: None, approval: None,
        model: None, effort: None, label: None, turn_done: false, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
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
            let first = agent::load(&first.name).unwrap().unwrap();
            let err = app_session::create_agent(&cfg, "claude", project.to_str().unwrap(), None, None).unwrap_err();
            assert!(err.contains("could not list panes"), "{err}");
            assert_eq!(agent::load("claude-first").unwrap().unwrap(), first);
            assert_eq!(agent::list().0.len(), 1, "the failed launch left its record behind");
            // Resume of the live agent must not treat the unanswered query as "exited".
            let err = app_session::resume_agent(&cfg, "claude-first").unwrap_err();
            assert!(err.contains("could not list panes"), "{err}");
            assert_eq!(agent::load("claude-first").unwrap().unwrap(), first);
            assert!(!home.join("new-session.log").exists(), "a session was started");
            let close = actions::run(&Tmux::from_env(), &cfg.shifu_bin, Action::Close, &first.name, "@1");
            assert!(close.unwrap_err().contains("could not list panes"));
            assert_eq!(agent::load(&first.name).unwrap().unwrap(), first);
            assert!(app_session::kill_agent(&first.name).unwrap_err().contains("could not list panes"));
            assert_eq!(agent::load(&first.name).unwrap().unwrap(), first);
            assert!(!home.join("killed.log").exists());
        }
        // One failed query, then tmux answers again and lists the first agent's pane.
        "query-fails-once" => {
            agent::save(&first).unwrap();
            let first = agent::load(&first.name).unwrap().unwrap();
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
        "cli-cold-start" | "workbench-cold-start" => {
            let first = live(&home, "claude-first", "%2");
            agent::save(&first).unwrap();
            let first = agent::load(&first.name).unwrap().unwrap();
            let mut cli = Command::new(&cfg.shifu_bin);
            if name == "cli-cold-start" {
                cli.args(["new", "sh", project.to_str().unwrap()]);
            } else {
                // Exercise the workbench startup without attaching a foreground tmux client.
                cli.env("TMUX", "/tmp/isolated-test,1,0");
            }
            let out = cli.output().unwrap();
            assert!(out.status.success(), "{out:?}");
            let old = agent::load(&first.name).unwrap().unwrap();
            assert_eq!((old.pane_id, old.window_id, old.status), (None, None, Status::Exited));
            assert_eq!(old.session_id, first.session_id);
            if name == "cli-cold-start" {
                let new = agent::load("sh-proj").unwrap().unwrap();
                assert_eq!(new.pane_id.as_deref(), Some("%2"), "the new server reused the pane ID");
            }
        }
        "close-fails" => {
            agent::save(&first).unwrap();
            let first = agent::load(&first.name).unwrap().unwrap();
            fs::write(home.join("reject-close"), "").unwrap();
            let close = || actions::run(&Tmux::from_env(), &cfg.shifu_bin, Action::Close, &first.name, "@1");
            assert!(close().unwrap_err().contains("close failed"));
            assert_eq!(agent::load(&first.name).unwrap().unwrap(), first);
            assert!(app_session::kill_agent(&first.name).unwrap_err().contains("close failed"));
            assert_eq!(agent::load(&first.name).unwrap().unwrap(), first);
            fs::remove_file(home.join("reject-close")).unwrap();
            // Duplicate pane IDs can survive an upgrade from a previously affected release.
            let newer = live(&home, "claude-second", "%1");
            agent::save(&newer).unwrap();
            let newer = agent::load(&newer.name).unwrap().unwrap();
            assert!(close().unwrap_err().contains("multiple conversations"));
            assert!(!home.join("killed.log").exists());
            agent::remove(&newer.name).unwrap();
            close().unwrap();
            assert!(agent::load(&first.name).unwrap().is_none());
            agent::save(&first).unwrap();
            let first = agent::load(&first.name).unwrap().unwrap();
            app_session::kill_agent(&first.name).unwrap();
            assert!(agent::load(&first.name).unwrap().is_none());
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
            let (record, _launch) = agent::reserve(&[], "claude", &project, fresh).unwrap();
            assert_eq!(record.name, "claude-proj");
            // The name is already taken: the next reservation moves on.
            let (next, launch) = agent::reserve(&[], "claude", &project, fresh).unwrap();
            assert!(agent::launching(&next.name), "a held reservation reads as a launch in progress");
            drop(launch);
            assert!(!agent::launching(&next.name));
            assert_eq!(next.name, "claude-proj-2");
            // Someone else's successful start now owns claude-proj (a pane is recorded): release leaves it.
            let other = Agent { pane_id: Some("%7".into()), ..record.clone() };
            agent::save(&other).unwrap();
            let other = agent::load(&other.name).unwrap().unwrap();
            agent::release(&record).unwrap();
            assert_eq!(agent::load("claude-proj").unwrap(), Some(other));
            // Still this launch's own: released, though its name is not given out again yet (`agent::remove`).
            agent::release(&next).unwrap();
            assert_eq!(agent::load("claude-proj-2").unwrap(), None);
            assert_eq!(agent::reserve(&[], "claude", &project, fresh).unwrap().0.name, "claude-proj-3");
        }
        // A name that cannot be dated as just ended keeps its record, and so stays taken.
        "undatable" => {
            agent::save(&first).unwrap();
            fs::create_dir(home.join("agents/.launch-claude-first.lock")).unwrap();
            assert!(agent::remove(&first.name).is_err());
            assert!(agent::load(&first.name).unwrap().is_some());
        }
        "end" => app_session::kill_agent("claude-proj").unwrap(),
        // A launcher died after reserving its name, before tmux: Starting, no pane, nobody launching it.
        "abandoned" => {
            let left = Agent { name: "claude-left".into(), pane_id: None, window_id: None, status: Status::Starting, ..live(&home, "", "") };
            agent::save(&left).unwrap();
            let left = agent::load(&left.name).unwrap().unwrap();
            fs::write(home.join("agents/.launch-claude-left.lock"), "").unwrap(); // its lock file, no longer held
            assert!(agent::abandoned(&left));
            // Shown as exited in every status view, not only after a cold start.
            assert_eq!(left.effective_status(&Default::default()), Status::Exited);
            app_session::create_agent(&cfg, "claude", project.to_str().unwrap(), None, None).unwrap();
            let cleared = agent::load("claude-left").unwrap().unwrap();
            assert_eq!((cleared.pane_id, cleared.status), (None, Status::Exited));
            // Even without a cold start, Resume does not call it running.
            agent::save(&left).unwrap();
            app_session::resume_agent(&cfg, "claude-left").unwrap();
            assert!(agent::load("claude-left").unwrap().unwrap().pane_id.is_some());
        }
        // Resume `claude-proj` once its record exists, whatever it says then; report the outcome.
        "resume" => {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while agent::load("claude-proj").unwrap().is_none() {
                assert!(std::time::Instant::now() < deadline, "no record to resume");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let outcome = app_session::resume_agent(&cfg, "claude-proj");
            fs::write(home.join(format!("result-{}", std::process::id())), format!("{outcome:?}")).unwrap();
        }
        // Three launches of one agent: the one that waited is visible once it holds the lock, and a third waits.
        "launch-lock" => {
            use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
            use std::time::Duration;
            let wait = || std::thread::sleep(Duration::from_millis(300));
            let first = agent::Launch::begin("x").unwrap();
            let (b_got, b_holds) = (Arc::new(AtomicBool::new(false)), mpsc::channel::<()>());
            let b = { let got = b_got.clone(); let done = b_holds.1;
                std::thread::spawn(move || { let held = agent::Launch::begin("x").unwrap(); got.store(true, Ordering::SeqCst); done.recv().unwrap(); drop(held); }) };
            wait();
            assert!(!b_got.load(Ordering::SeqCst), "B got in while A held the launch");
            drop(first);
            wait();
            assert!(b_got.load(Ordering::SeqCst), "B never got the launch");
            assert!(agent::launching("x"), "B holds the launch but it does not show");
            let c_got = Arc::new(AtomicBool::new(false));
            let c = { let got = c_got.clone(); std::thread::spawn(move || { let _held = agent::Launch::begin("x").unwrap(); got.store(true, Ordering::SeqCst); }) };
            wait();
            assert!(!c_got.load(Ordering::SeqCst), "C got in while B held the launch");
            b_holds.0.send(()).unwrap();
            b.join().unwrap();
            c.join().unwrap();
            assert!(c_got.load(Ordering::SeqCst));
            assert!(!agent::launching("x"));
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
    if [ "$mode" = cold ]; then
      # A real server: none until a session exists, then one live pane per session.
      if [ -z "$(ls "$SHIFU_HOME/sessions")" ]; then
        # The launcher that holds this answer while another starts the server (see `cold_start_race`).
        if [ -n "$SHIFU_TEST_SLOW_PROBE" ]; then sleep "$SHIFU_TEST_SLOW_PROBE"; fi
        echo "no server running on /private/tmp/tmux-501/isolated-test" >&2; exit 1
      fi
      for s in "$SHIFU_HOME"/sessions/*; do cat "$s/pane"; done
      exit 0
    fi
    case "$mode" in
      fail) echo "server exited unexpectedly" >&2; exit 1 ;;
      fail-once) echo "%1 0 @1 0" > "$state"; echo "lost server" >&2; exit 1 ;;
      none) echo "no server running on /private/tmp/tmux-501/isolated-test" >&2; exit 1 ;;
      *) printf '%s\n' "$mode" ;;
    esac ;;
  *" has-session "*)
    if [ "$(cat "$state")" = cold ]; then [ -d "$SHIFU_HOME/sessions/shifu" ]; fi ;;
  *" new-session "*)
    session=""; prev=""
    for a do [ "$prev" = "-s" ] && session="$a"; prev="$a"; done
    sleep 0.2
    # The launch held just before its session exists (see `resume_waits_for_a_launch_in_progress`).
    if [ -n "$SHIFU_TEST_SLOW_NEW" ]; then sleep 0.8; fi
    mkdir "$SHIFU_HOME/sessions/$session" 2>/dev/null || { echo "duplicate session: $session" >&2; exit 1; }
    echo "$session" >> "$SHIFU_HOME/new-session.log"
    if [ "$(cat "$state")" = cold ]; then
      n=$(ls "$SHIFU_HOME/sessions" | wc -l | tr -d ' ')
      echo "%$n 0 @$n 0" > "$SHIFU_HOME/sessions/$session/pane"
      printf '%%%s @%s\n' "$n" "$n"
    else
      printf '%%new @new\n'
    fi ;;
  *" new-window "*)
    if [ "$(cat "$state")" = cold ]; then
      n=$(( $(ls "$SHIFU_HOME/sessions" | wc -l | tr -d ' ') + 1 ))
      mkdir "$SHIFU_HOME/sessions/window-$n"; echo "%$n 0 @$n 0" > "$SHIFU_HOME/sessions/window-$n/pane"
      printf '@%s %%%s\n' "$n" "$n"
    else
      printf '@7 %%7\n'
    fi ;;
  *" split-window "*)
    if [ -n "$SHIFU_TEST_SPLIT_FAILS" ]; then echo "create pane failed: pane too small" >&2; exit 1; fi ;;
  *" kill-pane "*|*" kill-session "*)
    if [ -e "$SHIFU_HOME/reject-close" ]; then echo "close failed" >&2; exit 1; fi
    echo "$*" >> "$SHIFU_HOME/killed.log"
    # As in tmux, the killed pane is no longer listed (one-pane servers here; `cold` lists its sessions).
    if [ "$(cat "$state")" != cold ]; then : > "$state"; fi ;;
  *" kill-window "*) echo "$*" >> "$SHIFU_HOME/killed.log" ;;
esac
"#;

/// The fake tmux, and the guard whose folder is the `TMUX_TMPDIR` of the children and of the CLI runs: there Shifu
/// keeps its start lock, under the name they use. The tmux is the script, so no server starts.
struct Fixture { root: PathBuf, tmux: PathBuf, server: TmuxServer }

impl Fixture {
    fn new(tag: &str) -> Fixture {
        let root = common::test_dir::root().join(format!("shifu-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let tmux = root.join("tmux");
        common::write_script(&tmux, FAKE_TMUX);
        let server = TmuxServer::new(shifu::tmux::find_tmux_bin(), "isolated-test");
        Fixture { root, tmux, server }
    }

    /// A new home for `scenario`, issued for the children (`test_dir::issue`) and removed when dropped.
    fn home(&self, scenario: &str, list_panes: &str) -> TestDir {
        let name = format!("{}-{scenario}", self.root.file_name().unwrap().to_string_lossy());
        let home = common::test_dir::issue(&name, &self.server).unwrap();
        fs::create_dir_all(home.join("sessions")).unwrap();
        fs::write(home.join("list-panes"), list_panes).unwrap();
        home
    }

    /// `command` with this fixture's tmux, in the guard's folder (`TMUX_TMPDIR`), with the variables of an enclosing
    /// tmux and of a conversation gone.
    fn env<'a>(&self, command: &'a mut Command, home: &Path) -> &'a mut Command {
        self.server.env(command).env("SHIFU_HOME", home).env("SHIFU_SOCKET", self.server.name())
            .env("SHIFU_TMUX", &self.tmux).env_remove("SHIFU_ID")
    }

    fn child(&self, scenario: &str, home: &Path) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        self.env(&mut cmd, home).args(["--exact", TEST, "--nocapture"]).env("SHIFU_TEST_SESSION_RECORDS", scenario);
        cmd
    }
}

impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); }
}

#[test]
fn session_records() {
    if let Ok(name) = std::env::var("SHIFU_TEST_SESSION_RECORDS") {
        // Only in the home its parent issued it: refused, before anything is written, otherwise (a run by hand, say,
        // where `SHIFU_HOME` names the running Shifu's home).
        // SAFETY: getppid cannot fail.
        common::test_dir::issued(unsafe { libc::getppid() }).unwrap_or_else(|why| panic!("refusing to run: {why}"));
        return scenario(&name);
    }
    let fx = Fixture::new("session-records");
    for (name, list_panes) in [
        ("query-fails", "fail"), ("query-fails-once", "fail-once"), ("no-server", "none"),
        ("cli-cold-start", "cold"), ("workbench-cold-start", "cold"), ("close-fails", "%1 0 @1 0"),
        ("release-own", ""), ("undatable", ""), ("abandoned", "cold"), ("launch-lock", ""),
    ] {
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

/// Two launches at once, right after the conversation in their folder ended: neither gets its name (#548), and they
/// still get two.
#[test]
fn concurrent_launches_pass_over_the_name_of_one_that_just_ended() {
    if std::env::var_os("SHIFU_TEST_SESSION_RECORDS").is_some() {
        return;
    }
    let fx = Fixture::new("launch-after-end");
    let home = fx.home("launch", "%0 0 @0 0");
    for (scenario, count) in [("launch", 1), ("end", 1), ("launch", 2)] {
        if scenario == "end" {
            // Launched days ago: only its end can make the name recent.
            let lock = fs::File::options().write(true).open(home.join("agents/.launch-claude-proj.lock")).unwrap();
            lock.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 24 * 3600)).unwrap();
        }
        let children: Vec<_> = (0..count).map(|_| {
            fx.child(scenario, &home).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap()
        }).collect();
        for child in children {
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{scenario}: {}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        }
    }
    let mut started: Vec<String> = fs::read_to_string(home.join("new-session.log")).unwrap().lines().map(String::from).collect();
    started.sort();
    assert_eq!(started, ["claude-proj", "claude-proj-2", "claude-proj-3"]);
}

/// Launcher A gets tmux's genuine "no server" answer and holds it while launcher B starts the server and records
/// its pane; then A goes on. A must not take B for lost (review #2, follow-up to item 1).
#[test]
fn cold_start_race() {
    if std::env::var_os("SHIFU_TEST_SESSION_RECORDS").is_some() {
        return;
    }
    let fx = Fixture::new("cold-start-race");
    let home = fx.home("launch", "cold");
    let mut slow = fx.child("launch", &home);
    let a = slow.env("SHIFU_TEST_SLOW_PROBE", "0.8").stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let b = fx.child("launch", &home).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    for child in [a, b] {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    let load = |name: &str| -> Agent { serde_json::from_str(&fs::read_to_string(home.join("agents").join(format!("{name}.json"))).unwrap()).unwrap() };
    for name in ["claude-proj", "claude-proj-2"] {
        let record = load(name);
        assert!(record.pane_id.is_some() && record.status != Status::Exited, "{name} was taken for lost: {record:?}");
    }
    assert_ne!(load("claude-proj").pane_id, load("claude-proj-2").pane_id);
}

/// `shifu new` whose window fails after its pane was recorded (the sidebar split): the window is rolled back and
/// so is the record (review #2, follow-up to item 2).
#[test]
fn cli_launch_that_fails_after_its_pane_leaves_no_record() {
    if std::env::var_os("SHIFU_TEST_SESSION_RECORDS").is_some() {
        return;
    }
    let fx = Fixture::new("cli-rollback");
    let home = fx.home("cli", "");
    let project = home.join("cat-demo");
    fs::create_dir_all(&project).unwrap();
    for _ in 0..2 {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_shifu"));
        let out = fx.env(&mut cli, &home)
            .args(["new", "sh", project.to_str().unwrap()])
            .env("SHIFU_TEST_SPLIT_FAILS", "1")
            .output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("split") || String::from_utf8_lossy(&out.stderr).contains("pane"), "{}", String::from_utf8_lossy(&out.stderr));
        let left: Vec<_> = fs::read_dir(home.join("agents")).unwrap().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json")).map(|e| e.file_name()).collect();
        assert!(left.is_empty(), "records left behind: {left:?}");
    }
    let killed = fs::read_to_string(home.join("killed.log")).unwrap();
    assert_eq!(killed.lines().count(), 2);
    assert!(killed.lines().all(|l| l.contains("@7")));
}

/// The same as `cold_start_race`, with the second launch made by `shifu new` (the CLI) on the same home and socket.
#[test]
fn cold_start_race_between_desktop_and_cli() {
    if std::env::var_os("SHIFU_TEST_SESSION_RECORDS").is_some() {
        return;
    }
    let fx = Fixture::new("cold-start-mixed");
    let home = fx.home("launch", "cold");
    let desktop = fx.child("launch", &home).env("SHIFU_TEST_SLOW_PROBE", "0.8")
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let mut cli = Command::new(env!("CARGO_BIN_EXE_shifu"));
    // The same start lock as the desktop's launch: the same home, server name and `TMUX_TMPDIR`.
    let cli = fx.env(&mut cli, &home)
        .args(["new", "sh", home.join("proj").to_str().unwrap()])
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    for child in [desktop, cli] {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    let load = |name: &str| -> Agent { serde_json::from_str(&fs::read_to_string(home.join("agents").join(format!("{name}.json"))).unwrap()).unwrap() };
    for name in ["claude-proj", "sh-proj"] {
        let record = load(name);
        assert!(record.pane_id.is_some() && record.status != Status::Exited, "{name} was taken for lost: {record:?}");
    }
}

fn results(home: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(home).unwrap().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("result-"))
        .map(|e| fs::read_to_string(e.path()).unwrap()).collect();
    found.sort();
    found
}

/// A create is held just before its session exists; a Resume of the same agent reads its Starting record and
/// looks at tmux (no server yet) meanwhile. Resume must wait for that launch and then see the agent running.
#[test]
fn resume_waits_for_a_launch_in_progress() {
    if std::env::var_os("SHIFU_TEST_SESSION_RECORDS").is_some() {
        return;
    }
    let fx = Fixture::new("resume-vs-create");
    let home = fx.home("launch", "cold");
    let create = fx.child("launch", &home).env("SHIFU_TEST_SLOW_NEW", "1")
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    // Resume's "no server" answer is held until well after the create has finished.
    let resume = fx.child("resume", &home).env("SHIFU_TEST_SLOW_PROBE", "2")
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    for child in [create, resume] {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    let outcomes = results(&home);
    assert!(outcomes.iter().any(|o| o.contains("still running")), "{outcomes:?}");
    let record: Agent = serde_json::from_str(&fs::read_to_string(home.join("agents/claude-proj.json")).unwrap()).unwrap();
    assert!(record.pane_id.is_some() && record.status != Status::Exited, "the live agent was overwritten: {record:?}");
    assert_eq!(fs::read_to_string(home.join("new-session.log")).unwrap().lines().count(), 1);
}

/// Two Resumes of one exited agent with no pane: the first is held just before its session exists. The second
/// must not take the first one's Starting record for abandoned and start it again.
#[test]
fn two_resumes_start_the_agent_once() {
    if std::env::var_os("SHIFU_TEST_SESSION_RECORDS").is_some() {
        return;
    }
    let fx = Fixture::new("resume-vs-resume");
    let home = fx.home("launch", "cold");
    fs::create_dir_all(home.join("agents")).unwrap();
    let exited = Agent { name: "claude-proj".into(), pane_id: None, window_id: None, status: Status::Exited, ..live(&home, "", "") };
    fs::write(home.join("agents/claude-proj.json"), serde_json::to_string(&exited).unwrap()).unwrap();
    let first = fx.child("resume", &home).env("SHIFU_TEST_SLOW_NEW", "1")
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let second = fx.child("resume", &home)
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    for child in [first, second] {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    let outcomes = results(&home);
    assert_eq!(outcomes.iter().filter(|o| *o == "Ok(())").count(), 1, "{outcomes:?}");
    assert!(outcomes.iter().any(|o| o.contains("still running")), "{outcomes:?}");
    let record: Agent = serde_json::from_str(&fs::read_to_string(home.join("agents/claude-proj.json")).unwrap()).unwrap();
    assert!(record.pane_id.is_some() && record.status != Status::Exited, "the live agent was overwritten: {record:?}");
    assert_eq!(fs::read_to_string(home.join("new-session.log")).unwrap().lines().count(), 1);
}

/// The child run by hand, not by its parent (#484): its environment could name the running Shifu's home, as a Shifu
/// terminal's does. It refuses before it writes anything there: here a home of the test's own, named by its real path,
/// with a file in it, both left as they were.
#[test]
fn the_child_run_by_hand_writes_nothing() {
    if std::env::var_os("SHIFU_TEST_SESSION_RECORDS").is_some() {
        return;
    }
    let dir = TestDir::new("session-records-by-hand");
    let user = dir.join("user");
    fs::create_dir(&user).unwrap();
    fs::create_dir(dir.join("home")).unwrap();
    let home = dir.join("home").canonicalize().unwrap();
    fs::write(home.join("sentinel"), "not the test's").unwrap();
    let before = common::child::entries(&home);
    let mut run = Command::new(std::env::current_exe().unwrap());
    let out = common::clean_env(&mut run, &user)
        .args(["--exact", TEST, "--nocapture"])
        .env("SHIFU_TEST_SESSION_RECORDS", "query-fails")
        .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "isolated-test").env("TMUX_TMPDIR", dir.path())
        .env("SHIFU_TMUX", "/does/not/exist")
        .output().unwrap();
    let report = common::child::report(&out);
    assert_eq!(fs::read_to_string(home.join("sentinel")).unwrap(), "not the test's", "{report}");
    assert_eq!(common::child::entries(&home), before, "it wrote in the home: {report}");
    assert!(!out.status.success() && report.contains("refusing"), "{report}");
}
