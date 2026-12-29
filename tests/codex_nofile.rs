//! A tmux server keeps the limits it started with, even after its clients change.
#![cfg(target_os = "macos")]

mod common;

use common::test_dir::{TestDir, TmuxServer};
use std::fs;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

const SHIFU: &str = env!("CARGO_BIN_EXE_shifu");

// No model. Each completed child leaves nine private pipe pairs open in the parent,
// just as live tool transports consume descriptors. Report through the private pane.
const CODEX: &str = r#"#!/usr/bin/python3 -I
import errno, json, os, resource, subprocess, sys
soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
print("NOFILE", soft, hard, flush=True)
if "-c" in sys.argv:
    assert os.environ["CODEX_HOME"] == os.path.expanduser("~/selected")
    assert sum(arg.startswith("hooks.") and "hook codex" in arg for arg in sys.argv) == 7
    saved = "0199a2b4-1111-7000-8000-00000000000" + ("2" if os.getcwd().endswith("second") else "1")
    if sys.argv[1] == "resume": assert sys.argv[-1] == saved
    print("resume" if sys.argv[1] == "resume" else "new", "token" if os.getenv("SHIFU_COMPUTER_TOKEN") else "no-token", os.getenv("TEST_COMPANION", "own"))
    def run(argv):
        try:
            subprocess.run(argv, input=json.dumps({"session_id":saved}).encode(), capture_output=True, check=True)
            return "ok"
        except OSError as err:
            if err.errno != errno.EMFILE: raise
            return "EMFILE"
    def hook(event):
        return run([os.environ["TEST_SHIFU"], "hook", "codex", event])
    for turn in range(14):
        assert run(["/usr/bin/true"]) == "ok"
        for _ in range(9): os.pipe()
    started = hook("SessionStart")
    print("hook", started)
    print("exec", run(["/usr/bin/true"]))
    if started == "ok":
        for event in ["UserPromptSubmit", "Stop", "SessionEnd"]: assert hook(event) == "ok"
print("done")
"#;

struct Fixture {
    home: TestDir,
    server: TmuxServer,
    desktop: bool,
}

