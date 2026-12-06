//! The `preview:` protocol: how file tabs show web pages, video, audio and Markdown images straight from disk.
//!
//! It serves nothing by default. A tab asks for what it shows (`preview_allow`) and gets an unguessable grant id of
//! its own; every URL it uses is `preview://localhost/<id>/<path inside the grant>`, and the id is given back when
//! the tab closes (`preview_release`). A request is answered only from its own grant's root: one tab's page can
//! never reach a folder or file that only another tab opened. (Two grants on the same folder naturally cover the
//! same ordinary files in it; each still reaches them only through its own id.)
//!
//! Grants are counted and bounded (`MAX_GRANTS`): each holds an open handle. A grant belongs to the page that asked,
//! not only to its tab: when a window loads a page again (reload, or a restart of its web process), the tabs of the
//! old page never get to give theirs back, so all of that window's grants are released as the new page commits
//! (`Grants::page_loaded`, from Tauri's page-load hook: the main frame only, a previewed page in a tab does not count).
//!
//! A grant holds open file handles, not paths. The shown file is opened once, read-only, and what is checked is
//! where that very handle points (`F_GETPATH` on macOS): its canonical path, kind and hidden-ness. A file grant then
//! answers every request from that handle (`fstat`, positional reads), so replacing the file or swapping a symlink
//! afterwards cannot make it serve anything else. A page's grant holds its folder's directory handle; each request is
//! opened from it one component at a time with `openat(O_NOFOLLOW)`, so a request can only reach regular, non-hidden
//! files inside that directory: never a symlink (into or out of the folder), never `..`, whatever changes on disk.
//!
//! Rust decides what a grant covers from the opened file, never from what the window says:
//! - a web page (.html/.htm) opens the folder it sits in, so its relative CSS, scripts, modules and images load;
//! - a video or audio file, or a Markdown image, opens just that file, and only if it is one by extension;
//! - nothing dot-named is opened or served (.ssh, .env, .git). Folders the person works in are trusted roots: Shifu's
//!   own home, every task's project folder and every conversation's folder (an agent worktree in
//!   `.claude/worktrees/<name>` among them). Dot-names in a root's own path are fine; below it they count again.
//!
//! Previewed pages run in a sandbox without an origin. Their module scripts are fetched with CORS, so `.js`/`.mjs`
//! files inside a page's own grant answer the opaque origin (`null`); nothing else does, so a page's `fetch()` of its
//! data or of any other file stays blocked. WebKit sends no `Sec-Fetch-Dest` here, so a page can also read the
//! *source* of the scripts in its own folder (only those; never another folder, file type or tab). Where the header
//! is sent, only script loads get that answer.
//!
//! Every answer also carries a content policy (`PAGE_POLICY`), so a document loaded from here can only do what a local
//! report or game needs: its own inline and sibling scripts, styles, images, fonts and media, and public `https:` ones
//! (chart libraries, web fonts). It cannot `fetch()`, open a socket or send a beacon anywhere (so not read its own
//! scripts' source either, WebKit included), load anything over plain `http:` (a service on this Mac or the local
//! network), or post a form outside its own folder. The folder is named by scheme (`preview:`): WebKit does not match
//! `'self'` for a sandboxed page on a custom scheme; `'self'` is there for where the protocol is `http://preview.localhost`.

use std::collections::HashMap;
use std::ffi::CString;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::Manager;
use tauri::http::{Method, Request, Response, StatusCode, header};

pub const SCHEME: &str = "preview";

const PAGE: &[&str] = &["html", "htm"];
const MEDIA: &[&str] = &["mp4", "m4v", "mov", "webm", "mp3", "m4a", "aac", "wav", "ogg"];
const IMAGE: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "ico"];
const MODULE: &[&str] = &["js", "mjs"];
/// A range answer carries at most this much; the player asks again for the rest.
const MAX_RANGE: u64 = 4 * 1024 * 1024;
/// An answer without `Range` is the whole file in one buffer (the webview takes a finished body; nothing streams), so
/// it has a ceiling: pages, scripts, styles, fonts, images and WebAssembly fit; video and audio are asked for in ranges.
const MAX_WHOLE: u64 = 64 * 1024 * 1024;
/// Grants open at once, over all tabs: each keeps a file or folder handle open, and a GUI app starts with 256
/// descriptors for everything it does. A tab showing a page, video or audio file holds one; a Markdown tab one per
/// local image.
const MAX_GRANTS: usize = 128;
/// What a previewed page may do and reach, sent with every answer, so it holds wherever a document is loaded from here.
const PAGE_POLICY: &str = "default-src 'none'; script-src 'self' preview: 'unsafe-inline' 'unsafe-eval' data: blob: https:; style-src 'self' preview: 'unsafe-inline' https:; img-src 'self' preview: data: blob: https:; font-src 'self' preview: data: https:; media-src 'self' preview: data: blob: https:; connect-src data: blob:; worker-src data: blob:; frame-src 'self' preview: data: blob: https:; object-src 'none'; base-uri 'self' preview:; form-action 'self' preview:; sandbox allow-scripts allow-forms allow-modals";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Page,
    Media,
    Image,
}

