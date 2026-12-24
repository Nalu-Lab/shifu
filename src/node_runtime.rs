//! Shifu's own Node.js, for a Mac without one: most agents' one-line installers are `npm install -g …`, so before
//! this a newcomer had to install Node.js by hand first.
//!
//! - **Where from:** the official build on nodejs.org (`https://nodejs.org/dist`). The version is the newest LTS
//!   release in `index.json` that has this Mac's tarball, resolved when it is installed or updated, so a Node
//!   security release needs no Shifu release; it must be Node 20+ (the browser runtime's floor).
//! - **Checked:** the tarball's SHA-256 must match the line for it in that release's `SHASUMS256.txt`, always fetched
//!   from nodejs.org over HTTPS (with `index.json`): a mirror (`SHIFU_NODE_MIRROR`) only serves the tarball, never
//!   the checksum. A mismatch deletes it and installs nothing. Every entry of the archive must lie inside its release
//!   folder, and its `bin/node` must be a regular file there, before it is run.
//! - **Where to:** `~/.shifu/runtime/node-<version>`, unpacked in a temporary folder beside it and renamed into
//!   place, so the folder is either whole or not there. A `node-<version>` that is there and is not whole all the
//!   same (a crash, a damaged or deleted `bin/node`) is reported by `status` as broken and replaced by the next
//!   install or update; nothing else in the runtime is touched. `~/.shifu/runtime/node` is a symlink to the version
//!   in use, switched with one rename on update. Agents go into `~/.shifu/runtime/npm-global` (`npm install -g --prefix`).
//!   No sudo, and nothing outside `~/.shifu/runtime` is touched: not `/usr/local`, Homebrew or the user's npm config.
//!   Removing takes only what Shifu made there, and a runtime folder that is a symlink is refused. A file or folder
//!   named `node` there that is not Shifu's link is never replaced or removed.
//! - **Downloads:** curl ignores the person's `~/.curlrc`, speaks only HTTPS, and is bounded in time and size.
//! - **Lock:** `~/.shifu/.node-runtime.lock`, outside the folder removal deletes and never unlinked, so install,
//!   update and remove always queue on the same file.
//! - **Its own options:** Shifu runs its Node (the version check) and its npm (the line that installs an agent)
//!   without the `NODE_OPTIONS` of the shell it was started from. The agents themselves run with the person's
//!   environment, unchanged.
//! - **Who wins:** both `bin` folders go at the very end of the PATH Shifu's sessions and detection use
//!   (`clis::fallback_dirs`), after the user's own PATH, so a Node or agent the user installed is always found first.
//! - **Used by:** `shifu node install|update|remove|status` and the app's setup checklist (status and remove
//!   directly; install and update typed into a terminal tab as `shifu node …`, so the person sees it run).

use serde::Serialize;
use serde_json::json;
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Where official Node.js releases are published, and the only place the release list and checksums are read from.
pub const DIST: &str = "https://nodejs.org/dist";
/// StepFun's Pi runtime, in its own folder (`stepfun::default_runtime_path`), pinned as docs/STEPFUN.md says.
pub const STEPFUN_PI_INSTALL: &str =
    "npm install --prefix \"$HOME/.local/share/shifu/stepfun\" --no-audit --no-fund --ignore-scripts @mariozechner/pi-coding-agent@0.73.1";
/// Where a person installs Node.js themselves: what every failure points to.
pub const DOWNLOAD_PAGE: &str = "https://nodejs.org/en/download";
/// Free space wanted before a download: the tarball (~50 MB) and the unpacked folder (~200 MB), with room to spare.
pub const MIN_FREE: u64 = 600 * 1024 * 1024;
/// The most a tarball may weigh (they are ~50 MB): a server sending more is cut off.
const MAX_TARBALL: u64 = 512 * 1024 * 1024;
/// The most `index.json` or `SHASUMS256.txt` may weigh.
const MAX_TEXT: u64 = 16 * 1024 * 1024;
/// How long the tarball may take in all, in seconds; a stalled download ends after a minute (`--speed-time`).
const MAX_DOWNLOAD_SECS: u64 = 2 * 60 * 60;
/// The oldest Node the agents and the browser runtime accept.
const MIN_MAJOR: u32 = 20;
/// The folder agents are installed into, npm's `--prefix`.
const NPM_GLOBAL: &str = "npm-global";

/// Shifu's runtime folders under one user home.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    /// `<user_home>/.shifu/runtime`: fixed, shared by the app and the CLI whatever `SHIFU_HOME` says.
    pub fn for_home(user_home: impl AsRef<Path>) -> Layout {
        Layout { root: user_home.as_ref().join(".shifu/runtime") }
    }

    /// For `$HOME`.
    pub fn current() -> Layout {
        Layout::for_home(std::env::var_os("HOME").unwrap_or_default())
    }

    /// The symlink to the Node in use.
    pub fn node_link(&self) -> PathBuf {
        self.root.join("node")
    }

    pub fn node_bin(&self) -> PathBuf {
        self.node_link().join("bin")
    }

    /// Where agents installed with this Node go.
    pub fn npm_prefix(&self) -> PathBuf {
        self.root.join(NPM_GLOBAL)
    }

    pub fn npm_bin(&self) -> PathBuf {
        self.npm_prefix().join("bin")
    }

    fn version_dir(&self, version: &str) -> PathBuf {
        self.root.join(format!("node-{version}"))
    }

    /// The folder by exactly this name in the runtime folder: on a Mac's usual disk, `NPM-Global` answers to `npm-global`.
    fn folder(&self, name: &str) -> Option<PathBuf> {
        let entry = fs::read_dir(&self.root).ok()?.flatten().find(|entry| entry.file_name() == name)?;
        entry.file_type().is_ok_and(|kind| kind.is_dir()).then(|| entry.path())
    }

    /// The version the `node` link names, whether or not it is there. Shifu writes the link as `node-<version>`; one that
    /// says anything else is not Shifu's.
    fn linked(&self) -> Option<String> {
        let version = fs::read_link(self.node_link()).ok()?.to_str()?.strip_prefix("node-")?.to_string();
        parse_version(&version).map(|_| version)
    }

    /// The version in use (`v22.12.0`): the one the link names, when it is a whole install.
    pub fn version(&self) -> Option<String> {
        self.linked().filter(|v| crate::clis::is_executable(&self.version_dir(v).join("bin/node")))
    }

    /// `node-<version>` holds a `bin/node` of its own (a regular, executable file) that runs and says it is that
    /// version: what install and update take as already installed.
    fn runs(&self, version: &str) -> bool {
        let dir = self.version_dir(version);
        let node = dir.join("bin/node");
        node_inside(&dir, &node) && crate::clis::is_executable(&node) && node_says(&node).as_deref() == Some(version)
    }

    /// The version in use, when its `node` really runs.
    fn working(&self) -> Option<String> {
        self.version().filter(|v| self.runs(v))
    }

    /// The version the link names when it cannot be used: its folder has no `bin/node` that can be run (a deleted or
    /// damaged file). Read from the files alone (nothing is run), so the app can ask often.
    pub fn broken(&self) -> Option<String> {
        self.linked().filter(|_| self.version().is_none())
    }

    /// `path` lies inside Shifu's runtime folder.
    pub fn owns(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }

    /// `~/.shifu/.node-runtime.lock`: outside the runtime folder, so removing it never takes the lock with it.
    pub fn lock_path(&self) -> PathBuf {
        self.root.parent().unwrap_or(Path::new("/")).join(".node-runtime.lock")
    }

    /// The home it was made for is an absolute path. With `HOME` unset, empty or relative the root would be
    /// `.shifu/runtime` inside whatever folder the command runs in: nothing is read, made or removed there.
    fn absolute(&self) -> Result<(), String> {
        if self.root.is_absolute() {
            return Ok(());
        }
        Err(crate::trf!(
            "HOME 没有设置，或不是绝对路径：Shifu 的 Node.js 放在 ~/.shifu/runtime，不会放进当前目录（{}）。什么也没动；设好 HOME 再试。",
            "HOME is not set or is not an absolute path: Shifu's Node.js lives in ~/.shifu/runtime, never in the current folder ({}). Nothing was changed; set HOME and try again.",
            self.root.display()
        ))
    }

    /// The root is an absolute `<home>/.shifu/runtime` and, when it exists, a real folder (not a symlink to
    /// somewhere else).
    fn check(&self) -> Result<(), String> {
        self.absolute()?;
        let named = self.root.file_name().is_some_and(|n| n == "runtime")
            && self.root.parent().and_then(Path::file_name).is_some_and(|n| n == ".shifu");
        if !named {
            return Err(crate::trf!("{} 不是 Shifu 的运行时目录（~/.shifu/runtime）", "{} is not Shifu's runtime folder (~/.shifu/runtime)", self.root.display()));
        }
        match fs::symlink_metadata(&self.root) {
            Ok(m) if !m.file_type().is_dir() => Err(crate::trf!(
                "{} 是链接或文件，不是 Shifu 建的目录；没有动它",
                "{} is a link or a file, not the folder Shifu made; it was left alone",
                self.root.display()
            )),
            _ => Ok(()),
        }
    }

    /// Holds the runtime's lock (released when dropped); the folder holding it is created if needed.
    fn lock(&self) -> Result<fs::File, String> {
        let path = self.lock_path();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| crate::trf!("创建 {} 失败：{e}", "Creating {} failed: {e}", dir.display()))?;
        }
        let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path)
            .map_err(|e| crate::trf!("打开 {} 失败：{e}", "Opening {} failed: {e}", path.display()))?;
        file.lock().map_err(|e| crate::trf!("锁 {} 失败：{e}", "Locking {} failed: {e}", path.display()))?;
        Ok(file)
    }
}

/// The folders sessions and detection look in last: agents installed with Shifu's Node, then that Node. Listed
/// whether or not they exist yet, so what an install puts there is found without a restart.
pub fn bin_dirs(user_home: &str) -> Vec<String> {
    if user_home.is_empty() {
        return Vec::new();
    }
    let layout = Layout::for_home(user_home);
    [layout.npm_bin(), layout.node_bin()].iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

/// `path` exactly as it is (empty entries too: they are the current folder, which project-local agents rely on;
/// a wholly empty PATH is one such entry), with Shifu's runtime folders appended when it does not list them yet.
pub fn with_managed(path: &str, user_home: &str) -> String {
    let listed: Vec<&str> = path.split(':').collect();
    let extra: Vec<String> = bin_dirs(user_home).into_iter().filter(|d| !listed.contains(&d.as_str())).collect();
    if extra.is_empty() { path.to_string() } else { format!("{path}:{}", extra.join(":")) }
}

/// This Mac's build on nodejs.org: its name in file names and its key in `index.json`'s `files`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Platform {
    pub dist: &'static str,
    pub key: &'static str,
}

pub const DARWIN_ARM64: Platform = Platform { dist: "darwin-arm64", key: "osx-arm64-tar" };
pub const DARWIN_X64: Platform = Platform { dist: "darwin-x64", key: "osx-x64-tar" };

/// `None` off macOS: there Shifu does not offer its own Node and the person installs it.
pub fn platform() -> Option<Platform> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some(DARWIN_ARM64),
        ("macos", "x86_64") => Some(DARWIN_X64),
        _ => None,
    }
}

/// What the checklist and `shifu node status` show.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Status {
    /// Shifu can download Node for this Mac.
    pub supported: bool,
    /// The version in use (`v22.12.0`); `None` when Shifu's Node is not installed.
    pub version: Option<String>,
    /// A version whose folder is there but cannot be used (see `Layout::broken`); install or update replaces it.
    pub broken: Option<String>,
    pub dir: PathBuf,
    /// The commands of the agents installed with it (they go when it is removed).
    pub agents: Vec<String>,
}

pub fn status(layout: &Layout) -> Status {
    let mut agents: Vec<String> = layout.folder(NPM_GLOBAL).iter().flat_map(|prefix| commands(prefix))
        .filter_map(|(_, link)| Some(link.file_name()?.to_string_lossy().into_owned())).collect();
    agents.sort();
    Status { supported: platform().is_some(), version: layout.version(), broken: layout.broken(), dir: layout.root.clone(), agents }
}

/// Why Shifu's Node could not be installed. Every message ends by pointing to nodejs.org, the way it was done before.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// nodejs.org could not be reached (offline, DNS, a proxy, a timeout).
    Offline(String),
    /// The download does not match its SHA-256 in SHASUMS256.txt.
    Checksum { file: String, expected: String, actual: String },
    /// Not enough free space, before or during the download or unpacking.
    DiskFull,
    /// Shifu does not download Node for this system.
    Unsupported,
    Other(String),
}

