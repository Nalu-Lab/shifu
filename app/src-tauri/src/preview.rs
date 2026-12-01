//! The `preview:` protocol: how file tabs show web pages, video, audio and Markdown images straight from disk.
//!
//! It serves nothing by default. A tab asks for what it shows (`preview_allow`) and gives it back when it closes
//! (`preview_release`); grants are counted, so two tabs on one folder do not close it for each other. Rust decides
//! what is opened from the canonical path (symlinks resolved), never from what the window says it is:
//! - a web page (.html/.htm) opens the folder it sits in, so its relative CSS, scripts and images load;
//! - a video or audio file, or a Markdown image, opens just that file, and only if it really is one by extension;
//! - nothing under a hidden folder or named like a dot-file is opened or served (.ssh, .env, .git), except below
//!   inside Shifu's own home (~/.shifu/app), where the project manager and daily analysis keep their work.
//!
//! Previewed pages run in a sandbox without an origin. Their module scripts are fetched with CORS, so `.js`/`.mjs`
//! files inside a page's folder answer the opaque origin (`null`); nothing else does, so a page's `fetch()` of its
//! data or of any other file stays blocked. Where the browser says what a request is for (`Sec-Fetch-Dest`), only
//! script loads get that answer, which keeps even the scripts' source unreadable to `fetch()`.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tauri::http::{Request, Response, StatusCode, header};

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

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", content = "path", rename_all = "lowercase")]
pub enum Grant {
    File(PathBuf),
    Folder(PathBuf),
}

fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub struct Grants {
    /// Canonical; below it dot-folders are Shifu's own and may be shown.
    shifu_home: Option<PathBuf>,
    held: Mutex<HashMap<Grant, usize>>,
}

impl Grants {
    pub fn new(shifu_home: &Path) -> Self {
        Self { shifu_home: std::fs::canonicalize(shifu_home).ok(), held: Mutex::default() }
    }

    /// A dot-named component anywhere in the canonical path, counting below Shifu's home only.
    fn hidden(&self, real: &Path) -> bool {
        let rest = self.shifu_home.as_deref().and_then(|home| real.strip_prefix(home).ok()).unwrap_or(real);
        rest.components().any(|c| matches!(c, Component::Normal(name) if name.to_string_lossy().starts_with('.')))
    }

    /// What showing `path` as `kind` needs opened, checked on the canonical path.
    pub fn grant_for(&self, path: &str, kind: Kind) -> Result<Grant, String> {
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
        if self.hidden(&real) {
            return Err(format!("hidden files are not previewed: {}", real.display()));
        }
        Ok(match (kind, real.parent()) {
            (Kind::Page, Some(dir)) => Grant::Folder(dir.to_path_buf()),
            _ => Grant::File(real),
        })
    }

    pub fn allow(&self, grant: Grant) {
        *self.held.lock().unwrap().entry(grant).or_default() += 1;
    }

    /// The last holder closes it.
    pub fn release(&self, grant: &Grant) {
        let mut held = self.held.lock().unwrap();
        if let Some(n) = held.get_mut(grant) {
            *n -= 1;
            if *n == 0 {
                held.remove(grant);
            }
        }
    }

    /// The open grant that covers the canonical `real`, if any.
    fn covering(&self, real: &Path) -> Option<Grant> {
        if self.hidden(real) {
            return None;
        }
        let held = self.held.lock().unwrap();
        held.keys()
            .find(|g| match g {
                Grant::File(file) => file == real,
                Grant::Folder(dir) => real.starts_with(dir),
            })
            .cloned()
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

/// `bytes=a-b`, `bytes=a-` or `bytes=-n` against a file of `len` bytes; one range only.
fn parse_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (len.saturating_sub(n), len - 1)
    } else {
        let start: u64 = a.parse().ok()?;
        let end = if b.is_empty() { len - 1 } else { b.parse::<u64>().ok()?.min(len - 1) };
        (start, end)
    };
    (start <= end && start < len).then_some((start, end.min(start + MAX_RANGE - 1)))
}

