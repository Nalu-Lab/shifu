//! 查找我的项目: the first-run guide's look for project folders (onboarding.ts). Only names and modification times
//! are read, never file contents: a folder counts as a project when it holds `.git` or a common project file. The
//! usual places for code under the home folder are looked through, at most three levels down, for at most about
//! two seconds. Desktop, Documents and Downloads are protected by macOS, which asks the person before an app may
//! list them, so they are looked through only when the guide asks for them (one tap, `protected`), never on
//! their own.
//!
//! The folders the person's agent CLIs already worked in are offered too, read from those CLIs' own records under the
//! home folder (`known_folders`): Claude Code's `~/.claude.json` and `~/.claude/projects`, Codex's
//! `~/.codex/config.toml` and its newest session files. Only paths and times are taken from them. A recorded folder
//! inside a guarded place is listed as recorded (`unverified`) and never looked at, unless the guide already has the
//! person's tap for those places.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// Places that macOS does not guard: listing them never brings up a permission prompt.
const OPEN_ROOTS: &[&str] = &["Developer", "Projects", "code", "src", "dev", "GitHub", "repos", "workspace", "Code", "Workspace"];
/// Places macOS guards (Files and Folders privacy): the first listing makes it ask the person.
const PROTECTED_ROOTS: &[&str] = &["Desktop", "Documents", "Downloads"];
/// Files whose presence marks a project. Only their names are checked.
const MARKERS: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "setup.py",
    "requirements.txt",
    "go.mod",
    "Gemfile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "Package.swift",
    "composer.json",
    "CMakeLists.txt",
    "mix.exs",
    "deno.json",
    "pubspec.yaml",
    "CLAUDE.md",
    "AGENTS.md",
];
/// Folders that are never a project of their own and are often huge.
const SKIP: &[&str] = &["node_modules", "Library", "target", "build", "dist", "vendor", "Pods", "venv", "__pycache__"];
const MAX_DEPTH: usize = 3;
const MAX_FOUND: usize = 60;
/// At most this many folders from the CLIs' records, the most recently used first.
const MAX_KNOWN: usize = 30;
/// Records larger than this are not read (a `~/.claude.json` is a few hundred kilobytes; config.toml a few).
const MAX_RECORD: u64 = 32 << 20;
/// How much of a session file is read looking for its `cwd` (it is in the first lines).
const SESSION_HEAD: u64 = 512 << 10;
/// How many of the newest Codex session files are read for their `cwd`.
const CODEX_SESSIONS: usize = 40;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct FoundProject {
    pub path: String,
    pub name: String,
    pub git: bool,
    /// Seconds since 1970 of the latest change seen (the folder, or its `.git/index`/`HEAD`), or for a folder from
    /// a CLI's record, when that CLI last used it.
    pub modified: u64,
    /// The CLI whose record named this folder (`claude`, `codex`), when it came from one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<&'static str>,
    /// Listed as the CLI recorded it, not looked at: it is in a place macOS guards and the guide has no tap for it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unverified: bool,
    /// The folder's real path (symlinks followed, the file system's own case), for telling two listings of one
    /// folder apart; none for an `unverified` one, which is not looked at.
    #[serde(skip)]
    pub real: Option<PathBuf>,
}

#[derive(Serialize, Debug, Default)]
pub struct ScanResult {
    pub projects: Vec<FoundProject>,
    /// The guarded places that exist here but were not looked through (offered as one tap).
    pub protected_left: Vec<String>,
    /// The time box ran out before everything was looked through.
    pub partial: bool,
}

