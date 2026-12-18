//! Where the tests keep their files, so that a run leaves nothing in the temporary folder (issue #469).
//!
//! Every test folder is in this process's own folder, `<temp>/shifu-tests/<pid>/`, and that folder is removed when
//! the test process exits, whether its tests passed or panicked. A test can also hold a [`TestDir`], removed as soon
//! as it is dropped. A process killed before it could clean up leaves its folder behind: the next test process to
//! start removes such folders once they are a day old. It removes nothing else: only entries of `shifu-tests/` whose
//! name is a process id, that are real folders (not links) holding the mark this file leaves in each folder it makes,
//! and whose process is gone.
//!
//! Tmux servers a test starts are stopped, and their folders removed, by a [`TmuxServer`] guard, which first ends the
//! processes in their panes; each server's socket is in a folder its guard made. Process groups a test records in a
//! [`ProcessGroups`] guard are ended when it is dropped.
//!
//! Shared by the unit tests of both crates and the integration tests (`tests/common/mod.rs`); each includes this
//! file, so it uses nothing but `std` and `libc`.
#![allow(dead_code)] // each test binary uses only part of this

use std::ffi::OsStr;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

/// The one folder in the temporary folder that the tests write to.
pub const PARENT: &str = "shifu-tests";
/// A folder left in [`PARENT`] by a process that is gone is removed once it is this old.
pub const STALE_AFTER: Duration = Duration::from_secs(24 * 3600);
/// The file in each process's folder that says this file made it: no other folder is ever removed.
pub const MARK: &str = ".shifu-test-dir";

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
        // A folder with this process's id and the mark is a leftover of an earlier process that had the same id and
        // was killed before it could remove it: it is the tests' own, and starts this run empty. One without the mark
        // is not the tests': they stop rather than use or remove it.
        if is_real_dir(&root) {
            assert!(is_marked(&root), "{} was not made by the tests: they will not use or remove it", root.display());
            let _ = remove_marked(&root);
        }
        std::fs::DirBuilder::new().mode(0o700).create(&root).unwrap_or_else(|e| panic!("could not create {}: {e}", root.display()));
        std::fs::write(root.join(MARK), "").unwrap_or_else(|e| panic!("could not mark {}: {e}", root.display()));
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
        let _ = remove_marked(root);
    }
}

/// Removes a process's folder: everything in it first, and the mark with the folder only once nothing else is left,
/// so that a removal cut short (the process killed while it cleans up, or a file that will not go) still leaves a
/// marked folder, which a later sweep removes.
fn remove_marked(dir: &Path) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut stuck = 0;
    for entry in entries.flatten() {
        if entry.file_name() != MARK {
            let path = entry.path();
            // A directory entry's type is the link's own: a link is removed, not followed.
            let gone = if entry.file_type().is_ok_and(|t| t.is_dir()) { remove_tree(&path) } else { std::fs::remove_file(&path) };
            stuck += gone.is_err() as usize;
        }
    }
    if stuck > 0 {
        return Err(std::io::Error::other(format!("{stuck} entries of {} could not be removed", dir.display())));
    }
    remove_tree(dir)
}

/// Removes a folder of the tests' own with everything in it, links included and never followed. A folder in it that
/// a test left without owner access (mode 000, say, if the test was stopped halfway) cannot be looked into, so
/// `remove_dir_all` fails on it: such folders get their owner's access back, and the removal is tried again.
pub fn remove_tree(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            open_up(path);
            std::fs::remove_dir_all(path)
        }
        _ => Ok(()),
    }
}

/// Gives the owner full access to `dir` and to every folder in it; a link is neither changed nor followed.
fn open_up(dir: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return };
    if !meta.file_type().is_dir() {
        return;
    }
    let mode = meta.permissions().mode();
    if mode & 0o700 != 0o700 {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode | 0o700));
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        // A directory entry's type is the link's own, not its target's.
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            open_up(&entry.path());
        }
    }
}

