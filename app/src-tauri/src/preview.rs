//! The `preview:` protocol: how file tabs show web pages, video, audio and Markdown images straight from disk.
//!
//! It serves nothing by default. A tab asks for what it shows (`preview_allow`) and gets an unguessable grant id of
//! its own; every URL it uses is `preview://localhost/<id>/<path inside the grant>`, and the id is given back when
//! the tab closes (`preview_release`). A request is answered only from its own grant's root, so one tab's page can
//! never reach what another tab opened, even a file in the same folder.
//!
//! Rust decides what a grant covers from the canonical path (symlinks resolved), never from what the window says:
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

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tauri::http::{Method, Request, Response, StatusCode, header};

pub const SCHEME: &str = "preview";

const PAGE: &[&str] = &["html", "htm"];
const MEDIA: &[&str] = &["mp4", "m4v", "mov", "webm", "mp3", "m4a", "aac", "wav", "ogg"];
const IMAGE: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "ico"];
const MODULE: &[&str] = &["js", "mjs"];
/// A range answer carries at most this much; the player asks again for the rest.
const MAX_RANGE: u64 = 4 * 1024 * 1024;
/// What a previewed page may do, also sent with every answer, so it holds wherever a document is loaded from here.
const PAGE_SANDBOX: &str = "sandbox allow-scripts allow-forms allow-modals";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Page,
    Media,
    Image,
}

/// What one grant serves: a page's folder, or one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    Folder(PathBuf),
    File(PathBuf),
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

/// What showing `path` as `kind` needs opened, checked on the canonical path; the root and the shown file's name in it.
pub fn root_for(path: &str, kind: Kind, roots: &[PathBuf]) -> Result<(Root, String), String> {
    let written = Path::new(path);
    if !written.is_absolute() {
        return Err(format!("not an absolute path: {path}"));
    }
    let real = std::fs::canonicalize(written).map_err(|e| format!("{path}: {e}"))?;
    if !real.is_file() {
        return Err(format!("not a file: {path}"));
    }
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
    Ok(match (kind, real.parent()) {
        (Kind::Page, Some(dir)) => (Root::Folder(dir.to_path_buf()), name),
        _ => (Root::File(real), name),
    })
}

fn new_id() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Default)]
pub struct Grants {
    open: Mutex<HashMap<String, Root>>,
}

impl Grants {
    pub fn allow(&self, root: Root) -> Result<String, String> {
        let id = new_id().map_err(|e| e.to_string())?;
        self.open.lock().unwrap().insert(id.clone(), root);
        Ok(id)
    }

    pub fn release(&self, id: &str) {
        self.open.lock().unwrap().remove(id);
    }

    /// The canonical file `rest` names inside grant `id`, if that grant is open and covers it.
    fn resolve(&self, id: &str, rest: &str) -> Option<(PathBuf, bool)> {
        let root = self.open.lock().unwrap().get(id).cloned()?;
        match root {
            Root::File(file) => (file.file_name()? == std::ffi::OsStr::new(rest)).then_some((file, false)),
            Root::Folder(dir) => {
                let real = std::fs::canonicalize(dir.join(rest)).ok()?;
                let inside = real.strip_prefix(&dir).ok()?;
                (!dot_named(inside) && real.is_file()).then_some((real, true))
            }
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
    let Some((real, in_folder)) = grants.resolve(id, &rest) else { return status(StatusCode::FORBIDDEN) };
    let Ok(len) = std::fs::metadata(&real).map(|m| m.len()) else { return status(StatusCode::NOT_FOUND) };
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, mime(&real))
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, PAGE_SANDBOX)
        .header(header::ACCEPT_RANGES, "bytes");
    // A page's own module scripts, for its opaque origin. Not for fetch(), where the browser tells the two apart.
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
    // HEAD: the headers from the file's metadata; the file is not even opened.
    if request.method() == Method::HEAD {
        return response.status(code).header(header::CONTENT_LENGTH, size).body(Vec::new()).unwrap();
    }
    let mut body = Vec::new();
    if size > 0 {
        let Ok(mut file) = std::fs::File::open(&real) else { return status(StatusCode::FORBIDDEN) };
        if file.seek(SeekFrom::Start(start)).is_err() || file.take(size).read_to_end(&mut body).is_err() {
            return status(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    response.status(code).header(header::CONTENT_LENGTH, body.len()).body(body).unwrap()
}

/// Opens what showing `path` as `kind` needs, for one tab.
#[tauri::command]
pub fn preview_allow(cfg: tauri::State<crate::config::Config>, grants: tauri::State<Grants>, path: String, kind: Kind) -> Result<Granted, String> {
    let (root, name) = root_for(&path, kind, &trusted_roots(&cfg))?;
    Ok(Granted { id: grants.allow(root)?, name })
}

#[tauri::command]
pub fn preview_release(grants: tauri::State<Grants>, id: String) {
    grants.release(&id);
}

#[cfg(test)]
mod tests {
    use super::*;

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
        Granted { id: grants.allow(root).unwrap(), name }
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
        assert_eq!(root_for(&path(&dir, "site/index.html"), Kind::Page, none), Ok((Root::Folder(dir.0.join("site")), "index.html".into())));
        assert_eq!(root_for(&path(&dir, "clip.mp4"), Kind::Media, none), Ok((Root::File(dir.0.join("clip.mp4")), "clip.mp4".into())));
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
        assert_eq!(
            root_for(&path(&dir, "proj/.claude/worktrees/wt/report.html"), Kind::Page, &roots),
            Ok((Root::Folder(worktree.clone()), "report.html".into()))
        );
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
        let id = grants.allow(root).unwrap();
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
    fn a_folder_serves_its_files_but_not_dot_files_or_anything_outside() {
        let dir = fixture("serve");
        let grants = Grants::default();
        let site = open(&grants, &dir, "site/index.html", Kind::Page);
        let page = get(&grants, &site.id, "index.html", &[]);
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(page.body(), b"<p>hi</p>");
        assert!(page.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().starts_with("sandbox allow-scripts"));
        for hidden in [".env", ".git/config", "../other.txt", "../.ssh/id_ed25519"] {
            assert_eq!(get(&grants, &site.id, hidden, &[]).status(), StatusCode::FORBIDDEN, "{hidden}");
        }
        // A link inside the folder that leads out of it is judged by where it leads.
        std::os::unix::fs::symlink(dir.0.join("other.txt"), dir.0.join("site/out.txt")).unwrap();
        assert_eq!(get(&grants, &site.id, "out.txt", &[]).status(), StatusCode::FORBIDDEN);
        assert_eq!(get(&grants, &site.id, "notes.md", &[]).headers()[header::CONTENT_TYPE], "text/plain");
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
}
