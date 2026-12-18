//! The tests' own folders and tmux servers do not outlive them (issue #469): tens of thousands of test homes had
//! piled up in the Mac's temporary folder, and thousands of tmux sockets in `/tmp/tmux-<uid>`.
mod common;

use common::test_dir::{self, Group, ProcessGroups, TestDir, TmuxServer};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

const CHILD: &str = "SHIFU_TEST_DIRS_CHILD";

/// Run as a child of `a_test_process_removes_its_folder_when_it_exits` only.
#[test]
fn child_writes_test_folders_and_fails() {
    let Some(mode) = std::env::var_os(CHILD) else { return };
    let kept = test_dir::root().join("a-home-nobody-removes");
    fs::create_dir_all(kept.join("agents")).unwrap();
    fs::write(kept.join("agents/a.json"), "{}").unwrap();
    // As a test stopped halfway can leave one: a folder nobody can look into.
    lock(&kept.join("agents"));
    let guarded = TestDir::new("guarded");
    fs::write(guarded.join("f"), "x").unwrap();
    println!("ROOT={}", test_dir::root().display());
    println!("GUARDED={}", guarded.display());
    if mode == "panic" {
        panic!("this child fails on purpose");
    }
}

fn run_child(mode: &str) -> (std::process::Output, PathBuf, PathBuf) {
    let home = TestDir::new("child-home");
    let mut child = Command::new(std::env::current_exe().unwrap());
    let out = common::clean_env(&mut child, &home)
        .args(["--exact", "child_writes_test_folders_and_fails", "--nocapture", "--test-threads=1"])
        .env(CHILD, mode)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = |key: &str| PathBuf::from(stdout.lines().find_map(|l| l.split_once(key).map(|(_, rest)| rest)).unwrap_or_else(|| panic!("no {key} in {stdout}")));
    let (root, guarded) = (line("ROOT="), line("GUARDED="));
    (out, root, guarded)
}

/// Takes away all access to a folder, as `first_cli_minutes.rs` does to an agents folder while it runs.
fn lock(dir: &Path) {
    fs::set_permissions(dir, fs::Permissions::from_mode(0o000)).unwrap();
}