/// Creates `<temp>/shifu-tests` (mode 700) if it is missing. A link in its place, or a folder of another user (in a
/// temporary folder that users share), is refused, so that nothing is written, or later removed, through it.
fn make_parent(parent: &Path) {
    match std::fs::DirBuilder::new().mode(0o700).create(parent) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => panic!("could not create {}: {e}", parent.display()),
    }
    assert!(is_real_dir(parent), "{} is not a folder (a link?): the tests will not use it", parent.display());
    // SAFETY: getuid cannot fail.
    let me = unsafe { libc::getuid() };
    assert!(
        std::fs::symlink_metadata(parent).is_ok_and(|m| m.uid() == me),
        "{} belongs to another user: give the tests a temporary folder of your own (TMPDIR)",
        parent.display()
    );
}

/// Whether this file made the folder: it holds the mark, a plain file.
fn is_marked(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir.join(MARK)).is_ok_and(|m| m.file_type().is_file())
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).map(|m| m.file_type().is_dir()).unwrap_or(false)
}

/// Removes the folders in `parent` that a test process left behind: named by a process id that is no longer running,
/// a real folder and not a link, holding the [`MARK`], and last changed more than [`STALE_AFTER`] before `now`.
/// Returns what it removed.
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
        if !meta.file_type().is_dir() || !is_marked(&path) {
            continue;
        }
        let old = meta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age > STALE_AFTER);
        // Links inside the folder are removed, not followed.
        if old && remove_marked(&path).is_ok() {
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
        let _ = remove_tree(&path);
        std::fs::create_dir_all(&path).unwrap_or_else(|e| panic!("could not create {}: {e}", path.display()));
        TestDir(path)
    }

    /// A new folder at `path`, made here (`create_dir`, which fails when anything is there already) and only then held,
    /// to be removed the same way: for a folder somewhere else (in `/tmp`, where a socket path inside it stays short
    /// enough). A path that is already there is someone else's: it is refused, and left as it is.
    pub fn create(path: impl Into<PathBuf>) -> std::io::Result<TestDir> {
        let path = path.into();
        std::fs::create_dir(&path)?;
        Ok(TestDir(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = remove_tree(&self.0);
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

/// A tmux server a test starts with `tmux -L <name>`, in a folder of its own: when dropped, the processes in its panes
/// are ended, then the server is stopped and its folder removed.
///
/// The folder is made by [`TmuxServer::new`], in this process, new and empty (`mkdtemp`, mode 700), and a guard acts
/// only there: it is never given a folder it did not make. The test gives the folder as `TMUX_TMPDIR` to every tmux
/// command for this server and to every process it hands the server to ([`TmuxServer::env`]), a child test process
/// included, which starts the server there and holds no guard of its own: tmux puts the socket of `-L <name>` in
/// `$TMUX_TMPDIR/tmux-<uid>/`, so the code under test, which names the server by `-L <name>`, finds it there. The
/// guard, dropped once the child has ended, passed, panicked or killed, ends what the child left. An inherited
/// `TMUX_TMPDIR` is only where the new folder is made.
///
/// Stopping the server only sends its panes' processes SIGHUP, which one that ignores it (as an agent busy shutting
/// down may) outlives, with what it started (#477). So each pane's process group is sent SIGKILL first: the process
/// tmux starts in a pane leads a group of its own, which what it starts stays in. Only live panes count: once a pane's
/// process has ended, its id may have gone to another process (and some tmux versions name none for a dead pane). A
/// test that ends a pane's process while its children may run on records the pane's group in [`ProcessGroups`] when
/// the pane starts.
///
/// What the guard ends and removes, it checks first ([`take_down`]): as a child may have used the folder, nothing in
/// it is taken on trust.
#[derive(Debug)]
pub struct TmuxServer {
    tmux: PathBuf,
    name: String,
    /// The server's `TMUX_TMPDIR`: the folder this guard made.
    dir: PathBuf,
}

impl TmuxServer {
    /// The guard of the server the test is about to start with `tmux -L <name>`, in a new folder of its own.
    ///
    /// The folder is made in the inherited `TMUX_TMPDIR` when that is an existing folder of this user's and the
    /// socket's path stays within what tmux can use ([`SOCKET_PATH_MAX`]), else in `/tmp`. Under
    /// `scripts/dev/isolated-test.sh`, that is the wrapper's private tmux folder, which it removes on its way out,
    /// first stopping the servers whose sockets are in it. An inherited `TMUX_TMPDIR` that is itself a guard's folder
    /// (a child test process given its parent's server) counts as the folder it is in, so that the new folder is not
    /// inside one that another guard removes. Nothing in the base is used or removed but the new folder.
    ///
    /// Panics, before it makes the folder, when `name` is not one plain name ([`TmuxServer::try_new`]).
    pub fn new(tmux: impl Into<PathBuf>, name: impl Into<String>) -> TmuxServer {
        TmuxServer::try_new(tmux, name).unwrap_or_else(|why| panic!("no tmux server guard made: {why}"))
    }

    /// [`TmuxServer::new`], refused, with nothing made and no guard to drop, when `name` is not one plain name
    /// ([`check_name`]): a name with `/` in it (an absolute path, or one through `..`) would lead tmux, and this guard,
    /// to a socket outside the new folder.
    pub fn try_new(tmux: impl Into<PathBuf>, name: impl Into<String>) -> Result<TmuxServer, String> {
        let name = name.into();
        check_name(&name)?;
        Ok(TmuxServer { tmux: tmux.into(), dir: private_dir(&name), name })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The server's folder, its `TMUX_TMPDIR`.
    pub fn tmpdir(&self) -> &Path {
        &self.dir
    }

    /// `command`, for this server: `TMUX_TMPDIR` is its folder, and the variables of an enclosing tmux are gone.
    pub fn env<'a>(&self, command: &'a mut Command) -> &'a mut Command {
        command.env("TMUX_TMPDIR", &self.dir).env_remove("TMUX").env_remove("TMUX_PANE")
    }

    /// `tmux -L <name>`, for this server ([`TmuxServer::env`]).
    pub fn tmux(&self) -> Command {
        let mut command = Command::new(&self.tmux);
        self.env(&mut command).arg("-L").arg(&self.name);
        command
    }

    /// Where tmux puts the socket: `tmux-<uid>/<name>` in the server's folder.
    pub fn socket_path(&self) -> PathBuf {
        socket_in(&self.dir, &self.name)
    }

    /// Shifu's start lock for this server (`Tmux::start_lock`), beside the socket.
    pub fn lock_path(&self) -> PathBuf {
        let [_, _, lock] = own_entries(&self.name);
        self.socket_path().with_file_name(lock)
    }
}

/// `<dir>/tmux-<uid>/<name>`, where tmux puts the socket of `-L <name>` when `TMUX_TMPDIR` is `dir`.
fn socket_in(dir: &Path, name: &str) -> PathBuf {
    // SAFETY: getuid cannot fail.
    dir.join(format!("tmux-{}", unsafe { libc::getuid() })).join(name)
}

/// The longest server name a guard takes.
pub const NAME_MAX: usize = 64;

/// Whether `name` is one plain name for `tmux -L`: made only of letters, digits, `.`, `_` and `-` (so it holds no
/// `/`), not empty, at most [`NAME_MAX`] long, and not `.` or `..`. tmux puts the socket at
/// `<folder>/tmux-<uid>/<name>` as given, so a name with a `/` (an absolute path, or one through `..`), or `.` or `..`
/// itself, would name something outside the guard's folder or the folder itself. A name like `a..b` is one plain
/// name.
pub fn check_name(name: &str) -> Result<(), String> {
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if plain && !name.is_empty() && name.len() <= NAME_MAX && name != "." && name != ".." {
        Ok(())
    } else {
        Err(format!("{name:?} is not one plain name for a tmux server (letters, digits, '.', '_', '-'; at most {NAME_MAX})"))
    }
}

/// The longest socket path tmux can use: a socket's address holds 104 bytes on macOS (108 on Linux), the last a NUL.
pub const SOCKET_PATH_MAX: usize = 103;

/// The name of every folder a [`TmuxServer`] guard makes: this, then six characters `mkdtemp` picks.
pub const FOLDER_PREFIX: &str = "shifu-t.";

/// A new, empty folder of this process's own for the server `name` (`mkdtemp`, mode 700), named by its real path, as
/// tmux resolves `TMUX_TMPDIR`: see [`TmuxServer::new`] for where.
fn private_dir(name: &str) -> PathBuf {
    // SAFETY: getuid cannot fail.
    let below = format!("/{FOLDER_PREFIX}XXXXXX/tmux-{}/{name}", unsafe { libc::getuid() }).len();
    let tmp = Path::new("/tmp").canonicalize().unwrap_or_else(|_| PathBuf::from("/tmp"));
    inherited_base()
        .filter(|base| base.as_os_str().len() + below <= SOCKET_PATH_MAX)
        .and_then(|base| make_dir_in(&base))
        .or_else(|| make_dir_in(&tmp))
        .unwrap_or_else(|| panic!("could not make a folder for a tmux server in /tmp: {}", std::io::Error::last_os_error()))
}

/// The inherited `TMUX_TMPDIR`, by its real path, if it is an existing folder of this user's; for a guard's folder,
/// the folder it is in.
fn inherited_base() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("TMUX_TMPDIR").filter(|d| !d.is_empty())?).canonicalize().ok()?;
    let dir = match dir.file_name().and_then(OsStr::to_str) {
        Some(name) if name.starts_with(FOLDER_PREFIX) => dir.parent()?.to_path_buf(),
        _ => dir,
    };
    // SAFETY: getuid cannot fail.
    std::fs::metadata(&dir).is_ok_and(|m| m.is_dir() && m.uid() == unsafe { libc::getuid() }).then_some(dir)
}