/// One `preview:` request. The URL's path is the file's absolute path, percent-encoded (`preview.ts`).
pub fn respond(grants: &Grants, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let raw = request.uri().path();
    let decoded = percent_decode(raw.strip_prefix('/').unwrap_or(raw));
    let Ok(written) = String::from_utf8(decoded) else { return status(StatusCode::BAD_REQUEST) };
    let Ok(real) = std::fs::canonicalize(&written) else { return status(StatusCode::NOT_FOUND) };
    let Some(grant) = grants.covering(&real) else { return status(StatusCode::FORBIDDEN) };
    if !real.is_file() {
        return status(StatusCode::NOT_FOUND);
    }
    let Ok(mut file) = std::fs::File::open(&real) else { return status(StatusCode::FORBIDDEN) };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut head = vec![0u8; len.min(8192) as usize];
    if file.read_exact(&mut head).is_err() {
        return status(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let path_str = real.to_string_lossy();
    use tauri::utils::mime_type::MimeType;
    let extension = ext(&real);
    // Only .html/.htm is a page; anything else that looks like one, or is unknown, is bytes.
    let mime = match MimeType::parse_with_fallback(&head, &path_str, MimeType::OctetStream) {
        _ if PAGE.contains(&extension.as_str()) => MimeType::Html.to_string(),
        m if m.starts_with("text/html") => MimeType::OctetStream.to_string(),
        m => m,
    };
    // Every answer carries the sandbox, so whatever ends up rendered as a document has no origin either.
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, PAGE_SANDBOX)
        .header(header::ACCEPT_RANGES, "bytes");
    // A page's own module scripts, for its opaque origin. Not for fetch(), where the browser tells the two apart.
    let dest = request.headers().get("sec-fetch-dest").and_then(|v| v.to_str().ok());
    if matches!(grant, Grant::Folder(_)) && MODULE.contains(&extension.as_str()) && dest.is_none_or(|d| d == "script") {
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
    let mut body = Vec::new();
    if len > 0 {
        if file.seek(SeekFrom::Start(start)).is_err() || (&mut file).take(end - start + 1).read_to_end(&mut body).is_err() {
            return status(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    if code == StatusCode::PARTIAL_CONTENT {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response.status(code).header(header::CONTENT_LENGTH, body.len()).body(body).unwrap()
}

/// Opens what showing `path` as `kind` needs; the answer is the grant to hand back to `preview_release`.
#[tauri::command]
pub fn preview_allow(grants: tauri::State<Grants>, path: String, kind: Kind) -> Result<Grant, String> {
    let grant = grants.grant_for(&path, kind)?;
    grants.allow(grant.clone());
    Ok(grant)
}

#[tauri::command]
pub fn preview_release(grants: tauri::State<Grants>, grant: Grant) {
    grants.release(&grant);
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
            ("site/.env", "KEY=1"),
            ("site/.git/config", "[core]"),
            ("clip.mp4", "0123456789"),
            ("shot.png", "png"),
            (".ssh/id_ed25519", "secret"),
            (".ssh/notes.png", "png"),
            (".shifu/app/pm/report.html", "<p>bot</p>"),
            (".shifu/app/pm/.cache/x.html", "<p>x</p>"),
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
    fn get(grants: &Grants, file: &str, headers: &[(&str, &str)]) -> Response<Vec<u8>> {
        let encoded: String = file.split('/').map(|s| s.replace('%', "%25").replace(' ', "%20")).collect::<Vec<_>>().join("/");
        let mut request = Request::builder().uri(format!("preview://localhost/%2F{}", encoded.trim_start_matches('/')));
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        respond(grants, &request.body(Vec::new()).unwrap())
    }

    #[test]
    fn grants_follow_the_canonical_target_and_its_type() {
        let dir = fixture("kind");
        let grants = Grants::new(Path::new("/nonexistent"));
        assert_eq!(grants.grant_for(&path(&dir, "site/index.html"), Kind::Page), Ok(Grant::Folder(dir.0.join("site"))));
        assert_eq!(grants.grant_for(&path(&dir, "clip.mp4"), Kind::Media), Ok(Grant::File(dir.0.join("clip.mp4"))));
        // The window's word is not enough: the target must be that kind of file.
        assert!(grants.grant_for(&path(&dir, "other.txt"), Kind::Image).is_err());
        assert!(grants.grant_for(&path(&dir, "site/index.html"), Kind::Image).is_err());
        assert!(grants.grant_for(&path(&dir, "clip.mp4"), Kind::Page).is_err());
        // A link named like an image that points at a key opens nothing.
        let link = dir.0.join("innocent.png");
        std::os::unix::fs::symlink(dir.0.join(".ssh/id_ed25519"), &link).unwrap();
        assert!(grants.grant_for(link.to_str().unwrap(), Kind::Image).is_err());
        // Nor does a real image inside a hidden folder, or a link into one.
        assert!(grants.grant_for(&path(&dir, ".ssh/notes.png"), Kind::Image).is_err());
        let link = dir.0.join("notes.png");
        std::os::unix::fs::symlink(dir.0.join(".ssh/notes.png"), &link).unwrap();
        assert!(grants.grant_for(link.to_str().unwrap(), Kind::Image).is_err());
        // Shifu's own home sits in a dot-folder (~/.shifu/app) and the bots' work is shown from there; below it,
        // dot-folders count again.
        assert!(grants.grant_for(&path(&dir, ".shifu/app/pm/report.html"), Kind::Page).is_err());
        let home = Grants::new(&dir.0.join(".shifu/app"));
        assert!(home.grant_for(&path(&dir, ".shifu/app/pm/report.html"), Kind::Page).is_ok());
        assert!(home.grant_for(&path(&dir, ".shifu/app/pm/.cache/x.html"), Kind::Page).is_err());
        assert!(grants.grant_for("site/index.html", Kind::Page).is_err());
        assert!(grants.grant_for(&path(&dir, "site"), Kind::Page).is_err());
    }

    #[test]
    fn serves_only_while_a_holder_remains() {
        let dir = fixture("count");
        let grants = Grants::new(Path::new("/nonexistent"));
        let css = path(&dir, "site/chart.js");
        assert_eq!(get(&grants, &css, &[]).status(), StatusCode::FORBIDDEN);
        let page = grants.grant_for(&path(&dir, "site/index.html"), Kind::Page).unwrap();
        grants.allow(page.clone());
        grants.allow(page.clone());
        assert_eq!(get(&grants, &css, &[]).status(), StatusCode::OK);
        grants.release(&page);
        assert_eq!(get(&grants, &css, &[]).status(), StatusCode::OK, "the other tab still shows the folder");
        grants.release(&page);
        assert_eq!(get(&grants, &css, &[]).status(), StatusCode::FORBIDDEN);
        grants.release(&page);
        assert_eq!(get(&grants, &css, &[]).status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn a_folder_serves_its_files_but_not_dot_files_or_anything_outside() {
        let dir = fixture("serve");
        let grants = Grants::new(Path::new("/nonexistent"));
        grants.allow(grants.grant_for(&path(&dir, "site/index.html"), Kind::Page).unwrap());
        let page = get(&grants, &path(&dir, "site/index.html"), &[]);
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(page.body(), b"<p>hi</p>");
        assert!(page.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().starts_with("sandbox allow-scripts"));
        for hidden in ["site/.env", "site/.git/config", "other.txt", ".ssh/id_ed25519"] {
            assert_eq!(get(&grants, &path(&dir, hidden), &[]).status(), StatusCode::FORBIDDEN, "{hidden}");
        }
        // A link inside the folder that leads out of it is judged by where it leads.
        std::os::unix::fs::symlink(dir.0.join("other.txt"), dir.0.join("site/out.txt")).unwrap();
        assert_eq!(get(&grants, &path(&dir, "site/out.txt"), &[]).status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn only_a_pages_own_module_scripts_answer_its_opaque_origin() {
        let dir = fixture("cors");
        let grants = Grants::new(Path::new("/nonexistent"));
        grants.allow(grants.grant_for(&path(&dir, "site/index.html"), Kind::Page).unwrap());
        let cors = |file: &str, headers: &[(&str, &str)]| {
            get(&grants, &path(&dir, file), headers).headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).map(|v| v.to_str().unwrap().to_string())
        };
        assert_eq!(cors("site/chart.js", &[]).as_deref(), Some("null"));
        assert_eq!(cors("site/chart.js", &[("sec-fetch-dest", "script")]).as_deref(), Some("null"));
        assert_eq!(cors("site/chart.js", &[("sec-fetch-dest", "empty")]), None, "fetch() of the source");
        assert_eq!(cors("site/data.json", &[]), None);
        assert_eq!(cors("site/index.html", &[]), None);
        std::fs::write(dir.0.join("site/notes.md"), "<script>alert(1)</script>").unwrap();
        assert_eq!(get(&grants, &path(&dir, "site/notes.md"), &[]).headers()[header::CONTENT_TYPE], "application/octet-stream");
        let js = get(&grants, &path(&dir, "site/chart.js"), &[]);
        assert_eq!(js.headers()[header::CONTENT_TYPE], "text/javascript");
        // A single file grant (media, images) never answers another origin.
        grants.allow(grants.grant_for(&path(&dir, "shot.png"), Kind::Image).unwrap());
        assert_eq!(cors("shot.png", &[]), None);
    }

    #[test]
    fn media_answers_ranges() {
        let dir = fixture("range");
        let grants = Grants::new(Path::new("/nonexistent"));
        grants.allow(grants.grant_for(&path(&dir, "clip.mp4"), Kind::Media).unwrap());
        let part = get(&grants, &path(&dir, "clip.mp4"), &[("range", "bytes=2-5")]);
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.body(), b"2345");
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
        assert_eq!(get(&grants, &path(&dir, "clip.mp4"), &[("range", "bytes=7-")]).body(), b"789");
        assert_eq!(get(&grants, &path(&dir, "clip.mp4"), &[("range", "bytes=-2")]).body(), b"89");
        assert_eq!(get(&grants, &path(&dir, "clip.mp4"), &[("range", "bytes=20-")]).status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(get(&grants, &path(&dir, "clip.mp4"), &[]).body(), b"0123456789");
    }
}