/// A test process removes its whole folder when it exits, whether its tests passed or one panicked, and also a
/// folder in it that was left without access; and that folder is in `<temp>/shifu-tests`, not loose in the
/// temporary folder.
#[test]
fn a_test_process_removes_its_folder_when_it_exits() {
    for mode in ["pass", "panic"] {
        let (out, root, guarded) = run_child(mode);
        assert_eq!(out.status.success(), mode == "pass", "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(root.parent(), Some(test_dir::parent().as_path()), "{}", root.display());
        assert!(guarded.starts_with(&root), "{}", guarded.display());
        assert!(!root.exists(), "{mode}: {} was left behind", root.display());
        assert!(!guarded.exists(), "{mode}: {} was left behind", guarded.display());
    }
}

/// A guard removes its folder as soon as it is dropped, also while a test unwinds from a panic.
#[test]
fn a_test_folder_is_removed_when_dropped_or_unwound() {
    let dir = TestDir::new("dropped");
    fs::create_dir_all(dir.join("a/b")).unwrap();
    let path = dir.to_path_buf();
    drop(dir);
    assert!(!path.exists());

    let seen = std::panic::catch_unwind(|| {
        let dir = TestDir::new("unwound");
        fs::write(dir.join("f"), "x").unwrap();
        std::panic::panic_any(dir.to_path_buf());
    })
    .unwrap_err();
    let path = seen.downcast::<PathBuf>().unwrap();
    assert!(path.starts_with(test_dir::root()));
    assert!(!path.exists(), "{} was left behind by a panicking test", path.display());
}

/// The start-up sweep removes, in its own parent only, the folder of a test process that is gone and a day old;
/// nothing that is recent, belongs to a running process, is not named like a process's folder, is a link, or was not
/// made by the tests (it has no mark).
#[test]
fn the_sweep_removes_only_old_folders_of_gone_test_processes() {
    let parent = TestDir::new("sweep-parent");
    let outside = TestDir::new("sweep-outside");
    fs::write(outside.join("keep"), "x").unwrap();
    // Distinct ids of processes that are gone (ids are handed out in order, so they are asked for, not guessed).
    let mut taken = std::collections::HashSet::new();
    let mut gone = || loop {
        let pid = gone_pid();
        if taken.insert(pid) {
            break pid.to_string();
        }
    };
    let make = |name: &str| {
        let p = parent.join(name);
        fs::create_dir_all(p.join("inner")).unwrap();
        fs::write(p.join("inner/f"), "x").unwrap();
        fs::write(p.join(test_dir::MARK), "").unwrap();
        p
    };
    let dead = make(&gone());
    let running = make(&std::process::id().to_string());
    let other = make("shifu-guide-hook-1");
    // Named like a gone process's folder, but not made by the tests.
    let unmarked = make(&gone());
    fs::remove_file(unmarked.join(test_dir::MARK)).unwrap();
    let link = parent.join(gone());
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    let file = parent.join(gone());
    fs::write(&file, "x").unwrap();
    // A link inside a removed folder is removed, never followed.
    std::os::unix::fs::symlink(outside.path(), dead.join("inner/out")).unwrap();

    assert!(test_dir::sweep(&parent, SystemTime::now()).is_empty(), "nothing is a day old yet");
    let later = SystemTime::now() + test_dir::STALE_AFTER + Duration::from_secs(60);
    assert_eq!(test_dir::sweep(&parent, later), vec![dead.clone()]);
    assert!(!dead.exists());
    for kept in [&running, &other, &link, &file, &unmarked] {
        assert!(fs::symlink_metadata(kept).is_ok(), "{} was removed", kept.display());
    }
    assert!(outside.join("keep").exists(), "the sweep followed a link");
}

/// A folder that a test left without access, deep in its own, is removed all the same: when its guard is dropped,
/// and by the sweep.
#[test]
fn a_folder_left_without_access_is_removed_too() {
    let fill = |dir: &Path| {
        let agents = dir.join("agents");
        fs::create_dir_all(agents.join("deep")).unwrap();
        fs::write(agents.join("deep/f"), "x").unwrap();
        lock(&agents);
    };
    let dir = TestDir::new("locked");
    fill(&dir);
    let path = dir.to_path_buf();
    drop(dir);
    assert!(fs::symlink_metadata(&path).is_err(), "{} was left behind", path.display());

    let parent = TestDir::new("sweep-locked");
    let dead = parent.join(gone_pid().to_string());
    fill(&dead);
    fs::write(dead.join(test_dir::MARK), "").unwrap();
    let later = SystemTime::now() + test_dir::STALE_AFTER + Duration::from_secs(60);
    assert_eq!(test_dir::sweep(&parent, later), vec![dead.clone()]);
    assert!(fs::symlink_metadata(&dead).is_err(), "{} was left behind", dead.display());
}

/// A removal cut short keeps the folder's mark until the rest is gone, so that a later sweep still knows the folder is
/// the tests' own. Here a file the removal cannot delete (made immutable with `chflags uchg`) cuts it short; on APFS
/// the mark is listed before it, so a removal in listing order would take the mark first.
#[cfg(target_os = "macos")]
#[test]
fn a_removal_cut_short_keeps_the_mark() {
    let parent = TestDir::new("sweep-cut-short");
    let dead = parent.join(gone_pid().to_string());
    fs::create_dir(&dead).unwrap();
    fs::write(dead.join(test_dir::MARK), "").unwrap();
    let stuck = dead.join("stuck");
    fs::write(&stuck, "x").unwrap();
    let flags = |flag: &str| Command::new("/usr/bin/chflags").arg(flag).arg(&stuck).status().is_ok_and(|s| s.success());
    assert!(flags("uchg"));
    let later = SystemTime::now() + test_dir::STALE_AFTER + Duration::from_secs(60);
    let removed = test_dir::sweep(&parent, later);
    let marked = dead.join(test_dir::MARK).exists();
    assert!(flags("nouchg"));
    assert!(removed.is_empty(), "{removed:?}");
    assert!(marked, "the mark went before the rest of the folder");
    assert_eq!(test_dir::sweep(&parent, later), vec![dead.clone()], "the next sweep removes it");
}

/// The id of a process that has exited (and been reaped), so no process has it for now.
fn gone_pid() -> u32 {
    let mut child = Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

/// A tmux server a test starts is stopped when its guard is dropped, and its folder, with the socket that tmux itself
/// leaves behind and Shifu's start lock beside it, is removed.
#[test]
fn a_tmux_server_is_stopped_and_its_socket_removed() {
    let server = TmuxServer::new(shifu::tmux::find_tmux_bin(), format!("shifu-test-dirs-{}", std::process::id()));
    let home = TestDir::new("stopped-server");
    if start_server(&server, &home).is_none() {
        eprintln!("tmux is not available; skipping");
        return;
    }
    let (socket, dir) = (server.socket_path(), server.tmpdir().to_path_buf());
    assert!(socket.exists(), "{}", socket.display());
    let lock = socket.with_file_name(format!("{}.shifu-start.lock", server.name()));
    fs::OpenOptions::new().write(true).create_new(true).open(&lock).unwrap();
    let pid = server_pid(&server);
    drop(server);
    // By its process, not by asking tmux: once the socket is gone, tmux cannot tell a stopped server from a lost one.
    assert!(!running(pid), "the server still runs");
    assert!(!socket.exists() && !lock.exists() && !dir.exists(), "{} was left behind", dir.display());
}

/// A guard whose tmux cannot stop the server (here a tmux that always fails) leaves the socket in place, with its
/// folder, so that the running server can still be reached and stopped.
#[test]
fn a_tmux_server_that_did_not_stop_keeps_its_socket() {
    let tmux = shifu::tmux::find_tmux_bin();
    let failing = TmuxServer::new("false", format!("shifu-test-dirs-kept-{}", std::process::id()));
    // What the test stops itself afterwards, however it ends: the server in the folder the failing guard made.
    struct Stop(PathBuf, String, PathBuf);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = Command::new(&self.0).env("TMUX_TMPDIR", &self.2).args(["-L", &self.1, "kill-server"]).output();
            let _ = test_dir::remove_tree(&self.2);
        }
    }
    let stop = Stop(tmux.clone(), failing.name().to_string(), failing.tmpdir().to_path_buf());
    let real = || {
        let mut command = Command::new(&tmux);
        failing.env(&mut command).arg("-L").arg(failing.name());
        command
    };
    let home = TestDir::new("kept-server");
    let mut start = real();
    common::clean_env(&mut start, &home);
    let started = failing.env(&mut start).args(["-f", "/dev/null", "new-session", "-d", "-s", "keep", "sleep 600"]).output();
    if !started.is_ok_and(|o| o.status.success()) {
        eprintln!("tmux is not available; skipping");
        return;
    }
    let pid: i32 = String::from_utf8_lossy(&real().args(["display-message", "-p", "#{pid}"]).output().unwrap().stdout).trim().parse().unwrap();
    let socket = failing.socket_path();
    drop(failing);
    assert!(running(pid), "the server stopped without being asked to");
    assert!(socket.exists(), "the socket of a running server was removed");
    drop(stop);
    assert!(!running(pid), "the server still runs");
}