/// `mkdtemp` in `base`.
fn make_dir_in(base: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let mut template = base.join(format!("{FOLDER_PREFIX}XXXXXX")).as_os_str().as_bytes().to_vec();
    template.push(0);
    // SAFETY: a NUL-terminated template, which mkdtemp fills in place.
    let made = unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) };
    if made.is_null() {
        return None;
    }
    template.pop();
    let dir = PathBuf::from(std::ffi::OsString::from_vec(template));
    Some(dir.canonicalize().unwrap_or(dir))
}

/// The names in tmux's folder that belong to the server `name`: its socket, tmux's own lock, and Shifu's start lock.
fn own_entries(name: &str) -> [String; 3] {
    [name.to_string(), format!("{name}.lock"), format!("{name}.shifu-start.lock")]
}

/// Ends the server `name` whose folder is `dir`, a guard's folder, and removes the folder, once everything in it is
/// shown to be that server's own: what a guard does when dropped, and all that is done in a folder a test's process
/// may have used. Nothing is followed through a link, and nothing is removed but by `unlink` and `rmdir`.
///
/// First, before anything is done, every entry is looked at with `lstat`: `dir` must be a real folder (not a link)
/// of this user's, by its real path, named `shifu-t.*`, that no one else can open, holding nothing or only tmux's
/// folder `tmux-<uid>`, a real folder of this user's; that must hold nothing but entries named exactly (byte for
/// byte: a filesystem that ignores case resolves `Work` and `work` to the same file) as the server's own: its socket,
/// `<name>`, a socket, and tmux's `<name>.lock` and Shifu's `<name>.shifu-start.lock`, regular files; each with one
/// link. Anything else (a link, a hard link, a folder where a lock goes, another entry) is someone else's, or leads
/// to someone else's: then nothing is done, and the refusal is returned.
///
/// Then the processes in the server's live panes are ended (each pane's process group), and the server is stopped.
/// Once nothing listens on the socket, the socket and locks are unlinked, then tmux's folder and `dir` are removed
/// with `rmdir`. A server that did not stop (the tmux given could not talk to it) keeps its socket and folder, by
/// which it can still be reached and stopped (`Ok(false)`).
pub fn take_down(tmux: &Path, name: &str, dir: &Path) -> Result<bool, String> {
    check_name(name)?;
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    let refuse = |path: &Path, why: &str| Err(format!("{} {why}: not this guard's to end or remove", path.display()));
    let folder = std::fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let named = dir.file_name().and_then(OsStr::to_str).is_some_and(|n| n.starts_with(FOLDER_PREFIX));
    let real = dir.canonicalize().is_ok_and(|real| real == dir);
    if !(folder.file_type().is_dir() && folder.uid() == uid && folder.mode() & 0o777 == 0o700 && named && real) {
        return refuse(dir, "is not a guard's folder");
    }
    let sockets = socket_in(dir, name).parent().expect("a socket path has a folder").to_path_buf();
    let own = own_entries(name);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let m = std::fs::symlink_metadata(entry.path()).map_err(|e| format!("{}: {e}", entry.path().display()))?;
        if entry.path() != sockets || !m.file_type().is_dir() || m.uid() != uid {
            return refuse(&entry.path(), "is not tmux's folder");
        }
        for inside in std::fs::read_dir(&sockets).map_err(|e| format!("{}: {e}", sockets.display()))? {
            let inside = inside.map_err(|e| format!("{}: {e}", sockets.display()))?;
            let path = inside.path();
            let m = std::fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let Some(which) = own.iter().position(|own| inside.file_name().to_str() == Some(own.as_str())) else {
                return refuse(&path, "is not named as the server's own");
            };
            let kind = if which == 0 { m.file_type().is_socket() } else { m.file_type().is_file() };
            if !kind || m.nlink() != 1 || m.uid() != uid {
                return refuse(&path, "is not the server's own socket or lock (a link, a hard link, or another kind of file)");
            }
            found.push(path);
        }
    }
    let socket = sockets.join(name);
    if found.contains(&socket) {
        let panes = tmux_in(tmux, name, dir).args(["list-panes", "-a", "-F", "#{pane_dead} #{pane_pid}"]).output();
        if let Ok(panes) = panes
            && panes.status.success()
        {
            String::from_utf8_lossy(&panes.stdout)
                .lines()
                .filter_map(|line| line.strip_prefix("0 ")?.trim().parse().ok())
                .for_each(end_group);
        }
        let _ = tmux_in(tmux, name, dir).arg("kill-server").output();
        // The socket goes only once nothing listens on it (the connection is refused, or the socket is gone); one
        // that cannot be checked (no access to it) stays too.
        let gone = || match UnixStream::connect(&socket) {
            Ok(_) => false,
            Err(e) => matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound),
        };
        let stopped = (0..50).any(|_| gone() || {
            std::thread::sleep(Duration::from_millis(20));
            false
        });
        if !stopped {
            return Ok(false);
        }
    }
    for path in &found {
        // Gone already, as tmux removes its own lock, is as good.
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", path.display())),
            _ => {}
        }
    }
    for folder in [sockets.as_path(), dir] {
        match std::fs::remove_dir(folder) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", folder.display())),
            _ => {}
        }
    }
    Ok(true)
}

