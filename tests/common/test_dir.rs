//! Where the tests keep their files, so that a run leaves nothing in the temporary folder (issue #469).
//!
//! Every test folder is in this process's own folder, `<temp>/shifu-tests/<pid>/`, and that folder is removed when
//! the test process exits, whether its tests passed or panicked. A test can also hold a [`TestDir`], removed as soon
//! as it is dropped. A process killed before it could clean up leaves its folder behind: the next test process to
//! start removes such folders once they are a day old. It removes nothing else: only entries of `shifu-tests/` whose
//! name is a process id, that are real folders (not links), and whose process is gone.
//!
//! Tmux servers a test starts are stopped, and their sockets removed, by a [`TmuxServer`] guard.
//!
//! Shared by the unit tests of both crates and the integration tests (`tests/common/mod.rs`); each includes this
//! file, so it uses nothing but `std` and `libc`.
#![allow(dead_code)] // each test binary uses only part of this

use std::ffi::OsStr;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// The one folder in the temporary folder that the tests write to.
pub const PARENT: &str = "shifu-tests";
/// A folder left in [`PARENT`] by a process that is gone is removed once it is this old.
pub const STALE_AFTER: Duration = Duration::from_secs(24 * 3600);

/// `<temp>/shifu-tests`.
pub fn parent() -> PathBuf {
    std::env::temp_dir().join(PARENT)
}

/// This process's folder, `<temp>/shifu-tests/<pid>`: created on first use and removed when the process exits. Use
/// it where a test used `std::env::temp_dir()`.
pub fn root() -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let parent = parent();
        make_parent(&parent);
        sweep(&parent, SystemTime::now());
        let root = parent.join(std::process::id().to_string());
        // A folder with this process's id can only be a leftover of an earlier process that had the same id and was
        // killed before it could remove it: it is the tests' own, and starts this run empty.
        if is_real_dir(&root) {
            let _ = std::fs::remove_dir_all(&root);
        }
        std::fs::DirBuilder::new().mode(0o700).create(&root).unwrap_or_else(|e| panic!("could not create {}: {e}", root.display()));
        let _ = OWNER.set((std::process::id(), root.clone()));
        // SAFETY: registers a plain `extern "C" fn` with no arguments, as atexit expects.
        unsafe { libc::atexit(remove_root_at_exit) };
        root
    })
    .clone()
}

/// The process that created the folder, and the folder: a child that a test forks and that exits through `exit`
/// runs the same handler, and must not remove its parent's folder.
static OWNER: OnceLock<(u32, PathBuf)> = OnceLock::new();

extern "C" fn remove_root_at_exit() {
    if let Some((pid, root)) = OWNER.get()
        && *pid == std::process::id()
    {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Creates `<temp>/shifu-tests` (mode 700) if it is missing. A link in its place is refused, so that nothing is
/// written, or later removed, through it.
fn make_parent(parent: &Path) {
    match std::fs::DirBuilder::new().mode(0o700).create(parent) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => panic!("could not create {}: {e}", parent.display()),
    }
    assert!(is_real_dir(parent), "{} is not a folder (a link?): the tests will not use it", parent.display());
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).map(|m| m.file_type().is_dir()).unwrap_or(false)
}

/// Removes the folders in `parent` that a test process left behind: named by a process id that is no longer running,
/// a real folder and not a link, and last changed more than [`STALE_AFTER`] before `now`. Returns what it removed.
pub fn sweep(parent: &Path, now: SystemTime) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    let Ok(entries) = std::fs::read_dir(parent) else { return removed };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse::<i32>().ok()) else {
            continue;
        };
        if pid <= 0 || alive(pid) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if !meta.file_type().is_dir() {
            continue;
        }
        let old = meta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age > STALE_AFTER);
        // remove_dir_all does not follow links inside the folder: it removes the link itself.
        if old && std::fs::remove_dir_all(&path).is_ok() {
            removed.push(path);
        }
    }
    removed
}

/// Whether a process with this id exists (one owned by another user counts).
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
}

/// A folder of the test's own in [`root`], removed with everything in it when dropped.
#[derive(Debug)]
pub struct TestDir(PathBuf);

impl TestDir {
    /// A new, empty folder named `<name>-<n>`, unique in this process.
    pub fn new(name: &str) -> TestDir {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = root().join(format!("{name}-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap_or_else(|e| panic!("could not create {}: {e}", path.display()));
        TestDir(path)
    }

    /// A folder the test has just created itself somewhere else (in `/tmp`, where a socket path inside it stays
    /// short enough), to be removed the same way.
    pub fn adopt(path: PathBuf) -> TestDir {
        TestDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<OsStr> for TestDir {
    fn as_ref(&self) -> &OsStr {
        self.0.as_os_str()
    }
}

/// A tmux server a test starts with `tmux -L <name>`: when dropped, the server is stopped and its socket removed
/// (tmux leaves the socket file behind when its server exits).
#[derive(Debug)]
pub struct TmuxServer {
    tmux: PathBuf,
    name: String,
}

impl TmuxServer {
    /// `name` must be unique to the test (it usually holds the process id): the socket of that name is removed.
    pub fn new(tmux: impl Into<PathBuf>, name: impl Into<String>) -> TmuxServer {
        TmuxServer { tmux: tmux.into(), name: name.into() }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Where tmux puts the socket of `-L <name>`: `$TMUX_TMPDIR` (or `/tmp`), then `tmux-<uid>/<name>`.
    pub fn socket_path(&self) -> PathBuf {
        let base = std::env::var_os("TMUX_TMPDIR").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
        // SAFETY: getuid cannot fail.
        base.join(format!("tmux-{}", unsafe { libc::getuid() })).join(&self.name)
    }
}

impl Drop for TmuxServer {
    fn drop(&mut self) {
        let _ = Command::new(&self.tmux).args(["-L", &self.name, "kill-server"]).env_remove("TMUX").env_remove("TMUX_PANE").output();
        let socket = self.socket_path();
        if std::fs::symlink_metadata(&socket).is_ok_and(|m| m.file_type().is_socket()) {
            let _ = std::fs::remove_file(&socket);
        }
        // Shifu's start lock for this server (`Tmux::start_lock`), beside the socket.
        let lock = socket.with_file_name(format!("{}.shifu-start.lock", self.name));
        if std::fs::symlink_metadata(&lock).is_ok_and(|m| m.file_type().is_file()) {
            let _ = std::fs::remove_file(&lock);
        }
    }
}
