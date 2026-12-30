//! On-demand, metadata-only allocation totals. No transcript is opened, and no file index survives a scan.
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
#[cfg(test)]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(target_os = "macos")]
use std::os::macos::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
#[cfg(target_os = "macos")]
use std::process::{Command, Stdio};
#[cfg(target_os = "macos")]
use std::os::unix::process::CommandExt;
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
#[derive(serde::Deserialize)]
struct MetadataRow { record_type: String, first: String, second: String }

/// The OS sandbox enforces no writes at the actual SQLite sidecar opens, including after a writer exits.
fn metadata_rows(path: &Path, stop: &AtomicBool) -> Result<(Vec<Vec<String>>, Vec<Vec<String>>), String> {
    check(stop)?;
    if !open_root(path).and_then(|f| f.metadata()).is_ok_and(|m| m.is_file() && !offline(&m)) { return Err("metadata_database_unavailable".into()); }
    #[cfg(not(target_os = "macos"))]
    return Err("metadata_reader_unavailable".into());
    #[cfg(target_os = "macos")]
    {
        let sql = "PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; SELECT 'thread' AS record_type, id AS first, rollout_path AS second FROM threads UNION ALL SELECT 'edge', parent_thread_id, child_thread_id FROM thread_spawn_edges";
        let output = sandboxed_query(path, sql, stop)?;
        let rows: Vec<MetadataRow> = if output.is_empty() { Vec::new() } else { serde_json::from_slice(&output).map_err(|_| "metadata_schema_unavailable")? };
        let mut threads = Vec::new();
        let mut edges = Vec::new();
        for row in rows {
            match row.record_type.as_str() {
                "thread" => threads.push(vec![row.first, row.second]),
                "edge" => edges.push(vec![row.first, row.second]),
                _ => return Err("metadata_schema_unavailable".into()),
            }
        }
        Ok((threads, edges))
    }
}

#[cfg(target_os = "macos")]
fn sandboxed_query(path: &Path, sql: &str, stop: &AtomicBool) -> Result<Vec<u8>, String> {
    check(stop)?;
    for suffix in ["-wal", "-shm"] {
        let file = PathBuf::from(format!("{}{suffix}", path.display()));
        match open_root(&file).and_then(|f| f.metadata()) {
            Ok(m) if m.is_file() && !offline(&m) => {},
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
            _ => return Err("metadata_reader_sidecars_unavailable".into()),
        }
    }
    let profile = "(version 1)(allow default)(deny file-write*)(deny network*)";
    let mut child = Command::new("/usr/bin/sandbox-exec").args(["-p", profile, "/usr/bin/sqlite3", "-init", "/dev/null", "-readonly", "-nofollow", "-json"])
        .arg(path).arg(sql).env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0)
        .spawn().map_err(|_| "metadata_reader_unavailable")?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let overflow = Arc::new(AtomicBool::new(false));
    let drain = |stream: Box<dyn Read + Send>, limit: usize, overflow: Arc<AtomicBool>| std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = stream.take(limit as u64 + 1).read_to_end(&mut bytes);
        if bytes.len() > limit { overflow.store(true, Ordering::Relaxed); }
        result.map(|_| bytes)
    });
    let out = drain(Box::new(stdout), 16 * 1024 * 1024, overflow.clone());
    let err = drain(Box::new(stderr), 64 * 1024, overflow.clone());
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if stop.load(Ordering::Relaxed) || overflow.load(Ordering::Relaxed) || Instant::now() >= deadline {
            shifu::subprocess::kill_and_reap(&mut child, true);
            break None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => { shifu::subprocess::kill_and_reap(&mut child, true); break None; },
        }
    };
    let output = out.join().map_err(|_| "metadata_reader_unavailable")?.map_err(|_| "metadata_reader_unavailable")?;
    let _ = err.join();
    check(stop)?;
    if overflow.load(Ordering::Relaxed) { return Err("metadata_output_limit".into()); }
    if !status.is_some_and(|s| s.success()) { return Err("metadata_reader_unavailable".into()); }
    Ok(output)
}

#[derive(Default)]
struct ScanState {
    active: Option<(String, Arc<AtomicBool>)>,
    early: std::collections::VecDeque<String>,
    finished: std::collections::VecDeque<String>,
}

#[derive(Default)]
pub struct Scans(Mutex<ScanState>);

