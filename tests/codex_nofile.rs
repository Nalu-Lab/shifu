//! A tmux server keeps the limits it started with, even after its clients change.
#![cfg(target_os = "macos")]

mod common;

use common::test_dir::{TestDir, TmuxServer};
use shifu::agent::Kind;
use shifu::launch::{Permissions, agent_command, agent_command_with, resume_command, sh_quote};
use std::fs;
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::process::Command;
use std::time::{Duration, Instant};

const SHIFU: &str = env!("CARGO_BIN_EXE_shifu");

// Exercise real pipe creation and spawning without starting a model. Each completed turn
// leaves nine private pipe pairs open, just as live tool transports consume descriptors.
const CODEX: &str = r#"#!/usr/bin/python3 -I
import errno, os, resource, subprocess, sys
soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
print(soft, hard, sys.argv[1] if len(sys.argv) > 1 else "plain", flush=True)
if "-c" in sys.argv:
    assert sum("hooks." in arg for arg in sys.argv) == 7
    if sys.argv[1] == "resume":
        assert sys.argv[-1] == "saved id"
    def run(argv):
        try:
            subprocess.run(argv, input=b"{}", capture_output=True, check=True)
            return "ok"
        except OSError as err:
            if err.errno != errno.EMFILE: raise
            return "EMFILE"
    for turn in range(14):
        assert run(["/usr/bin/true"]) == "ok"
        for _ in range(9): os.pipe()
    print("hook", run([os.environ["TEST_SHIFU"], "hook", "codex", "SessionStart"]))
    print("exec", run(["/usr/bin/true"]))
print("done")
"#;

fn tmux(home: &TestDir, server: &TmuxServer) -> Command {
    let mut cmd = server.tmux();
    // tmux can take PATH from the client for each new pane.
    common::clean_env(&mut cmd, home);
    server.env(&mut cmd)
        .env("SHELL", "/bin/sh")
        .env("SHIFU_HOME", home.join("shifu"))
        .env("TEST_SHIFU", SHIFU)
        .env("PATH", format!("{}:/usr/bin:/bin", home.display()));
    cmd
}

fn server(soft: u64, hard: u64) -> (TestDir, TmuxServer) {
    let (home, server) = common::child::issue("shifu-nofile", "pane", shifu::tmux::find_tmux_bin());
    let codex = home.join("codex");
    fs::write(&codex, CODEX).unwrap();
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&codex, home.join("other-agent")).unwrap();
    let mut cmd = tmux(&home, &server);
    cmd.args(["-f", "/dev/null", "new-session", "-d", "-s", "seed", "/bin/sleep 90"]);
    // SAFETY: only setrlimit in the forked child. The test runner keeps its own limits.
    unsafe {
        cmd.pre_exec(move || {
            let limit = libc::rlimit { rlim_cur: soft, rlim_max: hard };
            if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
        });
    }
    checked(cmd);
    (home, server)
}

fn hard_limit() -> u64 {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: getrlimit writes a single rlimit into the provided storage.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
    limit.rlim_max
}

fn checked(mut cmd: Command) {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

fn probe(home: &TestDir, server: &TmuxServer, name: &str, launch: &str) -> String {
    let result = home.join(name);
    let mut cmd = tmux(home, server);
    cmd.args(["new-window", "-d", "-t", "=seed:", "-n", name])
        .arg(format!("{launch} >{} 2>&1", sh_quote(result.to_str().unwrap())));
    checked(cmd);
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let text = fs::read_to_string(&result).unwrap_or_default();
        if text.ends_with("done\n") {
            println!("{name}: {}", text.lines().collect::<Vec<_>>().join(", "));
            return text;
        }
        assert!(Instant::now() < end, "{name} probe did not finish: {text}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_low_limit_server_can_start_and_resume_independent_codex_panes() {
    let hard = hard_limit();
    if hard < 512 { return; } // Cannot exercise the post-256 workload on this host.
    let (home, server) = server(256, hard);
    let fresh = agent_command(Kind::Codex, "codex", SHIFU, "", &[], Permissions::Own);
    let resume = resume_command(Kind::Codex, "codex", SHIFU, "", Some("saved id"), &[], Permissions::Own);
    let plain = probe(&home, &server, "before", "codex");
    let new = probe(&home, &server, "new", &fresh);
    let reopened = probe(&home, &server, "resume", &resume);
    let other = probe(&home, &server, "independent", &fresh);
    let unrelated = agent_command_with(Kind::Other, "other-agent", SHIFU, "", &[], Permissions::Own, Some(&[]));
    assert_eq!(probe(&home, &server, "unrelated", &unrelated), plain);
    assert_eq!(probe(&home, &server, "after", "codex"), plain);
    assert_eq!(plain, format!("256 {hard} plain\ndone\n"));
    for (line, first) in [(new, "-c"), (reopened, "resume"), (other, "-c")] {
        assert_eq!(line, format!("{} {hard} {first}\nhook ok\nexec ok\ndone\n", hard.min(4096)));
    }
}

#[test]
fn codex_preserves_higher_limits_and_respects_the_hard_cap() {
    let host = hard_limit();
    for (soft, hard, expected) in [(256, 512, 512), (8192, 8192, 8192), (256, 256, 256)] {
        if host < hard { continue; }
        let (home, server) = server(soft, hard);
        let fresh = agent_command(Kind::Codex, "codex", SHIFU, "", &[], Permissions::Own);
        let new = probe(&home, &server, "limited", &fresh);
        let outcome = if expected == 256 { "EMFILE" } else { "ok" };
        assert_eq!(new, format!("{expected} {hard} -c\nhook {outcome}\nexec {outcome}\ndone\n"));
        assert_eq!(probe(&home, &server, "unrelated", "codex"), format!("{soft} {hard} plain\ndone\n"));
    }
}