#[cfg(test)]
thread_local! {
    /// Every path the scan looked at, in tests: they check that nothing inside a guarded place was.
    static LOOKED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Notes a path about to be listed or looked at (recorded in tests only), and hands it back.
fn look(path: &Path) -> &Path {
    #[cfg(test)]
    LOOKED.with(|l| l.borrow_mut().push(path.to_path_buf()));
    path
}

fn mtime(path: &Path) -> u64 {
    fs::symlink_metadata(look(path))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

/// Whether `entries` (names in a folder) mark a project, and whether it is a git repository.
fn project_kind(names: &[String]) -> Option<bool> {
    let git = names.iter().any(|n| n == ".git");
    let marked = git || names.iter().any(|n| MARKERS.contains(&n.as_str()) || n.ends_with(".xcodeproj"));
    marked.then_some(git)
}

fn skipped(name: &str) -> bool {
    name.starts_with('.') || SKIP.contains(&name) || name.ends_with(".app")
}

/// Looks through `roots` (not following symlinks) until `deadline`. A project folder is not looked into further.
pub fn scan_roots(roots: &[PathBuf], deadline: Instant) -> (Vec<FoundProject>, bool) {
    let mut found = Vec::new();
    let mut partial = false;
    let mut queue: Vec<(PathBuf, usize)> = roots.iter().filter(|r| look(r).is_dir()).map(|r| (r.clone(), 0)).collect();
    // Breadth first, so a time-out leaves the shallow (likelier) projects found.
    let mut at = 0;
    while at < queue.len() {
        if Instant::now() >= deadline || found.len() >= MAX_FOUND {
            partial = at < queue.len();
            break;
        }
        let (dir, depth) = queue[at].clone();
        at += 1;
        let Ok(entries) = fs::read_dir(look(&dir)) else { continue };
        let mut names = Vec::new();
        let mut subdirs = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().is_ok_and(|t| t.is_dir()) && !skipped(&name) {
                subdirs.push(entry.path());
            }
            names.push(name);
        }
        if let Some(git) = project_kind(&names) {
            let mut modified = mtime(&dir);
            if git {
                modified = modified.max(mtime(&dir.join(".git/index"))).max(mtime(&dir.join(".git/HEAD")));
            }
            found.push(FoundProject {
                path: dir.to_string_lossy().into_owned(),
                name: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                git,
                modified,
                from: None,
                unverified: false,
                real: None,
            });
            continue;
        }
        if depth < MAX_DEPTH {
            subdirs.sort();
            queue.extend(subdirs.into_iter().map(|d| (d, depth + 1)));
        }
    }
    found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
    found.dedup_by(|a, b| a.path == b.path);
    (found, partial)
}

/// The places to look through under `home`; the guarded ones only when `protected`. Case-insensitive file
/// systems would list ~/code and ~/Code twice, so a folder already listed (same canonical path) is dropped.
pub fn roots_in(home: &Path, protected: bool) -> (Vec<PathBuf>, Vec<String>) {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf, roots: &mut Vec<PathBuf>| {
        let canon = fs::canonicalize(look(&p)).unwrap_or_else(|_| p.clone());
        if p.is_dir() && !seen.contains(&canon) {
            seen.push(canon);
            roots.push(p);
        }
    };
    for name in OPEN_ROOTS {
        push(home.join(name), &mut roots);
    }
    // Whether a guarded folder exists can be told without listing it (no prompt).
    let guarded: Vec<PathBuf> = PROTECTED_ROOTS.iter().map(|n| home.join(n)).filter(|p| look(p).is_dir()).collect();
    if protected {
        for p in guarded {
            push(p, &mut roots);
        }
        (roots, Vec::new())
    } else {
        (roots, guarded.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect())
    }
}

pub fn scan(home: &Path, protected: bool, budget: Duration) -> ScanResult {
    let deadline = Instant::now() + budget;
    // The CLIs' records first: a few small files, and the likeliest answer. They get at most half the time box, so
    // a huge record leaves the usual places their turn.
    let (known, records_cut) = known_folders(home, protected, Instant::now() + budget / 2);
    let (roots, protected_left) = roots_in(home, protected);
    let (scanned, partial) = scan_roots(&roots, deadline);
    ScanResult { projects: merge_known(scanned, known), protected_left, partial: partial || records_cut }
}

/// A folder a CLI's record names, and when that CLI last used it (0 when the record has no time).
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub path: String,
    pub used: u64,
    pub from: &'static str,
}