/// `tmux -L <name>` with `TMUX_TMPDIR` set to `dir`, and the variables of an enclosing tmux gone.
fn tmux_in(tmux: &Path, name: &str, dir: &Path) -> Command {
    let mut command = Command::new(tmux);
    command.env("TMUX_TMPDIR", dir).env_remove("TMUX").env_remove("TMUX_PANE").arg("-L").arg(name);
    command
}

impl Drop for TmuxServer {
    /// [`take_down`]; a refusal fails the test (or, when the test is failing already, is told on stderr).
    fn drop(&mut self) {
        if let Err(why) = take_down(&self.tmux, &self.name, &self.dir) {
            if std::thread::panicking() {
                eprintln!("tmux server guard: {why}");
            } else {
                panic!("tmux server guard: {why}");
            }
        }
    }
}

/// The file a parent test makes, with `create_new`, in the home it issues to a child test process, before it starts
/// the child: it names the parent's process id, the server the child is to use, and that server's folder.
pub const ISSUED: &str = "issued-socket";

/// For a parent test: a new home `<real root>/<name>` for a child test process that is to use `server`, by its real
/// path (no link in it), made here (`create_dir`, which fails when anything is there already) and only then held
/// ([`TestDir::create`]), and marked as issued: the file [`ISSUED`], made with `create_new`. The child is to be given
/// the home as `SHIFU_HOME`, `SHIFU_SOCKET` (the server's name) and the server's folder ([`TmuxServer::env`]); it
/// writes only once it has checked them ([`issued`]).
pub fn issue(name: &str, server: &TmuxServer) -> Result<TestDir, String> {
    use std::io::Write;
    let real_root = root().canonicalize().map_err(|e| format!("{}: {e}", root().display()))?;
    let home = TestDir::create(real_root.join(name)).map_err(|e| format!("{}: {e}", real_root.join(name).display()))?;
    let note = format!("{}\n{}\n{}", std::process::id(), server.name(), server.tmpdir().display());
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(home.join(ISSUED))
        .and_then(|mut file| file.write_all(note.as_bytes()))
        .map_err(|e| format!("{}: {e}", home.join(ISSUED).display()))?;
    Ok(home)
}

