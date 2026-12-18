//! `scripts/dev/isolated-test.sh` is how agents run the test suites beside a running Shifu (AGENTS.md rule 5,
//! docs/DEV-TEAM.md). If it let a variable of the live session through, left tmux its default socket folder, or
//! kept the person's home, a test run from inside a Shifu conversation could reach the real app, its sessions or
//! the person's own files; if it stopped deleting its temporary folders, every run would leave two behind.

mod common;

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

fn wrapper() -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/dev/isolated-test.sh"));
    cmd
}

/// What a shell inside a Shifu conversation may carry: every value has "live" in it, so that the wrapped command
/// can tell a seeded value from the wrapper's own. `SHIFU_SOMETHING_NEW` stands for an override the wrapper has
/// never heard of.
const LIVE: [(&str, &str); 24] = [
    ("SHIFU_SOCKET", "/live/bridge.sock"),
    ("SHIFU_APP_SOCKET", "live-shifu"),
    ("SHIFU_ID", "claude-live"),
    ("SHIFU_COMPUTER_TOKEN", "live-token"),
    ("SHIFU_HOME", "/live/home"),
    ("SHIFU_APP_HOME", "/live/app"),
    ("SHIFU_COMPUTER_HOME", "/live/computer"),
    ("SHIFU_COMPUTER_TEST_FIXED_HOME", "/live/computer-fixed"),
    ("SHIFU_BROWSER_HOME", "/live/browser"),
    ("SHIFU_BROWSER_RUNTIME", "/live/runtime"),
    ("SHIFU_REMOTE_HOME", "/live/remote"),
    ("SHIFU_REMOTE_LAUNCH_DIR", "/live/launch"),
    ("SHIFU_REMOTE_LAUNCH_LABEL", "live.label"),
    ("SHIFU_WORKBUDDY_HOME", "/live/workbuddy"),
    ("SHIFU_SOMETHING_NEW", "/live/new"),
    ("TMUX", "/live/tmux,1,0"),
    ("TMUX_PANE", "%live"),
    ("TMUX_TMPDIR", "/live/tmux"),
    ("CODEX_HOME", "/live/codex"),
    ("KIMI_CODE_HOME", "/live/kimi"),
    ("CLAUDE_CONFIG_DIR", "/live/claude"),
    ("XDG_CONFIG_HOME", "/live/config"),
    ("DASHSCOPE_API_KEY", "live-key"),
    ("STEP_API_KEY", "live-key"),
];

#[test]
fn the_wrapper_hides_the_running_shifu_and_the_persons_home_and_cleans_up() {
    let mut cmd = wrapper();
    cmd.envs(LIVE).env("HOME", "/caller/user").env_remove("CARGO_HOME").env("RUSTUP_HOME", "/elsewhere/rustup");
    // A value that is not text must not stop the wrapper from finding the names (sed gives up on such a byte).
    cmd.env("SHIFU_NOT_TEXT", OsStr::from_bytes(b"/live/\xff"));
    let names: Vec<&str> = LIVE.iter().map(|(name, _)| *name).chain(["SHIFU_NOT_TEXT"]).collect();
    // Only the seeded names are looked at, and only a name is ever printed: the environment of whoever runs the
    // suite may hold secrets, and a failure message ends up in a log.
    let check = format!(
        r#"for v in {}; do
              eval "val=\${{$v-}}"
              case "$val" in *live*) echo "$v kept its live value"; exit 1;; esac
            done
            for v in SHIFU_SOCKET SHIFU_APP_SOCKET SHIFU_ID TMUX TMUX_PANE CODEX_HOME KIMI_CODE_HOME SHIFU_NOT_TEXT; do
              eval "[ -z \"\${{$v+set}}\" ]" || {{ echo "$v is still set"; exit 1; }}
            done
"#,
        names.join(" ")
    );
    let report = r#"
            [ -d "$HOME" ] || { echo "HOME is not a folder"; exit 1; }
            [ -d "$TMUX_TMPDIR" ] || { echo "TMUX_TMPDIR is not a folder"; exit 1; }
            printf '%s\n' "$HOME" "$SHIFU_HOME" "$SHIFU_APP_HOME" "$SHIFU_COMPUTER_HOME" "$SHIFU_BROWSER_HOME" \
              "$SHIFU_REMOTE_HOME" "$SHIFU_REMOTE_LAUNCH_DIR" "$TMUX_TMPDIR" "$CARGO_HOME" "$RUSTUP_HOME" \
              "$SHIFU_COMPUTER_TEST_FIXED_HOME"
            exit 7
        "#;
    let out = cmd.args(["sh", "-c", &format!("{check}{report}")]).output().expect("run the wrapper");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(7), "the command's own exit status comes back; output: {stdout}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 11, "output: {stdout}");
    // HOME first: parts of Shifu, and every agent CLI, find their folder from it alone.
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
    assert_eq!(lines[8], "/caller/user/.cargo");
    assert_eq!(lines[9], "/elsewhere/rustup");
    // Computer use's switch and record: a debug build takes this override before anything else, so an inherited one
    // must not survive. It sits where a temporary SHIFU_HOME would put it anyway.
    assert_eq!(Path::new(lines[10]), homes[1].join("computer-fixed"));
    assert!(!temp.exists(), "the temporary home is deleted when the command ends: {}", temp.display());
    assert!(!sockets.exists(), "the socket folder is deleted when the command ends: {}", sockets.display());
}