/// Run as a child of `a_tmux_server_guard_acts_only_in_its_own_folder` only: with whatever `TMUX_TMPDIR` its parent
/// gives it, as one inherited from whoever runs the tests, it guards and starts a server of the name its parent gives
/// it, which must be in the guard's own folder, made in the folder its parent expects, and ends it.
#[test]
fn child_guards_a_server_of_its_own() {
    let Some(name) = std::env::var_os(GUARD_CHILD) else { return };
    let server = TmuxServer::new(shifu::tmux::find_tmux_bin(), name.to_string_lossy());
    let expected = std::env::var_os(GUARD_BASE).map(PathBuf::from);
    assert_eq!(server.tmpdir().parent(), expected.as_deref(), "the guard's folder was made somewhere else");
    let home = TestDir::new("guarded-server");
    let pane = start_server(&server, &home).expect("the server did not start");
    let socket = String::from_utf8_lossy(&server.tmux().args(["display-message", "-p", "#{socket_path}"]).output().unwrap().stdout).trim().to_string();
    assert_eq!(Path::new(&socket), server.socket_path());
    assert!(server.socket_path().starts_with(server.tmpdir()));
    let (pid, dir) = (server_pid(&server), server.tmpdir().to_path_buf());
    drop(server);
    assert!(!running(pid) && !running(pane) && !dir.exists());
}