/// For a child test process, before it writes anything or starts anything: its server's name and its home, once it
/// is shown that process `issuer` (its parent) issued it them ([`issue`]): `SHIFU_HOME` is a folder named by its real
/// path (no link anywhere in it, which would lead elsewhere), holding the file [`ISSUED`] (a regular file, not a
/// link) that names `issuer`, the `SHIFU_SOCKET` given and the `TMUX_TMPDIR` given. A child run any other way (by
/// hand in a Shifu terminal, say, where `SHIFU_SOCKET` names the running Shifu's server and `SHIFU_HOME` its home) is
/// refused.
pub fn issued(issuer: i32) -> Result<(String, PathBuf), String> {
    let home = PathBuf::from(std::env::var_os("SHIFU_HOME").ok_or("SHIFU_HOME is not set")?);
    let socket = std::env::var("SHIFU_SOCKET").map_err(|_| "SHIFU_SOCKET is not set".to_string())?;
    let tmpdir = std::env::var_os("TMUX_TMPDIR").ok_or("TMUX_TMPDIR is not set")?;
    if home.canonicalize().ok().as_deref() != Some(home.as_path()) {
        return Err(format!("SHIFU_HOME={} is not named by its real path", home.display()));
    }
    if !std::fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir()) {
        return Err(format!("SHIFU_HOME={} is not a folder", home.display()));
    }
    let note = home.join(ISSUED);
    let note = std::fs::symlink_metadata(&note)
        .ok()
        .filter(|m| m.file_type().is_file())
        .and_then(|_| std::fs::read_to_string(&note).ok())
        .unwrap_or_default();
    let expected = format!("{issuer}\n{socket}\n{}", Path::new(&tmpdir).display());
    if note != expected {
        return Err(format!("SHIFU_HOME={} was not issued by process {issuer} for {socket} in {}", home.display(), Path::new(&tmpdir).display()));
    }
    Ok((socket, home))
}