#[test]
fn a_variable_given_in_the_command_reaches_it() {
    let out = wrapper()
        .env("SHIFU_BROWSER_RUNTIME", "/live/runtime")
        .args(["env", "SHIFU_BROWSER_RUNTIME=/chosen/runtime", "sh", "-c", r#"printf '%s' "$SHIFU_BROWSER_RUNTIME""#])
        .output()
        .expect("run the wrapper");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "/chosen/runtime");
}

#[test]
fn the_wrapper_refuses_to_run_without_a_command() {
    let out = wrapper().output().expect("run the wrapper");
    assert_eq!(out.status.code(), Some(2));
}

/// A folder the command left without write permission, or without any access, is still removed (rm alone cannot
/// empty it); a file in it keeps its mode, as it can be a second name (hard link) of a file outside.
#[test]
fn the_wrapper_removes_a_folder_left_read_only() {
    let outside = common::test_dir::TestDir::new("outside-file");
    let file = outside.join("f");
    std::fs::write(&file, "x").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    let script = r#"set -e
mkdir -p "$SHIFU_HOME/locked/shut"
touch "$SHIFU_HOME/locked/shut/g"
ln "$1" "$SHIFU_HOME/locked/f" 2>/dev/null || echo "no hard link across these folders" >&2
chmod 000 "$SHIFU_HOME/locked/shut"
chmod 500 "$SHIFU_HOME/locked"
printf '%s' "$SHIFU_HOME""#;
    let out = wrapper().args(["sh", "-c", script, "sh"]).arg(&file).output().expect("run the wrapper");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let home = Path::new(OsStr::from_bytes(&out.stdout));
    let temp = home.parent().expect("the home sits in the wrapper's folder");
    assert!(!temp.exists(), "the temporary home is deleted when the command ends: {}", temp.display());
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o644, "the clean-up changed a file outside its folders");
}

/// Tmux servers the command started and left running are stopped, by name (`-L`) or on a socket path of its own
/// in the private folder (`-S`, here in a folder then left without access): once that folder is gone, nothing else
/// would ever reach them, and they would run until the Mac restarts. The wrapper finds tmux without PATH where Shifu does (Homebrew's, /usr/local's), so a
/// tmux that is not on PATH is stopped too.
#[test]
fn the_wrapper_stops_a_tmux_server_the_command_left_running() {
    let tmux = shifu::tmux::find_tmux_bin();
    if !tmux_runs(&tmux) {
        eprintln!("tmux is not available; skipping");
        return;
    }
    let script = format!(
        r#"set -e
'{0}' -L left -f /dev/null new-session -d -s keep 'sleep 600'
'{0}' -L left display-message -p -t keep '#{{pid}}'
mkdir "$TMUX_TMPDIR/own"
'{0}' -S "$TMUX_TMPDIR/own/private.socket" -f /dev/null new-session -d -s keep 'sleep 600'
'{0}' -S "$TMUX_TMPDIR/own/private.socket" display-message -p -t keep '#{{pid}}'
chmod 000 "$TMUX_TMPDIR/own""#,
        tmux.display()
    );
    let out = wrapper().env("PATH", wrapper_path(&tmux)).args(["sh", "-c", &script]).output().expect("run the wrapper");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let pids: Vec<i32> = String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().parse().expect("a server's pid")).collect();
    // Every server left running is stopped here before the test fails.
    let left: Vec<i32> = pids
        .iter()
        .copied()
        .filter(|&pid| {
            // SAFETY: signal 0 only checks that the process exists.
            let running = || unsafe { libc::kill(pid, 0) == 0 };
            let stopped = (0..100).any(|_| !running() || { std::thread::sleep(std::time::Duration::from_millis(20)); false });
            if !stopped {
                // SAFETY: this test started that server, through the wrapper, a moment ago.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
            !stopped
        })
        .collect();
    assert_eq!(pids.len(), 2, "{pids:?}");
    assert!(left.is_empty(), "tmux servers left running: {left:?}");
}