const GUARD_CHILD: &str = "SHIFU_TEST_DIRS_GUARD_CHILD";
const GUARD_BASE: &str = "SHIFU_TEST_DIRS_GUARD_BASE";

/// A guard acts only on the server in its own folder (reviews of #478): never on a server of the same name elsewhere
/// (here a disposable server of this test's own, in another guard's folder, stands in for someone else's), whether
/// the guard is made in this process or in a child whose inherited `TMUX_TMPDIR` names that server's folder, a plain
/// folder in it, a folder that is missing (with which tmux would fall back to `/tmp`), or one whose path is too long
/// for a socket. That server, its session and the process in its pane are left as they were. The guard's new folder
/// is made in the inherited folder when it can be (as under `isolated-test.sh`, whose clean-up then reaches it); in
/// the folder a guard's folder is in; and otherwise in `/tmp`.
#[test]
fn a_tmux_server_guard_acts_only_in_its_own_folder() {
    let name = format!("shifu-td-same-{}", std::process::id());
    let bystander = TmuxServer::new(shifu::tmux::find_tmux_bin(), name.clone());
    let home = TestDir::new("same-name");
    let Some(pane) = start_server(&bystander, &home) else {
        eprintln!("tmux is not available; skipping");
        return;
    };
    let pid = server_pid(&bystander);
    let untouched = |when: &str| {
        // SAFETY: signal 0 only checks that the process exists.
        let alive = |pid: i32| unsafe { libc::kill(pid, 0) == 0 };
        assert!(alive(pid) && alive(pane), "{when}: the server or the process in its pane was ended");
        let sessions = bystander.tmux().args(["list-sessions", "-F", "#{session_name}"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&sessions.stdout).trim(), "keep", "{when}");
    };
    let other = TmuxServer::new(shifu::tmux::find_tmux_bin(), name.clone());
    assert!(other.tmpdir() != bystander.tmpdir() && other.socket_path().starts_with(other.tmpdir()));
    drop(other);
    untouched("a guard of the same name");
    let tmp = Path::new("/tmp").canonicalize().unwrap();
    // A plain folder of this test's own: the guard's folder is made in it when a socket below it is short enough.
    let plain = bystander.tmpdir().join("b");
    fs::create_dir(&plain).unwrap();
    // SAFETY: getuid cannot fail.
    let below = format!("/shifu-t.XXXXXX/tmux-{}/{name}", unsafe { libc::getuid() }).len();
    let plain_base = if plain.as_os_str().len() + below <= test_dir::SOCKET_PATH_MAX { plain.clone() } else { tmp.clone() };
    // Too long for a socket below it, whatever the temporary folder.
    let long = home.join("l".repeat(110));
    fs::create_dir(&long).unwrap();
    let cases = [
        (bystander.tmpdir().to_path_buf(), bystander.tmpdir().parent().unwrap().to_path_buf()),
        (plain.clone(), plain_base),
        (home.join("missing"), tmp.clone()),
        (long, tmp),
    ];
    for (inherited, base) in cases {
        let mut child = Command::new(std::env::current_exe().unwrap());
        let out = common::clean_env(&mut child, &home)
            .args(["--exact", "child_guards_a_server_of_its_own", "--nocapture"])
            .env("TMUX_TMPDIR", &inherited)
            .env(GUARD_CHILD, &name)
            .env(GUARD_BASE, &base)
            .output()
            .unwrap();
        let report = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        untouched(&format!("a child given TMUX_TMPDIR={}: {report}", inherited.display()));
        assert!(out.status.success() && report.contains("1 passed"), "{report}");
    }
    let dir = bystander.tmpdir().to_path_buf();
    drop(bystander);
    assert!(!running(pid) && !dir.exists(), "the test's own server was not ended");
}