/// Process groups a test started, each ended when the guard is dropped, as the test ends, passed or panicked: every
/// process still in one is sent SIGKILL. The process tmux starts in a pane leads a group of its own, and what it
/// starts stays in that group: a child that ignores SIGHUP, as children of a process that ignores it do, outlives a
/// hangup, its parent's end and its tmux server's (#477). Only the groups recorded here are signalled, by their id,
/// and not one whose id has since been given to another process ([`Group`]).
#[derive(Debug, Default)]
pub struct ProcessGroups(Mutex<Vec<Group>>);

impl ProcessGroups {
    pub const fn new() -> ProcessGroups {
        ProcessGroups(Mutex::new(Vec::new()))
    }

    /// Records the group led by `pid` ([`Group::led_by`]), and returns it: a test whose process may be killed before
    /// its guard can run writes it where its parent reads it back ([`ProcessGroups::add_lines`]).
    pub fn add(&self, pid: i32) -> Group {
        let group = Group::led_by(pid);
        self.push(group);
        group
    }

    /// Records the groups written one a line (each a [`Group`] as it prints), by a process that may have been killed
    /// before it could end them; a line that is not one is skipped.
    pub fn add_lines(&self, text: &str) {
        text.lines().filter_map(|line| line.parse().ok()).for_each(|group| self.push(group));
    }