/// What one grant serves, as open handles: a page's folder, or one file (with the path it was checked at).
#[derive(Clone, Debug)]
pub enum Root {
    Folder { dir: Arc<File> },
    File { file: Arc<File>, path: PathBuf },
}

/// The path an open handle refers to, from the handle itself (no symlinks in it).
#[cfg(target_os = "macos")]
fn handle_path(file: &File) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } < 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0)?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..end])))
}

#[cfg(not(target_os = "macos"))]
fn handle_path(file: &File) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}

/// Read-only, and never waiting on a FIFO or device.
fn open_read(path: &Path, extra: i32) -> std::io::Result<File> {
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC | extra).open(path)
}

/// `rest` inside the directory `dir`, opened component by component from the handle: no symlink is followed, no
/// `..` or dot-named entry is taken, and the end must be a regular file.
fn open_inside(dir: &File, rest: &str) -> Option<File> {
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || p.starts_with('.')) {
        return None;
    }
    let mut current: Option<File> = None;
    for (i, part) in parts.iter().enumerate() {
        let name = CString::new(*part).ok()?;
        let last = i + 1 == parts.len();
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | if last { libc::O_NONBLOCK } else { libc::O_DIRECTORY };
        let base = current.as_ref().unwrap_or(dir).as_raw_fd();
        let fd = unsafe { libc::openat(base, name.as_ptr(), flags) };
        if fd < 0 {
            return None;
        }
        current = Some(unsafe { File::from_raw_fd(fd) });
    }
    let file = current?;
    file.metadata().ok()?.is_file().then_some(file)
}

/// Why a preview was not opened. `full` says the bound on open grants (`MAX_GRANTS`) was the reason, so the window
/// can tell that refusal from every other, whatever language `message` is in.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Refused {
    pub message: String,
    pub full: bool,
}

impl From<String> for Refused {
    fn from(message: String) -> Self {
        Refused { message, full: false }
    }
}

/// The window's handle on a grant: its id, and the shown file's path inside it (for the URL).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Granted {
    pub id: String,
    pub name: String,
}

fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// By extension only (with `nosniff`): nothing is read to decide, and nothing but .html/.htm is ever a page.
fn mime(path: &Path) -> &'static str {
    match ext(path).as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "txt" | "csv" | "md" => "text/plain",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/aac",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "pdf" => "application/pdf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn dot_named(rest: &Path) -> bool {
    rest.components().any(|c| matches!(c, Component::Normal(name) if name.to_string_lossy().starts_with('.')))
}

/// A dot-named component of the canonical `real`, counted below the deepest trusted root that holds it.
pub fn hidden(real: &Path, roots: &[PathBuf]) -> bool {
    let below = roots.iter().filter(|r| real.starts_with(r)).max_by_key(|r| r.components().count());
    dot_named(below.map_or(real, |root| real.strip_prefix(root).unwrap_or(real)))
}

/// Shifu's home, every task's project and every conversation's folder, canonical.
fn trusted_roots(cfg: &crate::config::Config) -> Vec<PathBuf> {
    let mut roots = vec![cfg.home.clone()];
    if let Ok(Some(file)) = crate::tasks::read(cfg) {
        roots.extend(file.tasks.into_iter().map(|t| PathBuf::from(t.project)));
    }
    roots.extend(shifu::agent::list().0.into_iter().map(|a| PathBuf::from(a.cwd)));
    roots.into_iter().filter_map(|r| std::fs::canonicalize(r).ok()).collect()
}

/// What showing `path` as `kind` needs opened, checked on the opened file itself; the root and the shown file's name.
pub fn root_for(path: &str, kind: Kind, roots: &[PathBuf]) -> Result<(Root, String), String> {
    let written = Path::new(path);
    if !written.is_absolute() {
        return Err(format!("not an absolute path: {path}"));
    }
    let file = open_read(written, 0).map_err(|e| format!("{path}: {e}"))?;
    if !file.metadata().map(|m| m.is_file()).unwrap_or(false) {
        return Err(format!("not a file: {path}"));
    }
    let real = handle_path(&file).ok_or_else(|| format!("{path}: cannot tell where it is"))?;
    let allowed = match kind {
        Kind::Page => PAGE,
        Kind::Media => MEDIA,
        Kind::Image => IMAGE,
    };
    if !allowed.contains(&ext(&real).as_str()) {
        return Err(format!("not a {kind:?} file: {}", real.display()).to_lowercase());
    }
    if hidden(&real, roots) {
        return Err(format!("hidden files are not previewed: {}", real.display()));
    }
    let name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(folder) = real.parent().filter(|_| kind == Kind::Page) else {
        return Ok((Root::File { file: Arc::new(file), path: real }, name));
    };
    // The folder's own handle, checked to be the folder the page was found in.
    let dir = open_read(folder, libc::O_DIRECTORY | libc::O_NOFOLLOW).map_err(|e| format!("{}: {e}", folder.display()))?;
    if handle_path(&dir).as_deref() != Some(folder) {
        return Err(format!("{path}: the folder changed while opening it"));
    }
    Ok((Root::Folder { dir: Arc::new(dir) }, name))
}

