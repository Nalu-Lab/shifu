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
/// The folder is made by [`TmuxServer::new`], new and empty (`mkdtemp`, mode 700). The test gives it as `TMUX_TMPDIR`
/// to every tmux command for this server and to every process it hands the server to ([`TmuxServer::env`]): tmux
/// puts the socket of `-L <name>` in `$TMUX_TMPDIR/tmux-<uid>/`, so the code under test, which names the server by
/// `-L <name>`, finds it there. The guard acts only on the server whose socket is in its own folder, and removes
/// nothing outside it: no socket, lock or server is resolved from an inherited `TMUX_TMPDIR`, or in
/// `/tmp/tmux-<uid>`. An inherited `TMUX_TMPDIR` is only where the new folder is made ([`TmuxServer::new`]).
///
/// Stopping the server only sends its panes' processes SIGHUP, which one that ignores it (as an agent busy shutting
/// down may) outlives, with what it started (#477). So each pane's process group is sent SIGKILL first: the process
/// tmux starts in a pane leads a group of its own, which what it starts stays in. Only live panes count: once a pane's
/// process has ended, its id may have gone to another process (and some tmux versions name none for a dead pane). A
/// test that ends a pane's process while its children may run on records the pane's group in [`ProcessGroups`] when
/// the pane starts.
#[derive(Debug)]
pub struct TmuxServer {
    tmux: PathBuf,
    name: String,
    /// The server's `TMUX_TMPDIR`.
    dir: PathBuf,
    /// Whether this guard made `dir`, and removes it.
    owns_dir: bool,
}

impl TmuxServer {
    /// The guard of the server the test is about to start with `tmux -L <name>`, in a new folder of its own.
    ///
    /// The folder is made in the inherited `TMUX_TMPDIR` when that is an existing folder of this user's and the
    /// socket's path stays within what tmux can use ([`SOCKET_PATH_MAX`]), else in `/tmp`. Under
    /// `scripts/dev/isolated-test.sh`, that is the wrapper's private tmux folder, which it removes on its way out,
    /// first stopping every server whose socket is in it at any depth: so a test process killed before its guards ran
    /// leaves no server running behind the wrapper. An inherited `TMUX_TMPDIR` that is itself a guard's folder (a
    /// child test process handed its parent's server) counts as the folder it is in, so that the new folder is not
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
        Ok(TmuxServer { tmux: tmux.into(), dir: private_dir(&name), name, owns_dir: true })
    }

    /// The guard, in a child test process, of the server its parent's guard made `dir` for and handed it in
    /// `TMUX_TMPDIR`: it ends the server and removes the socket, and leaves the folder to the parent's guard. Made, as
    /// every guard is, before that server starts.
    ///
    /// Refused, with no guard to drop, unless `name` is one plain name ([`check_name`]), `dir` is a folder a guard made
    /// ([`guard_folder`]), and nothing of that name is there yet ([`check_unused`]): a server, socket, lock or anything
    /// else already there is someone else's, which this guard, or tmux itself, would end or remove.
    pub fn handed(tmux: impl Into<PathBuf>, name: impl Into<String>, dir: impl AsRef<Path>) -> Result<TmuxServer, String> {
        let name = name.into();
        check_name(&name)?;
        let dir = guard_folder(dir.as_ref())?;
        // Checked before the guard exists, so that a refusal leaves nothing to drop.
        check_unused(&dir, &name)?;
        Ok(TmuxServer { tmux: tmux.into(), name, dir, owns_dir: false })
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
        lock_beside(&self.socket_path(), &self.name)
    }
}

/// `<dir>/tmux-<uid>/<name>`, where tmux puts the socket of `-L <name>` when `TMUX_TMPDIR` is `dir`.
fn socket_in(dir: &Path, name: &str) -> PathBuf {
    // SAFETY: getuid cannot fail.
    dir.join(format!("tmux-{}", unsafe { libc::getuid() })).join(name)
}

/// Shifu's start lock for the server `name`, beside its `socket`.
fn lock_beside(socket: &Path, name: &str) -> PathBuf {
    socket.with_file_name(format!("{name}.shifu-start.lock"))
}