    fn push(&self, group: Group) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(group);
    }

    /// Ends every group recorded so far, and forgets them.
    pub fn end_all(&self) {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner())).into_iter().for_each(Group::end);
    }
}

impl Drop for ProcessGroups {
    fn drop(&mut self) {
        self.end_all();
    }
}

/// A process group a test started, as it was when recorded: its id, which is its leader's process id, and when that
/// leader started (none if it had already ended), so that an id given since to another process is told apart.
/// Prints as `<id> <start>` (`-` for none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    id: i32,
    started: Option<u64>,
}

impl Group {
    /// The group led by `pid`, a process the test started that leads its own group: a tmux pane's process (its
    /// `#{pane_pid}`), or a child started with `process_group(0)`.
    pub fn led_by(pid: i32) -> Group {
        // Signalled as -id: 1 or less would be every process, or the caller's own group.
        assert!(pid > 1, "{pid} is not a process group a test started");
        Group { id: pid, started: started(pid) }
    }

    /// Sends SIGKILL to every process in the group, unless a process started at another time holds its id now: the
    /// id was given out again, and that process and its group are not the test's. While a process group lives, its
    /// id is not given to a new process; so with the leader gone, what is left in the group (children that outlived
    /// it) is the test's own.
    fn end(self) {
        let now = started(self.id);
        if now.is_none() || now == self.started {
            end_group(self.id);
        }
    }
}

impl std::fmt::Display for Group {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.started {
            Some(started) => write!(f, "{} {started}", self.id),
            None => write!(f, "{} -", self.id),
        }
    }
}

impl std::str::FromStr for Group {
    type Err = ();

    fn from_str(line: &str) -> Result<Group, ()> {
        let (id, started) = line.trim().split_once(' ').ok_or(())?;
        let id: i32 = id.parse().map_err(|_| ())?;
        let started = if started == "-" { None } else { Some(started.parse().map_err(|_| ())?) };
        (id > 1).then_some(Group { id, started }).ok_or(())
    }
}

/// When the process `pid` started, as the system keeps it (in microseconds on macOS, clock ticks since boot on
/// Linux); none once it is gone.
#[cfg(target_os = "macos")]
fn started(pid: i32) -> Option<u64> {
    // SAFETY: an all-zero proc_bsdinfo is a valid value of this plain C struct.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a proc_bsdinfo of `size` bytes, what PROC_PIDTBSDINFO fills.
    let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size) };
    (n == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

/// From `/proc/<pid>/stat`, field 22.
#[cfg(not(target_os = "macos"))]
fn started(pid: i32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

/// Sends SIGKILL to every process in the group `pgid`; a group already gone is no error.
fn end_group(pgid: i32) {
    // -1 would be every process, 0 the caller's own group.
    if pgid > 1 {
        // SAFETY: a plain syscall, to a group of the test's own.
        unsafe { libc::kill(-pgid, libc::SIGKILL) };
    }
}