impl Fixture {
    fn start(soft: u64, hard: u64, desktop: bool) -> Self {
        let (home, server) = common::child::issue("shifu-nofile", "pane", shifu::tmux::find_tmux_bin());
        common::write_script(&home.join("codex"), CODEX);
        std::os::unix::fs::symlink(home.join("codex"), home.join("other-agent")).unwrap();
        // A shell function can choose a different Codex home from the installed executable's default.
        fs::write(home.join(".zshenv"), "codex() { export CODEX_HOME=\"$HOME/selected\"; command codex \"$@\"; }\n").unwrap();
        // A separately configured companion may only understand the original two arguments.
        common::write_script(&home.join("companion"), r#"#!/bin/sh
if [ "$1" = _with-token ] && [ "$#" -ne 3 ]; then echo "unexpected launcher arguments"; exit 2; fi
export TEST_COMPANION=companion
exec "$TEST_SHIFU" "$@"
"#);
        let fixture = Self { home, server, desktop };
        let mut cmd = fixture.server.tmux();
        cmd.args(["-f", "/dev/null", "new-session", "-d", "-s", "seed", "/bin/sleep 90"]);
        // SAFETY: only setrlimit in the forked child. The test runner keeps its own limits.
        unsafe {
            cmd.pre_exec(move || {
                let limit = libc::rlimit { rlim_cur: soft, rlim_max: hard };
                if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
            });
        }
        fixture.run(cmd);
        fixture.tmux(&["set-option", "-gw", "remain-on-exit", "on"]);
        fixture
    }

    fn run(&self, mut cmd: Command) -> String {
        common::clean_env(&mut cmd, &self.home);
        // tmux can take PATH from the client for each new pane. Only the fixture supplies Codex.
        self.server.env(&mut cmd)
            .env("SHELL", "/bin/zsh").env("ZDOTDIR", self.home.path())
            .env("SHIFU_HOME", self.home.path()).env("SHIFU_SOCKET", self.server.name())
            .env("SHIFU_TMUX", shifu::tmux::find_tmux_bin())
            .env("SHIFU_COMPUTER_TEST_FIXED_HOME", self.home.join("fixed"))
            .env("TEST_SHIFU", SHIFU).env("PATH", format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", self.home.display()));
        if self.desktop {
            cmd.env("SHIFU_APP_SOCKET", self.server.name()).env("SHIFU_APP_SHIFU", self.home.join("companion"));
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn tmux(&self, args: &[&str]) -> String {
        let mut cmd = self.server.tmux();
        cmd.args(args);
        self.run(cmd)
    }

    fn result(&self, pane: &str) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        while self.tmux(&["display-message", "-p", "-t", pane, "#{pane_dead}"]) != "1" {
            assert!(Instant::now() < end, "{pane} did not exit");
            std::thread::sleep(Duration::from_millis(30));
        }
        // tmux's exit banner can push the first line into scrollback, including on resume.
        let screen = self.tmux(&["capture-pane", "-p", "-S", "-", "-t", pane]);
        let text = screen.rsplit_once("NOFILE ").and_then(|(_, run)| run.split_once("\ndone"))
            .unwrap_or_else(|| panic!("unfinished fixture: {screen}")).0;
        println!("{pane}: {}", text.lines().collect::<Vec<_>>().join(", "));
        text.to_owned()
    }

    fn open(&self, agent: &str, project: &str) -> String {
        let dir = self.home.join(project);
        fs::create_dir(&dir).unwrap();
        let mut cmd = Command::new(SHIFU);
        cmd.args(["new", agent]).arg(dir);
        self.run(cmd);
        self.result(&self.record(&format!("{agent}-{project}")).pane_id.unwrap())
    }

    fn record(&self, name: &str) -> shifu::agent::Agent {
        serde_json::from_slice(&fs::read(self.home.join(format!("agents/{name}.json"))).unwrap()).unwrap()
    }
}

fn hard_limit() -> u64 {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: getrlimit writes a single rlimit into the provided storage.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
    limit.rlim_max
}

#[test]
fn a_low_limit_server_can_start_and_resume_independent_codex_panes() {
    let hard = hard_limit();
    if hard < 512 { return; } // Cannot exercise the post-256 workload on this host.
    for desktop in [true, false] {
        // The desktop's panes start through the separately configured copy, on every start.
        let by = if desktop { "companion" } else { "own" };
        let expected = |phase: &str| format!("{} {hard}\n{phase} token {by}\nhook ok\nexec ok", hard.min(4096));
        let f = Fixture::start(256, hard, desktop);
        for (project, id) in [("first", "0199a2b4-1111-7000-8000-000000000001"), ("second", "0199a2b4-1111-7000-8000-000000000002")] {
            assert_eq!(f.open("codex", project), expected("new"));
            assert_eq!(f.record(&format!("codex-{project}")).session_id.as_deref(), Some(id));
        }
        let mut resume = Command::new(SHIFU);
        if !desktop { resume.arg("act"); }
        resume.args(["resume", "codex-first"]);
        f.run(resume);
        assert_eq!(f.result(&f.record("codex-first").pane_id.unwrap()), expected("resume"));
        assert_eq!(f.open("other-agent", "sibling"), format!("256 {hard}"));
    }
}

#[test]
fn codex_preserves_higher_limits_and_respects_the_hard_cap() {
    let host = hard_limit();
    for (soft, hard, expected) in [(256, 512, 512), (8192, 8192, 8192), (256, 256, 256)] {
        if host < hard { continue; }
        let f = Fixture::start(soft, hard, false);
        let outcome = if expected == 256 { "EMFILE" } else { "ok" };
        assert_eq!(f.open("codex", "first"), format!("{expected} {hard}\nnew token own\nhook {outcome}\nexec {outcome}"));
        assert_eq!(f.open("other-agent", "sibling"), format!("{soft} {hard}"));
    }
}

#[test]
fn the_limit_still_applies_if_no_launch_token_can_be_written() {
    if hard_limit() < 512 { return; }
    let f = Fixture::start(256, 512, true);
    fs::write(f.home.join("launch-tokens"), "occupied").unwrap();
    assert_eq!(f.open("codex", "first"), "512 512\nnew no-token own\nhook ok\nexec ok");
}