/// A guard is refused, before anything is made or armed, for a name that is not one plain name (sixth independent
/// review of #478): a traversal or an absolute path would lead tmux and the guard to another folder's server and start
/// lock. A disposable server of this test's own, with its start lock beside its socket, stands in for someone else's:
/// the server, the process in its pane, its session and the lock are left as they were.
#[test]
fn a_tmux_server_guard_is_refused_a_name_that_is_not_one_plain_name() {
    use std::io::Write;
    let tmux = shifu::tmux::find_tmux_bin();
    let name = format!("shifu-td-refused-{}", std::process::id());
    let bystander = TmuxServer::new(tmux.clone(), name.clone());
    let home = TestDir::new("refused");
    let Some(pane) = start_server(&bystander, &home) else {
        eprintln!("tmux is not available; skipping");
        return;
    };
    let pid = server_pid(&bystander);
    fs::OpenOptions::new().write(true).create_new(true).open(bystander.lock_path()).unwrap().write_all(b"not the guard's").unwrap();
    let bystander_folder = bystander.tmpdir().file_name().unwrap().to_string_lossy().into_owned();
    // SAFETY: getuid cannot fail.
    let traversal = format!("../../{bystander_folder}/tmux-{}/{name}", unsafe { libc::getuid() });
    let absolute = bystander.socket_path().to_string_lossy().into_owned();
    let long = "x".repeat(test_dir::NAME_MAX + 1);
    for bad in [traversal.as_str(), absolute.as_str(), "..", ".", "", "a/b", "a b", long.as_str()] {
        assert!(TmuxServer::try_new(tmux.clone(), bad).is_err(), "a guard was made for {bad:?}");
        assert!(TmuxServer::for_child(tmux.clone(), bad, &home).is_err(), "a child's guard was made for {bad:?}");
    }
    assert_eq!(fs::read_dir(&home).unwrap().count(), 0, "a refused guard reported a folder");
    // SAFETY: signal 0 only checks that the process exists.
    let alive = |pid: i32| unsafe { libc::kill(pid, 0) == 0 };
    assert!(alive(pid) && alive(pane), "the server or the process in its pane was ended");
    let sessions = bystander.tmux().args(["list-sessions", "-F", "#{session_name}"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&sessions.stdout).trim(), "keep");
    assert_eq!(fs::read_to_string(bystander.lock_path()).ok().as_deref(), Some("not the guard's"), "the start lock was changed or removed");
    let dir = bystander.tmpdir().to_path_buf();
    drop(bystander);
    assert!(!running(pid) && !dir.exists(), "the test's own server was not ended");
}

/// Run as a child of `a_child_pointed_at_another_servers_folder_leaves_it_alone` only: pointed (`TMUX_TMPDIR`) at
/// another server's folder, it guards and starts the server its parent names, in a folder of its own beside that one,
/// which it reports in the home its parent made, then passes or is killed, as its parent says.
#[test]
fn child_reports_a_server_of_its_own() {
    let Some(end) = std::env::var_os(POINTED_CHILD) else { return };
    let tmux = shifu::tmux::find_tmux_bin();
    let server = TmuxServer::for_child(tmux, std::env::var("SHIFU_SOCKET").unwrap(), &test_dir::child_home().unwrap()).unwrap();
    let base = PathBuf::from(std::env::var_os(GUARD_BASE).unwrap());
    assert_eq!(server.tmpdir().parent(), Some(base.as_path()), "the guard's folder was made somewhere else");
    assert_eq!(std::env::var_os("TMUX_TMPDIR").as_deref(), Some(server.tmpdir().as_os_str()), "TMUX_TMPDIR is not the guard's folder");
    let home = test_dir::child_home().unwrap();
    assert_eq!(test_dir::reported(&home, server.name(), &base).as_deref(), Ok(server.tmpdir()), "the folder was not reported");
    let pane = start_server(&server, Path::new(&std::env::var_os("HOME").unwrap())).expect("the server did not start");
    let socket = String::from_utf8_lossy(&server.tmux().args(["display-message", "-p", "#{socket_path}"]).output().unwrap().stdout).trim().to_string();
    assert_eq!(Path::new(&socket), server.socket_path());
    println!("LEFT {} {pane}", server_pid(&server));
    if end == "kill" {
        // SAFETY: ends this process, as a test run killed outright ends; its guard never runs.
        unsafe { libc::kill(std::process::id() as i32, libc::SIGKILL) };
    }
}

const POINTED_CHILD: &str = "SHIFU_TEST_DIRS_POINTED_CHILD";

