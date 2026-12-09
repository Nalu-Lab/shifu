//! The branch the sidebar shows beside a folder, read from git's own files instead of starting `git` (performance
//! plan, row 6: the watcher started `git branch --show-current` for every folder every five seconds, about 96
//! processes a minute with 20 agents in 8 folders).
//!
//! Only the plain layouts are read here: a `.git` folder, or a `.git` file that names the folder (`gitdir:`, as a
//! linked worktree or a submodule has), with `HEAD` naming a branch or holding a commit. Anything else (a bare
//! repository, a reftable store, a symbolic ref that names another one, a folder git would refuse as owned by
//! someone else, git's discovery variables set, a config it cannot read plainly) answers "not sure", and the caller
//! asks git as before. So the sidebar shows what `git branch --show-current` prints, with one known exception: a
//! repository whose config holds a value git rejects (say `core.abbrev = true`, or `color.branch = invalid`) makes git
//! fail and print nothing, while this reader, which does not validate every setting, still shows the branch HEAD
//! names.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Variables that change where git looks for the repository; with any of them set, git decides.
const DISCOVERY_VARS: [&str; 7] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY",
    "GIT_CEILING_DIRECTORIES", "GIT_DISCOVERY_ACROSS_FILESYSTEM", "GIT_NAMESPACE"];

/// What `git -C <cwd> branch --show-current` would print, as the sidebar takes it: `Some(Some(name))` on a branch
/// (an unborn one included), `Some(None)` when it prints nothing or fails (a detached HEAD, not a repository, no
/// such folder), and `None` when the files are laid out in a way this reader does not know: then ask git.
pub fn current_branch(cwd: &Path) -> Option<Option<String>> {
    if DISCOVERY_VARS.iter().any(|name| std::env::var_os(name).is_some()) {
        return None;
    }
    current_branch_in(cwd, euid())
}

fn euid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

fn current_branch_in(cwd: &Path, uid: u32) -> Option<Option<String>> {
    if !cwd.is_absolute() {
        return None;
    }
    // git changes into the folder and works from the real path (symbolic links resolved), as `canonicalize` gives.
    let start = match fs::canonicalize(cwd) {
        Ok(path) => path,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(None),
        Err(_) => return None,
    };
    let device = fs::metadata(&start).ok()?.dev();
    let mut dir = start.as_path();
    loop {
        match found(dir) {
            Some(Found::Folder(git)) => {
                let common = common_dir(&git)?;
                return read_head(&git, &common, &[dir, &git], uid);
            }
            Some(Found::File(file)) => {
                let git = gitdir_of(&file, dir)?;
                let common = common_dir(&git)?;
                return read_head(&git, &common, &[dir, &file, &git], uid);
            }
            Some(Found::Unknown) => return None,
            None => {}
        }
        // A folder that is itself a repository (a bare one, or the inside of `.git`): git's to answer.
        if looks_like_git_dir(dir) {
            return None;
        }
        // Up one folder, but like git not onto another file system (a mounted volume ends the search).
        let Some(parent) = dir.parent() else { return Some(None) };
        if fs::metadata(parent).ok()?.dev() != device {
            return Some(None);
        }
        dir = parent;
    }
}

enum Found {
    Folder(PathBuf),
    File(PathBuf),
    Unknown,
}

/// `dir/.git` as git's discovery sees it, or `None` when there is none.
fn found(dir: &Path) -> Option<Found> {
    let path = dir.join(".git");
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() => Some(Found::Folder(path)),
        Ok(meta) if meta.is_file() => Some(Found::File(path)),
        Ok(_) => Some(Found::Unknown),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(Found::Unknown),
    }
}