impl Failure {
    pub fn code(&self) -> &'static str {
        match self {
            Failure::Offline(_) => "offline",
            Failure::Checksum { .. } => "checksum",
            Failure::DiskFull => "disk_full",
            Failure::Unsupported => "unsupported",
            Failure::Other(_) => "failed",
        }
    }

    /// One message in the CLI's language, ending with the nodejs.org page.
    pub fn message(&self) -> String {
        let what = match self {
            Failure::Offline(detail) => crate::trf!(
                "没连上 nodejs.org（{detail}）。联网后再试一次。",
                "Could not reach nodejs.org ({detail}). Try again once you are online."
            ),
            Failure::Checksum { file, expected, actual } => crate::trf!(
                "下载的 {file} 和 nodejs.org 公布的 SHA-256 不符（应为 {expected}，实为 {actual}），已删除，什么也没装。",
                "The downloaded {file} does not match the SHA-256 nodejs.org publishes (expected {expected}, got {actual}); it was deleted and nothing was installed."
            ),
            Failure::DiskFull => crate::trf!(
                "磁盘空间不够：Shifu 的 Node.js 需要约 {} MB。清出空间后再试。",
                "Not enough disk space: Shifu's Node.js needs about {} MB. Free some space and try again.",
                MIN_FREE / (1024 * 1024)
            ),
            Failure::Unsupported => crate::lang::tr("Shifu 只在 Mac 上下载自己的 Node.js。", "Shifu downloads its own Node.js only on a Mac.").to_string(),
            Failure::Other(detail) => crate::trf!("没装好 Node.js：{detail}", "Node.js was not installed: {detail}"),
        };
        crate::trf!("{what}\n也可以自己从 {} 安装 Node.js。", "{what}\nYou can also install Node.js yourself from {}.", DOWNLOAD_PAGE)
    }
}

/// A place releases are read from. Tests use a local `http://127.0.0.1` server.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub base: String,
}

impl Source {
    /// nodejs.org itself.
    pub fn official() -> Source {
        Source { base: DIST.into() }
    }

    /// Where the tarball comes from: an `https://` mirror in `mirror` (`SHIFU_NODE_MIRROR`) for people who cannot
    /// download from nodejs.org, else nodejs.org. The checksum it must match never comes from here.
    pub fn tarballs(mirror: Option<&str>) -> Source {
        let mirror = mirror.filter(|m| m.starts_with("https://")).map(|m| m.trim_end_matches('/').to_string());
        Source { base: mirror.unwrap_or_else(|| DIST.into()) }
    }

    /// The protocol curl may use: HTTPS, or plain HTTP only to this machine.
    fn proto(&self) -> Result<&'static str, Failure> {
        if self.base.starts_with("https://") {
            Ok("=https")
        } else if self.base.starts_with("http://127.0.0.1:") || self.base.starts_with("http://localhost:") {
            Ok("=http")
        } else {
            Err(Failure::Other(format!("{} is not an https:// address", self.base)))
        }
    }
}

/// How an install runs; the defaults are the real ones, tests change them.
#[derive(Debug, Clone)]
pub struct Options {
    /// Where the tarball is downloaded from (nodejs.org or a mirror).
    pub source: Source,
    /// Where `index.json` and `SHASUMS256.txt` are read from: nodejs.org, whatever `source` is.
    pub checksums: Source,
    pub platform: Platform,
    /// Free bytes required before downloading.
    pub min_free: u64,
    /// This user's temporary folder (`staging`).
    pub temp: PathBuf,
    /// Show curl's progress bar (on stderr, for a person watching the terminal).
    pub progress: bool,
}

impl Options {
    pub fn here(progress: bool) -> Result<Options, Failure> {
        let mirror = std::env::var("SHIFU_NODE_MIRROR").ok();
        Ok(Options {
            source: Source::tarballs(mirror.as_deref()),
            checksums: Source::official(),
            platform: platform().ok_or(Failure::Unsupported)?,
            min_free: MIN_FREE,
            temp: std::env::temp_dir(),
            progress,
        })
    }
}