/// A child test process makes its server's guard in a folder of its own, and acts nowhere else (eighth independent
/// review of #478): pointed at another server's folder, with a server name that differs from that server's only in
/// case (which a filesystem that ignores case resolves to the same socket and locks), it leaves that server, its
/// pane, its session, and the files and link beside its socket (named after it in other cases) as they were, whether
/// it passes (its own guard ends its server) or is killed (its parent ends the server it reported). And the parent
/// acts only on a report that names a guard's folder in the folder it expects, holding nothing but the reported
/// server's own socket and locks: a report naming the other server's folder, a folder elsewhere or one others can
/// open, or one that is a link or names no plain server, is refused and left alone.
#[test]
fn a_child_pointed_at_another_servers_folder_leaves_it_alone() {
    use std::io::Write;
    use std::os::unix::process::ExitStatusExt;
    let tmux = shifu::tmux::find_tmux_bin();
    let pid = std::process::id();
    let bystander = TmuxServer::new(tmux.clone(), format!("Work-{pid}"));
    let home = TestDir::new("pointed");
    let Some(pane) = start_server(&bystander, &home) else {
        eprintln!("tmux is not available; skipping");
        return;
    };
    let server = server_pid(&bystander);
    let sockets = bystander.socket_path().parent().unwrap().to_path_buf();
    let sentinels = [bystander.lock_path(), sockets.join(format!("WORK-{pid}.lock"))];
    for sentinel in &sentinels {
        fs::OpenOptions::new().write(true).create_new(true).open(sentinel).unwrap().write_all(b"not the child's").unwrap();
    }
    let link = sockets.join(format!("wOrK-{pid}.other"));
    std::os::unix::fs::symlink(&sentinels[0], &link).unwrap();
    // SAFETY: signal 0 only checks that the process exists.
    let alive = |pid: i32| unsafe { libc::kill(pid, 0) == 0 };
    let untouched = |when: &str| {
        assert!(alive(server) && alive(pane), "{when}: the server or the process in its pane was ended");
        let sessions = bystander.tmux().args(["list-sessions", "-F", "#{session_name}"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&sessions.stdout).trim(), "keep", "{when}");
        for sentinel in &sentinels {
            assert_eq!(fs::read_to_string(sentinel).ok().as_deref(), Some("not the child's"), "{when}: {} was changed", sentinel.display());
        }
        assert_eq!(fs::read_link(&link).ok().as_ref(), Some(&sentinels[0]), "{when}: the link was changed or removed");
    };
    let base = bystander.tmpdir().parent().unwrap().to_path_buf();
    let name = format!("work-{pid}");
    for end in ["pass", "kill"] {
        let reports = TestDir::new("pointed-reports");
        let mut child = Command::new(std::env::current_exe().unwrap());
        let out = common::clean_env(&mut child, &home)
            .args(["--exact", "child_reports_a_server_of_its_own", "--nocapture"])
            .env("TMUX_TMPDIR", bystander.tmpdir())
            .env("SHIFU_SOCKET", &name)
            .env("SHIFU_HOME", reports.path())
            .env(POINTED_CHILD, end)
            .env(GUARD_BASE, &base)
            .output()
            .unwrap();
        let report = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let left: Vec<i32> = report.lines().find_map(|l| l.split("LEFT ").nth(1)).map(|l| l.split_whitespace().map(|p| p.parse().unwrap()).collect()).unwrap_or_default();
        let folder = fs::read_to_string(reports.join(format!("tmux-server-{name}"))).map(PathBuf::from);
        let refused = test_dir::end_reported(&tmux, &base, &reports);
        untouched(&format!("{end}: {report}"));
        assert!(refused.is_empty(), "{end}: {refused:?}");
        if end == "kill" {
            assert_eq!(out.status.signal(), Some(libc::SIGKILL), "{report}");
        } else {
            assert!(out.status.success() && report.contains("1 passed"), "{report}");
        }
        assert_eq!(left.len(), 2, "{end}: the child did not start its server: {report}");
        assert!(left.iter().all(|pid| !running(*pid)), "{end}: the child's server or pane ran on: {report}");
        let folder = folder.unwrap_or_else(|e| panic!("{end}: no report: {e}: {report}"));
        assert_eq!(folder.parent(), Some(base.as_path()), "{end}: {report}");
        assert!(!folder.exists(), "{end}: the child's folder {} was left: {report}", folder.display());
    }
    // Reports the parent refuses, each left alone with what it names.
    let reports = TestDir::new("pointed-refused");
    let open = test_dir::TestDir::adopt(base.join(format!("shifu-t.open{pid}")));
    fs::create_dir(&open).unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    let elsewhere = home.join("shifu-t.elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o700)).unwrap();
    let write = |file: &str, folder: &Path| fs::write(reports.join(file), folder.as_os_str().as_encoded_bytes()).unwrap();
    // The bystander's own folder, under a name that differs from its server's only in case.
    write(&format!("tmux-server-{name}"), bystander.tmpdir());
    write("tmux-server-open", &open);
    write("tmux-server-elsewhere", &elsewhere);
    write("tmux-server-a b", bystander.tmpdir());
    std::os::unix::fs::symlink(reports.join(format!("tmux-server-{name}")), reports.join("tmux-server-linked")).unwrap();
    let refused = test_dir::end_reported(&tmux, &base, &reports);
    assert_eq!(refused.len(), 5, "{refused:?}");
    untouched(&format!("refused reports: {refused:?}"));
    assert!(open.exists() && elsewhere.exists(), "a refused report's folder was removed");
    drop(open);
    let dir = bystander.tmpdir().to_path_buf();
    drop(bystander);
    assert!(!running(server) && !dir.exists(), "the test's own server was not ended");
}

/// The processes in a tmux server's panes end with its guard, with everything they started, even when they ignore
/// SIGHUP, the hangup tmux sends their terminals as it stops (#477).
#[test]
fn a_tmux_server_ends_the_processes_in_its_panes() {
    let server = TmuxServer::new(shifu::tmux::find_tmux_bin(), format!("shifu-test-dirs-panes-{}", std::process::id()));
    let dir = TestDir::new("pane-processes");
    // Ignores SIGHUP, as an agent busy shutting down does, and starts a child, which inherits that.
    let script = dir.join("stubborn");
    common::write_script(&script, "#!/bin/sh\ntrap '' HUP\n/bin/sleep 600 &\necho $$ $! > \"$1.new\" && mv \"$1.new\" \"$1\"\nwait\n");
    let pids = dir.join("pids");
    // Its panes get only what the test gives them.
    let mut start = server.tmux();
    common::clean_env(&mut start, &dir);
    let started = server
        .env(&mut start)
        .args(["-f", "/dev/null", "new-session", "-d", "-s", "keep"])
        .arg(format!("{} {}", shifu::launch::sh_quote(&script.to_string_lossy()), shifu::launch::sh_quote(&pids.to_string_lossy())))
        .output();
    if !started.is_ok_and(|o| o.status.success()) {
        eprintln!("tmux is not available; skipping");
        return;
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !pids.exists() {
        assert!(std::time::Instant::now() < deadline, "the pane's process did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let pids: Vec<i32> = fs::read_to_string(&pids).unwrap().split_whitespace().map(|p| p.parse().unwrap()).collect();
    assert_eq!(pids.len(), 2, "{pids:?}");
    drop(server);
    let left: Vec<i32> = pids.into_iter().filter(|pid| running(*pid)).collect();
    // Ended here too, so that a failure leaves nothing behind either: they are this test's own.
    for pid in &left {
        // SAFETY: a pid this test started.
        unsafe { libc::kill(*pid, libc::SIGKILL) };
    }
    assert!(left.is_empty(), "still running after the server's guard: {left:?}");
}

/// The groups recorded in a `ProcessGroups` end when it is dropped: every process in them, one that ignores SIGHUP
/// and one whose group leader has already ended included, and a group read back from the line written for it, as a
/// parent reads its child's. A group whose id a process started at another time holds now (the id was given out
/// again) is left alone, and an id that would signal every process or the test's own group is refused.
#[test]
fn recorded_process_groups_end_with_their_guard() {
    use std::io::BufRead;
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    for refused in [-1, 0, 1] {
        assert!(std::panic::catch_unwind(|| ProcessGroups::new().add(refused)).is_err(), "{refused} was taken");
    }
    let dir = TestDir::new("process-groups");
    let clean = |program: &str| {
        let mut command = Command::new(program);
        common::clean_env(&mut command, &dir);
        command
    };
    let guard = ProcessGroups::new();
    // A leader that starts a child ignoring SIGHUP, says its id, and ends once its input closes: the child runs on in
    // its group.
    let mut leader = clean("/bin/sh")
        .args(["-c", "trap '' HUP; /bin/sleep 600 >/dev/null 2>&1 & echo $!; read _"])
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    guard.add(leader.id() as i32);
    let mut line = String::new();
    std::io::BufReader::new(leader.stdout.take().unwrap()).read_line(&mut line).unwrap();
    drop(leader.stdin.take());
    leader.wait().unwrap();
    let orphan: i32 = line.trim().parse().unwrap();
    // A leader that runs on, recorded from the line written for it.
    let mut leading = clean("/bin/sleep").arg("600").process_group(0).spawn().unwrap();
    guard.add_lines(&format!("{}\n", Group::led_by(leading.id() as i32)));
    // One whose id the guard holds with another start time, as if the id had been given to it since.
    let mut other = clean("/bin/sleep").arg("600").process_group(0).spawn().unwrap();
    guard.add_lines(&format!("{} 1\n", other.id()));
    drop(guard);
    let reaped = (0..100).any(|_| leading.try_wait().unwrap().is_some() || {
        std::thread::sleep(Duration::from_millis(20));
        false
    });
    let orphan_left = running(orphan);
    let other_left = other.try_wait().unwrap().is_none();
    // Ended here too, so that a failure leaves nothing behind either: they are this test's own.
    let _ = (other.kill(), other.wait(), leading.kill(), leading.wait());
    if orphan_left {
        // SAFETY: a pid this test started.
        unsafe { libc::kill(orphan, libc::SIGKILL) };
    }
    assert!(reaped, "the group's leader still runs");
    assert!(!orphan_left, "the child of an ended leader still runs");
    assert!(other_left, "a group whose id was given out again was ended");
}

/// Starts the guarded server, from a cleared environment with `home` as its home and the server's own folder, with
/// one session, `keep`, whose pane runs `sleep 600`; the id of that process, if it started.
fn start_server(server: &TmuxServer, home: &Path) -> Option<i32> {
    let mut start = server.tmux();
    common::clean_env(&mut start, home);
    let out = server.env(&mut start).args(["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_pid}", "-s", "keep", "sleep 600"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn server_pid(server: &TmuxServer) -> i32 {
    let out = server.tmux().args(["display-message", "-p", "#{pid}"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().expect("the server's pid")
}

/// Whether the process runs, waiting up to a second for it to end.
fn running(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    let alive = || unsafe { libc::kill(pid, 0) == 0 };
    !(0..50).any(|_| !alive() || {
        std::thread::sleep(Duration::from_millis(20));
        false
    })
}

/// No test writes straight into the temporary folder: every one goes through `common::test_dir` (or the unit tests'
/// `test_common::test_dir`), so that its folder is removed and a leak is one folder, not thousands.
#[test]
fn no_test_writes_straight_to_the_temporary_folder() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    // The production code that names the temporary folder, and the checks that only ask whether a path is in it.
    let allowed: [(&str, &str); 6] = [
        ("tests/common/test_dir.rs", "std::env::temp_dir().join(PARENT)"),
        ("src/computer/record.rs", "let temp = std::env::temp_dir();"),
        ("src/computer/record/tests.rs", "assert!(dir.starts_with(std::env::temp_dir())"),
        ("app/src-tauri/src/antigravity.rs", "let directory = std::env::temp_dir().join(format!(\"shifu-agy-{}-{stamp}\""),
        ("app/src-tauri/src/projectscan.rs", "let temp = std::env::temp_dir();"),
        ("app/src-tauri/src/computerwatch.rs", "let temp = std::env::temp_dir();"),
    ];
    let mut found = Vec::new();
    for top in ["src", "tests", "app/src-tauri/src"] {
        walk(&repo.join(top), &mut |file| {
            let text = fs::read_to_string(file).unwrap();
            let rel = file.strip_prefix(repo).unwrap().to_string_lossy().into_owned();
            if rel == "tests/test_dirs.rs" {
                return; // this check names what it looks for
            }
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if code.contains("temp_dir()")
                    && !allowed.iter().any(|(f, l)| rel == *f && line.contains(l))
                {
                    found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
                }
            }
        });
    }
    assert!(found.is_empty(), "use common::test_dir::root() or TestDir instead:\n{}", found.join("\n"));
}

fn walk(dir: &Path, each: &mut dyn FnMut(&Path)) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, each);
        } else if path.extension().is_some_and(|e| e == "rs") {
            each(&path);
        }
    }
}