fn new_id() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// One load of a window's page: its grants live until that window loads a page again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    window: String,
    load: u64,
}

#[derive(Default)]
struct Open {
    /// Grant id to what it serves and the page it was given to.
    grants: HashMap<String, (Root, Page)>,
    /// How many pages each window has loaded.
    loads: HashMap<String, u64>,
}

#[derive(Default)]
pub struct Grants {
    open: Mutex<Open>,
}

impl Grants {
    /// The page `window` shows now. Taken when a request to open something arrives, before the slow part.
    pub fn page(&self, window: &str) -> Page {
        let load = self.open.lock().unwrap().loads.get(window).copied().unwrap_or(0);
        Page { window: window.to_string(), load }
    }

    /// `window` committed a new page: whatever its earlier page opened is closed, and anything that page asked for
    /// that is still being opened will be refused.
    pub fn page_loaded(&self, window: &str) {
        let mut open = self.open.lock().unwrap();
        *open.loads.entry(window.to_string()).or_insert(0) += 1;
        open.grants.retain(|_, (_, page)| page.window != window);
    }

    pub fn allow(&self, page: &Page, root: Root) -> Result<String, Refused> {
        let id = new_id().map_err(|e| e.to_string())?;
        let mut open = self.open.lock().unwrap();
        if open.loads.get(&page.window).copied().unwrap_or(0) != page.load {
            return Err("the page that asked for this preview is gone".to_string().into());
        }
        if open.grants.len() >= MAX_GRANTS {
            let message = crate::trf!(
                "同时打开的预览太多（上限 {} 个），请先关掉一些文件标签页",
                "Too many previews are open at once (limit {}). Close some file tabs first",
                MAX_GRANTS
            );
            return Err(Refused { message, full: true });
        }
        open.grants.insert(id.clone(), (root, page.clone()));
        Ok(id)
    }

    pub fn release(&self, id: &str) {
        self.open.lock().unwrap().grants.remove(id);
    }