/// `v22.12.0` → (22, 12, 0); `None` for anything else (pre-releases included).
pub(crate) fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.strip_prefix('v')?.split('.').map(|p| p.parse::<u32>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// The newest LTS release in nodejs.org's `index.json` that has `platform`'s tarball and is Node 20+.
pub fn latest_lts(index_json: &str, platform: Platform) -> Option<String> {
    let releases: Vec<serde_json::Value> = serde_json::from_str(index_json).ok()?;
    releases
        .iter()
        .filter(|r| r["lts"].as_str().is_some_and(|name| !name.is_empty()))
        .filter(|r| r["files"].as_array().is_some_and(|f| f.iter().any(|k| k == platform.key)))
        .filter_map(|r| r["version"].as_str())
        .filter_map(|v| parse_version(v).filter(|p| p.0 >= MIN_MAJOR).map(|p| (p, v)))
        .max_by_key(|(p, _)| *p)
        .map(|(_, v)| v.to_string())
}

/// The SHA-256 SHASUMS256.txt gives for `file` (lowercase hex).
pub fn expected_sha(shasums: &str, file: &str) -> Option<String> {
    shasums.lines().find_map(|line| {
        let (hash, name) = line.trim().split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == file && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    let mut file = fs::File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Bytes this user may still write on the disk holding `dir` (or its nearest existing parent).
fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let existing = dir.ancestors().find(|d| d.exists())?;
    let c = std::ffi::CString::new(existing.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` is a valid NUL-terminated path and `stat` a zeroed struct the call fills in.
    unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(c.as_ptr(), &mut stat) == 0).then(|| stat.f_bavail as u64 * stat.f_frsize as u64)
    }
}

fn is_disk_full(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(libc::ENOSPC)
}

fn io_failure(what: &str, e: std::io::Error) -> Failure {
    if is_disk_full(&e) { Failure::DiskFull } else { Failure::Other(format!("{what}: {e}")) }
}

/// curl without the person's `~/.curlrc` (`-q`, which curl only takes as its first argument): a proxy, output file
/// or protocol set there would change what Shifu downloads and from where.
fn curl() -> Command {
    let mut cmd = Command::new(if Path::new("/usr/bin/curl").is_file() { "/usr/bin/curl" } else { "curl" });
    cmd.arg("-q");
    cmd
}

/// curl's exit codes for a network that is not there (no DNS, no connection, a timeout, TLS cut off).
fn curl_failure(code: Option<i32>, stderr: &str, url: &str, dir: &Path, min_free: u64) -> Failure {
    // "curl: (7) Failed to connect…" → "Failed to connect…"
    let detail = stderr.trim().trim_start_matches("curl: ");
    let detail = detail.strip_prefix('(').and_then(|d| d.split_once(") ")).map_or(detail, |(_, rest)| rest).to_string();
    match code {
        Some(5 | 6 | 7 | 28 | 35 | 52 | 55 | 56) => Failure::Offline(if detail.is_empty() { url.into() } else { detail }),
        // A write error: most often the disk.
        Some(23) if free_bytes(dir).is_some_and(|f| f < min_free) => Failure::DiskFull,
        _ => Failure::Other(if detail.is_empty() { format!("curl {url}: {code:?}") } else { format!("{url}: {detail}") }),
    }
}

/// The curl that downloads `url` into `out`: bounded in time and size.
fn download_command(opts: &Options, url: &str, out: &Path) -> Result<Command, Failure> {
    let proto = opts.source.proto()?;
    let mut cmd = curl();
    cmd.args(["--fail", "--location", "--show-error", "--proto", proto, "--proto-redir", proto])
        .args(["--connect-timeout", "20", "--speed-limit", "1024", "--speed-time", "60"])
        .args(["--max-time", &MAX_DOWNLOAD_SECS.to_string(), "--max-filesize", &MAX_TARBALL.to_string()])
        .arg(if opts.progress { "--progress-bar" } else { "--silent" })
        .arg("--output")
        .arg(out)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(if opts.progress { Stdio::inherit() } else { Stdio::piped() });
    Ok(cmd)
}

/// Downloads `url` into `out`, failing on HTTP errors, on a download that stalls for a minute and on one that is
/// larger or slower than any Node tarball.
fn download(opts: &Options, url: &str, out: &Path) -> Result<(), Failure> {
    let mut cmd = download_command(opts, url, out)?;
    let child = cmd.spawn().map_err(|e| Failure::Other(format!("curl: {e}")))?;
    let output = child.wait_with_output().map_err(|e| Failure::Other(format!("curl: {e}")))?;
    if output.status.success() {
        return Ok(());
    }
    let dir = out.parent().unwrap_or(Path::new("/"));
    Err(curl_failure(output.status.code(), &String::from_utf8_lossy(&output.stderr), url, dir, opts.min_free))
}

/// The curl that prints `url`, read from `opts.checksums`: bounded in time and size.
fn fetch_command(opts: &Options, url: &str) -> Result<Command, Failure> {
    let proto = opts.checksums.proto()?;
    let mut cmd = curl();
    cmd.args(["--fail", "--location", "--silent", "--show-error", "--proto", proto, "--proto-redir", proto])
        .args(["--connect-timeout", "20", "--max-time", "120", "--max-filesize", &MAX_TEXT.to_string()])
        .arg(url)
        .stdin(Stdio::null());
    Ok(cmd)
}

/// A small text file (index.json, SHASUMS256.txt) from `opts.checksums`, that is nodejs.org.
fn fetch_text(opts: &Options, url: &str) -> Result<String, Failure> {
    let mut cmd = fetch_command(opts, url)?;
    let limits = crate::subprocess::Limits { timeout: Duration::from_secs(150), max_bytes: MAX_TEXT as usize, own_group: true };
    let out = crate::subprocess::run(&mut cmd, &limits).map_err(|e| Failure::Other(format!("curl: {e}")))?;
    match out.status {
        Some(s) if s.success() && !out.stdout_truncated => String::from_utf8(out.stdout).map_err(|_| Failure::Other(format!("{url}: not text"))),
        status => Err(curl_failure(status.and_then(|s| s.code()), &String::from_utf8_lossy(&out.stderr), url, Path::new("/"), 0)),
    }
}

/// The newest LTS for `opts.platform`, asked of nodejs.org now.
pub fn resolve_latest(opts: &Options) -> Result<String, Failure> {
    let index = fetch_text(opts, &format!("{}/index.json", opts.checksums.base))?;
    latest_lts(&index, opts.platform).ok_or_else(|| Failure::Other(crate::lang::tr("nodejs.org 的版本列表里没有适合这台 Mac 的 LTS 版本", "nodejs.org's release list has no LTS build for this Mac").into()))
}

/// A folder deleted when dropped, unless kept: what a failed install leaves behind is removed.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Checks the root, takes the lock, creates the root and checks it again (it may have changed meanwhile).
fn lock_root(layout: &Layout) -> Result<fs::File, Failure> {
    layout.check().map_err(Failure::Other)?;
    let lock = layout.lock().map_err(Failure::Other)?;
    layout.check().map_err(Failure::Other)?;
    fs::create_dir_all(&layout.root).map_err(|e| io_failure(&layout.root.display().to_string(), e))?;
    layout.check().map_err(Failure::Other)?;
    Ok(lock)
}

/// Every entry `tar -tzf` lists lies inside `stem/`: no absolute path, no `..`, nothing beside it.
pub fn entries_inside(listing: &str, stem: &str) -> Result<(), String> {
    for entry in listing.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let entry = entry.strip_prefix("./").unwrap_or(entry);
        let inside = !entry.starts_with('/')
            && !entry.split('/').any(|part| part == "..")
            && (entry.trim_end_matches('/') == stem || entry.starts_with(&format!("{stem}/")));
        if !inside {
            return Err(crate::trf!("下载的压缩包里有 {stem}/ 以外的条目：{entry}", "The download has an entry outside {stem}/: {entry}"));
        }
    }
    Ok(())
}

/// `node` is a regular file (not a link) that really lies inside `top`.
fn node_inside(top: &Path, node: &Path) -> bool {
    let regular = fs::symlink_metadata(node).is_ok_and(|m| m.file_type().is_file());
    let inside = match (fs::canonicalize(top), fs::canonicalize(node)) {
        (Ok(top), Ok(node)) => node.starts_with(top),
        _ => false,
    };
    regular && inside
}

/// What `<node> --version` prints, when it runs. Shifu's Node is asked without the person's `NODE_OPTIONS`: a flag
/// this version does not know makes node exit at once, and a preload there would run inside the check.
fn node_says(node: &Path) -> Option<String> {
    let out = Command::new(node).arg("--version").env_remove("NODE_OPTIONS").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `node` in the runtime folder is Shifu's to point at a version: not there yet, or the link Shifu made (`linked`).
/// Anything else by that name is someone else's and is left as it is (`remove` leaves it too).
fn link_is_free(layout: &Layout) -> Result<(), Failure> {
    let link = layout.node_link();
    if fs::symlink_metadata(&link).is_err() || layout.linked().is_some() {
        return Ok(());
    }
    Err(Failure::Other(crate::trf!(
        "{} 不是 Shifu 建的链接；没有动它。把它移走后再试。",
        "{} is not the link Shifu makes; it was left alone. Move it away and try again.",
        link.display()
    )))
}

/// A new folder for one install, gone when that is done: in this user's temporary folder, which macOS empties, so a run
/// cut short leaves nothing for Shifu to clear. A rename stays on one disk: from another one it is in the runtime folder.
fn staging(layout: &Layout, opts: &Options) -> Result<Scratch, Failure> {
    let disk = |dir: &Path| fs::metadata(dir).map(|m| m.dev()).ok();
    let parent = if disk(&opts.temp) == disk(&layout.root) { &opts.temp } else { &layout.root };
    crate::stage::make(parent, "shifu-node").map(Scratch).map_err(|e| io_failure("mkdir", e))
}

/// The file in a version's folder with the `contents` Shifu unpacked there.
const UNPACKED: &str = ".shifu-unpacked";

/// Everything in the folder `top` but that file, as one hash: each path, and when it was last touched. Nothing can be
/// added, edited, renamed or taken away in there without changing it.
fn contents(top: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    fn add(top: &Path, dir: &Path, hash: &mut sha2::Sha256) -> std::io::Result<()> {
        let mut paths = fs::read_dir(dir)?.map(|entry| entry.map(|e| e.path())).collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        for path in paths.iter().filter(|path| **path != top.join(UNPACKED)) {
            let meta = fs::symlink_metadata(path)?;
            hash.update(format!("{:?} {} {}\n", path.strip_prefix(top).unwrap_or(path), meta.ctime(), meta.ctime_nsec()));
            if meta.is_dir() { add(top, path, hash)?; }
        }
        Ok(())
    }
    let mut hash = sha2::Sha256::new();
    add(top, top, &mut hash)?;
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether a version's folder still holds exactly what Shifu unpacked there. One an earlier Shifu installed has no record.
fn as_unpacked(dir: &Path) -> bool {
    fs::read_to_string(dir.join(UNPACKED)).is_ok_and(|then| contents(dir).is_ok_and(|now| now == then))
}

/// Installs `version` and points `node` at it (`install_version`). The version `node` named before goes when its folder
/// is `as_unpacked`. Returns `Installed`'s `kept`, that folder when it stays, and `replaced`.
fn switch_to(layout: &Layout, opts: &Options, version: &str) -> Result<(Option<PathBuf>, Option<PathBuf>), Failure> {
    let old = layout.linked().filter(|old| old != version).map(|old| layout.version_dir(&old));
    let replaced = install_version(layout, opts, version)?;
    Ok((old.filter(|dir| fs::symlink_metadata(dir).is_ok_and(|m| !m.is_dir() || !as_unpacked(dir) || fs::remove_dir_all(dir).is_err())), replaced))
}

/// Downloads, checks and unpacks Node `version` into `node-<version>`, then points `node` at it. The caller holds
/// the lock. A version already unpacked whose `node` runs is not downloaded again; anything else by that name (a
/// folder without a `bin/node` that runs) makes room for the new download once that one is checked, and is kept: in the
/// folder returned, which is also said on stderr, so that it is known when something fails after it.
fn install_version(layout: &Layout, opts: &Options, version: &str) -> Result<Option<PathBuf>, Failure> {
    // `node-<version>` is replaced below: it must be a plain version, so the name stays inside the runtime folder.
    if parse_version(version).is_none() {
        return Err(Failure::Other(format!("{version} is not a Node.js version")));
    }
    // Before anything is downloaded: `node` must be free for the link made at the end.
    link_is_free(layout)?;
    let target = layout.version_dir(version);
    let scratch = staging(layout, opts)?;
    let mut replaced = None;
    if !layout.runs(version) {
        if free_bytes(&layout.root).is_some_and(|free| free < opts.min_free) {
            return Err(Failure::DiskFull);
        }
        let stem = format!("node-{version}-{}", opts.platform.dist);
        let file = format!("{stem}.tar.gz");
        let release = format!("{}/{version}", opts.source.base);
        // The checksum comes from nodejs.org, even when a mirror serves the tarball.
        let shasums = fetch_text(opts, &format!("{}/{version}/SHASUMS256.txt", opts.checksums.base)).map_err(|f| match f {
            Failure::Offline(detail) if opts.checksums != opts.source => Failure::Offline(crate::trf!(
                "校验值只从 nodejs.org 取，不用镜像的：{detail}",
                "the checksum is only taken from nodejs.org, never from the mirror: {detail}"
            )),
            other => other,
        })?;
        let expected = expected_sha(&shasums, &file)
            .ok_or_else(|| Failure::Other(crate::trf!("SHASUMS256.txt 里没有 {file}", "SHASUMS256.txt does not list {file}")))?;
        let tarball = scratch.0.join(&file);
        if opts.progress {
            eprintln!("{}", crate::trf!("正在下载 Node.js {version}（{}）…", "Downloading Node.js {version} ({})…", opts.platform.dist));
        }
        download(opts, &format!("{release}/{file}"), &tarball)?;
        let actual = sha256_file(&tarball).map_err(|e| io_failure("sha256", e))?;
        if actual != expected {
            return Err(Failure::Checksum { file, expected, actual });
        }
        let tar = if Path::new("/usr/bin/tar").is_file() { "/usr/bin/tar" } else { "tar" };
        let listing = Command::new(tar).arg("-tzf").arg(&tarball).stdin(Stdio::null()).output().map_err(|e| Failure::Other(format!("tar: {e}")))?;
        if !listing.status.success() {
            return Err(Failure::Other(format!("tar: {}", String::from_utf8_lossy(&listing.stderr).trim())));
        }
        entries_inside(&String::from_utf8_lossy(&listing.stdout), &stem).map_err(Failure::Other)?;
        let unpacked = scratch.0.join("unpacked");
        fs::create_dir_all(&unpacked).map_err(|e| io_failure("mkdir", e))?;
        let out = Command::new(tar)
            .arg("-xzf")
            .arg(&tarball)
            .arg("-C")
            .arg(&unpacked)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| Failure::Other(format!("tar: {e}")))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let full = stderr.contains("No space left") || free_bytes(&unpacked).is_some_and(|f| f < 16 * 1024 * 1024);
            return Err(if full { Failure::DiskFull } else { Failure::Other(format!("tar: {}", stderr.trim())) });
        }
        let top = unpacked.join(&stem);
        let node = top.join("bin/node");
        if !node_inside(&top, &node) {
            return Err(Failure::Other(crate::trf!(
                "下载里的 {stem}/bin/node 不是这个目录里的普通文件，没有运行它",
                "{stem}/bin/node in the download is not a regular file inside its folder; it was not run"
            )));
        }
        let said = node_says(&node);
        if said.as_deref() != Some(version) {
            return Err(Failure::Other(crate::trf!(
                "解开的 {stem}/bin/node 不能运行或版本不对（{}）",
                "{stem}/bin/node from the download does not run or is not that version ({})",
                said.unwrap_or_default()
            )));
        }
        contents(&top).and_then(|unpacked| fs::write(top.join(UNPACKED), unpacked)).map_err(|e| io_failure(UNPACKED, e))?;
        // What is at `node-<version>` now is not a whole install, or not one any more, and nobody knows by whose hand: it
        // is moved (the entry itself, a link is never followed) into a new folder beside it and stays there.
        if fs::symlink_metadata(&target).is_ok() {
            let aside = crate::stage::make(&layout.root, &format!("replaced-{version}")).map_err(|e| io_failure("mkdir", e))?;
            fs::rename(&target, aside.join(format!("node-{version}"))).map_err(|e| io_failure("rename", e))?;
            eprintln!("{}", crate::trf!("原来的 {} 不完整，移到了 {}。不需要就删掉。", "What was at {} is not a whole Node.js; it is now in {}. Delete it if you do not need it.", target.display(), aside.display()));
            replaced = Some(aside);
        }
        fs::rename(&top, &target).map_err(|e| io_failure("rename", e))?;
    }
    // Point `node` at it with one rename, so the PATH never sees a missing folder.
    let link = scratch.0.join("node");
    std::os::unix::fs::symlink(format!("node-{version}"), &link).map_err(|e| io_failure("symlink", e))?;
    // A rename would silently replace a file by that name.
    link_is_free(layout)?;
    fs::rename(&link, layout.node_link()).map_err(|e| io_failure("rename", e))?;
    Ok(replaced)
}

/// What `install` and `update` did.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Installed {
    pub version: String,
    /// The version it replaced, on an update.
    pub previous: Option<String>,
    /// The folder of the version `node` named before, when it stays (`switch_to`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<PathBuf>,
    /// The folder that what was at `node-<version>` is in now, when that was not a whole install (`install_version`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaced: Option<PathBuf>,
    /// Something was downloaded or switched.
    pub changed: bool,
}

/// Installs the newest LTS unless Shifu's Node is already there and runs (then nothing is downloaded: it works
/// offline). A broken one is replaced.
pub fn install(layout: &Layout, opts: &Options) -> Result<Installed, Failure> {
    let _lock = lock_root(layout)?;
    if let Some(version) = layout.working() {
        return Ok(Installed { version, previous: None, kept: None, replaced: None, changed: false });
    }
    let version = resolve_latest(opts)?;
    let (kept, replaced) = switch_to(layout, opts, &version)?;
    Ok(Installed { version, previous: None, kept, replaced, changed: true })
}

/// Moves to the newest LTS (`switch_to`). Agents are kept.
pub fn update(layout: &Layout, opts: &Options) -> Result<Installed, Failure> {
    let _lock = lock_root(layout)?;
    // A version in use that no longer runs is downloaded again, even when it is the newest.
    let previous = layout.working();
    let version = resolve_latest(opts)?;
    if previous.as_deref() == Some(&version) {
        return Ok(Installed { version, previous, kept: None, replaced: None, changed: false });
    }
    let (kept, replaced) = switch_to(layout, opts, &version)?;
    Ok(Installed { version, previous, kept, replaced, changed: true })
}

/// The package a link of npm's leads into: `up`, the package's name (`@openai/codex`), and a file in it.
fn package(link: &Path, up: &str) -> Option<PathBuf> {
    let target = fs::read_link(link).ok()?;
    let names: Vec<_> = target.strip_prefix(up).ok()?.components().collect();
    let len = if names.first()?.as_os_str().to_str()?.starts_with('@') { 2 } else { 1 };
    let normal = names.iter().all(|name| matches!(name, std::path::Component::Normal(_)));
    (normal && names.len() > len).then(|| names[..len].iter().collect())
}

/// Whether `dir`, in `prefix`, or a folder on the way there is a link: what is in it is then somewhere else.
fn linked(prefix: &Path, dir: &Path) -> bool {
    dir.ancestors().take_while(|at| *at != prefix).any(Path::is_symlink)
}

/// What is in `dir`, a folder in `prefix`; nothing when that is `linked`.
fn within(prefix: &Path, dir: &Path) -> Vec<PathBuf> {
    if linked(prefix, dir) {
        return Vec::new();
    }
    fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).collect()
}

/// The links npm made in `dir`, a folder in its `--prefix` folder, each after the `package` it leads into, `up` from there
/// (`bin/codex` → `../lib/node_modules/@openai/codex/…`). npm makes real folders: through one that is `linked`, a link
/// leads to something it did not put there.
fn npm_links(prefix: &Path, dir: &Path, up: &str) -> Vec<(PathBuf, PathBuf)> {
    let here = |name: &Path| prefix.join("lib/node_modules").join(name).parent().is_some_and(|folder| !linked(prefix, folder));
    within(prefix, dir).into_iter().filter_map(|link| Some((package(&link, up)?, link))).filter(|(name, _)| here(name)).collect()
}

/// The commands of the agents installed in `prefix`, each after its package.
fn commands(prefix: &Path) -> Vec<(PathBuf, PathBuf)> {
    npm_links(prefix, &prefix.join("bin"), "../lib/node_modules")
}

/// Whether `dir` has the package `name` in it, as its package.json says, or is not there. A command can be left of a package
/// that is gone, and other files be put in a folder of that name since.
fn has_package(dir: &Path, name: &Path) -> bool {
    match dir.symlink_metadata() {
        Ok(_) => fs::read(dir.join("package.json")).ok().and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok())
            .is_some_and(|package| package["name"].as_str().map(Path::new) == Some(name)),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Deletes the agents from `prefix`: the packages with one of the `commands`, those commands and the packages' manual
/// pages, and the folders this leaves empty. npm keeps no list of what it put there, so everything else may be somebody's,
/// and stays.
fn remove_agents(prefix: &Path) -> std::io::Result<()> {
    let gone = |done: std::io::Result<()>| done.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
    let modules = prefix.join("lib/node_modules");
    let manuals = within(prefix, &prefix.join("share/man"));
    let commands = commands(prefix);
    let pages: Vec<_> = manuals.iter().flat_map(|dir| npm_links(prefix, dir, "../../../lib/node_modules")).collect();
    let packages: std::collections::BTreeSet<&PathBuf> = commands.iter().map(|(package, _)| package)
        .filter(|package| has_package(&modules.join(package), package)).collect();
    for package in &packages { gone(fs::remove_dir_all(modules.join(package)))?; }
    // After the packages: a link still there says which of them is left when that fails.
    for (_, link) in commands.iter().chain(&pages).filter(|(package, _)| packages.contains(package)) { gone(fs::remove_file(link))?; }
    let scopes = packages.iter().filter(|name| name.components().count() == 2).filter_map(|name| name.parent()).map(|scope| modules.join(scope));
    let folders = ["lib/node_modules", "lib", "share/man", "share", "bin", ""].map(|name| prefix.join(name));
    // Only an empty folder can be deleted this way.
    for dir in scopes.chain(manuals).chain(folders).filter(|dir| !linked(prefix, dir)) { let _ = fs::remove_dir(dir); }
    Ok(())
}

/// What `remove` did.
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Removed {
    /// The version that was in use, whether or not it still ran.
    pub version: String,
    /// What is left in the runtime folder, an earlier version too: there may be files of the person's in it.
    pub kept: Vec<PathBuf>,
}

/// What is in the runtime folder.
fn left(layout: &Layout) -> Vec<PathBuf> {
    let mut left: Vec<PathBuf> = fs::read_dir(&layout.root).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    left.sort();
    left
}

/// Removes Shifu's Node and the agents installed with it: the `node` link, the folder of the version it names when that is
/// `as_unpacked`, and what `remove_agents` takes. That link is what says a Node of Shifu's is installed: without it nothing
/// is removed. Anything else in `~/.shifu/runtime` stays; that folder goes once it is empty. The lock file stays.
pub fn remove(layout: &Layout) -> Result<Option<Removed>, String> {
    layout.check()?;
    let _lock = layout.lock()?;
    layout.check()?;
    let Some(version) = layout.linked() else { return Ok(None) };
    let failed = |path: &Path, e: std::io::Error| crate::trf!("删不掉 {}：{e}", "Cannot remove {}: {e}", path.display());
    let (agents, node) = (layout.folder(NPM_GLOBAL), layout.folder(&format!("node-{version}")));
    // The agents first: if that fails the link is still there, and `remove` can be run again. The link before the Node, so
    // nothing finds a half-removed one.
    if let Some(prefix) = &agents { remove_agents(prefix).map_err(|e| failed(prefix, e))?; }
    fs::remove_file(layout.node_link()).map_err(|e| failed(&layout.node_link(), e))?;
    if let Some(dir) = node.as_ref().filter(|dir| as_unpacked(dir)) { fs::remove_dir_all(dir).map_err(|e| failed(dir, e))?; }
    let _ = fs::remove_dir(&layout.root);
    Ok(Some(Removed { version, kept: left(layout) }))
}

/// The line that installs an agent whose installer is an `npm …` command, given the PATH it runs with:
/// - with the user's own npm, theirs is used (for `npm install -g`, `clis::install_line`: their global folder, or
///   `~/.npm-global` when that is not theirs to write);
/// - without one, on a Mac, Shifu's Node: `shifu node install` first when it is not there yet, then its npm (its
///   own `bin` first on that one command's PATH, so npm runs on it, and `NODE_OPTIONS` empty for that one command,
///   so options exported for another Node cannot stop or redirect it); `install -g` goes to Shifu's prefix, an
///   install with its own `--prefix` (StepFun's Pi runtime) stays where it says;
/// - anything else is typed as it is.
pub fn install_line(command: &str, path: &str, user_home: &str, shifu_bin: &str, supported: bool) -> String {
    let Some(npm_args) = command.strip_prefix("npm ") else { return command.to_string() };
    let layout = Layout::for_home(user_home);
    match crate::clis::find_program(path, &["npm"]) {
        Some(npm) if !layout.owns(&npm) => {
            let writable = crate::clis::npm_global_prefix(&npm, user_home, |k| std::env::var(k).ok())
                .is_none_or(|prefix| crate::clis::npm_prefix_writable(&prefix));
            crate::clis::install_line(command, writable)
        }
        _ if !supported || !Path::new(user_home).is_absolute() => command.to_string(),
        _ => {
            use crate::launch::sh_quote;
            let args = match npm_args.strip_prefix("install -g ") {
                Some(rest) => format!("install -g --prefix {} {rest}", sh_quote(&layout.npm_prefix().to_string_lossy())),
                None => npm_args.to_string(),
            };
            let line = format!("PATH={}:\"$PATH\" NODE_OPTIONS= npm {args}", sh_quote(&layout.node_bin().to_string_lossy()));
            if layout.version().is_some() { line } else { format!("{} node install && {line}", sh_quote(shifu_bin)) }
        }
    }
}

pub const USAGE: &str = "用法: shifu node install|update|remove|status [--json]
  没有 Node.js 的 Mac 上，Shifu 自己下载一份官方 Node.js（nodejs.org 最新的 LTS 版，校验 SHA-256），
  放在 ~/.shifu/runtime，用它把 npm 类 Agent 装进 ~/.shifu/runtime/npm-global。不用 sudo，不改系统、
  Homebrew 或你的 npm 设置；你自己装的 Node 和 Agent 总是优先。
  install  没装就下载（装好后不再联网）     update  换成最新的 LTS 版，已装的 Agent 保留
  remove   删掉 Shifu 的 Node 和用它装的 Agent，别的留着并告诉你     status  看装了哪个版本
  下载慢时可设 SHIFU_NODE_MIRROR=https://…（同样的目录结构）：只从镜像下载压缩包，校验值仍从 nodejs.org 取。";

pub const USAGE_EN: &str = "usage: shifu node install|update|remove|status [--json]
  On a Mac without Node.js, Shifu downloads its own copy of the official Node.js (the newest LTS on nodejs.org,
  SHA-256 checked) into ~/.shifu/runtime and installs npm-based agents with it into ~/.shifu/runtime/npm-global.
  No sudo, and nothing changes in the system, Homebrew or your npm config; a Node or agent you installed always wins.
  install  download it if it is not there (no network needed after that)
  update   move to the newest LTS, keeping the agents installed with it
  remove   delete Shifu's Node and the agents installed with it; anything else is left, and named
  status   show which version is installed
  For a faster download, set SHIFU_NODE_MIRROR=https://… (same folder layout): only the tarball comes from the
  mirror; its checksum is still read from nodejs.org.";

fn usage() -> &'static str {
    crate::lang::tr(USAGE, USAGE_EN)
}

/// `shifu node …`. `--json` prints one answer, `{"ok":…, "result"|"error":…}`, as `shifu browser` does.
pub fn run(args: &[String]) -> Result<(), String> {
    let json = args.iter().any(|a| a == "--json");
    let rest: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--json").collect();
    let layout = Layout::current();
    let print = |value: serde_json::Value| println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
    // With --json the failure is the one answer on stdout (and the exit status still says it failed).
    let fail = |f: Failure| -> Result<(), String> {
        if json {
            print(json!({"ok":false,"error":{"code":f.code(),"message":f.message(),"url":DOWNLOAD_PAGE}}));
        }
        Err(f.message())
    };
    match rest.as_slice() {
        [] | ["status"] => {
            layout.absolute()?;
            let s = status(&layout);
            if json {
                print(json!({"ok":true,"result":s}));
            } else {
                match (&s.version, &s.broken) {
                    (Some(v), _) => println!("{}", crate::trf!("Shifu 的 Node.js：{v}（{}）", "Shifu's Node.js: {v} ({})", s.dir.display())),
                    (None, Some(v)) => println!("{}", crate::trf!(
                        "Shifu 的 Node.js：{v} 坏了，不能用（{} 里的文件不全）。运行 shifu node install 重新下载，用它装的 Agent 会保留。",
                        "Shifu's Node.js: {v} is broken and cannot be used (files are missing in {}). Run shifu node install to download it again; the agents installed with it are kept.",
                        s.dir.join(format!("node-{v}")).display()
                    )),
                    (None, None) => println!("{}", crate::lang::tr("Shifu 的 Node.js：没装（shifu node install 安装）", "Shifu's Node.js: not installed (shifu node install installs it)")),
                }
                if !s.agents.is_empty() {
                    println!("{}", crate::trf!("用它装的：{}", "Installed with it: {}", s.agents.join(", ")));
                }
            }
            Ok(())
        }
        [verb @ ("install" | "update")] => {
            // Said first, whatever the system: nothing is looked up or made for a home that is not a real one.
            if let Err(e) = layout.absolute() {
                return fail(Failure::Other(e));
            }
            let opts = match Options::here(!json) {
                Ok(o) => o,
                Err(f) => return fail(f),
            };
            let done = if *verb == "install" { install(&layout, &opts) } else { update(&layout, &opts) };
            match done {
                Ok(d) if json => {
                    print(json!({"ok":true,"result":d}));
                    Ok(())
                }
                Ok(d) => {
                    let line = match (&d.previous, d.changed) {
                        (_, false) => crate::trf!("Shifu 的 Node.js {} 已经是最新的。", "Shifu's Node.js {} is up to date.", d.version),
                        (Some(old), true) => crate::trf!("Shifu 的 Node.js 从 {old} 更新到 {}。", "Shifu's Node.js was updated from {old} to {}.", d.version),
                        (None, true) => crate::trf!("Shifu 的 Node.js {} 装好了（{}）。", "Shifu's Node.js {} is installed ({}).", d.version, layout.root.display()),
                    };
                    eprintln!("{line}");
                    if let Some(dir) = &d.kept {
                        eprintln!("{}", crate::trf!("旧版本还在 {}：里面可能有你自己的文件。不需要就删掉。", "The old version is still at {}: there may be files of your own in it. Delete it if you do not need it.", dir.display()));
                    }
                    Ok(())
                }
                Err(f) => fail(f),
            }
        }
        ["remove"] => {
            let removed = remove(&layout)?;
            // Also when there was no Node of Shifu's to remove: an earlier Remove may have left something.
            let left = left(&layout);
            if json {
                print(json!({"ok":true,"result":{"removed":removed.map(|done| done.version),"kept":left}}));
            } else {
                match removed {
                    Some(done) => println!("{}", crate::trf!("已删除 Shifu 的 Node.js {} 和用它装的 Agent。", "Removed Shifu's Node.js {} and the agents installed with it.", done.version)),
                    None => println!("{}", crate::lang::tr("Shifu 的 Node.js 没装，没有要删的。", "Shifu's Node.js is not installed; nothing to remove.")),
                }
                let left: Vec<_> = left.iter().filter_map(|path| path.file_name()).map(|name| name.to_string_lossy()).collect();
                if !left.is_empty() {
                    println!("{}", crate::trf!("{} 里这些没有动，里面可能有你自己的文件：{}。不需要就删掉。", "Left alone in {}, because there may be files of your own in it: {}. Delete what you do not need.", layout.root.display(), left.join(", ")));
                }
            }
            Ok(())
        }
        ["help" | "-h" | "--help"] => {
            println!("{}", usage());
            Ok(())
        }
        _ => Err(crate::trf!("shifu node 不认识 {rest:?}。\n{}", "shifu node does not know {rest:?}.\n{}", usage())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    const VERSION: &str = "v22.99.0";

    fn temp(name: &str) -> PathBuf {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-node-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A tiny release: `node-<v>-darwin-arm64/bin/node` (a script that prints its version) and `bin/npm`.
    fn fake_tarball(work: &Path, version: &str) -> Vec<u8> {
        fake_tarball_with(work, version, |_, _| Vec::new())
    }

    /// `fake_tarball`, changed by `tweak(work, release folder)`, which returns more paths (under `work`) to pack.
    fn fake_tarball_with(work: &Path, version: &str, tweak: impl Fn(&Path, &Path) -> Vec<String>) -> Vec<u8> {
        let stem = format!("node-{version}-darwin-arm64");
        let bin = work.join(&stem).join("bin");
        fs::create_dir_all(&bin).unwrap();
        for (name, body) in [("node", format!("#!/bin/sh\necho {version}\n")), ("npm", "#!/bin/sh\necho npm\n".to_string())] {
            fs::write(bin.join(name), body).unwrap();
            fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(work.join(&stem).join("LICENSE"), "MIT").unwrap();
        let more = tweak(work, &work.join(&stem));
        let out = work.join("t.tar.gz");
        assert!(Command::new("tar").arg("-czf").arg(&out).arg("-C").arg(work).arg(&stem).args(&more).status().unwrap().success());
        let bytes = fs::read(&out).unwrap();
        fs::remove_dir_all(work.join(&stem)).unwrap();
        for extra in more {
            let _ = fs::remove_dir_all(work.join(&extra));
            let _ = fs::remove_file(work.join(&extra));
        }
        fs::remove_file(out).unwrap();
        bytes
    }

    fn sha_hex(bytes: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A local nodejs.org: path → body; anything else is a 404. Counts the requests.
    struct Fixture {
        base: String,
        files: Arc<Mutex<std::collections::HashMap<String, Vec<u8>>>>,
        hits: Arc<Mutex<Vec<String>>>,
    }

    impl Fixture {
        fn start() -> Fixture {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
            let files: Arc<Mutex<std::collections::HashMap<String, Vec<u8>>>> = Arc::default();
            let hits: Arc<Mutex<Vec<String>>> = Arc::default();
            let (f, h) = (files.clone(), hits.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut stream = stream;
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    h.lock().unwrap().push(path.clone());
                    let body = f.lock().unwrap().get(&path).cloned();
                    let (status, body) = match body {
                        Some(b) => ("200 OK", b),
                        None => ("404 Not Found", b"nope".to_vec()),
                    };
                    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = stream.write_all(&body);
                }
            });
            Fixture { base, files, hits }
        }

        fn serve(&self, path: &str, body: Vec<u8>) {
            self.files.lock().unwrap().insert(path.into(), body);
        }

        /// index.json naming `version` as the newest LTS, its SHASUMS (with `sha`) and its tarball.
        fn release(&self, work: &Path, version: &str, sha: Option<&str>) {
            self.release_of(version, fake_tarball(work, version), sha);
        }

        fn release_of(&self, version: &str, tarball: Vec<u8>, sha: Option<&str>) {
            let file = format!("node-{version}-darwin-arm64.tar.gz");
            let sha = sha.map(Into::into).unwrap_or_else(|| sha_hex(&tarball));
            let index = format!(
                r#"[{{"version":"v99.0.0","lts":false,"files":["osx-arm64-tar"]}},{{"version":"{version}","lts":"Jod","files":["osx-arm64-tar"]}},{{"version":"v18.20.0","lts":"Hydrogen","files":["osx-arm64-tar"]}}]"#
            );
            self.serve("/index.json", index.into_bytes());
            self.serve(&format!("/{version}/SHASUMS256.txt"), format!("{}  node-{version}-linux-x64.tar.gz\n{sha}  {file}\n", "0".repeat(64)).into_bytes());
            self.serve(&format!("/{version}/{file}"), tarball);
        }

        fn options(&self) -> Options {
            let here = Source { base: self.base.clone() };
            Options { source: here.clone(), checksums: here, platform: DARWIN_ARM64, min_free: 0, temp: crate::test_common::test_dir::root(), progress: false }
        }
    }

    /// `remove`: the version that was in use. What it says it left is what is there, all of it.
    fn removed(layout: &Layout) -> Option<String> {
        let done = remove(layout).unwrap()?;
        assert_eq!(done.kept, entries(&layout.root).iter().map(|name| layout.root.join(name)).collect::<Vec<_>>());
        Some(done.version)
    }

    /// An agent as npm leaves it in Shifu's prefix: the package, its command and its manual page.
    fn npm_install(layout: &Layout, package: &str, command: &str) {
        let (prefix, page) = (layout.npm_prefix(), format!("{command}.1"));
        let (folder, pages) = (prefix.join("lib/node_modules").join(package), prefix.join("share/man/man1"));
        for dir in [&folder, &pages, &layout.npm_bin()] { fs::create_dir_all(dir).unwrap(); }
        for file in ["cli.js", &page] { fs::write(folder.join(file), "").unwrap(); }
        fs::write(folder.join("package.json"), json!({"name":package,"version":"1.0.0"}).to_string()).unwrap();
        std::os::unix::fs::symlink(format!("../lib/node_modules/{package}/cli.js"), layout.npm_bin().join(command)).unwrap();
        std::os::unix::fs::symlink(format!("../../../lib/node_modules/{package}/{page}"), pages.join(&page)).unwrap();
    }

    /// Only the runtime's own files are left in `root` (no temporary folder, no tarball).
    fn entries(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn the_newest_lts_with_this_macs_tarball_is_chosen() {
        let index = r#"[
            {"version":"v27.0.0","lts":false,"files":["osx-arm64-tar"]},
            {"version":"v24.23.0","lts":"Krypton","files":["osx-arm64-tar","osx-x64-tar"]},
            {"version":"v26.14.0","lts":"Lithium","files":["osx-arm64-tar"]},
            {"version":"v26.15.0-rc.1","lts":"Lithium","files":["osx-arm64-tar"]},
            {"version":"v18.20.0","lts":"Hydrogen","files":["osx-arm64-tar"]}
        ]"#;
        assert_eq!(latest_lts(index, DARWIN_ARM64).as_deref(), Some("v26.14.0"));
        assert_eq!(latest_lts(index, DARWIN_X64).as_deref(), Some("v24.23.0"));
        assert_eq!(latest_lts(r#"[{"version":"v18.20.0","lts":"Hydrogen","files":["osx-arm64-tar"]}]"#, DARWIN_ARM64), None, "below Node 20");
        assert_eq!(latest_lts("not json", DARWIN_ARM64), None);
    }

    #[test]
    fn the_checksum_is_read_for_exactly_that_file() {
        let a = "a".repeat(64);
        let sums = format!("{}  node-v22.1.0-darwin-arm64.tar.gz.sig\n{a}  node-v22.1.0-darwin-arm64.tar.gz\n", "b".repeat(64));
        assert_eq!(expected_sha(&sums, "node-v22.1.0-darwin-arm64.tar.gz"), Some(a));
        assert_eq!(expected_sha(&sums, "node-v22.1.0-darwin-x64.tar.gz"), None);
        assert_eq!(expected_sha("short  node.tar.gz", "node.tar.gz"), None);
    }

    #[test]
    fn a_verified_download_is_unpacked_whole_and_used() {
        let work = temp("ok");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        let got = install(&layout, &fixture.options()).unwrap();
        assert_eq!(got, Installed { version: VERSION.into(), previous: None, kept: None, replaced: None, changed: true });
        assert_eq!(layout.version().as_deref(), Some(VERSION));
        assert!(crate::clis::is_executable(&layout.node_bin().join("node")));
        assert!(layout.node_link().join("LICENSE").is_file());
        assert_eq!(entries(&layout.root), ["node", &format!("node-{VERSION}")]);
        // Installed once, it works offline: no request is made again.
        let before = fixture.hits.lock().unwrap().len();
        assert!(!install(&layout, &fixture.options()).unwrap().changed);
        assert_eq!(fixture.hits.lock().unwrap().len(), before);
        // Status, then remove: nothing of it is left.
        npm_install(&layout, "@openai/codex", "codex");
        let s = status(&layout);
        assert_eq!((s.version.as_deref(), s.agents.clone()), (Some(VERSION), vec!["codex".to_string()]));
        assert_eq!(removed(&layout).as_deref(), Some(VERSION));
        assert!(!layout.root.exists());
        assert_eq!(removed(&layout), None);
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_checksum_mismatch_installs_nothing_and_leaves_nothing() {
        let work = temp("badsum");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, Some(&"0".repeat(64)));
        let layout = Layout::for_home(work.join("home"));
        let staged = work.join("temp");
        fs::create_dir_all(&staged).unwrap();
        let err = install(&layout, &Options { temp: staged.clone(), ..fixture.options() }).unwrap_err();
        assert!(matches!(&err, Failure::Checksum { expected, .. } if expected == &"0".repeat(64)), "{err:?}");
        assert!(err.message().contains(DOWNLOAD_PAGE));
        assert_eq!(layout.version(), None);
        assert!(entries(&layout.root).is_empty() && entries(&staged).is_empty());
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn offline_and_a_full_disk_fail_clearly_and_leave_nothing() {
        let work = temp("offline");
        // A port nobody listens on.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", closed.local_addr().unwrap().port());
        drop(closed);
        let layout = Layout::for_home(work.join("home"));
        let staged = work.join("temp");
        fs::create_dir_all(&staged).unwrap();
        let nothing = || assert!(entries(&layout.root).is_empty() && entries(&staged).is_empty());
        let opts = Options { source: Source { base: base.clone() }, checksums: Source { base }, platform: DARWIN_ARM64, min_free: 0, temp: staged.clone(), progress: false };
        let err = install(&layout, &opts).unwrap_err();
        assert!(matches!(err, Failure::Offline(_)), "{err:?}");
        assert!(err.message().contains("nodejs.org/en/download"), "{}", err.message());
        nothing();

        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let full = Options { min_free: u64::MAX, temp: staged.clone(), ..fixture.options() };
        assert_eq!(install(&layout, &full).unwrap_err(), Failure::DiskFull);
        nothing();
        // A release whose tarball is gone (404) is a failure too, with nothing left behind.
        fixture.files.lock().unwrap().retain(|k, _| !k.ends_with(".tar.gz"));
        assert!(matches!(install(&layout, &Options { temp: staged.clone(), ..fixture.options() }).unwrap_err(), Failure::Other(_)));
        nothing();
        // Only https, or http to this machine.
        let far = Options { checksums: Source { base: "http://example.com".into() }, ..fixture.options() };
        assert!(matches!(install(&layout, &far).unwrap_err(), Failure::Other(_)));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn an_update_switches_versions_and_the_old_folder_goes_unless_something_in_it_was_changed() {
        let work = temp("update");
        let fixture = Fixture::start();
        fixture.release(&work, "v22.1.0", None);
        let layout = Layout::for_home(work.join("home"));
        install(&layout, &fixture.options()).unwrap();
        fs::create_dir_all(layout.npm_bin()).unwrap();
        fs::write(layout.npm_bin().join("gemini"), "").unwrap();
        fixture.release(&work, "v22.2.0", None);
        let got = update(&layout, &fixture.options()).unwrap();
        assert_eq!(got, Installed { version: "v22.2.0".into(), previous: Some("v22.1.0".into()), kept: None, replaced: None, changed: true });
        assert_eq!(entries(&layout.root), ["node", "node-v22.2.0", "npm-global"]);
        assert!(layout.npm_bin().join("gemini").exists(), "agents are kept");
        assert!(!update(&layout, &fixture.options()).unwrap().changed);

        // A file added, one moved in beside `bin`, one edited and given its old time back, one taken away, a mode changed;
        // a folder without the note, as Shifu 0.4.35 left it, one that is a link to a folder elsewhere, and a file edited
        // further in.
        let mine = work.join("mine");
        fs::create_dir_all(mine.join("folder")).unwrap();
        fs::write(mine.join("old.txt"), "mine").unwrap();
        let changes: [(&str, &dyn Fn(&Path)); 8] = [
            ("v22.3.0", &|dir| fs::write(dir.join("bin/mine"), "mine").unwrap()),
            ("v22.4.0", &|dir| fs::rename(mine.join("old.txt"), dir.join("old.txt")).unwrap()),
            ("v22.5.0", &|dir| {
                let then = fs::metadata(dir.join("LICENSE")).unwrap().modified().unwrap();
                fs::write(dir.join("LICENSE"), "my").unwrap();
                fs::File::options().write(true).open(dir.join("LICENSE")).unwrap().set_modified(then).unwrap();
            }),
            ("v22.6.0", &|dir| fs::remove_file(dir.join("bin/npm")).unwrap()),
            ("v22.7.0", &|dir| fs::set_permissions(dir.join("LICENSE"), fs::Permissions::from_mode(0o600)).unwrap()),
            ("v22.8.0", &|dir| fs::remove_file(dir.join(UNPACKED)).unwrap()),
            ("v22.9.0", &|dir| {
                fs::rename(dir, mine.join("folder/node")).unwrap();
                std::os::unix::fs::symlink(mine.join("folder/node"), dir).unwrap();
            }),
            ("v22.10.0", &|dir| fs::write(dir.join("bin/npm"), "mine").unwrap()),
        ];
        let mut stay = Vec::new();
        for (next, change) in changes {
            let dir = layout.version_dir(&layout.version().unwrap());
            change(&dir);
            fixture.release(&work, next, None);
            assert_eq!(update(&layout, &fixture.options()).unwrap().kept.as_ref(), Some(&dir), "{next}");
            stay.push(dir);
        }
        assert_eq!(fs::read_to_string(stay[0].join("bin/mine")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(stay[1].join("old.txt")).unwrap(), "mine");
        assert!(stay.iter().all(|dir| dir.join("bin/node").is_file()));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_broken_version_folder_is_reported_and_replaced_instead_of_wedging_install() {
        let work = temp("broken");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        let dir = layout.root.join(format!("node-{VERSION}"));
        let whole = |layout: &Layout| {
            assert_eq!((layout.version().as_deref(), layout.broken()), (Some(VERSION), None));
            assert_eq!(node_says(&layout.node_bin().join("node")).as_deref(), Some(VERSION));
            assert!(layout.node_link().join("LICENSE").is_file());
        };
        // The folder is there and the link names it, without bin/node.
        fs::create_dir_all(dir.join("lib")).unwrap();
        fs::write(dir.join("lib/half"), "half").unwrap();
        std::os::unix::fs::symlink(format!("node-{VERSION}"), layout.node_link()).unwrap();
        let s = status(&layout);
        assert_eq!((s.version, s.broken.as_deref()), (None, Some(VERSION)));
        let replaced = |n: u32| format!("replaced-{VERSION}.{}.{n}", std::process::id());
        assert_eq!(install(&layout, &fixture.options()).unwrap(), Installed { version: VERSION.into(), previous: None, kept: None, replaced: Some(layout.root.join(replaced(0))), changed: true });
        whole(&layout);
        assert!(!dir.join("lib").exists(), "the broken folder was replaced, not merged into");
        assert_eq!(entries(&layout.root), ["node", &format!("node-{VERSION}"), &replaced(0)]);
        assert_eq!(fs::read_to_string(layout.root.join(replaced(0)).join(format!("node-{VERSION}/lib/half"))).unwrap(), "half", "and kept");

        // bin/node is gone, or is there and cannot be executed: broken, and the agents installed with it stay.
        npm_install(&layout, "@openai/codex", "codex");
        for (i, verb) in [install, update].into_iter().enumerate() {
            if i == 0 {
                fs::remove_file(dir.join("bin/node")).unwrap();
            } else {
                fs::set_permissions(dir.join("bin/node"), fs::Permissions::from_mode(0o644)).unwrap();
            }
            let s = status(&layout);
            assert_eq!((s.version, s.broken.as_deref(), s.agents), (None, Some(VERSION), vec!["codex".to_string()]));
            assert!(verb(&layout, &fixture.options()).unwrap().changed);
            whole(&layout);
            assert_eq!(entries(&layout.root)[..3], ["node", &format!("node-{VERSION}"), "npm-global"]);
            assert!(layout.root.join(replaced(i as u32 + 1)).join(format!("node-{VERSION}/LICENSE")).is_file());
            assert!(layout.npm_bin().join("codex").exists());
        }

        // bin/node is an executable file that does not run (a damaged download): install and update replace it too.
        for verb in [install, update] {
            fs::write(dir.join("bin/node"), "#!/bin/sh\nexit 9\n").unwrap();
            assert!(verb(&layout, &fixture.options()).unwrap().changed);
            whole(&layout);
        }
        // Whole again, nothing more is downloaded.
        let before = fixture.hits.lock().unwrap().len();
        assert!(!install(&layout, &fixture.options()).unwrap().changed);
        assert_eq!(fixture.hits.lock().unwrap().len(), before);
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_download_is_unpacked_in_the_temporary_folder_or_beside_the_result_when_that_is_on_another_disk() {
        let work = temp("staging");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        fs::create_dir_all(&layout.root).unwrap();
        fs::create_dir_all(work.join("temp")).unwrap();
        for (temp, parent) in [(work.join("temp"), work.join("temp")), ("/dev".into(), layout.root.clone()), (work.join("gone"), layout.root.clone())] {
            let opts = Options { temp, ..fixture.options() };
            assert_eq!(staging(&layout, &opts).unwrap().0.parent(), Some(parent.as_path()));
            assert!(install(&layout, &opts).unwrap().changed);
            assert_eq!((layout.version().as_deref(), entries(&work.join("temp"))), (Some(VERSION), vec![]));
            assert_eq!(removed(&layout).as_deref(), Some(VERSION));
            assert!(!layout.root.exists());
            fs::create_dir_all(&layout.root).unwrap();
        }
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_broken_folder_of_another_version_does_not_stop_the_newest_from_installing() {
        let work = temp("broken-other");
        let fixture = Fixture::start();
        fixture.release(&work, "v22.2.0", None);
        let layout = Layout::for_home(work.join("home"));
        // The link still names a version whose folder lost its node.
        fs::create_dir_all(layout.root.join("node-v22.1.0/bin")).unwrap();
        std::os::unix::fs::symlink("node-v22.1.0", layout.node_link()).unwrap();
        assert_eq!((layout.version(), layout.broken().as_deref()), (None, Some("v22.1.0")));
        let got = install(&layout, &fixture.options()).unwrap();
        assert_eq!(got, Installed { version: "v22.2.0".into(), previous: None, kept: Some(layout.version_dir("v22.1.0")), replaced: None, changed: true });
        assert_eq!((layout.version().as_deref(), layout.broken()), (Some("v22.2.0"), None));
        assert_eq!(entries(&layout.root), ["node", "node-v22.1.0", "node-v22.2.0"]);
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_link_in_place_of_the_version_folder_is_replaced_without_touching_what_it_points_at() {
        let work = temp("broken-link");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        let elsewhere = work.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("precious"), "x").unwrap();
        fs::create_dir_all(&layout.root).unwrap();
        let dir = layout.root.join(format!("node-{VERSION}"));
        std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
        assert!(install(&layout, &fixture.options()).unwrap().changed);
        assert!(fs::symlink_metadata(&dir).unwrap().file_type().is_dir(), "a real folder now");
        assert_eq!(entries(&elsewhere), ["precious"]);
        let aside = layout.root.join(format!("replaced-{VERSION}.{}.0/node-{VERSION}", std::process::id()));
        assert_eq!(fs::read_link(aside).unwrap(), elsewhere, "the link is kept");
        assert_eq!(layout.version().as_deref(), Some(VERSION));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_relative_or_empty_home_is_refused_instead_of_using_the_current_folder() {
        // `HOME` unset or empty is `for_home("")`: `.shifu/runtime` under whatever folder the command runs in.
        for home in ["", "relative/home", "."] {
            let layout = Layout::for_home(home);
            let err = layout.check().unwrap_err();
            assert!(err.contains("HOME"), "{home:?}: {err}");
        }
        assert!(Layout::for_home("/Users/e").check().is_ok());
        // Nothing is asked of nodejs.org, and no agent is told to install into a folder beside the project.
        let fixture = Fixture::start();
        let relative = Layout::for_home("relative/home");
        for verb in [install, update] {
            let err = verb(&relative, &fixture.options()).unwrap_err();
            assert!(matches!(&err, Failure::Other(m) if m.contains("HOME")), "{err:?}");
        }
        assert!(remove(&relative).unwrap_err().contains("HOME"));
        assert!(fixture.hits.lock().unwrap().is_empty());
        assert!(!Path::new("relative").exists());
        let codex = "npm install -g @openai/codex";
        assert_eq!(install_line(codex, "/nowhere", "relative/home", "shifu", true), codex);
    }

    #[test]
    fn a_users_node_options_do_not_reach_shifus_node_or_npm() {
        // NODE_OPTIONS is inherited from the environment, which a test must not change under the others: this test
        // runs itself once more, alone, with the value a person might have exported.
        const INNER: &str = "SHIFU_TEST_NODE_OPTIONS_INNER";
        if std::env::var_os(INNER).is_none() {
            let name = format!("{}::a_users_node_options_do_not_reach_shifus_node_or_npm", module_path!().split_once("::").unwrap().1);
            let out = Command::new(std::env::current_exe().unwrap())
                .args([&name, "--exact", "--nocapture", "--test-threads=1"])
                .env(INNER, "1")
                .env("NODE_OPTIONS", "--definitely-invalid-flag")
                .output()
                .unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        assert_eq!(std::env::var("NODE_OPTIONS").as_deref(), Ok("--definitely-invalid-flag"));
        let work = temp("node-options");
        // Like the real one: with options it does not know, node prints an error and exits 9.
        let strict = "[ -z \"$NODE_OPTIONS\" ] || { echo \"node: $NODE_OPTIONS is not allowed in NODE_OPTIONS\" >&2; exit 9; }";
        let fixture = Fixture::start();
        let tarball = fake_tarball_with(&work, VERSION, |_, dir| {
            fs::write(dir.join("bin/node"), format!("#!/bin/sh\n{strict}\necho {VERSION}\n")).unwrap();
            fs::write(dir.join("bin/npm"), format!("#!/bin/sh\n{strict}\necho \"$@\" > \"$NPM_RAN\"\n")).unwrap();
            Vec::new()
        });
        fixture.release_of(VERSION, tarball, None);
        let home = work.join("home");
        let h = home.to_string_lossy().into_owned();
        let layout = Layout::for_home(&home);
        // The check of the download, then the check of what is installed (nothing is downloaded twice).
        assert!(install(&layout, &fixture.options()).unwrap().changed);
        assert!(!install(&layout, &fixture.options()).unwrap().changed);
        assert!(!update(&layout, &fixture.options()).unwrap().changed);
        // The line typed to install an agent with Shifu's npm.
        let line = install_line("npm install -g @openai/codex", &with_managed("/nowhere", &h), &h, "shifu", true);
        let ran = work.join("npm-ran");
        let out = Command::new("/bin/sh").arg("-c").arg(&line).env("NPM_RAN", &ran).output().unwrap();
        assert!(out.status.success(), "{line}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(fs::read_to_string(&ran).unwrap().contains("@openai/codex"));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_curlrc_in_the_users_home_does_not_change_what_is_downloaded() {
        let work = temp("curlrc");
        let fixture = Fixture::start();
        fixture.serve("/index.json", b"[]".to_vec());
        fixture.serve("/big.tar.gz", b"tarball".to_vec());
        // A ~/.curlrc sending everything through a proxy that is not there.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let home = work.join("home");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join(".curlrc"), format!("proxy = \"http://127.0.0.1:{}\"\n", closed.local_addr().unwrap().port())).unwrap();
        drop(closed);
        let opts = fixture.options();
        let at_home = |mut cmd: Command| cmd.env("HOME", &home).env_remove("CURL_HOME").env_remove("XDG_CONFIG_HOME").output().unwrap();
        let text = at_home(fetch_command(&opts, &format!("{}/index.json", fixture.base)).unwrap());
        assert!(text.status.success(), "{}", String::from_utf8_lossy(&text.stderr));
        assert_eq!(text.stdout, b"[]");
        let out = work.join("big.tar.gz");
        let got = at_home(download_command(&opts, &format!("{}/big.tar.gz", fixture.base), &out).unwrap());
        assert!(got.status.success(), "{}", String::from_utf8_lossy(&got.stderr));
        assert_eq!(fs::read(&out).unwrap(), b"tarball");
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn downloads_are_bounded_in_time_and_size() {
        let opts = Options { source: Source::official(), checksums: Source::official(), platform: DARWIN_ARM64, min_free: 0, temp: crate::test_common::test_dir::root(), progress: false };
        let args = |cmd: Command| cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let after = |args: &[String], flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].parse::<u64>().unwrap());
        let tarball = args(download_command(&opts, "https://nodejs.org/dist/x.tar.gz", Path::new("/tmp/x")).unwrap());
        let text = args(fetch_command(&opts, "https://nodejs.org/dist/index.json").unwrap());
        for args in [&tarball, &text] {
            assert_eq!(args[0], "-q", "curl only takes -q first: {args:?}");
            assert!(after(args, "--max-time").is_some_and(|secs| secs > 0), "{args:?}");
            assert!(after(args, "--connect-timeout").is_some_and(|secs| secs > 0), "{args:?}");
        }
        // Room for a real tarball (~50 MB), not for anything a server cares to send.
        assert!(after(&tarball, "--max-filesize").is_some_and(|bytes| (100 << 20..=1 << 30).contains(&bytes)), "{tarball:?}");
        assert!(after(&text, "--max-filesize").is_some_and(|bytes| bytes <= 16 << 20), "{text:?}");
    }

    /// What a person may have at `~/.shifu/runtime/node`: a folder, a file, a link to a Node of their own (elsewhere, or
    /// beside it under a name that is no version of Shifu's).
    fn somebodys_node(layout: &Layout, work: &Path, kind: &str) {
        let own = work.join("own/node-v20.1.0");
        fs::create_dir_all(own.join("bin")).unwrap();
        fs::write(own.join("bin/mine"), "x").unwrap();
        fs::create_dir_all(&layout.root).unwrap();
        match kind {
            "folder" => fs::rename(&own, layout.node_link()).unwrap(),
            "file" => fs::write(layout.node_link(), "mine").unwrap(),
            "link" => std::os::unix::fs::symlink(&own, layout.node_link()).unwrap(),
            _ => std::os::unix::fs::symlink("node-lts", layout.node_link()).unwrap(),
        }
    }

    /// It is as `somebodys_node` made it.
    fn is_as_it_was(layout: &Layout, work: &Path, kind: &str) -> bool {
        match kind {
            "folder" => layout.node_link().join("bin/mine").is_file(),
            "file" => fs::read_to_string(layout.node_link()).unwrap() == "mine",
            "link" => fs::read_link(layout.node_link()).unwrap() == work.join("own/node-v20.1.0") && layout.node_link().join("bin/mine").is_file(),
            _ => fs::read_link(layout.node_link()).unwrap() == Path::new("node-lts"),
        }
    }

    const KINDS: [&str; 4] = ["folder", "file", "link", "link beside"];

    #[test]
    fn somebody_elses_node_is_not_overwritten_by_install() {
        for (i, kind) in KINDS.into_iter().enumerate() {
            let work = temp(&format!("plain-node-install-{i}"));
            let fixture = Fixture::start();
            fixture.release(&work, VERSION, None);
            let layout = Layout::for_home(work.join("home"));
            somebodys_node(&layout, &work, kind);
            for verb in [install, update] {
                let err = verb(&layout, &fixture.options()).unwrap_err();
                assert!(matches!(&err, Failure::Other(m) if m.contains(&*layout.node_link().to_string_lossy())), "{err:?}");
                assert_eq!(entries(&layout.root), ["node"], "nothing was unpacked beside it");
                assert!(is_as_it_was(&layout, &work, kind), "{kind}");
            }
            assert!(!fixture.hits.lock().unwrap().iter().any(|p| p.ends_with(".tar.gz")), "refused before the download");
            assert_eq!((layout.version(), layout.broken()), (None, None), "{kind}");
            // Moved away, Shifu's Node installs.
            fs::rename(layout.node_link(), work.join("moved")).unwrap();
            assert!(install(&layout, &fixture.options()).unwrap().changed);
            assert_eq!(layout.version().as_deref(), Some(VERSION));
            fs::remove_dir_all(&work).unwrap();
        }
    }

    #[test]
    fn shifus_folders_come_after_the_users_own() {
        let home = "/Users/e";
        let path = with_managed("/Users/e/.nvm/versions/node/v22.0.0/bin:/usr/bin", home);
        assert_eq!(path, "/Users/e/.nvm/versions/node/v22.0.0/bin:/usr/bin:/Users/e/.shifu/runtime/npm-global/bin:/Users/e/.shifu/runtime/node/bin");
        // In every list sessions and detection use, they are last.
        let dirs = crate::clis::fallback_dirs(home);
        assert_eq!(&dirs[dirs.len() - 2..], ["/Users/e/.shifu/runtime/npm-global/bin", "/Users/e/.shifu/runtime/node/bin"]);
        assert!(bin_dirs("").is_empty());
    }

    #[test]
    fn agents_in_shifus_prefix_are_detected_but_the_users_own_win() {
        let work = temp("detect");
        let home = work.join("home");
        let h = home.to_string_lossy().into_owned();
        let layout = Layout::for_home(&home);
        let user_bin = work.join("user-bin");
        for p in [layout.npm_bin().join("codex"), user_bin.join("gemini"), layout.npm_bin().join("gemini")] {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = with_managed(&user_bin.to_string_lossy(), &h);
        let found = crate::clis::detect_with(&path, &[]);
        let at = |kind: &str| found.iter().find(|f| f.kind == kind).unwrap().path.clone().unwrap();
        assert_eq!(at("codex"), layout.npm_bin().join("codex").to_string_lossy());
        assert_eq!(at("gemini"), user_bin.join("gemini").to_string_lossy());
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn npm_installs_use_the_users_npm_else_shifus_node() {
        let work = temp("line");
        let home = work.join("home");
        let h = home.to_string_lossy().into_owned();
        let layout = Layout::for_home(&home);
        let codex = "npm install -g @openai/codex";
        let q = |p: PathBuf| crate::launch::sh_quote(&p.to_string_lossy());
        let managed = format!("PATH={}:\"$PATH\" NODE_OPTIONS= npm install -g --prefix {} @openai/codex", q(layout.node_bin()), q(layout.npm_prefix()));
        // No npm anywhere: Shifu's Node is installed first.
        assert_eq!(install_line(codex, "/nowhere", &h, "/A b/shifu", true), format!("'/A b/shifu' node install && {managed}"));
        // Not on a Mac: as it is.
        assert_eq!(install_line(codex, "/nowhere", &h, "shifu", false), codex);
        // Other installers are never changed.
        assert_eq!(install_line("curl -fsSL https://claude.ai/install.sh | bash", "/nowhere", &h, "shifu", true), "curl -fsSL https://claude.ai/install.sh | bash");
        // Shifu's Node already there (its npm found on the PATH): straight to npm.
        let node_dir = home.join(format!(".shifu/runtime/node-{VERSION}/bin"));
        fs::create_dir_all(&node_dir).unwrap();
        for name in ["node", "npm"] {
            fs::write(node_dir.join(name), "#!/bin/sh\n").unwrap();
            fs::set_permissions(node_dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::os::unix::fs::symlink(format!("node-{VERSION}"), layout.node_link()).unwrap();
        assert_eq!(install_line(codex, &with_managed("/nowhere", &h), &h, "shifu", true), managed);
        // The user's own npm wins, with its own prefix when that is writable.
        let user_bin = work.join("prefix/bin");
        fs::create_dir_all(&user_bin).unwrap();
        fs::write(user_bin.join("npm"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(user_bin.join("npm"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(install_line(codex, &with_managed(&user_bin.to_string_lossy(), &h), &h, "shifu", true), codex);
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn empty_path_entries_are_kept_and_the_managed_bins_appended() {
        // An empty entry is the current folder: `shifu new` relies on it for project-local agents (#287).
        assert_eq!(with_managed(":/nowhere", "/Users/e"), ":/nowhere:/Users/e/.shifu/runtime/npm-global/bin:/Users/e/.shifu/runtime/node/bin");
        assert_eq!(with_managed("/a::/b:", "/Users/e"), "/a::/b::/Users/e/.shifu/runtime/npm-global/bin:/Users/e/.shifu/runtime/node/bin");
        // Already there: the PATH is left exactly as it is.
        let full = "/x:/Users/e/.shifu/runtime/npm-global/bin:/Users/e/.shifu/runtime/node/bin";
        assert_eq!(with_managed(full, "/Users/e"), full);
        // `PATH=''` is one empty entry, the current folder too: it is kept.
        assert_eq!(with_managed("", "/Users/e"), ":/Users/e/.shifu/runtime/npm-global/bin:/Users/e/.shifu/runtime/node/bin");
    }

    #[test]
    fn install_update_and_remove_leave_everything_that_is_not_shifus_node_or_its_agents() {
        let work = temp("theirs");
        let fixture = Fixture::start();
        fixture.release(&work, "v22.1.0", None);
        let layout = Layout::for_home(work.join("home"));
        let pid = std::process::id();
        // Names of a person's own, a Node of theirs, and names Shifu gives: a run cut short, here and in 0.4.35.
        let folders = [".tmp-npm-backup".to_string(), ".tmp-v22.1.0".into(), ".tmp-9-v1.0.0/unpacked".into(), format!(".tmp-v22.1.0.{pid}.0"),
            format!(".tmp-v22.2.0.{pid}.0"), "node-v18.20.0".into(), "node-not-a-version".into(), "keep-me".into()];
        for folder in &folders {
            fs::create_dir_all(layout.root.join(folder)).unwrap();
            fs::write(layout.root.join(folder).join("notes.txt"), "mine").unwrap();
        }
        fs::write(layout.root.join("notes.txt"), "mine").unwrap();
        std::os::unix::fs::symlink("node-v18.20.0", layout.root.join(".tmp-link-8")).unwrap();
        let kept = || {
            for folder in &folders { assert_eq!(fs::read_to_string(layout.root.join(folder).join("notes.txt")).unwrap(), "mine", "{folder}"); }
            assert_eq!(fs::read_to_string(layout.root.join(".tmp-link-8/notes.txt")).unwrap(), "mine");
            assert_eq!(fs::read_to_string(layout.root.join("notes.txt")).unwrap(), "mine");
        };
        install(&layout, &fixture.options()).unwrap();
        kept();
        fixture.release(&work, "v22.2.0", None);
        assert_eq!(update(&layout, &fixture.options()).unwrap().kept, None);
        kept();
        npm_install(&layout, "@openai/codex", "codex");
        assert_eq!(removed(&layout).as_deref(), Some("v22.2.0"));
        kept();
        assert_eq!(entries(&layout.root).len(), folders.len() + 2, "nothing of Shifu's is left");
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn remove_takes_shifus_node_the_agents_and_the_folder_when_nothing_else_is_in_it() {
        let work = temp("owned");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        install(&layout, &fixture.options()).unwrap();
        for (package, command) in [("@openai/codex", "codex"), ("@openai/other", "other"), ("gemini", "gemini")] { npm_install(&layout, package, command); }
        // A package another program deleted, and one that is a link to a folder elsewhere (`npm link`), which stays.
        npm_install(&layout, "gone", "gone");
        npm_install(&layout, "linked", "linked");
        let modules = layout.npm_prefix().join("lib/node_modules");
        fs::remove_dir_all(modules.join("gone")).unwrap();
        fs::rename(modules.join("linked"), work.join("linked")).unwrap();
        std::os::unix::fs::symlink(work.join("linked"), modules.join("linked")).unwrap();
        assert_eq!(removed(&layout).as_deref(), Some(VERSION));
        assert!(!layout.root.exists());
        assert_eq!(entries(&work.join("linked")), ["cli.js", "linked.1", "package.json"]);
        // A link in place of a folder is somebody's.
        install(&layout, &fixture.options()).unwrap();
        let elsewhere = work.join("elsewhere");
        fs::create_dir_all(elsewhere.join("bin")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, layout.npm_prefix()).unwrap();
        assert_eq!(removed(&layout).as_deref(), Some(VERSION));
        assert_eq!((entries(&layout.root), entries(&elsewhere)), (vec!["npm-global".to_string()], vec!["bin".to_string()]));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn remove_goes_by_exact_names_and_does_nothing_without_a_node_of_shifus() {
        let work = temp("names");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        // On most Macs these two are one folder, whichever name it was made by.
        let theirs = layout.root.join("NPM-Global");
        fs::create_dir_all(&theirs).unwrap();
        fs::write(theirs.join("notes.txt"), "mine").unwrap();
        assert_eq!(remove(&layout).unwrap(), None);
        assert_eq!(fs::read_to_string(theirs.join("notes.txt")).unwrap(), "mine");
        install(&layout, &fixture.options()).unwrap();
        assert_eq!(removed(&layout).as_deref(), Some(VERSION));
        assert_eq!((entries(&layout.root), entries(&theirs)), (vec!["NPM-Global".to_string()], vec!["notes.txt".to_string()]));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn remove_leaves_what_a_person_put_beside_the_agents_and_says_so() {
        let work = temp("beside");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        let prefix = layout.npm_prefix();
        // There before Shifu's Node, and put in later: notes, a package without a command, links that are not npm's.
        let files = ["notes.txt", "bin/run.sh", "lib/notes.txt", "lib/node_modules/@me/lib/index.js", "lib/node_modules/@openai/notes.txt", "share/man/man1/mine.1"];
        for file in files {
            fs::create_dir_all(prefix.join(file).parent().unwrap()).unwrap();
            fs::write(prefix.join(file), "mine").unwrap();
        }
        let links = [("tool", "/elsewhere/tool"), ("folder", "../lib/node_modules/@me/lib"), ("scope", "../lib/node_modules/@me"),
            ("out", "../lib/node_modules/@me/lib/../../../../notes.txt")];
        for (link, target) in links { std::os::unix::fs::symlink(target, layout.npm_bin().join(link)).unwrap(); }
        install(&layout, &fixture.options()).unwrap();
        npm_install(&layout, "@openai/codex", "codex");
        // Named as what goes: only what does.
        assert_eq!(status(&layout).agents, ["codex"]);
        // An older version, as an update by an earlier Shifu left it: named as well.
        let old = layout.root.join("node-v22.0.0");
        fs::create_dir(&old).unwrap();
        assert_eq!(remove(&layout).unwrap(), Some(Removed { version: VERSION.into(), kept: vec![old.clone(), prefix.clone()] }));
        fs::remove_dir(&old).unwrap();
        for file in files { assert_eq!(fs::read_to_string(prefix.join(file)).unwrap(), "mine", "{file}"); }
        for (link, target) in links { assert_eq!(fs::read_link(layout.npm_bin().join(link)).unwrap(), Path::new(target)); }
        assert_eq!((entries(&layout.root), entries(&layout.npm_bin())), (vec!["npm-global".to_string()], ["folder", "out", "run.sh", "scope", "tool"].map(String::from).to_vec()));
        assert_eq!((entries(&prefix.join("lib/node_modules/@openai")), entries(&prefix.join("share/man/man1"))), (vec!["notes.txt".to_string()], vec!["mine.1".to_string()]));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn remove_goes_by_what_a_package_folder_says_it_is_not_by_a_command_left_over() {
        let work = temp("left-over");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        install(&layout, &fixture.options()).unwrap();
        let modules = layout.npm_prefix().join("lib/node_modules");
        // Three packages were deleted by hand but for their commands, and something else is in folders of those names since.
        for (package, command) in [("@openai/codex", "codex"), ("empty", "empty"), ("notes", "notes"), ("other", "other")] { npm_install(&layout, package, command); }
        for (package, file, text) in [("empty", "todo.txt", "mine"), ("notes", "package.json", "mine"), ("other", "package.json", r#"{"name":"my-own-tool"}"#)] {
            fs::remove_dir_all(modules.join(package)).unwrap();
            fs::create_dir(modules.join(package)).unwrap();
            fs::write(modules.join(package).join(file), text).unwrap();
        }
        assert_eq!(remove(&layout).unwrap(), Some(Removed { version: VERSION.into(), kept: vec![layout.npm_prefix()] }));
        assert_eq!((entries(&modules), entries(&layout.npm_bin())), (["empty", "notes", "other"].map(String::from).to_vec(), ["empty", "notes", "other"].map(String::from).to_vec()));
        assert_eq!(["empty/todo.txt", "notes/package.json"].map(|file| fs::read_to_string(modules.join(file)).unwrap()), ["mine"; 2]);
        // Asked again, with no Node of Shifu's any more: it still says what is there.
        assert_eq!((remove(&layout).unwrap(), left(&layout)), (None, vec![layout.npm_prefix()]));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn remove_does_not_go_through_a_folder_that_is_a_link() {
        let listing = |dir: &Path| String::from_utf8(Command::new("ls").arg("-lAR").arg(dir).output().unwrap().stdout).unwrap();
        for folder in ["bin", "lib", "lib/node_modules", "lib/node_modules/@me", "share", "share/man", "share/man/man1"] {
            let work = temp("linked");
            let fixture = Fixture::start();
            fixture.release(&work, VERSION, None);
            let layout = Layout::for_home(work.join("home"));
            install(&layout, &fixture.options()).unwrap();
            npm_install(&layout, "@me/tool", "tool");
            // As npm has it, but one folder is a link to a folder of the person's with the same in it; for `share`, that is empty.
            let (inside, theirs) = (layout.npm_prefix().join(folder), work.join("theirs"));
            fs::rename(&inside, &theirs).unwrap();
            if folder == "share" { fs::remove_dir_all(theirs.join("man/man1")).unwrap(); }
            std::os::unix::fs::symlink(&theirs, &inside).unwrap();
            let before = listing(&theirs);
            assert_eq!(remove(&layout).unwrap(), Some(Removed { version: VERSION.into(), kept: vec![layout.npm_prefix()] }), "{folder}");
            assert_eq!((listing(&theirs), fs::read_link(&inside).unwrap()), (before, theirs), "{folder}");
            fs::remove_dir_all(&work).unwrap();
        }
    }

    #[test]
    fn remove_leaves_a_version_that_is_not_as_shifu_unpacked_it() {
        for case in ["a file added", "no longer whole", "installed by an earlier Shifu"] {
            let work = temp("changed");
            let fixture = Fixture::start();
            fixture.release(&work, VERSION, None);
            let layout = Layout::for_home(work.join("home"));
            install(&layout, &fixture.options()).unwrap();
            let folder = layout.version_dir(VERSION);
            match case {
                "a file added" => fs::write(folder.join("notes.txt"), "mine").unwrap(),
                "no longer whole" => fs::remove_file(folder.join("bin/node")).unwrap(),
                _ => fs::remove_file(folder.join(UNPACKED)).unwrap(),
            }
            let before = entries(&folder);
            assert_eq!(remove(&layout).unwrap(), Some(Removed { version: VERSION.into(), kept: vec![folder.clone()] }), "{case}");
            assert_eq!((entries(&layout.root), entries(&folder)), (vec![format!("node-{VERSION}")], before), "{case}");
            // Nothing of Shifu's is in use any more, and an install works beside or over it.
            assert_eq!(remove(&layout).unwrap(), None, "{case}");
            assert!(install(&layout, &fixture.options()).unwrap().changed, "{case}");
            fs::remove_dir_all(&work).unwrap();
        }
    }

    #[test]
    fn a_remove_that_fails_on_the_agents_can_be_run_again() {
        let work = temp("again");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        install(&layout, &fixture.options()).unwrap();
        npm_install(&layout, "gemini", "gemini");
        let folder = layout.npm_prefix().join("lib/node_modules/gemini");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
        // Root may delete it all the same.
        if remove(&layout).is_err() {
            assert_eq!(layout.version().as_deref(), Some(VERSION));
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(removed(&layout).as_deref(), Some(VERSION));
        }
        assert!(!layout.root.exists());
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn somebody_elses_node_is_never_removed() {
        for (i, kind) in KINDS.into_iter().enumerate() {
            let work = temp(&format!("plain-node-{i}"));
            let layout = Layout::for_home(work.join("home"));
            fs::create_dir_all(layout.npm_bin()).unwrap();
            somebodys_node(&layout, &work, kind);
            assert_eq!(remove(&layout).unwrap(), None);
            assert_eq!(entries(&layout.root), ["node", "npm-global"]);
            assert!(is_as_it_was(&layout, &work, kind), "{kind}");
            fs::remove_dir_all(&work).unwrap();
        }
    }

    #[test]
    fn a_runtime_root_that_is_a_symlink_or_elsewhere_is_refused() {
        let work = temp("symroot");
        let elsewhere = work.join("elsewhere");
        fs::create_dir_all(elsewhere.join("node-v22.1.0")).unwrap();
        fs::write(elsewhere.join("precious"), "x").unwrap();
        fs::create_dir_all(work.join("home/.shifu")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, work.join("home/.shifu/runtime")).unwrap();
        let layout = Layout::for_home(work.join("home"));
        assert!(remove(&layout).is_err());
        assert!(elsewhere.join("node-v22.1.0").is_dir() && elsewhere.join("precious").is_file());
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        assert!(install(&layout, &fixture.options()).is_err());
        assert!(!elsewhere.join("node").exists());
        let odd = Layout { root: work.join("somewhere/else") };
        assert!(remove(&odd).is_err());
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn the_lock_lives_outside_the_runtime_and_is_never_unlinked() {
        let work = temp("lock");
        let fixture = Fixture::start();
        fixture.release(&work, VERSION, None);
        let layout = Layout::for_home(work.join("home"));
        install(&layout, &fixture.options()).unwrap();
        let lock = work.join("home/.shifu/.node-runtime.lock");
        assert!(lock.is_file());
        assert!(!layout.root.join(".lock").exists());
        remove(&layout).unwrap();
        assert!(!layout.root.exists());
        assert!(lock.is_file(), "a waiting install keeps the same lock file");
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn stepfuns_pi_runtime_installs_with_shifus_node_into_its_own_folder() {
        let spec = crate::agents_spec::AGENTS.iter().find(|a| a.id == "stepfun").unwrap();
        let pi = spec.install_command.expect("StepFun has a one-line install of its Pi runtime");
        assert_eq!(pi, STEPFUN_PI_INSTALL);
        assert!(pi.contains("--prefix \"$HOME/.local/share/shifu/stepfun\"") && pi.contains("@mariozechner/pi-coding-agent@0.73.1"), "{pi}");
        let work = temp("pi");
        let h = work.join("home").to_string_lossy().into_owned();
        let layout = Layout::for_home(&h);
        let line = install_line(pi, "/nowhere", &h, "shifu", true);
        let rest = pi.strip_prefix("npm ").unwrap();
        assert_eq!(line, format!("'shifu' node install && PATH={}:\"$PATH\" NODE_OPTIONS= npm {rest}", crate::launch::sh_quote(&layout.node_bin().to_string_lossy())));
        assert_eq!(install_line(pi, "/nowhere", &h, "shifu", false), pi);
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn the_checksum_comes_from_nodejs_org_never_from_the_mirror() {
        // The real options: whatever the mirror, the release list and checksums are nodejs.org's.
        assert_eq!(Source::tarballs(Some("https://mirror.example/node/")), Source { base: "https://mirror.example/node".into() });
        assert_eq!(Source::tarballs(Some("http://mirror.example")), Source::official(), "only an https mirror");
        assert_eq!(Source::tarballs(None), Source::official());
        assert_eq!(Source::official().base, "https://nodejs.org/dist");

        let work = temp("mirror");
        let official = Fixture::start();
        official.release(&work, VERSION, None);
        // The mirror serves a different tarball, with a SHASUMS256.txt that vouches for it.
        let mirror = Fixture::start();
        let tampered = fake_tarball_with(&work, VERSION, |_, dir| {
            fs::write(dir.join("EXTRA"), "not official").unwrap();
            Vec::new()
        });
        mirror.release_of(VERSION, tampered, None);
        let layout = Layout::for_home(work.join("home"));
        let opts = Options { source: Source { base: mirror.base.clone() }, ..official.options() };
        let err = install(&layout, &opts).unwrap_err();
        assert!(matches!(err, Failure::Checksum { .. }), "{err:?}");
        assert!(entries(&layout.root).is_empty());
        let asked: Vec<String> = mirror.hits.lock().unwrap().clone();
        assert_eq!(asked, [format!("/{VERSION}/node-{VERSION}-darwin-arm64.tar.gz")], "only the tarball is asked of the mirror");
        // nodejs.org cannot be reached for the checksum: no install, and the message says why.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let gone = Source { base: format!("http://127.0.0.1:{}", closed.local_addr().unwrap().port()) };
        drop(closed);
        let err = install(&layout, &Options { checksums: gone, ..opts.clone() }).unwrap_err();
        assert!(matches!(err, Failure::Offline(_)), "{err:?}");
        // With nodejs.org's tarball from the mirror, it installs.
        mirror.release(&work, VERSION, None);
        official.release_of(VERSION, mirror.files.lock().unwrap()[&format!("/{VERSION}/node-{VERSION}-darwin-arm64.tar.gz")].clone(), None);
        assert!(install(&layout, &opts).unwrap().changed);
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn archive_entries_must_stay_inside_the_release_folder() {
        let stem = "node-v22.1.0-darwin-arm64";
        assert!(entries_inside("node-v22.1.0-darwin-arm64/\nnode-v22.1.0-darwin-arm64/bin/node\n./node-v22.1.0-darwin-arm64/LICENSE\n", stem).is_ok());
        for bad in ["/etc/passwd", "node-v22.1.0-darwin-arm64/../../x", "other/file", "node-v22.1.0-darwin-arm64-evil/x", "../x"] {
            assert!(entries_inside(bad, stem).is_err(), "{bad}");
        }
        // A real archive with something beside the release folder installs nothing.
        let work = temp("escape");
        let fixture = Fixture::start();
        let tarball = fake_tarball_with(&work, VERSION, |work, _| {
            fs::create_dir_all(work.join("beside")).unwrap();
            fs::write(work.join("beside/x"), "x").unwrap();
            vec!["beside".into()]
        });
        fixture.release_of(VERSION, tarball, None);
        let layout = Layout::for_home(work.join("home"));
        let err = install(&layout, &fixture.options()).unwrap_err();
        assert!(matches!(&err, Failure::Other(m) if m.contains("beside")), "{err:?}");
        assert!(entries(&layout.root).is_empty());
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_staged_node_that_is_a_link_is_never_run() {
        let work = temp("nodelink");
        let marker = work.join("ran");
        let outside = work.join("outside-node");
        fs::write(&outside, format!("#!/bin/sh\ntouch {}\necho {VERSION}\n", marker.display())).unwrap();
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o755)).unwrap();
        let fixture = Fixture::start();
        let tarball = fake_tarball_with(&work, VERSION, |_, dir| {
            fs::remove_file(dir.join("bin/node")).unwrap();
            std::os::unix::fs::symlink(&outside, dir.join("bin/node")).unwrap();
            Vec::new()
        });
        fixture.release_of(VERSION, tarball, None);
        let layout = Layout::for_home(work.join("home"));
        let err = install(&layout, &fixture.options()).unwrap_err();
        assert!(matches!(&err, Failure::Other(m) if m.contains("bin/node")), "{err:?}");
        assert!(!marker.exists(), "the linked program was not run");
        assert!(entries(&layout.root).is_empty());
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn every_failure_names_nodejs_org() {
        for f in [Failure::Offline("x".into()), Failure::DiskFull, Failure::Unsupported, Failure::Other("x".into()), Failure::Checksum { file: "f".into(), expected: "a".into(), actual: "b".into() }] {
            assert!(f.message().contains(DOWNLOAD_PAGE), "{f:?}");
            assert!(!f.code().is_empty());
        }
    }
}