impl Scans {
    pub fn start(&self, id: &str) -> Result<Arc<AtomicBool>, String> {
        let mut state = self.0.lock().map_err(|_| "scan lock unavailable")?;
        if let Some(index) = state.early.iter().position(|current| current == id) {
            state.early.remove(index);
            state.finished.push_back(id.to_owned());
            if state.finished.len() > 64 { state.finished.pop_front(); }
            return Err("storage_scan_cancelled".into());
        }
        if state.active.is_some() { return Err("storage_scan_busy".into()); }
        let stop = Arc::new(AtomicBool::new(false));
        state.active = Some((id.to_owned(), stop.clone()));
        Ok(stop)
    }
    pub fn cancel(&self, id: &str) {
        if let Ok(mut state) = self.0.lock() {
            if let Some((_, stop)) = state.active.as_ref().filter(|(current, _)| current == id) {
                stop.store(true, Ordering::Relaxed);
            } else if !state.finished.iter().any(|current| current == id) && !state.early.iter().any(|current| current == id) {
                state.early.push_back(id.to_owned());
                if state.early.len() > 64 { state.early.pop_front(); }
            }
        }
    }
    pub fn finish(&self, id: &str) {
        if let Ok(mut state) = self.0.lock() {
            if state.active.as_ref().is_some_and(|(current, _)| current == id) {
                state.active = None;
                state.finished.push_back(id.to_owned());
                if state.finished.len() > 64 { state.finished.pop_front(); }
            }
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Total { pub allocated: u64, pub file_bytes: u64, pub files: usize }

impl Total {
    fn add(&mut self, m: &Metadata) {
        self.allocated += m.blocks() * 512;
        self.file_bytes += m.len();
        self.files += 1;
    }
}

#[derive(Serialize)]
pub struct Reading {
    pub machine: String,
    pub measured_at: u64,
    pub roots: BTreeMap<String, String>,
    pub unit: &'static str,
    pub complete: bool,
    pub totals: BTreeMap<String, Total>,
    pub linked: Total,
    pub linked_sessions: usize,
    /// Only an in-memory comparison key. Never persisted as a per-session list.
    pub linked_key: String,
    pub issues: BTreeMap<String, usize>,
}

fn check(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) { Err("storage_scan_cancelled".into()) } else { Ok(()) }
}

fn issue(issues: &mut BTreeMap<String, usize>, why: &str) { *issues.entry(why.into()).or_default() += 1; }

fn offline(m: &Metadata) -> bool {
    #[cfg(target_os = "macos")]
    { m.st_flags() & 0x40000000 != 0 } // UF_DATALESS: do not hydrate File Provider/iCloud files.
    #[cfg(not(target_os = "macos"))]
    { let _ = m; false }
}

fn open_at(parent: i32, name: &std::ffi::OsStr) -> std::io::Result<File> {
    let name = CString::new(name.as_bytes())?;
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatat(parent, name.as_ptr(), &mut stat, libc::AT_SYMLINK_NOFOLLOW) } != 0 { return Err(std::io::Error::last_os_error()); }
    #[cfg(target_os = "macos")]
    if stat.st_flags & 0x40000000 != 0 { return Err(std::io::Error::other("cloud_placeholder")); }
    let kind = stat.st_mode & libc::S_IFMT;
    if kind != libc::S_IFREG && kind != libc::S_IFDIR { return Err(std::io::Error::other("link or unsupported file")); }
    #[cfg(target_os = "macos")]
    let access = if kind == libc::S_IFDIR { libc::O_RDONLY | libc::O_DIRECTORY } else { libc::O_EVTONLY };
    #[cfg(not(target_os = "macos"))]
    let access = if kind == libc::S_IFDIR { libc::O_RDONLY | libc::O_DIRECTORY } else { libc::O_PATH };
    // No symlinks, FIFOs, or device reads. Every descendant is resolved against its already-open parent.
    let fd = unsafe { libc::openat(parent, name.as_ptr(), access | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if fd < 0 { return Err(std::io::Error::last_os_error()); }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn open_root(path: &Path) -> std::io::Result<File> {
    if !path.is_absolute() { return Err(std::io::Error::other("non-absolute root")); }
    let mut file = File::open("/")?;
    for part in path.components() {
        match part {
            Component::RootDir => {},
            Component::Normal(name) => file = open_at(file.as_raw_fd(), name)?,
            _ => return Err(std::io::Error::other("non-local root")),
        }
    }
    Ok(file)
}

/// Read directory names through the held descriptor; a renamed directory cannot redirect traversal.
fn names(dir: &File, stop: &AtomicBool) -> std::io::Result<Vec<std::ffi::OsString>> {
    let fd = unsafe { libc::dup(dir.as_raw_fd()) };
    if fd < 0 { return Err(std::io::Error::last_os_error()); }
    let stream = unsafe { libc::fdopendir(fd) };
    if stream.is_null() { unsafe { libc::close(fd); } return Err(std::io::Error::last_os_error()); }
    struct Directory(*mut libc::DIR);
    impl Drop for Directory { fn drop(&mut self) { unsafe { libc::closedir(self.0); } } }
    let stream = Directory(stream);
    let mut result = Vec::new();
    loop {
        if stop.load(Ordering::Relaxed) { return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled")); }
        // readdir's pointer lives until the next call; copy the name before then.
        #[cfg(target_os = "macos")]
        let errno = unsafe { libc::__error() };
        #[cfg(not(target_os = "macos"))]
        let errno = unsafe { libc::__errno_location() };
        unsafe { *errno = 0; }
        let entry = unsafe { libc::readdir(stream.0) };
        if entry.is_null() {
            if unsafe { *errno } != 0 { return Err(std::io::Error::last_os_error()); }
            break;
        }
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
        if name != b"." && name != b".." {
            result.push(std::ffi::OsStr::from_bytes(name).to_owned());
        }
    }
    Ok(result)
}

#[derive(Clone)]
struct Observed { identity: (u64, u64), size: u64, allocated: u64, modified: (i64, i64) }

impl Observed {
    fn of(m: &Metadata) -> Self { Self { identity: (m.dev(), m.ino()), size: m.len(), allocated: m.blocks() * 512, modified: (m.mtime(), m.mtime_nsec()) } }
    fn unchanged(&self, m: &Metadata) -> bool {
        self.identity == (m.dev(), m.ino()) && self.size == m.len() && self.allocated == m.blocks() * 512 && self.modified == (m.mtime(), m.mtime_nsec())
    }
}

fn walk(file: File, relative: PathBuf, stop: &AtomicBool, found: &mut BTreeMap<PathBuf, Observed>, directories: &mut BTreeMap<PathBuf, Observed>, issues: &mut BTreeMap<String, usize>) -> Result<(), String> {
    check(stop)?;
    let before = match file.metadata() { Ok(m) => m, Err(_) => { issue(issues, "unreadable"); return Ok(()); } };
    if offline(&before) { issue(issues, "cloud_placeholder"); return Ok(()); }
    if before.is_dir() {
        directories.insert(relative.clone(), Observed::of(&before));
        match names(&file, stop) {
            Ok(entries) => for name in entries {
                check(stop)?;
                match open_at(file.as_raw_fd(), &name) {
                    Ok(child) => walk(child, relative.join(name), stop, found, directories, issues)?,
                    Err(error) => issue(issues, if error.to_string() == "cloud_placeholder" { "cloud_placeholder" } else { "unreadable_or_link" }),
                }
            },
            Err(_) => issue(issues, "unreadable"),
        }
    } else if before.is_file() {
        found.insert(relative, Observed::of(&before));
    } else { issue(issues, "unsupported_file"); }
    if !file.metadata().is_ok_and(|after| Observed::of(&before).unchanged(&after)) { issue(issues, "changed"); }
    Ok(())
}

#[cfg(test)]
#[link(name = "sqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(path: *const libc::c_char, db: *mut *mut libc::c_void, flags: i32, vfs: *const libc::c_char) -> i32;
    fn sqlite3_close(db: *mut libc::c_void) -> i32;
    fn sqlite3_exec(db: *mut libc::c_void, sql: *const libc::c_char, callback: Option<unsafe extern "C" fn(*mut libc::c_void, i32, *mut *mut libc::c_char, *mut *mut libc::c_char) -> i32>, data: *mut libc::c_void, error: *mut *mut libc::c_char) -> i32;
    fn sqlite3_progress_handler(db: *mut libc::c_void, count: i32, callback: Option<unsafe extern "C" fn(*mut libc::c_void) -> i32>, data: *mut libc::c_void);
}

#[cfg(test)]
struct Database(*mut libc::c_void);
#[cfg(test)]
impl Drop for Database { fn drop(&mut self) { unsafe { sqlite3_close(self.0); } } }

#[cfg(test)]
impl Database {
    fn open(path: &Path) -> Result<Self, String> {
        // WAL readers may coordinate in existing shared memory. Never create missing sidecars in a user root.
        let held = open_root(path).map_err(|_| "metadata_database_unavailable")?;
        if !held.metadata().is_ok_and(|m| m.is_file() && !offline(&m)) { return Err("metadata_database_unavailable".into()); }
        let mut header = [0u8; 20];
        File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
            .and_then(|mut file| file.read_exact(&mut header)).map_err(|_| "metadata_database_unavailable")?;
        if header[18] == 2 || header[19] == 2 {
            for suffix in ["-wal", "-shm"] {
                let sidecar = PathBuf::from(format!("{}{suffix}", path.display()));
                if !open_root(&sidecar).and_then(|f| f.metadata()).is_ok_and(|m| m.is_file() && !offline(&m)) {
                    return Err("metadata_reader_sidecars_unavailable".into());
                }
            }
        }
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| "invalid database path")?;
        let mut db = std::ptr::null_mut();
        // READONLY | NOFOLLOW. No CREATE, no immutable flag (which would silently ignore a live WAL).
        let status = unsafe { sqlite3_open_v2(path.as_ptr(), &mut db, 0x1 | 0x01000000, std::ptr::null()) };
        let result = Self(db);
        if status != 0 { return Err("metadata_database_unavailable".into()); }
        Ok(result)
    }
    fn query(&self, sql: &str, stop: &AtomicBool) -> Result<Vec<Vec<String>>, String> {
        unsafe extern "C" fn row(data: *mut libc::c_void, n: i32, values: *mut *mut libc::c_char, _: *mut *mut libc::c_char) -> i32 {
            let rows = unsafe { &mut *(data as *mut Vec<Vec<String>>) };
            let mut row = Vec::new();
            for i in 0..n { let p = unsafe { *values.add(i as usize) }; row.push(if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }); }
            rows.push(row);
            0
        }
        unsafe extern "C" fn cancelled(data: *mut libc::c_void) -> i32 { unsafe { &*(data as *const AtomicBool) }.load(Ordering::Relaxed) as i32 }
        check(stop)?;
        let sql = CString::new(sql).map_err(|_| "invalid query")?;
        let mut rows: Vec<Vec<String>> = Vec::new();
        unsafe { sqlite3_progress_handler(self.0, 100, Some(cancelled), stop as *const _ as *mut _); }
        let result = unsafe { sqlite3_exec(self.0, sql.as_ptr(), Some(row), &mut rows as *mut _ as *mut _, std::ptr::null_mut()) };
        unsafe { sqlite3_progress_handler(self.0, 0, None, std::ptr::null_mut()); }
        check(stop)?;
        if result != 0 { return Err("metadata_schema_unavailable".into()); }
        Ok(rows)
    }
}

fn machine() -> String {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" { fn gethostuuid(id: *mut u8, wait: *const libc::timespec) -> i32; }
        let mut id = [0u8; 16];
        if unsafe { gethostuuid(id.as_mut_ptr(), &libc::timespec { tv_sec: 0, tv_nsec: 0 }) } == 0 { return id.iter().map(|b| format!("{b:02x}")).collect(); }
    }
    String::new() // No stable identity means comparisons are unavailable.
}

pub fn collect(codex: &Path, shifu: &Path, screenshots: &Path, session_ids: Vec<String>, stop: &AtomicBool) -> Result<Reading, String> {
    let mut reading = Reading { machine: machine(), measured_at: shifu::agent::now_secs(), roots: BTreeMap::new(), unit: "bytes-decimal", complete: true, totals: BTreeMap::new(), linked: Total::default(), linked_sessions: 0, linked_key: String::new(), issues: BTreeMap::new() };
    let roots = [("sessions", codex.join("sessions")), ("archived_sessions", codex.join("archived_sessions")), ("attachments", codex.join("attachments")), ("drops", shifu.join("drops")), ("screenshots", screenshots.to_path_buf())];
    let mut all_sessions = BTreeMap::new();
    let mut observed = BTreeMap::new();
    let mut identities = BTreeSet::new();
    let mut absent = Vec::new();
    for (label, path) in roots {
        reading.roots.insert(label.into(), path.to_string_lossy().into_owned());
        let mut found = BTreeMap::new();
        let mut directories = BTreeMap::new();
        match open_root(&path) {
            Ok(file) => walk(file, PathBuf::new(), stop, &mut found, &mut directories, &mut reading.issues)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => absent.push(path.clone()),
            Err(error) => issue(&mut reading.issues, if error.to_string() == "cloud_placeholder" { "cloud_placeholder" } else { "unreadable_or_link" }),
        }
        for (relative, directory) in directories { observed.insert(path.join(relative), directory); }
        let mut total = Total::default();
        for (relative, file) in &found {
            if identities.insert(file.identity) { total.allocated += file.allocated; total.file_bytes += file.size; total.files += 1; }
            if label == "sessions" || label == "archived_sessions" { all_sessions.insert(path.join(relative), file.clone()); }
            observed.insert(path.join(relative), file.clone());
        }
        reading.totals.insert(label.into(), total);
    }
    // Only fixed-root state databases, WAL and SHM; no transcript or database contents enter the totals.
    reading.roots.insert("databases".into(), codex.to_string_lossy().into_owned());
    let mut databases = Total::default();
    let mut metadata_db = None;
    if let Ok(root) = open_root(codex) {
        if let Ok(m) = root.metadata() { observed.insert(codex.to_path_buf(), Observed::of(&m)); }
        if let Ok(entries) = names(&root, stop) {
            for name in entries {
                check(stop)?;
                let text = name.to_string_lossy();
                if !(text.ends_with(".sqlite") || text.ends_with(".sqlite-wal") || text.ends_with(".sqlite-shm")) { continue; }
                match open_at(root.as_raw_fd(), &name).and_then(|f| f.metadata()) {
                    Ok(m) if m.is_file() && !offline(&m) => {
                        if identities.insert((m.dev(), m.ino())) { databases.add(&m); }
                        if text == "state_5.sqlite" { metadata_db = Some(codex.join(&name)); }
                        observed.insert(codex.join(&name), Observed::of(&m));
                    },
                    _ => issue(&mut reading.issues, "unreadable_or_link"),
                }
            }
        } else { issue(&mut reading.issues, "unreadable"); }
    }
    reading.totals.insert("databases".into(), databases);
    let mut linked: BTreeSet<String> = session_ids.into_iter().filter(|s| !s.is_empty()).collect();
    let metadata = metadata_db.ok_or_else(|| "metadata_database_unavailable".to_string()).and_then(|path| metadata_rows(&path, stop));
    match metadata {
        Ok((threads, edges)) => {
            let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for edge in edges {
                check(stop)?;
                children.entry(edge[0].clone()).or_default().push(edge[1].clone());
            }
            let mut pending: std::collections::VecDeque<String> = linked.iter().cloned().collect();
            while let Some(parent) = pending.pop_front() {
                check(stop)?;
                for child in children.remove(&parent).unwrap_or_default() {
                    if linked.insert(child.clone()) { pending.push_back(child); }
                }
            }
            let mut linked_files = BTreeSet::new();
            let mut indexed_files = BTreeSet::new();
            let mut resolved = BTreeSet::new();
            let mut count_linked = |id: &String, file: &Observed| {
                if linked.contains(id) {
                    resolved.insert(id.clone());
                    if linked_files.insert(file.identity) {
                        reading.linked.allocated += file.allocated;
                        reading.linked.file_bytes += file.size;
                        reading.linked.files += 1;
                    }
                }
            };
            // Codex can keep the nominal .jsonl path in SQLite after packing the file.
            // Defer those matches until all exact owners are known, including hard-link aliases.
            let mut packed = BTreeMap::new();
            for row in &threads {
                check(stop)?;
                let (id, path) = (&row[0], Path::new(&row[1]));
                if let Some(file) = all_sessions.get(path) {
                    indexed_files.insert(file.identity);
                    count_linked(id, file);
                    continue;
                }
                if row[1].ends_with(".jsonl") {
                    let sibling = PathBuf::from(format!("{}.zst", row[1]));
                    if let Some(file) = all_sessions.get(&sibling) {
                        // Two missing rows claim one file. Neither may win by scan order.
                        packed.entry(file.identity).and_modify(|owner| *owner = None).or_insert(Some((id, file)));
                        continue;
                    }
                }
                if linked.contains(id) { issue(&mut reading.issues, "linked_path_missing_or_outside_roots"); }
            }
            for (identity, owner) in packed {
                check(stop)?;
                if let Some((id, file)) = owner && indexed_files.insert(identity) { count_linked(id, file); }
            }
            // Report each unindexed file once, even when several names refer to its inode.
            for file in all_sessions.values() {
                check(stop)?;
                if indexed_files.insert(file.identity) { issue(&mut reading.issues, "unindexed_session_file"); }
            }
            if resolved != linked { issue(&mut reading.issues, "linked_session_missing"); }
            reading.linked_sessions = resolved.len();
        },
        Err(error) if error == "storage_scan_cancelled" => return Err(error),
        Err(error) => issue(&mut reading.issues, &error),
    }
    // Re-stat held paths without following links: changing files never become a complete reading.
    for (path, was) in &observed {
        check(stop)?;
        if !open_root(path).and_then(|f| f.metadata()).is_ok_and(|m| was.unchanged(&m)) { issue(&mut reading.issues, "changed"); }
    }
    for path in absent {
        check(stop)?;
        if !matches!(open_root(&path), Err(error) if error.kind() == std::io::ErrorKind::NotFound) { issue(&mut reading.issues, "changed"); }
    }
    // This opaque aggregate identity is for comparison only, not a saved per-conversation timeline.
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    linked.hash(&mut hash);
    reading.linked_key = format!("{:016x}", hash.finish());
    reading.complete = reading.issues.is_empty();
    check(stop)?;
    Ok(reading)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn fixture() -> (TestDir, PathBuf, PathBuf, Database) {
        let dir = TestDir::new("storage");
        let root = dir.path().canonicalize().unwrap();
        let codex = root.join("codex");
        let shifu = root.join("shifu");
        fs::create_dir_all(codex.join("sessions")).unwrap();
        fs::create_dir_all(&shifu).unwrap();
        let path = CString::new(codex.join("state_5.sqlite").as_os_str().as_bytes()).unwrap();
        let mut db = std::ptr::null_mut();
        assert_eq!(unsafe { sqlite3_open_v2(path.as_ptr(), &mut db, 6, std::ptr::null()) }, 0);
        let db = Database(db);
        db.query("CREATE TABLE threads (id TEXT, rollout_path TEXT); CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT)", &AtomicBool::new(false)).unwrap();
        (dir, codex, shifu, db)
    }

    fn record(db: &Database, root: &Path, id: &str, bytes: usize) -> PathBuf {
        let path = root.join("sessions").join(format!("{id}.jsonl"));
        // Not JSON: a transcript parser or first-line reader is unnecessary for these totals.
        fs::write(&path, vec![b'x'; bytes]).unwrap();
        db.query(&format!("INSERT INTO threads VALUES ('{id}', '{}')", path.display()), &AtomicBool::new(false)).unwrap();
        path
    }

    #[test]
    fn directory_total_contains_the_linked_subset_and_database_is_separate() {
        let (_dir, codex, shifu, db) = fixture();
        let main = record(&db, &codex, "main", 20 * 4096);
        let child = record(&db, &codex, "child", 10 * 4096);
        record(&db, &codex, "other", 70 * 4096);
        db.query("INSERT INTO thread_spawn_edges VALUES ('main', 'child'), ('main', 'child'), ('child', 'main')", &AtomicBool::new(false)).unwrap();
        fs::hard_link(&main, codex.join("sessions/main-hardlink.jsonl")).unwrap();
        drop(db);
        let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), vec!["main".into(), "main".into()], &AtomicBool::new(false)).unwrap();
        assert!(result.complete, "{:?}", result.issues);
        assert_eq!(result.totals["sessions"].file_bytes, 100 * 4096);
        assert_eq!(result.totals["sessions"].files, 3);
        assert_eq!(result.linked.file_bytes, 30 * 4096);
        assert_eq!(result.linked.allocated, fs::metadata(main).unwrap().blocks() * 512 + fs::metadata(child).unwrap().blocks() * 512);
        assert_eq!(result.linked_sessions, 2);
        assert_eq!(result.linked.files, 2);
        assert!(result.totals["databases"].allocated > 0);
        assert_eq!(result.totals["databases"].files, 1);
    }

    #[test]
    fn compressed_files_match_only_the_indexed_jsonl_path_and_stay_compressed() {
        let (_dir, codex, shifu, db) = fixture();
        let main = record(&db, &codex, "main", 20);
        let child = record(&db, &codex, "child", 39);
        record(&db, &codex, "unrelated", 7);
        let packed = child.with_extension("jsonl.zst");
        // Even a non-zstd payload must be counted from its metadata alone.
        fs::rename(&child, &packed).unwrap();
        fs::hard_link(&packed, codex.join("sessions/alias.jsonl.zst")).unwrap();
        db.query("INSERT INTO thread_spawn_edges VALUES ('main', 'child'), ('main', 'child')", &AtomicBool::new(false)).unwrap();
        drop(db);
        let inspect = || collect(&codex, &shifu, &shifu.join("computer/screenshots"), vec!["main".into()], &AtomicBool::new(false)).unwrap();
        let result = inspect();
        assert!(result.complete, "{:?}", result.issues);
        assert_eq!((result.linked_sessions, result.linked.files, result.linked.file_bytes), (2, 2, 59));
        assert_eq!(result.linked.allocated, (fs::metadata(main).unwrap().blocks() + fs::metadata(&packed).unwrap().blocks()) * 512);
        assert_eq!((result.totals["sessions"].files, result.totals["sessions"].file_bytes), (3, 66));
        assert!(!child.exists());
        assert_eq!(fs::read(&packed).unwrap(), vec![b'x'; 39]);

        // Once the plain file exists it wins. A separate compressed copy is still unaccounted for.
        fs::write(&child, b"plain").unwrap();
        let both = inspect();
        assert!(!both.complete);
        assert_eq!(both.linked.file_bytes, 25);
        assert_eq!(both.issues["unindexed_session_file"], 1);
    }

    #[test]
    fn a_compressed_path_already_indexed_for_another_session_cannot_fill_a_missing_row() {
        let (_dir, codex, shifu, db) = fixture();
        let plain = record(&db, &codex, "missing", 8);
        let packed = plain.with_extension("jsonl.zst");
        fs::rename(plain, &packed).unwrap();
        db.query(&format!("INSERT INTO threads VALUES ('owner', '{}')", packed.display()), &AtomicBool::new(false)).unwrap();
        drop(db);
        let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), vec!["missing".into()], &AtomicBool::new(false)).unwrap();
        assert!(!result.complete);
        assert_eq!((result.totals["sessions"].files, result.linked.files), (1, 0));
        assert_eq!(result.issues["linked_session_missing"], 1);
    }

    #[test]
    fn a_packed_hard_link_cannot_claim_a_different_threads_file_in_either_order() {
        for owner_path in ["owner.jsonl.zst", "owner.jsonl"] {
            for reverse in [false, true] {
                let (_dir, codex, shifu, db) = fixture();
                let other = codex.join("sessions/owner.jsonl.zst");
                fs::write(&other, b"other").unwrap();
                fs::hard_link(other, codex.join("sessions/missing.jsonl.zst")).unwrap();
                let mut rows = [("missing", "missing.jsonl"), ("owner", owner_path)];
                if reverse { rows.reverse(); }
                for (id, name) in rows {
                    let indexed = codex.join("sessions").join(name);
                    db.query(&format!("INSERT INTO threads VALUES ('{id}', '{}')", indexed.display()), &AtomicBool::new(false)).unwrap();
                }
                drop(db);
                let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), vec!["missing".into()], &AtomicBool::new(false)).unwrap();
                assert!(!result.complete);
                assert_eq!((result.linked_sessions, result.linked.files, result.totals["sessions"].files), (0, 0, 1));
                assert_eq!(result.issues["linked_session_missing"], 1);
            }
        }
    }

    #[test]
    fn packed_resolution_never_searches_other_directories_or_appends_to_arbitrary_names() {
        let (_dir, codex, shifu, db) = fixture();
        let archived = codex.join("archived_sessions");
        fs::create_dir(&archived).unwrap();
        let plain = archived.join("entry.jsonl");
        fs::write(plain.with_extension("jsonl.zst"), b"archived").unwrap();
        fs::write(codex.join("sessions/unrelated.txt.zst"), b"unattributed").unwrap();
        db.query(&format!("INSERT INTO threads VALUES ('archived', '{}'), ('other', '{}'), ('text', '{}')",
            plain.display(), codex.join("sessions/entry.jsonl").display(), codex.join("sessions/unrelated.txt").display()),
            &AtomicBool::new(false)).unwrap();
        drop(db);
        let ids = vec!["archived".into(), "other".into(), "text".into()];
        let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), ids, &AtomicBool::new(false)).unwrap();
        assert!(!result.complete);
        assert_eq!((result.linked_sessions, result.linked.files, result.linked.file_bytes), (1, 1, 8));
        assert_eq!(result.totals["archived_sessions"].files, 1);
        assert_eq!(result.issues["unindexed_session_file"], 1);
        assert_eq!(result.issues["linked_path_missing_or_outside_roots"], 2);
    }

    #[test]
    fn unindexed_copies_outside_paths_and_links_are_partial_without_opening_them() {
        let (dir, codex, shifu, db) = fixture();
        let main = record(&db, &codex, "main", 4096);
        fs::copy(main, codex.join("sessions/independent-copy.jsonl.zst")).unwrap();
        let outside = dir.path().join("outside.jsonl");
        fs::write(&outside, b"private message body").unwrap();
        symlink(&outside, codex.join("sessions/external-link")).unwrap();
        db.query(&format!("INSERT INTO threads VALUES ('outside', '{}')", outside.display()), &AtomicBool::new(false)).unwrap();
        drop(db);
        let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), vec!["main".into(), "outside".into()], &AtomicBool::new(false)).unwrap();
        assert!(!result.complete);
        assert_eq!(result.totals["sessions"].files, 2);
        assert_eq!(result.linked.files, 1);
        assert_eq!(result.issues["unindexed_session_file"], 1);
        assert_eq!(result.issues["unreadable_or_link"], 1);
        assert!(result.issues.contains_key("linked_path_missing_or_outside_roots"));
    }

    #[test]
    fn missing_metadata_and_missing_linked_ids_do_not_report_complete_zeroes() {
        let (_dir, codex, shifu, db) = fixture();
        drop(db);
        let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), vec!["absent".into()], &AtomicBool::new(false)).unwrap();
        assert!(!result.complete);
        assert_eq!(result.issues["linked_session_missing"], 1);
        fs::remove_file(codex.join("state_5.sqlite")).unwrap();
        let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), Vec::new(), &AtomicBool::new(false)).unwrap();
        assert!(!result.complete);
        assert_eq!(result.issues["metadata_database_unavailable"], 1);
    }

    #[test]
    fn cancelled_scan_does_not_produce_a_reading_and_old_cancel_does_not_stop_new_scan() {
        let scans = Scans::default();
        scans.cancel("before-start");
        assert!(matches!(scans.start("before-start"), Err(error) if error == "storage_scan_cancelled"));
        let stop = scans.start("one").unwrap();
        assert!(scans.start("two").is_err());
        scans.cancel("one");
        assert!(check(&stop).is_err());
        scans.finish("one");
        let next = scans.start("two").unwrap();
        scans.cancel("one");
        scans.finish("one");
        assert!(!next.load(Ordering::Relaxed));
        assert!(scans.start("three").is_err());
        let (_dir, codex, shifu, _db) = fixture();
        assert!(matches!(collect(&codex, &shifu, &shifu.join("computer/screenshots"), Vec::new(), &stop), Err(error) if error == "storage_scan_cancelled"));
    }

    #[test]
    fn readonly_database_rejects_writes_and_does_not_create_missing_files() {
        let (_dir, codex, _shifu, writer) = fixture();
        drop(writer);
        let reader = Database::open(&codex.join("state_5.sqlite")).unwrap();
        assert!(reader.query("DELETE FROM threads", &AtomicBool::new(false)).is_err());
        assert!(Database::open(&codex.join("missing.sqlite")).is_err());
        assert!(!codex.join("missing.sqlite").exists());
    }

    #[test]
    fn wal_metadata_is_visible_without_creating_missing_sidecars() {
        let (_dir, codex, shifu, writer) = fixture();
        writer.query("PRAGMA journal_mode=WAL", &AtomicBool::new(false)).unwrap();
        record(&writer, &codex, "in-wal", 4096);
        let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), vec!["in-wal".into()], &AtomicBool::new(false)).unwrap();
        assert!(result.complete, "{:?}", result.issues);
        assert_eq!(result.linked.files, 1);
        assert_eq!(result.totals["databases"].files, 3);
        writer.query("PRAGMA wal_checkpoint(TRUNCATE)", &AtomicBool::new(false)).unwrap();
        drop(writer);
        // Explicitly remove only this fixture's closed, checkpointed sidecars; SQLite can retain them.
        for suffix in ["-wal", "-shm"] {
            let path = codex.join(format!("state_5.sqlite{suffix}"));
            if path.exists() { fs::remove_file(path).unwrap(); }
        }
        assert!(!codex.join("state_5.sqlite-wal").exists());
        assert!(!codex.join("state_5.sqlite-shm").exists());
        assert!(metadata_rows(&codex.join("state_5.sqlite"), &AtomicBool::new(false)).is_err());
        assert!(!codex.join("state_5.sqlite-wal").exists());
        assert!(!codex.join("state_5.sqlite-shm").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sqlite_query_cancellation_interrupts_an_in_progress_metadata_read() {
        let (_dir, codex, _shifu, writer) = fixture();
        drop(writer);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(5)); worker_stop.store(true, Ordering::Relaxed); });
        let result = sandboxed_query(&codex.join("state_5.sqlite"), "WITH RECURSIVE ids(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM ids WHERE x<100000000) SELECT count(*) FROM ids", &stop);
        worker.join().unwrap();
        assert_eq!(result.unwrap_err(), "storage_scan_cancelled");
    }

    #[test]
    fn changing_file_metadata_cannot_match_the_original_reading() {
        let (_dir, codex, _shifu, db) = fixture();
        let file = record(&db, &codex, "changing", 4096);
        let before = Observed::of(&fs::metadata(&file).unwrap());
        fs::write(&file, vec![b'y'; 8192]).unwrap();
        assert!(!before.unchanged(&fs::metadata(&file).unwrap()));
    }

    #[test]
    fn symlinked_root_and_nonregular_files_are_never_followed_or_read() {
        let (dir, codex, shifu, db) = fixture();
        drop(db);
        let link = dir.path().canonicalize().unwrap().join("codex-link");
        symlink(&codex, &link).unwrap();
        let result = collect(&link, &shifu, &shifu.join("computer/screenshots"), Vec::new(), &AtomicBool::new(false)).unwrap();
        assert!(!result.complete);
        assert_eq!(result.totals["sessions"].files, 0);
        let fifo = CString::new(codex.join("sessions/pipe").as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let result = collect(&codex, &shifu, &shifu.join("computer/screenshots"), Vec::new(), &AtomicBool::new(false)).unwrap();
        assert!(!result.complete);
        assert_eq!(result.totals["sessions"].files, 0);
    }
}