/// Claude Code's name for a folder under `~/.claude/projects`: every character other than an ASCII letter or digit
/// becomes `-`. Many paths share a name (`/a/b-c` and `/a/b/c`), so a name is never turned back into a path.
pub fn claude_dir_name(path: &str) -> String {
    path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Where a CLI's record under the home folder really is, or none when it is missing or a link leads it into a
/// guarded place (reading it there would make macOS ask). Links inside the record folders are not followed at all.
fn record(home: &Path, rel: &str) -> Option<PathBuf> {
    match lead(home, &home.join(rel)) {
        Lead::Real(p) => Some(p),
        _ => None,
    }
}

/// Reads a small file whole, or nothing when it is missing, unreadable or larger than `MAX_RECORD`.
fn read_small(path: &Path) -> Option<String> {
    let meta = fs::metadata(look(path)).ok()?;
    if !meta.is_file() || meta.len() > MAX_RECORD {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// The first `cwd` field among the first lines of a JSON-lines session file that `accept` takes. Only that field is
/// kept; a line cut by the `SESSION_HEAD` limit, or one that is not JSON, is passed over.
fn session_cwd(file: &Path, accept: impl Fn(&str) -> bool) -> Option<String> {
    #[derive(Deserialize)]
    struct Line {
        cwd: Option<String>,
        payload: Option<Payload>,
    }
    #[derive(Deserialize)]
    struct Payload {
        cwd: Option<String>,
    }
    let reader = BufReader::new(fs::File::open(look(file)).ok()?.take(SESSION_HEAD));
    for line in reader.split(b'\n').map_while(Result::ok) {
        let Ok(parsed) = serde_json::from_slice::<Line>(&line) else { continue };
        if let Some(cwd) = parsed.cwd.or_else(|| parsed.payload.and_then(|p| p.cwd))
            && accept(&cwd)
        {
            return Some(cwd);
        }
    }
    None
}

/// Claude Code's folders. `~/.claude.json` keys its `projects` by path, exactly; `~/.claude/projects` has a folder
/// per project, named lossily (`claude_dir_name`), holding that project's session files, whose times say when it was
/// last used. A folder name is matched back to a path by: the one `~/.claude.json` path with that name; else (no
/// such path, or several) the `cwd` recorded in its newest session file, taken only if it has that name; else the
/// folder is left out. Paths only in `~/.claude.json` are listed with no time.
pub fn claude_known(home: &Path, deadline: Instant) -> Vec<Known> {
    #[derive(Deserialize)]
    struct ClaudeJson {
        #[serde(default)]
        projects: HashMap<String, serde::de::IgnoredAny>,
    }
    let paths: Vec<String> = record(home, ".claude.json")
        .and_then(|f| read_small(&f))
        .and_then(|text| serde_json::from_str::<ClaudeJson>(&text).ok())
        .map(|j| j.projects.into_keys().collect())
        .unwrap_or_default();
    let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
    for p in &paths {
        by_name.entry(claude_dir_name(p)).or_default().push(p);
    }
    let mut found: HashMap<String, u64> = paths.iter().map(|p| (p.clone(), 0)).collect();
    if let Some(Ok(entries)) = record(home, ".claude/projects").map(|d| fs::read_dir(look(&d))) {
        for entry in entries.flatten() {
            if Instant::now() >= deadline {
                break;
            }
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            // The newest session file says when, and is the one asked for a cwd when the name is ambiguous.
            let mut used = 0;
            let mut newest: Option<(u64, PathBuf)> = None;
            for file in fs::read_dir(look(&entry.path())).into_iter().flatten().flatten() {
                if Instant::now() >= deadline {
                    break;
                }
                let fp = file.path();
                // Regular files only (not a link or a pipe, which could block the read).
                if file.file_type().is_ok_and(|t| t.is_file()) && fp.extension().is_some_and(|e| e == "jsonl") {
                    let t = mtime(&fp);
                    used = used.max(t);
                    if newest.as_ref().is_none_or(|(n, _)| t > *n) {
                        newest = Some((t, fp));
                    }
                }
            }
            let path = match by_name.get(&name).map(Vec::as_slice) {
                Some([only]) => Some(only.to_string()),
                _ => newest.and_then(|(_, f)| session_cwd(&f, |cwd| claude_dir_name(cwd) == name)),
            };
            if let Some(path) = path {
                let at = found.entry(path).or_insert(0);
                *at = (*at).max(used);
            }
        }
    }
    found.into_iter().map(|(path, used)| Known { path, used, from: "claude" }).collect()
}

/// Codex's folders: the `[projects."<path>"]` tables of `~/.codex/config.toml` (no time), and the `cwd` of the
/// newest `CODEX_SESSIONS` session files under `~/.codex/sessions/<year>/<month>/<day>/`, timed by the file.
pub fn codex_known(home: &Path, deadline: Instant) -> Vec<Known> {
    let mut found: HashMap<String, u64> = HashMap::new();
    let config = record(home, ".codex/config.toml").and_then(|f| read_small(&f)).and_then(|t| t.parse::<toml::Table>().ok());
    if let Some(projects) = config.as_ref().and_then(|t| t.get("projects")).and_then(|p| p.as_table()) {
        for path in projects.keys() {
            found.insert(path.clone(), 0);
        }
    }
    // Newest first by name: the folders are dates, and session file names start with their time.
    let sorted_desc = |dir: &Path, files: bool| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(look(dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| if files { t.is_file() } else { t.is_dir() }))
            .map(|e| e.path())
            .collect();
        v.sort_by(|a, b| b.cmp(a));
        v
    };
    let mut files = Vec::new();
    let sessions = record(home, ".codex/sessions").unwrap_or_default();
    'walk: for year in sorted_desc(&sessions, false) {
        for month in sorted_desc(&year, false) {
            for day in sorted_desc(&month, false) {
                files.extend(sorted_desc(&day, true).into_iter().filter(|f| f.extension().is_some_and(|e| e == "jsonl")));
                if files.len() >= CODEX_SESSIONS || Instant::now() >= deadline {
                    break 'walk;
                }
            }
        }
    }
    for file in files.into_iter().take(CODEX_SESSIONS) {
        if Instant::now() >= deadline {
            break;
        }
        if let Some(cwd) = session_cwd(&file, |_| true) {
            let at = found.entry(cwd).or_insert(0);
            *at = (*at).max(mtime(&file));
        }
    }
    found.into_iter().map(|(path, used)| Known { path, used, from: "codex" }).collect()
}

/// Whether listing or looking at `path` can make macOS ask: inside Desktop, Documents or Downloads, or on another
/// volume (removable and network volumes are guarded too).
fn guarded(home: &Path, path: &Path) -> bool {
    // macOS disks ignore case by default, so `/users/me/desktop` is Desktop too.
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let (home, path) = (lower(home), lower(path));
    if let Ok(rest) = path.strip_prefix(&home) {
        let first = rest.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned());
        return first.is_some_and(|f| PROTECTED_ROOTS.iter().any(|r| r.to_lowercase() == f));
    }
    path.starts_with("/volumes")
}

/// On another volume (any letter case): the Desktop tap does not name those.
fn on_volume(path: &Path) -> bool {
    PathBuf::from(path.to_string_lossy().to_lowercase()).starts_with("/volumes")
}

/// Records that are not a place to work: the home folder and above, temporary folders, hidden folders under the
/// home folder (Shifu's own bot folders, `~/.claude`), and the folders the scan skips.
fn not_a_workspace(home: &Path, path: &Path) -> bool {
    let temp = crate::test_dir::root();
    let tmp_roots = [Path::new("/tmp"), Path::new("/private/tmp"), Path::new("/var/folders"), Path::new("/private/var/folders"), temp.as_path()];
    let in_temp = !path.starts_with(home) && tmp_roots.iter().any(|t| path.starts_with(t));
    if !path.is_absolute() || home.starts_with(path) || in_temp {
        return true;
    }
    if path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return true;
    }
    let rest = path.strip_prefix(home).unwrap_or(path);
    rest.components().any(|c| {
        let name = c.as_os_str().to_string_lossy();
        matches!(c, Component::Normal(_)) && skipped(&name)
    })
}

/// Where a recorded path outside the guarded places really leads.
#[derive(Debug, PartialEq)]
enum Lead {
    /// Its real path, every symlink on the way followed.
    Real(PathBuf),
    /// Into a guarded place (through a symlink): it is not looked at further.
    Guarded,
    /// Nowhere: a part of it is gone, or the links loop.
    Gone,
}

