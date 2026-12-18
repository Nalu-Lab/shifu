//! A test that runs part of itself again in a child process, on a tmux socket and in a home it makes for that child
//! (`tests/memory.rs`, `tests/app_new_session.rs`), and the fake agents that child starts in its panes. The child and
//! its fake agents act only with a socket and in a home their own test made: run by hand, in a Shifu terminal say,
//! their environment could name the running Shifu's server and home, or someone's file (reviews of #478). No variable
//! names a file for them to write, and they write only new files.
#![allow(dead_code)] // each test binary uses only part of this

use super::test_dir::{self, ProcessGroups, TmuxServer};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The file the parent leaves in the home it makes for a child, naming the socket it chose for it, then the folder in
/// which that server's guard makes its folder ([`test_dir::base_for`]).
pub const NOTE: &str = "issued-socket";

/// What a test makes for a child that runs `test`: a new home in this process's test folder, the name of a tmux server,
/// `<prefix>-<pid>-<n>` (one of each per child, though tests run side by side), and the folder in which that server's
/// guard is to make its own folder ([`test_dir::base_for`]). The home is made here, never found, and holds the note
/// that names the socket and that folder ([`issued`]). The child is to be given `SHIFU_HOME`, `SHIFU_SOCKET` and that
/// folder as `TMUX_TMPDIR` ([`test_dir::base_env`]); it makes its server's guard itself, and reports the guard's folder
/// in the home ([`TmuxServer::for_child`]), where its parent then ends what a killed child left
/// ([`test_dir::end_reported`]).
pub fn issue(prefix: &str, test: &str) -> (PathBuf, String, PathBuf) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let socket = format!("{prefix}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let home = test_dir::root().join(format!("{socket}-{test}"));
    fs::create_dir(&home).unwrap_or_else(|e| panic!("could not make {}: {e}", home.display()));
    let base = test_dir::base_for(&socket);
    fs::write(home.join(NOTE), format!("{socket}\n{}", base.display())).unwrap();
    (home, socket, base)
}

/// [`issue`], for a test that starts the server in this process: the home, and the guard of the server, run by
/// `tmux`, whose folder is reported in the home ([`TmuxServer::report_to`]), as a child reports its own.
pub fn issue_server(prefix: &str, test: &str, tmux: PathBuf) -> (PathBuf, TmuxServer) {
    let (home, socket, base) = issue(prefix, test);
    let server = TmuxServer::new(tmux, socket);
    assert_eq!(server.tmpdir().parent(), Some(base.as_path()), "the server's folder was made elsewhere");
    server.report_to(&home).unwrap();
    (home, server)
}