fn looks_like_git_dir(dir: &Path) -> bool {
    dir.join("HEAD").exists() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

/// The folder a `.git` file points at: `gitdir: <path>`, relative to the folder holding the file.
fn gitdir_of(file: &Path, worktree: &Path) -> Option<PathBuf> {
    let text = String::from_utf8(read_small(file)?).ok()?;
    let line = text.strip_suffix('\n').unwrap_or(&text);
    let named = line.strip_prefix("gitdir: ")?;
    if named.is_empty() || named.contains('\n') {
        return None;
    }
    // Resolved, so the owner checked later is the folder's own and not a link's.
    let path = fs::canonicalize(worktree.join(named)).ok()?;
    fs::metadata(&path).ok()?.is_dir().then_some(path)
}

/// Where a linked worktree's shared refs live (`commondir`, relative to its own folder), or the folder itself.
fn common_dir(git: &Path) -> Option<PathBuf> {
    let path = git.join("commondir");
    match fs::symlink_metadata(&path) {
        Ok(_) => {
            let text = String::from_utf8(read_small(&path)?).ok()?;
            let named = text.trim_end_matches('\n');
            if named.is_empty() || named.contains('\n') { return None; }
            let path = git.join(named);
            fs::metadata(&path).ok()?.is_dir().then_some(path)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(git.to_path_buf()),
        Err(_) => None,
    }
}

/// `HEAD` of the repository folder `git`, whose branches live under `common`. `owned` are the places git checks
/// belong to the user before it works in them (`safe.directory`).
fn read_head(git: &Path, common: &Path, owned: &[&Path], uid: u32) -> Option<Option<String>> {
    if owned.iter().any(|path| fs::symlink_metadata(path).map_or(true, |meta| meta.uid() != uid)) {
        return None;
    }
    // Repositories that keep their refs in a reftable store write a placeholder HEAD.
    if common.join("reftable").exists() || !common.join("objects").is_dir() || !common.join("refs").is_dir() {
        return None;
    }
    // Only the default repository format: one with extensions (another object format, reftable, anything this git
    // may not even know) is git's to read, and git may refuse it.
    if !default_format(common) {
        return None;
    }
    let bytes = read_small(&git.join("HEAD"))?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let text = text.strip_suffix('\n').unwrap_or(text);
    if let Some(target) = text.strip_prefix("ref: ") {
        let name = target.strip_prefix("refs/heads/")?;
        if !plain_branch_name(name) {
            return None;
        }
        // `refs/heads/<name>` may itself be a symbolic ref; git prints where the chain ends.
        return match fs::symlink_metadata(common.join("refs/heads").join(name)) {
            Ok(meta) if meta.is_file() => {
                // An object id; anything else (a symbolic ref, a damaged file git fails on) is git's to answer.
                let content = read_small(&common.join("refs/heads").join(name))?;
                let id = std::str::from_utf8(&content).ok()?;
                object_id(id.strip_suffix('\n').unwrap_or(id)).then(|| Some(name.to_string()))
            }
            Ok(_) => None,
            // Packed, or a branch with no commit yet: git prints the name either way, once it has read `packed-refs`.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => packed_refs_readable(common).then(|| Some(name.to_string())),
            Err(_) => None,
        };
    }
    object_id(text).then_some(None)
}

/// `config` says format version 0, names no extension and does not move or drop the checkout (`core.worktree`,
/// `core.bare`). Read as text: a version line other than `= 0`, an `[extensions]` or `[include…]` section, any
/// `worktree` key, a `bare` key that is not `false`, or a config too big to glance at all count as "not default".
fn default_format(common: &Path) -> bool {
    use std::io::Read;
    const MOST: u64 = 64 * 1024;
    let Ok(file) = fs::File::open(common.join("config")) else { return false };
    let mut text = String::new();
    if file.take(MOST + 1).read_to_string(&mut text).is_err() || text.len() as u64 > MOST {
        return false;
    }
    let mut version_zero = false;
    let mut section = String::new();
    for line in text.lines().map(|l| l.trim().to_ascii_lowercase()) {
        // Only lines plainly well formed; anything git might reject (and then print nothing) is git's to read.
        if !plain_config_line(&line) {
            return false;
        }
        // git reads `[core]` as it starts, and stops at a value it cannot take: there only plain booleans and numbers,
        // or a text setting git takes as it is (a hooks folder, as husky sets, an editor).
        if section == "core" && !line.is_empty() && !line.starts_with(['#', ';']) {
            const TEXT: [&str; 7] = ["hookspath", "editor", "pager", "excludesfile", "attributesfile", "sshcommand", "askpass"];
            let (key, value) = line.split_once('=').map_or((line.as_str(), "true"), |(k, v)| (k.trim(), v.trim()));
            let plain = TEXT.contains(&key) || ["true", "false", "yes", "no", "on", "off"].contains(&value)
                || (!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()));
            if !plain { return false; }
        }
        // An included file could say anything, a broken one makes git fail.
        if line.starts_with("[extensions") || line.starts_with("[include") {
            return false;
        }
        if let Some(inner) = line.strip_prefix('[') {
            section = inner.trim_end_matches(']').split(' ').next().unwrap_or("").to_string();
            continue;
        }
        // `core.worktree` moves the checkout elsewhere, `core.bare` makes it none: git decides what it prints.
        let key = line.split('=').next().unwrap_or("").trim();
        if key == "worktree" || key == "bare" && !line.ends_with("false") {
            return false;
        }
        if let Some(value) = line.strip_prefix("repositoryformatversion") {
            let value = value.trim_start().strip_prefix('=').map(str::trim);
            if value != Some("0") { return false; }
            version_zero = true;
        }
    }
    version_zero
}

/// A blank or comment line, a section header (`[core]`, `[remote "origin"]`), or `key = value` / a bare `key` with
/// no quoting or line continuation to interpret.
fn plain_config_line(line: &str) -> bool {
    let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
        return true;
    }
    if let Some(inner) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
        return match inner.split_once(' ') {
            None => word(inner),
            Some((name, sub)) => word(name) && sub.len() >= 2 && sub.starts_with('"') && sub.ends_with('"') && !sub[1..sub.len() - 1].contains(['"', '\\']),
        };
    }
    let (key, value) = line.split_once('=').unwrap_or((line, ""));
    let key = key.trim();
    key.starts_with(|c: char| c.is_ascii_alphabetic()) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !value.contains(['"', '\\'])
}