/// Follows `path` one part at a time from the root, reading each symlink on the way (`symlink_metadata` and
/// `read_link` never enter the folder a link names), and stops before looking at anything inside a guarded place,
/// so a link such as `~/Alias -> ~/Desktop` cannot make macOS ask.
fn lead(home: &Path, path: &Path) -> Lead {
    let mut pending: Vec<std::ffi::OsString> = Vec::new();
    let push = |pending: &mut Vec<std::ffi::OsString>, p: &Path| {
        for c in p.components().rev() {
            match c {
                Component::Normal(n) => pending.push(n.to_os_string()),
                Component::ParentDir => pending.push("..".into()),
                _ => {}
            }
        }
    };
    push(&mut pending, path);
    let mut at = PathBuf::from("/");
    let mut hops = 0;
    while let Some(name) = pending.pop() {
        if name == ".." {
            at.pop();
            continue;
        }
        let next = at.join(&name);
        if guarded(home, &next) {
            return Lead::Guarded;
        }
        match fs::symlink_metadata(look(&next)) {
            Ok(m) if m.file_type().is_symlink() => {
                hops += 1;
                let Ok(target) = fs::read_link(&next) else { return Lead::Gone };
                if hops > 40 {
                    return Lead::Gone;
                }
                if target.is_absolute() {
                    at = PathBuf::from("/");
                }
                push(&mut pending, &target);
            }
            Ok(_) => at = next,
            Err(_) => return Lead::Gone,
        }
    }
    Lead::Real(at)
}

/// The folders the CLIs' records name, each once, the most recently used first, at most `MAX_KNOWN`, and whether the
/// time ran out first. A folder outside the guarded places is listed only if it is still a folder; one inside them
/// (also through a symlink) is listed as recorded (`unverified`) without being looked at, unless `protected` (the
/// person tapped to have those places looked through): then it is checked, left out when it is gone, and still
/// listed as recorded when macOS said no.
pub fn known_folders(home: &Path, protected: bool, deadline: Instant) -> (Vec<FoundProject>, bool) {
    let mut all: HashMap<String, Known> = HashMap::new();
    // Each reader starts only with time left.
    let claude = if Instant::now() < deadline { claude_known(home, deadline) } else { Vec::new() };
    let codex = if Instant::now() < deadline { codex_known(home, deadline) } else { Vec::new() };
    for k in claude.into_iter().chain(codex) {
        let path = k.path.trim_end_matches('/').to_string();
        if path.is_empty() || not_a_workspace(home, Path::new(&path)) {
            continue;
        }
        match all.get_mut(&path) {
            Some(have) if have.used >= k.used => {}
            Some(have) => *have = Known { path, ..k },
            None => {
                all.insert(path.clone(), Known { path, ..k });
            }
        }
    }
    let mut cut = Instant::now() >= deadline;
    // The recently used first, so a time-out leaves the likeliest ones looked at.
    let mut known: Vec<Known> = all.into_values().collect();
    known.sort_by(|a, b| b.used.cmp(&a.used).then_with(|| a.path.cmp(&b.path)));
    let mut out = Vec::new();
    for k in known {
        if Instant::now() >= deadline {
            cut = true;
            break;
        }
        let path = Path::new(&k.path);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Only Desktop, Documents and Downloads named as such are looked at after the tap; not another volume, and not
        // a place reached through a link, which the tap did not name.
        let tapped = protected && guarded(home, path) && !on_volume(path);
        let place = if guarded(home, path) { Lead::Guarded } else { lead(home, path) };
        let (unverified, real) = match place {
            Lead::Gone => continue,
            // The folder's own spelling (case), and the same exclusions for where a link led as for the record.
            Lead::Real(real) => match fs::symlink_metadata(look(&real)) {
                Ok(m) if m.is_dir() => {
                    let real = fs::canonicalize(&real).unwrap_or(real);
                    if not_a_workspace(home, &real) {
                        continue;
                    }
                    (false, Some(real))
                }
                _ => continue,
            },
            // Never looked at without the tap; with it, a gone folder is dropped and a refused one stays as recorded.
            Lead::Guarded if !tapped => (true, None),
            Lead::Guarded => match fs::metadata(look(path)) {
                Ok(m) if m.is_dir() => {
                    // Where a link inside led: the same exclusions as for any record (a link to the home folder).
                    let real = fs::canonicalize(path).ok();
                    if real.as_deref().is_some_and(|r| not_a_workspace(home, r)) {
                        continue;
                    }
                    (false, real)
                }
                Ok(_) => continue,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => continue,
                Err(_) => (true, None),
            },
        };
        let (git, modified) = match &real {
            Some(real) if !unverified => {
                // The marker itself, not what a `.git` link points at.
                let git = fs::symlink_metadata(look(&real.join(".git"))).is_ok();
                (git, if k.used > 0 { k.used } else { mtime(real) })
            }
            _ => (false, k.used),
        };
        out.push(FoundProject { path: k.path.clone(), name, git, modified, from: Some(k.from), unverified, real });
    }
    // The limit goes by the times shown, the folder's own for a record with none.
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
    out.truncate(MAX_KNOWN);
    (out, cut)
}