/// What a test made for its child with [`issue`] (and the same `prefix`): the socket and the home, once all of these
/// hold: `SHIFU_SOCKET` is named as the test names them, after its own process id, which must be `parent` when given
/// (the child's own parent's); `SHIFU_HOME` is a folder, not a link, in that process's test folder; and the test's note
/// there names the same socket, and a folder:
///
/// - the child (`parent` given), which has yet to make its server's guard, makes it in that folder
///   ([`test_dir::base_for`]), as its parent expects;
/// - a fake agent in a pane (no `parent`: its own parent is the tmux server) has as `TMUX_TMPDIR` the server's folder
///   reported in the home, a guard's folder in that folder ([`test_dir::reported`]). The server passes its environment
///   on to its panes.
pub fn issued(prefix: &str, parent: Option<i32>) -> Result<(String, PathBuf), String> {
    let socket = std::env::var("SHIFU_SOCKET").map_err(|_| "SHIFU_SOCKET is not set".to_string())?;
    let home = PathBuf::from(std::env::var_os("SHIFU_HOME").ok_or("SHIFU_HOME is not set")?);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let maker = socket
        .strip_prefix(&format!("{prefix}-"))
        .and_then(|rest| rest.split_once('-'))
        .filter(|(pid, n)| digits(pid) && digits(n))
        .map(|(pid, _)| pid);
    let Some(maker) = maker.filter(|pid| parent.is_none_or(|parent| *pid == parent.to_string())) else {
        return Err(match parent {
            Some(parent) => format!("SHIFU_SOCKET={socket} is not a socket its parent (process {parent}) made"),
            None => format!("SHIFU_SOCKET={socket} is not a socket a test made"),
        });
    };
    let folder = fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir());
    if !folder || home.parent() != Some(test_dir::parent().join(maker).as_path()) {
        return Err(format!("SHIFU_HOME={} is not a folder in the test folder of process {maker}", home.display()));
    }
    let note = fs::read_to_string(home.join(NOTE)).unwrap_or_default();
    let Some(base) = note.split_once('\n').filter(|(named, _)| *named == socket).map(|(_, base)| PathBuf::from(base)) else {
        return Err(format!("SHIFU_HOME={} has no note from its test naming {socket}", home.display()));
    };
    if parent.is_some() {
        let here = test_dir::base_for(&socket);
        if here != base {
            return Err(format!("TMUX_TMPDIR leads to {}, not to {}, where its test expects {socket}'s folder", here.display(), base.display()));
        }
    } else {
        let reported = test_dir::reported(&home, &socket, &base)?;
        let tmpdir = std::env::var_os("TMUX_TMPDIR").map(PathBuf::from).ok_or("TMUX_TMPDIR is not set")?;
        if tmpdir != reported {
            return Err(format!("TMUX_TMPDIR={} is not the folder reported for {socket}", tmpdir.display()));
        }
    }
    Ok((socket, home))
}

/// The home of a fake agent `who` and its label, once both are as they must be: the home is one a test made for its
/// child ([`issued`]), and the label a plain part of a file name (letters, digits, `-`, `.` and `_`), which names the
/// files the fake agent writes there. Refuses otherwise, before the fake agent starts anything.
pub fn fake_agent_home(prefix: &str, who: &str, label: &OsStr) -> (PathBuf, String) {
    let plain = |l: &&str| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
    let Some(label) = label.to_str().filter(plain).map(str::to_owned) else {
        refuse(who, format!("its label {label:?} is not a plain name"))
    };
    let (_, home) = issued(prefix, None).unwrap_or_else(|why| refuse(who, why));
    (home, label)
}

pub fn refuse(who: &str, why: impl std::fmt::Display) -> ! {
    panic!("refusing to run {who}: {why}. It runs only in a pane of a test's own")
}

/// Writes `text` to `path` as a new file: one already there is not the test's, and is left as it is.
pub fn write_new(path: &Path, text: &str) {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap_or_else(|e| panic!("refusing to write {}: {e}", path.display()));
    std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
}

/// Runs the fake agent `test` straight from this test program, as anyone may run one test: from a cleared
/// environment with `env` added, and in `home`, its home. Returns how it ended and what it printed; `None` when it
/// still ran after ten seconds (a fake agent that runs sleeps for ten minutes), when it is ended. Whatever it started
/// is ended either way: it runs in a process group led by a process of this test's own, which keeps the group's id
/// until the group is ended.
pub fn run_fake_agent(test: &str, home: &Path, env: &[(&str, &OsStr)]) -> (Option<ExitStatus>, String) {
    use std::os::unix::process::CommandExt;
    let mut start = Command::new("/bin/sleep");
    let mut leader = super::clean_env(&mut start, home).arg("60").process_group(0).spawn().unwrap();
    let group = ProcessGroups::new();
    group.add(leader.id() as i32);
    let mut run = Command::new(std::env::current_exe().unwrap());
    super::clean_env(&mut run, home).current_dir(home).args(["--exact", test, "--nocapture"]).envs(env.iter().copied());
    let mut agent = run.process_group(leader.id() as i32).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let ended = loop {
        if let Some(status) = agent.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(group);
    let _ = leader.wait();
    (ended, report(&agent.wait_with_output().unwrap()))
}

/// What a test program printed.
pub fn report(out: &Output) -> String {
    format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The names in `dir`, sorted.
pub fn entries(dir: &Path) -> Vec<OsString> {
    let mut names: Vec<_> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name()).collect();
    names.sort();
    names
}