    /// The open file `rest` names inside grant `id`, if that grant is open and covers it; and whether from a folder.
    fn resolve(&self, id: &str, rest: &str) -> Option<(Arc<File>, bool)> {
        let root = self.open.lock().unwrap().grants.get(id).map(|(root, _)| root.clone())?;
        match root {
            Root::File { file, path } => (path.file_name()? == std::ffi::OsStr::new(rest)).then_some((file, false)),
            Root::Folder { dir, .. } => open_inside(&dir, rest).map(|f| (Arc::new(f), true)),
        }
    }
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(code).body(Vec::new()).unwrap()
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n` against a file of `len` bytes; one range only, checked before use.
fn parse_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok().filter(|n| *n > 0)?;
        (len.saturating_sub(n), len - 1)
    } else {
        let start: u64 = a.parse().ok()?;
        let end = if b.is_empty() { len - 1 } else { b.parse::<u64>().ok()?.min(len - 1) };
        (start, end)
    };
    if start >= len || start > end {
        return None;
    }
    Some((start, end.min(start.saturating_add(MAX_RANGE - 1))))
}

/// One `preview:` request: `/<grant id>/<path inside the grant>`, each segment percent-encoded.
pub fn respond(grants: &Grants, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let raw = request.uri().path().trim_start_matches('/');
    let Some((id, rest)) = raw.split_once('/') else { return status(StatusCode::NOT_FOUND) };
    let Ok(rest) = String::from_utf8(percent_decode(rest)) else { return status(StatusCode::BAD_REQUEST) };
    let Some((file, in_folder)) = grants.resolve(id, &rest) else { return status(StatusCode::FORBIDDEN) };
    // The handle's own fstat: the file that was authorized, whatever its path names now.
    let Ok(len) = file.metadata().map(|m| m.len()) else { return status(StatusCode::NOT_FOUND) };
    let real = Path::new(&rest);
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, mime(&real))
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, PAGE_POLICY)
        .header(header::ACCEPT_RANGES, "bytes");
    // A page's own module scripts, for its opaque origin: a module load is a CORS request (`Origin: null`), refused
    // without this. Not for fetch(), where the browser tells the two apart; where it does not (WebKit), the page's
    // policy refuses the fetch itself (`connect-src`), so the answer is only ever used to run the script.
    let dest = request.headers().get("sec-fetch-dest").and_then(|v| v.to_str().ok());
    if in_folder && MODULE.contains(&ext(&real).as_str()) && dest.is_none_or(|d| d == "script") {
        response = response.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "null");
    }
    let range = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok());
    let (start, end, code) = match range {
        Some(value) => match parse_range(value, len) {
            Some((s, e)) => (s, e, StatusCode::PARTIAL_CONTENT),
            None => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                    .body(Vec::new())
                    .unwrap();
            }
        },
        None => (0, len.saturating_sub(1), StatusCode::OK),
    };
    if code == StatusCode::PARTIAL_CONTENT {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    let size = if len == 0 { 0 } else { end - start + 1 };
    // HEAD: the headers from the file's metadata; nothing is read.
    if request.method() == Method::HEAD {
        return response.status(code).header(header::CONTENT_LENGTH, size).body(Vec::new()).unwrap();
    }
    // Never the whole of a huge file in memory: only a range request reaches past the ceiling.
    if code == StatusCode::OK && len > MAX_WHOLE {
        return Response::builder().status(StatusCode::PAYLOAD_TOO_LARGE).header(header::ACCEPT_RANGES, "bytes").body(Vec::new()).unwrap();
    }
    // Positional reads on the handle: requests on one grant share it without moving each other's offset.
    let mut body = vec![0u8; size as usize];
    let mut filled = 0;
    while filled < body.len() {
        match file.read_at(&mut body[filled..], start + filled as u64) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return status(StatusCode::INTERNAL_SERVER_ERROR),
        }
    }
    body.truncate(filled);
    response.status(code).header(header::CONTENT_LENGTH, body.len()).body(body).unwrap()
}

/// Opens what showing `path` as `kind` needs, for one tab of the page `webview` shows now. Off the main thread: it
/// reads the task list and every conversation's record, resolves each trusted root and opens the file.
#[tauri::command]
pub async fn preview_allow(webview: tauri::Webview, path: String, kind: Kind) -> Result<Granted, Refused> {
    let app = webview.app_handle().clone();
    let page = app.state::<Grants>().page(webview.label());
    tauri::async_runtime::spawn_blocking(move || {
        let (root, name) = root_for(&path, kind, &trusted_roots(&app.state::<crate::config::Config>()))?;
        Ok(Granted { id: app.state::<Grants>().allow(&page, root)?, name })
    })
    .await
    .map_err(|e| Refused::from(e.to_string()))?
}

#[tauri::command]
pub fn preview_release(grants: tauri::State<Grants>, id: String) {
    grants.release(&id);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the grant's handle points now.
    fn root_path(root: &Root) -> PathBuf {
        match root {
            Root::Folder { dir } => handle_path(dir).unwrap(),
            Root::File { file, .. } => handle_path(file).unwrap(),
        }
    }

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn fixture(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("shifu-preview-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (file, body) in [
            ("site/index.html", "<p>hi</p>"),
            ("site/chart.js", "export const x = 1;"),
            ("site/data.json", "{}"),
            ("site/notes.md", "<script>alert(1)</script>"),
            ("site/.env", "KEY=1"),
            ("site/.git/config", "[core]"),
            ("other/index.html", "<p>other</p>"),
            ("other/secret.js", "export const key = 'k';"),
            ("clip.mp4", "0123456789"),
            ("shot.png", "png"),
            (".ssh/id_ed25519", "secret"),
            (".ssh/notes.png", "png"),
            ("proj/.claude/worktrees/wt/report.html", "<p>wt</p>"),
            ("proj/.claude/worktrees/wt/clip.mp4", "0123"),
            ("proj/.claude/worktrees/wt/.env", "KEY=1"),
            ("proj/.claude/worktrees/wt/.cache/x.html", "<p>x</p>"),
            ("proj/.claude/other/report.html", "<p>not a root</p>"),
            ("other.txt", "other"),
        ] {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        Dir(std::fs::canonicalize(&dir).unwrap())
    }
    fn path(dir: &Dir, file: &str) -> String {
        dir.0.join(file).to_string_lossy().into_owned()
    }
    fn open(grants: &Grants, dir: &Dir, file: &str, kind: Kind) -> Granted {
        let (root, name) = root_for(&path(dir, file), kind, &[]).unwrap();
        Granted { id: grants.allow(&grants.page("main"), root).unwrap(), name }
    }
    fn request(method: Method, id: &str, rest: &str, headers: &[(&str, &str)]) -> Request<Vec<u8>> {
        let mut request = Request::builder().method(method).uri(format!("preview://localhost/{id}/{rest}"));
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        request.body(Vec::new()).unwrap()
    }
    fn get(grants: &Grants, id: &str, rest: &str, headers: &[(&str, &str)]) -> Response<Vec<u8>> {
        respond(grants, &request(Method::GET, id, rest, headers))
    }

    #[test]
    fn grants_follow_the_canonical_target_and_its_type() {
        let dir = fixture("kind");
        let none: &[PathBuf] = &[];
        let seen = |file: &str, kind| root_for(&path(&dir, file), kind, none).map(|(root, name)| (matches!(root, Root::Folder { .. }), root_path(&root), name));
        assert_eq!(seen("site/index.html", Kind::Page), Ok((true, dir.0.join("site"), "index.html".into())));
        assert_eq!(seen("clip.mp4", Kind::Media), Ok((false, dir.0.join("clip.mp4"), "clip.mp4".into())));
        // The window's word is not enough: the target must be that kind of file.
        assert!(root_for(&path(&dir, "other.txt"), Kind::Image, none).is_err());
        assert!(root_for(&path(&dir, "site/index.html"), Kind::Image, none).is_err());
        assert!(root_for(&path(&dir, "clip.mp4"), Kind::Page, none).is_err());
        // A link named like an image that points at a key opens nothing.
        let link = dir.0.join("innocent.png");
        std::os::unix::fs::symlink(dir.0.join(".ssh/id_ed25519"), &link).unwrap();
        assert!(root_for(link.to_str().unwrap(), Kind::Image, none).is_err());
        // Nor does a real image inside a hidden folder, or a link into one.
        assert!(root_for(&path(&dir, ".ssh/notes.png"), Kind::Image, none).is_err());
        let link = dir.0.join("notes.png");
        std::os::unix::fs::symlink(dir.0.join(".ssh/notes.png"), &link).unwrap();
        assert!(root_for(link.to_str().unwrap(), Kind::Image, none).is_err());
        assert!(root_for("site/index.html", Kind::Page, none).is_err());
        assert!(root_for(&path(&dir, "site"), Kind::Page, none).is_err());
    }

    #[test]
    fn a_worktree_someone_works_in_is_a_root_but_dot_entries_below_it_are_not() {
        let dir = fixture("roots");
        let worktree = dir.0.join("proj/.claude/worktrees/wt");
        // Shifu's home, the task's project and the conversation's worktree, as trusted_roots gives them.
        let roots = vec![dir.0.join("home-missing"), dir.0.join("proj"), worktree.clone()];
        let (root, name) = root_for(&path(&dir, "proj/.claude/worktrees/wt/report.html"), Kind::Page, &roots).unwrap();
        assert_eq!((root_path(&root), name.as_str()), (worktree.clone(), "report.html"));
        assert!(root_for(&path(&dir, "proj/.claude/worktrees/wt/clip.mp4"), Kind::Media, &roots).is_ok());
        assert!(root_for(&path(&dir, "proj/.claude/worktrees/wt/.cache/x.html"), Kind::Page, &roots).is_err());
        // The project being a root does not open its other dot-folders.
        assert!(root_for(&path(&dir, "proj/.claude/other/report.html"), Kind::Page, &roots).is_err());
        assert!(root_for(&path(&dir, ".ssh/notes.png"), Kind::Image, &roots).is_err());
        // Without the conversation there, the worktree is just a dot-path.
        assert!(root_for(&path(&dir, "proj/.claude/worktrees/wt/report.html"), Kind::Page, &roots[..2]).is_err());
        // Inside the worktree's grant, its own dot-files stay out.
        let grants = Grants::default();
        let (root, _) = root_for(&path(&dir, "proj/.claude/worktrees/wt/report.html"), Kind::Page, &roots).unwrap();
        let id = grants.allow(&grants.page("main"), root).unwrap();
        assert_eq!(get(&grants, &id, "report.html", &[]).status(), StatusCode::OK);
        assert_eq!(get(&grants, &id, ".env", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &id, ".cache/x.html", &[]).status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn a_request_is_answered_only_from_its_own_grant() {
        let dir = fixture("bind");
        let grants = Grants::default();
        let site = open(&grants, &dir, "site/index.html", Kind::Page);
        let other = open(&grants, &dir, "other/index.html", Kind::Page);
        let again = open(&grants, &dir, "site/index.html", Kind::Page);
        assert_ne!(site.id, again.id, "each tab has its own id");
        assert_eq!(site.id.len(), 32);
        assert_eq!(get(&grants, &site.id, "chart.js", &[]).status(), StatusCode::OK);
        // Another tab's folder, by its path from inside this grant or by absolute path: refused.
        assert_eq!(get(&grants, &site.id, "../other/secret.js", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &site.id, "%2E%2E/other/secret.js", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &site.id, &format!("{}/other/secret.js", dir.0.display()), &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &other.id, "secret.js", &[]).status(), StatusCode::OK);
        // A made-up or released id opens nothing; the other tab on the same folder keeps its own.
        assert_eq!(get(&grants, "0123456789abcdef0123456789abcdef", "chart.js", &[]).status(), StatusCode::FORBIDDEN);
        grants.release(&site.id);
        assert_eq!(get(&grants, &site.id, "chart.js", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &again.id, "chart.js", &[]).status(), StatusCode::OK);
        grants.release(&again.id);
        assert_eq!(get(&grants, &again.id, "chart.js", &[]).status(), StatusCode::FORBIDDEN);
        // A single-file grant serves that file only.
        let clip = open(&grants, &dir, "clip.mp4", Kind::Media);
        assert_eq!(get(&grants, &clip.id, "clip.mp4", &[]).status(), StatusCode::OK);
        assert_eq!(get(&grants, &clip.id, "shot.png", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &clip.id, "site/index.html", &[]).status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn a_window_loading_its_page_again_releases_what_the_old_page_opened() {
        let dir = fixture("reload");
        let grants = Grants::default();
        let grant = |page: &Page, file: &str, kind| root_for(&path(&dir, file), kind, &[]).map_err(Refused::from).and_then(|(root, _)| grants.allow(page, root));
        let main = grants.page("main");
        let site = grant(&main, "site/index.html", Kind::Page).unwrap();
        let clip = grant(&main, "clip.mp4", Kind::Media).unwrap();
        let elsewhere = grant(&grants.page("other-window"), "other/index.html", Kind::Page).unwrap();
        assert_eq!(get(&grants, &site, "chart.js", &[]).status(), StatusCode::OK);
        // Reload: the tabs of the old page never close, so nothing calls release.
        grants.page_loaded("main");
        assert_eq!(get(&grants, &site, "chart.js", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &clip, "clip.mp4", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(grants.open.lock().unwrap().grants.len(), 1, "the handles are closed, not only refused");
        // Another window's page keeps its own.
        assert_eq!(get(&grants, &elsewhere, "secret.js", &[]).status(), StatusCode::OK);
        // Something the old page asked for that finishes opening only now is not kept either.
        assert!(!grant(&main, "site/index.html", Kind::Page).unwrap_err().full, "refused, but not for the limit");
        assert_eq!(grants.open.lock().unwrap().grants.len(), 1);
        // The new page opens its own as usual.
        let again = grant(&grants.page("main"), "site/index.html", Kind::Page).unwrap();
        assert_eq!(get(&grants, &again, "chart.js", &[]).status(), StatusCode::OK);
    }

    #[test]
    fn open_grants_are_bounded_and_closing_one_makes_room() {
        let dir = fixture("bound");
        let grants = Grants::default();
        let page = grants.page("main");
        let grant = || root_for(&path(&dir, "shot.png"), Kind::Image, &[]).map_err(Refused::from).and_then(|(root, _)| grants.allow(&page, root));
        let held: Vec<String> = (0..MAX_GRANTS).map(|_| grant().unwrap()).collect();
        assert!(grant().unwrap_err().full, "one past the limit is refused, and says the limit is why");
        assert_eq!(grants.open.lock().unwrap().grants.len(), MAX_GRANTS);
        // Those already open keep working; a closed tab makes room for one more.
        assert_eq!(get(&grants, &held[0], "shot.png", &[]).status(), StatusCode::OK);
        grants.release(&held[0]);
        let next = grant().unwrap();
        assert_eq!(get(&grants, &next, "shot.png", &[]).status(), StatusCode::OK);
        assert!(grant().is_err());
        // A reload gives all of them back at once.
        grants.page_loaded("main");
        assert!(grants.open.lock().unwrap().grants.is_empty());
    }

    #[test]
    fn a_folder_serves_its_files_but_not_dot_files_or_anything_outside() {
        let dir = fixture("serve");
        let grants = Grants::default();
        let site = open(&grants, &dir, "site/index.html", Kind::Page);
        let page = get(&grants, &site.id, "index.html", &[]);
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(page.body(), b"<p>hi</p>");
        for hidden in [".env", ".git/config", "../other.txt", "../.ssh/id_ed25519"] {
            assert_eq!(get(&grants, &site.id, hidden, &[]).status(), StatusCode::FORBIDDEN, "{hidden}");
        }
        // A link inside the folder that leads out of it is judged by where it leads.
        std::os::unix::fs::symlink(dir.0.join("other.txt"), dir.0.join("site/out.txt")).unwrap();
        assert_eq!(get(&grants, &site.id, "out.txt", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &site.id, "notes.md", &[]).headers()[header::CONTENT_TYPE], "text/plain");
    }

    #[test]
    fn every_answer_carries_a_policy_that_keeps_a_page_to_its_folder_and_public_https() {
        let dir = fixture("policy");
        let grants = Grants::default();
        let site = open(&grants, &dir, "site/index.html", Kind::Page);
        let clip = open(&grants, &dir, "clip.mp4", Kind::Media);
        let policy = |id: &str, file: &str, headers: &[(&str, &str)]| get(&grants, id, file, headers).headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_string();
        let sent = policy(&site.id, "index.html", &[]);
        let directive = |name: &str| -> Vec<&str> {
            let found: Vec<&str> = sent.split(';').map(str::trim).filter(|d| d.split(' ').next() == Some(name)).collect();
            assert_eq!(found.len(), 1, "{name} is set once");
            found[0].split(' ').skip(1).collect()
        };
        // No origin of its own, no top navigation, no popups.
        assert_eq!(directive("sandbox"), ["allow-scripts", "allow-forms", "allow-modals"]);
        // Nothing is reachable unless named below.
        assert_eq!(directive("default-src"), ["'none'"]);
        // No fetch, XHR, WebSocket, EventSource or beacon to any server: only in-memory data: and blob: URLs.
        assert_eq!(directive("connect-src"), ["data:", "blob:"]);
        // A form is sent to the page's own folder or not at all.
        assert_eq!(directive("form-action"), ["'self'", "preview:"]);
        assert_eq!(directive("base-uri"), ["'self'", "preview:"]);
        assert_eq!(directive("object-src"), ["'none'"]);
        // Inline and sibling scripts and styles run (the folder by scheme, for WebKit), public https: ones load.
        for (name, needed) in [("script-src", "'unsafe-inline'"), ("style-src", "'unsafe-inline'"), ("img-src", "data:"), ("font-src", "data:"), ("media-src", "blob:")] {
            let sources = directive(name);
            for source in ["'self'", "preview:", "https:", needed] {
                assert!(sources.contains(&source), "{name} allows {source}");
            }
        }
        // Plain http: (a service on this Mac or network) and every other scheme are named nowhere.
        for part in sent.split([';', ' ']) {
            assert!(!part.starts_with("http:") && !part.starts_with("ws") && part != "*" && part != "file:", "{part}");
        }
        // The same on every answer: a script, a ranged media answer, whatever the request says it is for.
        assert_eq!(policy(&site.id, "chart.js", &[("sec-fetch-dest", "script")]), sent);
        assert_eq!(policy(&clip.id, "clip.mp4", &[("range", "bytes=0-1")]), sent);
    }

    #[test]
    fn only_a_pages_own_module_scripts_answer_its_opaque_origin() {
        let dir = fixture("cors");
        let grants = Grants::default();
        let site = open(&grants, &dir, "site/index.html", Kind::Page);
        let cors = |id: &str, file: &str, headers: &[(&str, &str)]| {
            get(&grants, id, file, headers).headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).map(|v| v.to_str().unwrap().to_string())
        };
        assert_eq!(cors(&site.id, "chart.js", &[]).as_deref(), Some("null"));
        assert_eq!(cors(&site.id, "chart.js", &[("sec-fetch-dest", "script")]).as_deref(), Some("null"));
        assert_eq!(cors(&site.id, "chart.js", &[("sec-fetch-dest", "empty")]), None, "fetch() of the source");
        assert_eq!(cors(&site.id, "data.json", &[]), None);
        assert_eq!(cors(&site.id, "index.html", &[]), None);
        assert_eq!(get(&grants, &site.id, "chart.js", &[]).headers()[header::CONTENT_TYPE], "text/javascript");
        // A single file grant (media, images) never answers another origin.
        let shot = open(&grants, &dir, "shot.png", Kind::Image);
        assert_eq!(cors(&shot.id, "shot.png", &[]), None);
    }

    #[test]
    fn media_answers_ranges_and_refuses_bad_ones() {
        let dir = fixture("range");
        let grants = Grants::default();
        let clip = open(&grants, &dir, "clip.mp4", Kind::Media);
        let part = get(&grants, &clip.id, "clip.mp4", &[("range", "bytes=2-5")]);
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.body(), b"2345");
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
        assert_eq!(get(&grants, &clip.id, "clip.mp4", &[("range", "bytes=7-")]).body(), b"789");
        assert_eq!(get(&grants, &clip.id, "clip.mp4", &[("range", "bytes=-2")]).body(), b"89");
        for bad in ["bytes=20-", "bytes=5-2", "bytes=-0", "bytes=18446744073709551615-", "bytes=x-1", "items=0-1"] {
            assert_eq!(get(&grants, &clip.id, "clip.mp4", &[("range", bad)]).status(), StatusCode::RANGE_NOT_SATISFIABLE, "{bad}");
        }
        assert_eq!(get(&grants, &clip.id, "clip.mp4", &[]).body(), b"0123456789");
    }

    #[test]
    fn a_file_past_the_whole_answer_limit_is_refused_without_a_range_and_still_plays_in_ranges() {
        let dir = fixture("whole");
        // Sparse: sized past the limit without writing it.
        let sized = |file: &str, len: u64| std::fs::File::create(dir.0.join(file)).unwrap().set_len(len).unwrap();
        sized("site/huge.bin", MAX_WHOLE + 1);
        sized("site/large.bin", MAX_WHOLE);
        sized("huge.mp4", MAX_WHOLE + 1);
        let grants = Grants::default();
        let site = open(&grants, &dir, "site/index.html", Kind::Page);
        let clip = open(&grants, &dir, "huge.mp4", Kind::Media);
        for (id, file) in [(&site.id, "huge.bin"), (&clip.id, "huge.mp4")] {
            let whole = get(&grants, id, file, &[]);
            assert_eq!(whole.status(), StatusCode::PAYLOAD_TOO_LARGE, "{file}");
            assert!(whole.body().is_empty(), "{file}");
            // What a player sends: the first bytes, the rest (cut to one range), the end.
            let first = get(&grants, id, file, &[("range", "bytes=0-1")]);
            assert_eq!((first.status(), first.body().len()), (StatusCode::PARTIAL_CONTENT, 2), "{file}");
            let rest = get(&grants, id, file, &[("range", "bytes=0-")]);
            assert_eq!((rest.status(), rest.body().len() as u64), (StatusCode::PARTIAL_CONTENT, MAX_RANGE), "{file}");
            assert_eq!(rest.headers()[header::CONTENT_RANGE], format!("bytes 0-{}/{}", MAX_RANGE - 1, MAX_WHOLE + 1), "{file}");
            assert_eq!(get(&grants, id, file, &[("range", "bytes=-3")]).body().len(), 3, "{file}");
            // HEAD reads nothing, so it still tells the size.
            let head = respond(&grants, &request(Method::HEAD, id, file, &[]));
            assert_eq!((head.status(), &head.headers()[header::CONTENT_LENGTH]), (StatusCode::OK, &header::HeaderValue::from(MAX_WHOLE + 1)), "{file}");
        }
        // Right at the limit, the whole file is still answered.
        let large = get(&grants, &site.id, "large.bin", &[]);
        assert_eq!((large.status(), large.body().len() as u64), (StatusCode::OK, MAX_WHOLE));
    }

    #[test]
    fn head_answers_from_metadata_without_reading_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fixture("head");
        let grants = Grants::default();
        let clip = open(&grants, &dir, "clip.mp4", Kind::Media);
        // Unreadable now: a HEAD that opened the file would fail.
        std::fs::set_permissions(dir.0.join("clip.mp4"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let head = respond(&grants, &request(Method::HEAD, &clip.id, "clip.mp4", &[]));
        assert_eq!(head.status(), StatusCode::OK);
        assert!(head.body().is_empty());
        assert_eq!(head.headers()[header::CONTENT_LENGTH], "10");
        assert_eq!(head.headers()[header::CONTENT_TYPE], "video/mp4");
        let ranged = respond(&grants, &request(Method::HEAD, &clip.id, "clip.mp4", &[("range", "bytes=0-3")]));
        assert_eq!(ranged.status(), StatusCode::PARTIAL_CONTENT);
        assert!(ranged.body().is_empty());
        assert_eq!(ranged.headers()[header::CONTENT_LENGTH], "4");
        std::fs::set_permissions(dir.0.join("clip.mp4"), std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_file_grant_keeps_serving_the_file_it_checked_when_the_path_changes() {
        let dir = fixture("swap-file");
        let grants = Grants::default();
        // Replaced in place: a new file at the same path.
        let clip = open(&grants, &dir, "clip.mp4", Kind::Media);
        std::fs::remove_file(dir.0.join("clip.mp4")).unwrap();
        std::fs::write(dir.0.join("clip.mp4"), "SWAPPED!!!").unwrap();
        assert_eq!(get(&grants, &clip.id, "clip.mp4", &[]).body(), b"0123456789");
        assert_eq!(get(&grants, &clip.id, "clip.mp4", &[("range", "bytes=2-5")]).body(), b"2345");
        // Opened through a symlink that is then pointed at a key: still the image it was.
        std::fs::write(dir.0.join("a.png"), "picture").unwrap();
        let link = dir.0.join("link.png");
        std::os::unix::fs::symlink(dir.0.join("a.png"), &link).unwrap();
        let (root, name) = root_for(link.to_str().unwrap(), Kind::Image, &[]).unwrap();
        assert_eq!(name, "a.png", "named by where the handle points");
        let id = grants.allow(&grants.page("main"), root).unwrap();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(dir.0.join(".ssh/id_ed25519"), &link).unwrap();
        std::fs::remove_file(dir.0.join("a.png")).unwrap();
        std::os::unix::fs::symlink(dir.0.join(".ssh/id_ed25519"), dir.0.join("a.png")).unwrap();
        assert_eq!(get(&grants, &id, "a.png", &[]).body(), b"picture");
    }

    #[test]
    fn a_folder_grant_refuses_symlinks_swapped_in_after_it_was_granted() {
        let dir = fixture("swap-folder");
        std::fs::create_dir_all(dir.0.join("site/assets")).unwrap();
        std::fs::write(dir.0.join("site/assets/style.css"), "body{}").unwrap();
        let grants = Grants::default();
        let site = open(&grants, &dir, "site/index.html", Kind::Page);
        assert_eq!(get(&grants, &site.id, "assets/style.css", &[]).body(), b"body{}");
        // A folder on the way swapped for a link out of the root.
        std::fs::rename(dir.0.join("site/assets"), dir.0.join("site/assets-old")).unwrap();
        std::os::unix::fs::symlink(dir.0.join(".ssh"), dir.0.join("site/assets")).unwrap();
        assert_eq!(get(&grants, &site.id, "assets/id_ed25519", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &site.id, "assets/notes.png", &[]).status(), StatusCode::FORBIDDEN);
        // The file itself swapped for a link out.
        std::fs::remove_file(dir.0.join("site/chart.js")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("other/secret.js"), dir.0.join("site/chart.js")).unwrap();
        assert_eq!(get(&grants, &site.id, "chart.js", &[]).status(), StatusCode::FORBIDDEN);
        // The folder's own path pointed elsewhere: the grant still means the folder it opened.
        std::fs::rename(dir.0.join("site"), dir.0.join("site-moved")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("other"), dir.0.join("site")).unwrap();
        assert_eq!(get(&grants, &site.id, "secret.js", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &site.id, "index.html", &[]).body(), b"<p>hi</p>");
    }
}