/// The scan's projects joined with the CLIs' folders: a folder found by both (by its real path, so `~/code/x` and
/// `~/Code/x` on a case-insensitive disk are one) is listed once, the scan's, with the later of the two times; a
/// recorded folder inside a listed project is left out, as the scan does not look inside one either. Newest first.
pub fn merge_known(mut scanned: Vec<FoundProject>, known: Vec<FoundProject>) -> Vec<FoundProject> {
    // The scan has looked at these already, so finding their real paths asks nothing new.
    for p in &mut scanned {
        p.real = fs::canonicalize(look(Path::new(&p.path))).ok();
    }
    let key = |p: &FoundProject| p.real.clone().unwrap_or_else(|| PathBuf::from(&p.path));
    let mut extra: Vec<FoundProject> = Vec::new();
    for k in known {
        let kk = key(&k);
        if let Some(same) = scanned.iter_mut().chain(extra.iter_mut()).find(|p| p.path == k.path || key(p) == kk) {
            same.modified = same.modified.max(k.modified);
            same.from = same.from.or(k.from);
            continue;
        }
        extra.push(k);
    }
    let listed: Vec<PathBuf> = scanned.iter().chain(&extra).map(key).collect();
    extra.retain(|k| {
        let kp = key(k);
        !listed.iter().any(|l| *l != kp && kp.starts_with(l))
    });
    scanned.extend(extra);
    scanned.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
    scanned
}