/// Whether a server named `name` (one plain name, [`check_name`]) may be started in the guard's folder `dir` by a
/// test that did not make the folder: tmux's folder in it (`tmux-<uid>`), if there is one yet, is a real folder of
/// this user's, never a link that leads elsewhere, and holds nothing named `name` or starting with `<name>.`. Those are
/// the server's: its socket, tmux's own `<name>.lock` (which a starting server removes), Shifu's
/// `<name>.shifu-start.lock`, and whatever else may come to be named after it. Anything of the kind there already, a
/// link included, is someone else's.
pub fn check_unused(dir: &Path, name: &str) -> Result<(), String> {
    let sockets = socket_in(dir, name).parent().expect("a socket path has a folder").to_path_buf();
    match std::fs::symlink_metadata(&sockets) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        // SAFETY: getuid cannot fail.
        Ok(m) if m.file_type().is_dir() && m.uid() == unsafe { libc::getuid() } => {}
        _ => return Err(format!("{} is not tmux's folder of this user's", sockets.display())),
    }
    let entries = std::fs::read_dir(&sockets).map_err(|e| format!("{} cannot be read: {e}", sockets.display()))?;
    let prefix = format!("{name}.");
    for entry in entries {
        let entry = entry.map_err(|e| format!("{} cannot be read: {e}", sockets.display()))?;
        let found = entry.file_name();
        let found = found.to_string_lossy();
        if found == name || found.starts_with(&prefix) {
            return Err(format!("{} is already there: that server is not this guard's to start or stop", entry.path().display()));
        }
    }
    Ok(())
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
const FOLDER_PREFIX: &str = "shifu-t.";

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

/// The folder named by `TMUX_TMPDIR`, once it is shown to be one a [`TmuxServer`] guard made ([`guard_folder`]). A
/// child test process checks this before it uses the server its parent's guard handed it there
/// ([`TmuxServer::handed`]).
pub fn handed_folder() -> Result<PathBuf, String> {
    let dir = PathBuf::from(std::env::var_os("TMUX_TMPDIR").filter(|d| !d.is_empty()).ok_or("TMUX_TMPDIR is not set")?);
    guard_folder(&dir).map_err(|why| format!("TMUX_TMPDIR: {why}"))
}

/// The guard, in a child test process, of the server its parent handed it in its environment: `SHIFU_SOCKET` names
/// it and `TMUX_TMPDIR` is its folder ([`handed_folder`]), checked as [`TmuxServer::handed`] checks them. Made before
/// the child starts that server or does anything else, so that one run any other way (by hand in a Shifu terminal,
/// where `SHIFU_SOCKET` names the running Shifu's server) is refused first.
pub fn handed_from_env(tmux: impl Into<PathBuf>) -> Result<TmuxServer, String> {
    let name = std::env::var("SHIFU_SOCKET").map_err(|_| "SHIFU_SOCKET is not set".to_string())?;
    TmuxServer::handed(tmux, name, handed_folder()?)
}

/// `dir`, once it is shown to be a folder a [`TmuxServer`] guard made: a real folder (not a link), by its real path,
/// named `shifu-t.*`, this user's, that no one else can open.
pub fn guard_folder(dir: &Path) -> Result<PathBuf, String> {
    let real = dir.canonicalize().is_ok_and(|real| real == dir);
    let named = real && dir.file_name().and_then(OsStr::to_str).is_some_and(|n| n.starts_with(FOLDER_PREFIX));
    // SAFETY: getuid cannot fail.
    let own = std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_dir() && m.uid() == unsafe { libc::getuid() } && m.mode() & 0o777 == 0o700);
    if named && own {
        Ok(dir.to_path_buf())
    } else {
        Err(format!("{} is not a folder a test's tmux server guard made", dir.display()))
    }
}

impl Drop for TmuxServer {
    fn drop(&mut self) {
        let panes = self.tmux().args(["list-panes", "-a", "-F", "#{pane_dead} #{pane_pid}"]).output();
        if let Ok(panes) = panes
            && panes.status.success()
        {
            String::from_utf8_lossy(&panes.stdout)
                .lines()
                .filter_map(|line| line.strip_prefix("0 ")?.trim().parse().ok())
                .for_each(end_group);
        }
        let _ = self.tmux().arg("kill-server").output();
        let socket = self.socket_path();
        // The socket goes only once nothing listens on it (the connection is refused, or the socket is gone). A server
        // that did not stop (the tmux given could not talk to it) keeps its socket, and its folder, by which it can
        // still be reached and stopped; so does one that cannot be checked (no access to the socket).
        let gone = || match UnixStream::connect(&socket) {
            Ok(_) => false,
            Err(e) => matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound),
        };
        let stopped = (0..50).any(|_| gone() || {
            std::thread::sleep(Duration::from_millis(20));
            false
        });
        if stopped && std::fs::symlink_metadata(&socket).is_ok_and(|m| m.file_type().is_socket()) {
            let _ = std::fs::remove_file(&socket);
        }
        let lock = self.lock_path();
        if std::fs::symlink_metadata(&lock).is_ok_and(|m| m.file_type().is_file()) {
            let _ = std::fs::remove_file(&lock);
        }
        // Then the folder this guard made, with what is left in it.
        if stopped && self.owns_dir {
            let _ = remove_tree(&self.dir);
        }
    }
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