/// The clean-up stops only servers whose socket is in its own private folder. A link the command left there to
/// another server's folder or socket, a second name (hard link) of that socket, or a path in the private folder that
/// holds a line break and, after it, that socket's path, does not lead it to that server: it could be the running
/// Shifu's. The server on that odd path in the private folder is stopped.
#[test]
fn the_wrapper_stops_no_tmux_server_outside_its_own_folder() {
    let tmux = shifu::tmux::find_tmux_bin();
    if !tmux_runs(&tmux) {
        eprintln!("tmux is not available; skipping");
        return;
    }
    // In /tmp for a short socket path, and removed when the test ends, passed or not.
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let outer = std::path::PathBuf::from(format!("/tmp/shifu-outer-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&outer).expect("a fresh folder");
    let outer = common::test_dir::TestDir::adopt(outer);
    let socket = outer.join("s");
    struct Stop<'a>(&'a Path, &'a Path);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            let _ = Command::new(self.0).arg("-S").arg(self.1).arg("kill-server").env_remove("TMUX").output();
        }
    }
    let started = Command::new(&tmux)
        .arg("-S")
        .arg(&socket)
        .args(["-f", "/dev/null", "new-session", "-d", "-s", "outer", "sleep 600"])
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .status()
        .expect("start tmux");
    let _stop = Stop(&tmux, &socket);
    assert!(started.success());
    let script = r#"set -e
mkdir "$TMUX_TMPDIR/tmux-sym" "$TMUX_TMPDIR/tmux-hard"
ln -s "$1" "$TMUX_TMPDIR/tmux-dir"
ln -s "$1/s" "$TMUX_TMPDIR/tmux-sym/s"
ln "$1/s" "$TMUX_TMPDIR/tmux-hard/s" 2>/dev/null || echo "no hard link across these folders" >&2
odd="$TMUX_TMPDIR/n
$1"
mkdir -p "$odd"
"$2" -S "$odd/s" -f /dev/null new-session -d -s inner 'sleep 600'
"$2" -S "$odd/s" display-message -p -t inner '#{pid}'"#;
    // tmux on PATH, so that the clean-up finds a tmux to stop servers with whichever way it looks.
    let out = wrapper()
        .env("PATH", path_with(&tmux))
        .args(["sh", "-c", script, "sh"])
        .arg(outer.path())
        .arg(&tmux)
        .output()
        .expect("run the wrapper");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let inner: i32 = String::from_utf8_lossy(&out.stdout).trim().parse().expect("the inner server's pid");
    // SAFETY: signal 0 only checks that the process exists.
    let running = || unsafe { libc::kill(inner, 0) == 0 };
    let stopped = (0..100).any(|_| !running() || { std::thread::sleep(std::time::Duration::from_millis(20)); false });
    if !stopped {
        // SAFETY: this test started that server, through the wrapper, a moment ago.
        unsafe { libc::kill(inner, libc::SIGKILL) };
    }
    let alive = Command::new(&tmux).arg("-S").arg(&socket).args(["has-session", "-t", "outer"]).env_remove("TMUX").output().unwrap();
    assert!(alive.status.success(), "the clean-up stopped a tmux server outside its own folder");
    assert!(stopped, "the server on the odd path in the private folder was left running");
}

const KILLED_CHILD: &str = "DEV_SCRIPTS_KILLED_CHILD";

/// Run by `a_server_a_killed_test_left_is_stopped_by_the_wrapper` only, under the wrapper: it guards and starts a tmux
/// server as a test does, prints the server's and its pane's ids and the guard's folder, then is killed before its
/// guard can run. Only in the wrapper's own tmux folder, which the wrapper clears on its way out: run any other way,
/// it refuses before it starts anything, as it would leave a server running.
#[test]
fn child_leaves_a_guarded_server_and_is_killed() {
    if std::env::var_os(KILLED_CHILD).is_none() {
        return;
    }
    let tmp = Path::new("/tmp").canonicalize().unwrap();
    let wrapper_folder = std::env::var_os("TMUX_TMPDIR").and_then(|d| Path::new(&d).canonicalize().ok());
    let is_wrappers = wrapper_folder
        .as_deref()
        .is_some_and(|d| d.parent() == Some(tmp.as_path()) && d.file_name().is_some_and(|n| n.to_string_lossy().starts_with("shifu-tmux.")));
    assert!(is_wrappers, "refusing to run: only isolated-test.sh's own tmux folder may be left with a server");
    let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), format!("killed-{}", std::process::id()));
    let out = server.tmux().args(["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_pid}", "-s", "keep", "sleep 600"]).output().unwrap();
    let pane = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let pid = String::from_utf8_lossy(&server.tmux().args(["display-message", "-p", "#{pid}"]).output().unwrap().stdout).trim().to_string();
    println!("{pid} {pane} {}", server.tmpdir().display());
    // SAFETY: ends this process, as a test run killed outright ends; its guard never runs.
    unsafe { libc::kill(std::process::id() as i32, libc::SIGKILL) };
}