/// The guide's scan, off the main thread. `protected` adds Desktop, Documents and Downloads.
#[tauri::command]
pub async fn projects_scan(protected: bool) -> Result<ScanResult, String> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    tauri::async_runtime::spawn_blocking(move || scan(&home, protected, Duration::from_secs(2)))
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = crate::test_dir::root().join(format!("shifu-projectscan-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    #[test]
    fn finds_git_repos_and_marked_folders_but_skips_hidden_deep_and_heavy_ones() {
        let home = tmp("find");
        fs::create_dir_all(home.join("code/alpha/.git")).unwrap();
        touch(&home.join("code/group/beta/package.json"));
        fs::create_dir_all(home.join("code/group/beta/node_modules/inner/.git")).unwrap();
        fs::create_dir_all(home.join("code/a/b/c/too-deep/.git")).unwrap();
        fs::create_dir_all(home.join("code/.hidden/.git")).unwrap();
        fs::create_dir_all(home.join("code/node_modules/pkg/.git")).unwrap();
        fs::create_dir_all(home.join("code/plain/notes")).unwrap();
        fs::create_dir_all(home.join("Projects/App.xcodeproj")).unwrap();
        fs::create_dir_all(home.join("Desktop/desk/.git")).unwrap();

        let open = scan(&home, false, Duration::from_secs(5));
        let mut names: Vec<_> = open.projects.iter().map(|p| p.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Projects", "alpha", "beta"]);
        assert!(open.projects.iter().find(|p| p.name == "alpha").unwrap().git);
        assert!(!open.projects.iter().find(|p| p.name == "beta").unwrap().git);
        assert_eq!(open.protected_left, ["Desktop"]);
        assert!(!open.partial);

        let all = scan(&home, true, Duration::from_secs(5));
        assert!(all.projects.iter().any(|p| p.name == "desk"));
        assert!(all.protected_left.is_empty());
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn newest_first_and_stops_at_the_deadline() {
        let home = tmp("order");
        fs::create_dir_all(home.join("dev/old/.git")).unwrap();
        fs::create_dir_all(home.join("dev/new/.git")).unwrap();
        let old = fs::File::create(home.join("dev/old/.git/index")).unwrap();
        old.set_modified(UNIX_EPOCH + Duration::from_secs(1_000)).unwrap();
        let (found, _) = scan_roots(&[home.join("dev")], Instant::now() + Duration::from_secs(5));
        // "old"'s folder itself is new too; its index is not newer than the folder, so both compare by folder time.
        assert_eq!(found.len(), 2);
        assert!(found[0].modified >= found[1].modified);

        let (none, partial) = scan_roots(&[home.join("dev")], Instant::now());
        assert!(none.is_empty() && partial);
        fs::remove_dir_all(&home).unwrap();
    }

    /// A new folder for one test, under a name nobody else has; it fails rather than reuse one that exists.
    fn fresh(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = crate::test_dir::root().join(format!("shifu-known-{name}-{}-{nanos}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        // macOS hands out /var/folders/... through a symlink; the real path is what the records would hold.
        fs::canonicalize(&dir).unwrap()
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn set_time(path: &Path, secs: u64) {
        fs::File::open(path).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
    }

    fn looked_since_reset() -> Vec<PathBuf> {
        LOOKED.with(|l| std::mem::take(&mut *l.borrow_mut()))
    }

    /// Temporary folders are not a workspace, and fixture homes live in one: the tests put their "outside" folders
    /// under the home folder and check temp filtering on its own.
    fn known_paths(found: &[FoundProject]) -> Vec<(&str, Option<&str>, bool)> {
        found.iter().map(|p| (p.path.as_str(), p.from, p.unverified)).collect()
    }

    #[test]
    fn claude_names_are_matched_to_paths_without_guessing() {
        assert_eq!(claude_dir_name("/Users/me/Desktop/Workspace/shifu"), "-Users-me-Desktop-Workspace-shifu");
        assert_eq!(claude_dir_name("/a/b-c"), claude_dir_name("/a/b/c"));
        let home = fresh("claude");
        let h = home.to_string_lossy().into_owned();
        // ~/.claude.json names three folders; two of them share a ~/.claude/projects name.
        let (one, two_a, two_b) = (format!("{h}/w/one"), format!("{h}/w/x-y"), format!("{h}/w/x/y"));
        let json = serde_json::json!({ "projects": { &one: { "history": [{ "display": "secret prompt" }] }, &two_a: {}, &two_b: {} }, "other": 1 });
        write(&home.join(".claude.json"), &json.to_string());
        let projects = home.join(".claude/projects");
        write(&projects.join(claude_dir_name(&one)).join("s.jsonl"), "{}\n");
        set_time(&projects.join(claude_dir_name(&one)).join("s.jsonl"), 3_000);
        // The shared name: its newest session's cwd says which, and only a cwd with that name is taken.
        let shared = projects.join(claude_dir_name(&two_a));
        let lines = [
            serde_json::json!({ "type": "summary", "summary": "x" }).to_string(),
            serde_json::json!({ "cwd": "/elsewhere", "message": "hi" }).to_string(),
            serde_json::json!({ "cwd": &two_b, "message": "hi" }).to_string(),
        ];
        write(&shared.join("new.jsonl"), &(lines.join("\n") + "\n"));
        set_time(&shared.join("new.jsonl"), 2_000);
        // Not in ~/.claude.json: only a cwd with this name resolves it; a cwd that does not match leaves it out.
        let only_here = format!("{h}/w/only.here");
        write(&projects.join(claude_dir_name(&only_here)).join("a.jsonl"), &format!("{{\"cwd\":\"{only_here}\"}}\n"));
        write(&projects.join("-somewhere-unknown").join("a.jsonl"), "{\"cwd\":\"/not/this\"}\n");
        write(&projects.join("-no-sessions").join("notes.txt"), "");

        let mut got = claude_known(&home, Instant::now() + Duration::from_secs(5));
        got.sort_by(|a, b| a.path.cmp(&b.path));
        let only_used = got.iter().find(|k| k.path == only_here).map(|k| k.used);
        assert!(only_used.is_some_and(|t| t > 0));
        let want = [(one.clone(), 3_000), (only_here.clone(), only_used.unwrap()), (two_a.clone(), 0), (two_b.clone(), 2_000)];
        let mut want: Vec<_> = want.into_iter().collect();
        want.sort();
        assert_eq!(got.iter().map(|k| (k.path.clone(), k.used)).collect::<Vec<_>>(), want);
        assert!(got.iter().all(|k| k.from == "claude"));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn codex_projects_and_newest_session_folders() {
        let home = fresh("codex");
        let h = home.to_string_lossy().into_owned();
        write(&home.join(".codex/config.toml"), &format!("model = \"x\"\n[projects.\"{h}/trusted\"]\ntrust_level = \"trusted\"\n"));
        let day = home.join(".codex/sessions/2026/12/14");
        let meta = |cwd: &str| serde_json::json!({ "type": "session_meta", "payload": { "cwd": cwd, "instructions": "long" } }).to_string() + "\n";
        write(&day.join("rollout-2026-12-14T10-00-00-a.jsonl"), &meta(&format!("{h}/recent")));
        set_time(&day.join("rollout-2026-12-14T10-00-00-a.jsonl"), 5_000);
        write(&day.join("rollout-2026-12-14T09-00-00-b.jsonl"), "not json\n");
        let mut got = codex_known(&home, Instant::now() + Duration::from_secs(5));
        got.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(
            got,
            [
                Known { path: format!("{h}/recent"), used: 5_000, from: "codex" },
                Known { path: format!("{h}/trusted"), used: 0, from: "codex" },
            ]
        );
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn missing_or_malformed_records_are_ignored() {
        let home = fresh("broken");
        write(&home.join(".claude.json"), "{ not json");
        write(&home.join(".codex/config.toml"), "[projects.\"unterminated");
        write(&home.join(".codex/sessions/2026/01/01/r.jsonl"), "\u{0}\u{1}garbage");
        fs::create_dir_all(home.join(".claude/projects/-x")).unwrap();
        let r = scan(&home, false, Duration::from_secs(2));
        assert!(r.projects.is_empty());
        let r = scan(&fresh_missing(), false, Duration::from_secs(1));
        assert!(r.projects.is_empty());
        fs::remove_dir_all(&home).unwrap();
    }

    fn fresh_missing() -> PathBuf {
        let p = crate::test_dir::root().join(format!("shifu-known-never-made-{}", std::process::id()));
        assert!(!p.exists());
        p
    }

    #[test]
    fn a_workspace_only_under_desktop_is_listed_as_recorded_and_desktop_is_not_touched() {
        let home = fresh("desk");
        let h = home.to_string_lossy().into_owned();
        let work = format!("{h}/Desktop/Workspace/app");
        fs::create_dir_all(home.join("Desktop/Workspace/app/.git")).unwrap();
        write(&home.join(".claude.json"), &serde_json::json!({ "projects": { &work: {}, &h: {} } }).to_string());
        write(&home.join(".claude/projects").join(claude_dir_name(&work)).join("s.jsonl"), "{}\n");
        set_time(&home.join(".claude/projects").join(claude_dir_name(&work)).join("s.jsonl"), 9_000);
        let _ = looked_since_reset();

        let r = scan(&home, false, Duration::from_secs(5));
        let inside: Vec<_> = looked_since_reset().into_iter().filter(|p| p.starts_with(home.join("Desktop")) && *p != home.join("Desktop")).collect();
        assert!(inside.is_empty(), "looked inside Desktop: {inside:?}");
        assert_eq!(known_paths(&r.projects), [(work.as_str(), Some("claude"), true)]);
        assert_eq!(r.projects[0].modified, 9_000);
        assert_eq!(r.protected_left, ["Desktop"]);

        // With the person's tap the folder is checked: listed as found, and gone ones are dropped.
        let r = scan(&home, true, Duration::from_secs(5));
        assert_eq!(known_paths(&r.projects), [(work.as_str(), Some("claude"), false)]);
        fs::remove_dir_all(home.join("Desktop/Workspace/app")).unwrap();
        let r = scan(&home, true, Duration::from_secs(5));
        assert!(r.projects.is_empty());

        // Where macOS says no (here: a folder nobody may read), it stays listed as recorded.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::create_dir_all(home.join("Desktop/Workspace/app")).unwrap();
            fs::set_permissions(home.join("Desktop/Workspace"), fs::Permissions::from_mode(0o000)).unwrap();
            let r = scan(&home, true, Duration::from_secs(5));
            fs::set_permissions(home.join("Desktop/Workspace"), fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(r.projects.len(), 1);
            // Running as root reads it anyway; then it is simply found.
            if unsafe { libc::geteuid() } != 0 {
                assert!(r.projects[0].unverified);
            }
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn recorded_folders_are_deduped_against_the_scan_ranked_by_use_and_filtered() {
        let home = fresh("merge");
        let h = home.to_string_lossy().into_owned();
        fs::create_dir_all(home.join("code/alpha/.git")).unwrap();
        fs::create_dir_all(home.join("work/beta/sub")).unwrap();
        fs::create_dir_all(home.join("code/alpha/app")).unwrap();
        set_time(&home.join("code/alpha"), 1_000);
        let toml = [
            format!("{h}/code/alpha"),     // also found by the scan: listed once, with Codex's later time
            format!("{h}/work/beta"),      // only in the record
            format!("{h}/work/beta/sub"),  // inside a listed one: left out
            format!("{h}/code/alpha/app"), // inside a scanned one: left out
            format!("{h}/gone"),           // no longer there: left out
            format!("{h}/.shifu/app/pm"),  // hidden: Shifu's own
            h.clone(),                     // the home folder
            "/".into(),
            "relative/path".into(),
            "/tmp/scratch".into(),
            format!("{h}/../escape"),
        ];
        let mut text = String::new();
        for p in &toml {
            text += &format!("[projects.{}]\ntrust_level = \"trusted\"\n", toml::Value::String(p.clone()));
        }
        write(&home.join(".codex/config.toml"), &text);
        fs::create_dir_all(home.join(".shifu/app/pm")).unwrap();
        let day = home.join(".codex/sessions/2026/12/15");
        let meta = serde_json::json!({ "type": "session_meta", "payload": { "cwd": format!("{h}/code/alpha") } }).to_string();
        write(&day.join("rollout-1.jsonl"), &(meta + "\n"));
        set_time(&day.join("rollout-1.jsonl"), 8_000);

        let r = scan(&home, false, Duration::from_secs(5));
        let got: Vec<_> = r.projects.iter().map(|p| (p.path.clone(), p.from, p.git)).collect();
        let beta_time = mtime(&home.join("work/beta"));
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(r.projects.iter().find(|p| p.name == "alpha").map(|p| (p.modified, p.from, p.git)), Some((8_000, Some("codex"), true)));
        assert_eq!(r.projects.iter().find(|p| p.name == "beta").map(|p| (p.modified, p.unverified, p.git)), Some((beta_time, false, false)));
        // Newest first.
        assert!(r.projects[0].modified >= r.projects[1].modified);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_records_share_the_time_box() {
        let home = fresh("deadline");
        let h = home.to_string_lossy().into_owned();
        fs::create_dir_all(home.join("w")).unwrap();
        write(&home.join(".codex/sessions/2026/12/15/r.jsonl"), &format!("{{\"payload\":{{\"cwd\":\"{h}/w\"}}}}\n"));
        assert_eq!(known_folders(&home, false, Instant::now()), (Vec::new(), true));
        let r = scan(&home, false, Duration::ZERO);
        assert!(r.projects.is_empty() && r.partial);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_link_into_a_guarded_place_is_not_followed_into_it() {
        let home = fresh("alias");
        let h = home.to_string_lossy().into_owned();
        fs::create_dir_all(home.join("Desktop/Repo/.git")).unwrap();
        std::os::unix::fs::symlink(home.join("Desktop"), home.join("Alias")).unwrap();
        // A link that stays outside is followed: listed as found.
        fs::create_dir_all(home.join("real/tool")).unwrap();
        std::os::unix::fs::symlink("real", home.join("short")).unwrap();
        let text = format!("[projects.\"{h}/Alias/Repo\"]\n[projects.\"{h}/short/tool\"]\n");
        write(&home.join(".codex/config.toml"), &text);
        let _ = looked_since_reset();
        let (found, _) = known_folders(&home, false, Instant::now() + Duration::from_secs(5));
        let inside: Vec<_> = looked_since_reset().into_iter().filter(|p| p.starts_with(home.join("Desktop"))).collect();
        assert!(inside.is_empty(), "looked inside Desktop: {inside:?}");
        let mut got = known_paths(&found);
        got.sort();
        let (alias, short) = (format!("{h}/Alias/Repo"), format!("{h}/short/tool"));
        assert_eq!(got, [(alias.as_str(), Some("codex"), true), (short.as_str(), Some("codex"), false)]);
        // The tap names Desktop, not the link: it stays as recorded.
        let (found, _) = known_folders(&home, true, Instant::now() + Duration::from_secs(5));
        assert!(found.iter().any(|p| p.path == alias && p.unverified));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn one_folder_named_two_ways_is_listed_once() {
        let home = fresh("case");
        let h = home.to_string_lossy().into_owned();
        fs::create_dir_all(home.join("Code/Proj/.git")).unwrap();
        // A link to a scanned project is the same project too.
        std::os::unix::fs::symlink(home.join("Code/Proj"), home.join("ProjLink")).unwrap();
        write(&home.join(".claude.json"), &serde_json::json!({ "projects": { format!("{h}/Code/Proj"): {}, format!("{h}/ProjLink"): {} } }).to_string());
        let r = scan(&home, false, Duration::from_secs(5));
        assert_eq!(r.projects.len(), 1, "{:?}", r.projects);
        assert_eq!(r.projects[0].from, Some("claude"));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_limit_keeps_the_newest_by_the_time_shown() {
        let home = fresh("limit");
        let h = home.to_string_lossy().into_owned();
        let mut text = String::new();
        for n in 0..=MAX_KNOWN {
            let dir = home.join(format!("w/p{n:02}"));
            fs::create_dir_all(&dir).unwrap();
            set_time(&dir, 1_000 + n as u64);
            text += &format!("[projects.\"{h}/w/p{n:02}\"]\n");
        }
        write(&home.join(".codex/config.toml"), &text);
        let (found, cut) = known_folders(&home, false, Instant::now() + Duration::from_secs(5));
        assert!(!cut);
        assert_eq!(found.len(), MAX_KNOWN);
        assert_eq!(found[0].name, format!("p{MAX_KNOWN:02}"));
        assert!(!found.iter().any(|p| p.name == "p00"));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn odd_records_neither_reach_guarded_places_nor_block() {
        let home = fresh("odd");
        let h = home.to_string_lossy().into_owned();
        // Desktop spelled in another case is still Desktop.
        assert!(guarded(&home, &home.join("DESKTOP/x")));
        assert!(guarded(Path::new("/Users/Me"), Path::new("/users/me/Desktop/x")));
        assert!(guarded(&home, Path::new("/volumes/USB/x")));
        assert!(on_volume(Path::new("/volumes/USB/x")) && on_volume(Path::new("/Volumes/x")) && !on_volume(&home));
        // A recorded project whose `.git` is a link into Desktop: the marker counts, its target is not looked at.
        fs::create_dir_all(home.join("Desktop/hidden-repo")).unwrap();
        fs::create_dir_all(home.join("w/linked")).unwrap();
        std::os::unix::fs::symlink(home.join("Desktop/hidden-repo"), home.join("w/linked/.git")).unwrap();
        // A link to the home folder is not a workspace, wherever it is recorded from.
        std::os::unix::fs::symlink(&home, home.join("w/home-link")).unwrap();
        // A pipe named like a session file in an unresolved Claude folder is never opened (it would block).
        let pipe_dir = home.join(".claude/projects/-not-recorded");
        fs::create_dir_all(&pipe_dir).unwrap();
        let fifo = std::ffi::CString::new(pipe_dir.join("s.jsonl").to_string_lossy().into_owned()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        write(&home.join(".codex/config.toml"), &format!("[projects.\"{h}/w/linked\"]\n[projects.\"{h}/w/home-link\"]\n"));
        let _ = looked_since_reset();
        let started = Instant::now();
        let r = scan(&home, false, Duration::from_secs(5));
        assert!(started.elapsed() < Duration::from_secs(2));
        let inside: Vec<_> = looked_since_reset().into_iter().filter(|p| p.starts_with(home.join("Desktop")) && *p != home.join("Desktop")).collect();
        assert!(inside.is_empty(), "looked inside Desktop: {inside:?}");
        assert_eq!(known_paths(&r.projects), [(format!("{h}/w/linked").as_str(), Some("codex"), false)]);
        assert!(r.projects[0].git);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn records_linked_into_a_guarded_place_are_not_read() {
        let home = fresh("reclink");
        let h = home.to_string_lossy().into_owned();
        fs::create_dir_all(home.join("w/p")).unwrap();
        write(&home.join("Documents/config.toml"), &format!("[projects.\"{h}/w/p\"]\n"));
        fs::create_dir_all(home.join(".codex")).unwrap();
        std::os::unix::fs::symlink(home.join("Documents/config.toml"), home.join(".codex/config.toml")).unwrap();
        // After the tap, a Desktop link to the home folder is still not a workspace.
        fs::create_dir_all(home.join("Desktop")).unwrap();
        std::os::unix::fs::symlink(&home, home.join("Desktop/alias")).unwrap();
        // A recorded folder under what is now a file is gone too.
        write(&home.join("Desktop/prev"), "");
        let gone = format!("{h}/Desktop/prev/repo");
        write(&home.join(".claude.json"), &serde_json::json!({ "projects": { format!("{h}/Desktop/alias"): {}, &gone: {} } }).to_string());
        let _ = looked_since_reset();
        let (found, _) = known_folders(&home, false, Instant::now() + Duration::from_secs(5));
        let inside: Vec<_> = looked_since_reset().into_iter().filter(|p| p.starts_with(home.join("Documents")) && *p != home.join("Documents")).collect();
        assert!(inside.is_empty(), "looked inside Documents: {inside:?}");
        let mut got = known_paths(&found);
        got.sort();
        assert_eq!(got, [(format!("{h}/Desktop/alias").as_str(), Some("claude"), true), (gone.as_str(), Some("claude"), true)]);
        let (found, _) = known_folders(&home, true, Instant::now() + Duration::from_secs(5));
        assert!(found.is_empty(), "{found:?}");
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn missing_home_finds_nothing() {
        let r = scan(Path::new("/nonexistent-shifu-home"), true, Duration::from_secs(1));
        assert!(r.projects.is_empty() && r.protected_left.is_empty());
    }
}