/// The bytes of a small regular file (`HEAD`, a ref, a `gitdir:` pointer: a line each); `None` for anything else,
/// which is left to git, so a big or odd file is never read into the app.
fn read_small(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    const MOST: u64 = 4096;
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path).ok()?.take(MOST + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MOST).then_some(bytes)
}

/// `packed-refs` is absent, or every line is what git writes there (its header, `<id> <ref>`, `^<id>`); a damaged
/// file, which git fails on, or one too big to glance at is left to git.
fn packed_refs_readable(common: &Path) -> bool {
    use std::io::Read;
    const MOST: u64 = 1024 * 1024;
    let path = common.join("packed-refs");
    let file = match fs::File::open(&path) {
        Ok(file) => file,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    if file.metadata().map_or(true, |meta| meta.len() > MOST) {
        return false;
    }
    let mut text = String::new();
    if file.take(MOST + 1).read_to_string(&mut text).is_err() || text.len() as u64 > MOST {
        return false;
    }
    text.lines().all(|line| {
        line.starts_with("# pack-refs with:")
            || line.strip_prefix('^').is_some_and(object_id)
            || line.split_once(' ').is_some_and(|(id, name)| object_id(id) && name.starts_with("refs/") && !name.contains(char::is_whitespace))
    })
}

/// A full SHA-1 or SHA-256 object id as git writes it.
fn object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A name git itself would accept as a branch (`git check-ref-format`), kept to the plain cases; anything else, a
/// placeholder such as reftable's `.invalid` included, is left to git.
fn plain_branch_name(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with('/') && !name.ends_with('.') && !name.contains("..") && !name.contains("@{") && name != "@"
        && !name.chars().any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
        && name.split('/').all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::Command;

    /// A fresh folder under the system's temporary folder, removed when dropped. Claimed with `create_dir`, so it is
    /// always one this run made: a folder already at a name (another run's, a reused process id) is left alone and
    /// the next name is tried.
    pub(crate) struct Temp(pub PathBuf);
    impl Temp {
        pub(crate) fn new(label: &str) -> Temp {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            Temp::claim(|| {
                let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                std::env::temp_dir().join(format!("shifu-githead-{label}-{}-{n}", std::process::id()))
            })
        }

        fn claim(mut name: impl FnMut() -> PathBuf) -> Temp {
            for _ in 0..1000 {
                let path = name();
                match fs::create_dir(&path) {
                    Ok(()) => return Temp(path),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("cannot create {}: {e}", path.display()),
                }
            }
            panic!("no free name for a temporary folder");
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn a_temporary_folder_never_takes_over_one_that_was_already_there() {
        let base = std::env::temp_dir().join(format!("shifu-githead-claim-{}", std::process::id()));
        let _ = fs::create_dir(&base);
        let taken = base.join("0");
        fs::create_dir_all(&taken).unwrap();
        fs::write(taken.join("sentinel"), "kept").unwrap();
        let mut n = 0;
        let temp = Temp::claim(|| { let path = base.join(n.to_string()); n += 1; path });
        assert_eq!(temp.0, base.join("1"));
        drop(temp);
        assert!(!base.join("1").exists(), "its own folder is removed");
        assert_eq!(fs::read_to_string(taken.join("sentinel")).unwrap(), "kept", "the folder it did not make is untouched");
        fs::remove_dir_all(&base).unwrap();
    }

    pub(crate) fn git(dir: &Path, args: &[&str]) {
        let mut command = Command::new("git");
        // Nothing of the caller's git (a `GIT_DIR` from a hook or a script) may lead these commands into its checkout.
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") { command.env_remove(&key); }
        }
        let out = command.arg("-C").arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
            .args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// What the sidebar showed before: git's own answer, as `agents::git_branch` takes it.
    fn printed(dir: &Path) -> Option<String> {
        crate::agents::git_branch(dir.to_str().unwrap())
    }

    /// Reads `dir` without git; `Some` means the files settled it. Past the discovery-variable check, which
    /// `discovery_variables_hand_the_question_to_git` covers, so a caller's `GIT_*` does not decide these cases.
    fn read(dir: &Path) -> Option<Option<String>> {
        current_branch_in(dir, euid())
    }

    fn repo(root: &Path, name: &str, branch: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", branch]);
        dir
    }

    #[test]
    fn plain_layouts_are_read_without_git_and_match_what_git_prints() {
        let temp = Temp::new("plain");
        let root = temp.0.as_path();
        let mut cases: Vec<(&str, PathBuf, Option<&str>)> = Vec::new();

        // A branch with commits; then the same branch packed away (no loose ref file left).
        let main = repo(root, "main", "main");
        git(&main, &["commit", "-q", "--allow-empty", "-m", "one"]);
        cases.push(("branch", main.clone(), Some("main")));
        let sub = main.join("deep/er");
        fs::create_dir_all(&sub).unwrap();
        cases.push(("subfolder", sub, Some("main")));
        let packed = repo(root, "packed", "release/1.0");
        git(&packed, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&packed, &["pack-refs", "--all"]);
        assert!(!packed.join(".git/refs/heads/release/1.0").exists());
        cases.push(("packed ref", packed, Some("release/1.0")));
        // A new repository: no commit yet, the branch still has its name.
        cases.push(("unborn", repo(root, "unborn", "feature/中文-x"), Some("feature/中文-x")));
        // Detached: git prints nothing, the sidebar shows no branch.
        let detached = repo(root, "detached", "main");
        git(&detached, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&detached, &["checkout", "-q", "--detach"]);
        cases.push(("detached", detached, None));
        // A linked worktree: `.git` is a file naming the folder, branches live in the main repository.
        git(&main, &["worktree", "add", "-q", "-b", "wt/side", root.join("wt").to_str().unwrap()]);
        cases.push(("worktree", root.join("wt"), Some("wt/side")));
        git(&main, &["worktree", "add", "-q", "--detach", root.join("wt-detached").to_str().unwrap()]);
        cases.push(("detached worktree", root.join("wt-detached"), None));
        // A separate git folder (`--separate-git-dir`, as submodules have): absolute and relative `gitdir:`.
        let separate = root.join("separate");
        git(root, &["init", "-q", "-b", "sep", "--separate-git-dir", root.join("separate.git").to_str().unwrap(), separate.to_str().unwrap()]);
        cases.push(("separate git dir", separate.clone(), Some("sep")));
        let relative = root.join("relative");
        fs::create_dir_all(&relative).unwrap();
        fs::write(relative.join(".git"), "gitdir: ../separate.git\n").unwrap();
        cases.push(("relative gitdir", relative, Some("sep")));
        // Not a repository, and a folder that does not exist.
        let plain = root.join("plain");
        fs::create_dir_all(&plain).unwrap();
        cases.push(("no repository", plain, None));
        cases.push(("no folder", root.join("gone"), None));

        for (what, dir, expected) in cases {
            let git_says = printed(&dir);
            assert_eq!(git_says.as_deref(), expected, "{what}: git printed something else than the test expects");
            assert_eq!(read(&dir), Some(expected.map(str::to_string)), "{what}: read without git");
        }
    }

    #[test]
    fn a_local_hooks_folder_stays_on_the_fast_path() {
        let temp = Temp::new("hooks");
        let dir = repo(&temp.0, "husky", "main");
        git(&dir, &["config", "core.hooksPath", ".husky/_"]);
        assert_eq!(printed(&dir).as_deref(), Some("main"));
        assert_eq!(read(&dir), Some(Some("main".into())));
    }

    #[test]
    fn unusual_layouts_are_left_to_git() {
        let temp = Temp::new("unusual");
        let root = temp.0.as_path();
        let mut cases: Vec<(&str, PathBuf)> = Vec::new();
        // A bare repository, and the inside of `.git`.
        let bare = root.join("bare.git");
        git(root, &["init", "-q", "--bare", "-b", "trunk", bare.to_str().unwrap()]);
        cases.push(("bare", bare));
        let main = repo(root, "main", "main");
        git(&main, &["commit", "-q", "--allow-empty", "-m", "one"]);
        cases.push(("inside .git", main.join(".git")));
        // A symbolic ref that names another branch: git prints where the chain ends.
        let chained = repo(root, "chained", "main");
        git(&chained, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&chained, &["symbolic-ref", "refs/heads/alias", "refs/heads/main"]);
        git(&chained, &["symbolic-ref", "HEAD", "refs/heads/alias"]);
        cases.push(("symref chain", chained));
        // Refs in a reftable store (git 2.45 and later): its folder is what the reader looks for, made by hand so
        // the test runs with any git.
        let reftable = repo(root, "reftable", "main");
        fs::create_dir_all(reftable.join(".git/reftable")).unwrap();
        cases.push(("reftable", reftable));
        // A repository format git may not read (version 1 with an extension it does not know).
        let extended = repo(root, "extended", "main");
        git(&extended, &["config", "core.repositoryformatversion", "1"]);
        git(&extended, &["config", "extensions.somethingnew", "true"]);
        cases.push(("unknown extension", extended));
        // A checkout moved by `core.worktree` to a folder that is gone: git fails there.
        let moved = repo(root, "moved", "main");
        git(&moved, &["config", "core.worktree", root.join("nowhere").to_str().unwrap()]);
        cases.push(("core.worktree", moved));
        // A config that includes another file (here a broken one, which makes git fail).
        let included = repo(root, "included", "main");
        fs::write(included.join(".git/extra.config"), "[core\n").unwrap();
        git(&included, &["config", "include.path", "extra.config"]);
        cases.push(("include", included));
        // A config git cannot parse (an unclosed section): git fails.
        let unparsed = repo(root, "unparsed", "main");
        let mut config = fs::read_to_string(unparsed.join(".git/config")).unwrap();
        config.push_str("[broken\n");
        fs::write(unparsed.join(".git/config"), config).unwrap();
        cases.push(("unparsable config", unparsed));
        // A branch with no commit yet beside a damaged `packed-refs`: git fails reading it.
        let damaged_pack = repo(root, "damaged-pack", "main");
        fs::write(damaged_pack.join(".git/packed-refs"), "not a ref line\n").unwrap();
        cases.push(("damaged packed-refs", damaged_pack));
        // A `[core]` value git cannot take.
        let bad_value = repo(root, "bad-value", "main");
        git(&bad_value, &["config", "core.filemode", "invalid"]);
        cases.push(("invalid core value", bad_value));
        // A `.git` file far bigger than a pointer is not read.
        let big = root.join("big");
        fs::create_dir_all(&big).unwrap();
        fs::write(big.join(".git"), format!("gitdir: ../separate.git\n{}", "x".repeat(10_000))).unwrap();
        cases.push(("oversized .git file", big));
        // A `.git` file that names nothing usable.
        let broken = root.join("broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join(".git"), "gitdir: ../nowhere\n").unwrap();
        cases.push(("broken gitdir", broken));
        for (what, dir) in cases {
            assert_eq!(read(&dir), None, "{what}: should be left to git");
        }
        // A loose ref git cannot read: git fails, so the reader must not answer.
        let damaged = repo(root, "damaged", "main");
        git(&damaged, &["commit", "-q", "--allow-empty", "-m", "one"]);
        fs::write(damaged.join(".git/refs/heads/main"), "garbage\n").unwrap();
        assert_eq!(read(&damaged), None);
        // HEAD pointing outside refs/heads, or at a name git would not make.
        let odd = repo(root, "odd", "main");
        for head in ["ref: refs/remotes/origin/main\n", "ref: refs/heads/../config\n", "ref: refs/heads/a//b\n", "ref: refs/heads/.invalid\n", "ref: refs/heads/x.lock\n", "deadbeef\n"] {
            fs::write(odd.join(".git/HEAD"), head).unwrap();
            assert_eq!(read(&odd), None, "{head:?}");
        }
    }

    #[test]
    fn a_folder_owned_by_someone_else_is_left_to_git() {
        // git refuses a repository another user owns (`safe.directory`); the reader does not guess what it says.
        let temp = Temp::new("owner");
        let dir = repo(&temp.0, "mine", "main");
        let me = euid();
        assert_eq!(current_branch_in(&dir, me), Some(Some("main".into())));
        assert_eq!(current_branch_in(&dir, me.wrapping_add(1)), None);
    }

    #[test]
    fn discovery_variables_hand_the_question_to_git() {
        // Checked by name only: setting one here would change every other test's git.
        assert!(DISCOVERY_VARS.contains(&"GIT_DIR") && DISCOVERY_VARS.contains(&"GIT_CEILING_DIRECTORIES"));
        assert!(current_branch_in(Path::new("relative/path"), euid()).is_none());
    }
}