/// A test process killed outright runs none of its guards, so a tmux server it started runs on. Its guard made the
/// server's folder in the wrapper's private tmux folder (`TmuxServer::new`), and the wrapper stops every server whose
/// socket is in that folder, at any depth, as it exits: the server and its pane end, and the guard's folder is gone.
#[test]
fn a_server_a_killed_test_left_is_stopped_by_the_wrapper() {
    let tmux = shifu::tmux::find_tmux_bin();
    if !tmux_runs(&tmux) {
        eprintln!("tmux is not available; skipping");
        return;
    }
    // The child's temporary files go in the wrapper's own folder, which the wrapper removes.
    let script = r#""$1" --exact child_leaves_a_guarded_server_and_is_killed --nocapture --test-threads 1 > "$HOME/out" 2>&1
(cd "$TMUX_TMPDIR" && pwd -P)
grep -oE '[0-9]+ [0-9]+ /[^ ]+$' "$HOME/out" || cat "$HOME/out" >&2"#;
    let out = wrapper()
        .env("PATH", wrapper_path(&tmux))
        .env(KILLED_CHILD, "1")
        .args(["sh", "-c", script, "sh"])
        .arg(std::env::current_exe().unwrap())
        .output()
        .expect("run the wrapper");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let report = format!("{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    let mut lines = stdout.lines();
    // By its real path, as the guard names its own folder.
    let wrapper_folder = lines.next().map(|l| std::path::PathBuf::from(l.trim()));
    let left: Vec<&str> = lines.next().map(|l| l.splitn(3, ' ').collect()).unwrap_or_default();
    assert_eq!(left.len(), 3, "the child did not start its server: {report}");
    let pids: Vec<i32> = left[..2].iter().map(|p| p.parse().expect("a pid")).collect();
    let folder = Path::new(left[2]);
    // Every process left running is ended here before the test fails, and a folder left behind is removed: they are
    // the child's, started through the wrapper a moment ago.
    let running: Vec<i32> = pids
        .iter()
        .copied()
        .filter(|&pid| {
            // SAFETY: signal 0 only checks that the process exists.
            let alive = || unsafe { libc::kill(pid, 0) == 0 };
            let ended = (0..100).any(|_| !alive() || { std::thread::sleep(std::time::Duration::from_millis(20)); false });
            if !ended {
                // SAFETY: a process the child started, through the wrapper, a moment ago.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
            !ended
        })
        .collect();
    let wrapper_folder = wrapper_folder.expect("the wrapper's folder");
    // Removed only when it is what the child said it made: a guard's folder (`shifu-t.*`) directly in the wrapper's,
    // a real folder of this user's, not a link.
    let folder_left = folder.symlink_metadata().is_ok();
    // SAFETY: getuid cannot fail.
    let own = folder.symlink_metadata().is_ok_and(|m| m.file_type().is_dir() && m.uid() == unsafe { libc::getuid() });
    let placed = folder.parent() == Some(wrapper_folder.as_path()) && folder.file_name().is_some_and(|n| n.to_string_lossy().starts_with("shifu-t."));
    if folder_left && own && placed {
        let _ = common::test_dir::remove_tree(folder);
    }
    assert!(running.is_empty(), "the killed test's server or pane ran on: {running:?}: {report}");
    assert!(!folder_left, "the guard's folder {} was left behind: {report}", folder.display());
    assert!(placed, "the guard's folder was not made in the wrapper's: {report}");
}

fn tmux_runs(tmux: &Path) -> bool {
    Command::new(tmux).arg("-V").output().is_ok_and(|o| o.status.success())
}

/// The PATH the wrapper runs with: only the system's folders when tmux is in a place the wrapper knows without PATH
/// (Shifu finds a Homebrew tmux that is not on PATH), else tmux's own folder first.
fn wrapper_path(tmux: &Path) -> std::ffi::OsString {
    let known = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    if tmux.parent().is_some_and(|dir| known.iter().any(|k| dir == Path::new(k))) {
        return "/usr/bin:/bin".into();
    }
    path_with(tmux)
}

/// PATH with the folder of the tmux the tests use first.
fn path_with(tmux: &Path) -> std::ffi::OsString {
    let mut path = tmux.parent().map(|d| d.as_os_str().to_os_string()).unwrap_or_default();
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    path
}
