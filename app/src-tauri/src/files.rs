//! Paths clicked in a terminal: which exist, open them in their default app, read one for the in-app viewer.

use serde::Serialize;
use shifu::tmux::run_command;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Big enough for screenshots and PDFs, small enough not to stall the window.
const MAX_READ: u64 = 30 * 1024 * 1024;
const MAX_EDIT: usize = 2 * 1024 * 1024;
const MAX_DOCX_PREVIEW: usize = 8 * 1024 * 1024;

#[derive(Serialize, Debug, PartialEq)]
pub struct Resolved {
    pub path: String,
    pub is_dir: bool,
}

/// `~/x` against `home`, `x` and `./x` against `cwd`; `None` when nothing is there.
pub fn resolve(written: &str, cwd: &str, home: &str) -> Option<Resolved> {
    let full: PathBuf = if written == "~" {
        PathBuf::from(home)
    } else if let Some(rest) = written.strip_prefix("~/") {
        Path::new(home).join(rest)
    } else if written.starts_with('/') {
        PathBuf::from(written)
    } else {
        Path::new(cwd).join(written)
    };
    let real = full.canonicalize().ok()?;
    let is_dir = real.is_dir();
    Some(Resolved { path: real.to_string_lossy().into_owned(), is_dir })
}

/// A web link, or an existing absolute path, in its default app (`open` decides which).
pub fn open(target: &str) -> Result<(), String> {
    let web = target.starts_with("https://") || target.starts_with("http://");
    if !web && !(target.starts_with('/') && Path::new(target).exists()) {
        return Err(crate::trf!("打不开：{target}", "Cannot open: {target}"));
    }
    let mut cmd = Command::new("open");
    cmd.arg(target);
    let Err(first) = run_command(cmd).map(|_| ()) else { return Ok(()) };
    // No app claims this file type (e.g. a .csr, .pem or .log): open text in the default text editor, and show
    // anything else in Finder, rather than leaving the click with LaunchServices' error.
    let path = Path::new(target);
    if web || path.is_dir() {
        return Err(first);
    }
    let mut fallback = Command::new("open");
    fallback.arg(if looks_like_text(path) { "-t" } else { "-R" }).arg(target);
    run_command(fallback).map(|_| ()).map_err(|_| first)
}

/// Whether the start of `path` reads as text: valid UTF-8 (a character cut at the end is fine) with no NUL bytes.
fn looks_like_text(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else { return false };
    let mut head = Vec::new();
    if file.take(8192).read_to_end(&mut head).is_err() || head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(&head) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() && head.len() == 8192,
    }
}

pub fn read(path: &str) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| crate::trf!("读不了 {path}：{e}", "Cannot read {path}: {e}"))?;
    if !meta.is_file() {
        return Err(crate::trf!("{path} 不是文件", "{path} is not a file"));
    }
    if meta.len() > MAX_READ {
        return Err(crate::trf!("文件有 {} MB，太大，请用默认程序打开", "The file is {} MB, too large; open it with the default app", meta.len() / 1024 / 1024));
    }
    std::fs::read(path).map_err(|e| crate::trf!("读不了 {path}：{e}", "Cannot read {path}: {e}"))
}

/// The `textutil -format` name for a word-processor file, by extension (`.rtfd` is a folder, so it is left out).
fn word_format(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    ["docx", "doc", "rtf", "odt", "wordml"].into_iter().find(|f| *f == ext)
}

/// macOS reads Word, RTF and OpenDocument text without launching an editor or writing a converted file beside the source.
pub fn docx_preview(path: &str) -> Result<String, String> {
    let written = Path::new(path);
    let format = match word_format(written) {
        Some(format) if written.is_absolute() => format,
        _ => return Err(crate::tr("请选择完整路径的 Word、RTF 或 ODT 文件预览", "Choose a Word, RTF or ODT file by its full path to preview").into()),
    };
    let meta = std::fs::metadata(written).map_err(|e| crate::trf!("读不了 {path}：{e}", "Cannot read {path}: {e}"))?;
    if !meta.is_file() {
        return Err(crate::trf!("{path} 不是文件", "{path} is not a file"));
    }
    if meta.len() > MAX_READ {
        return Err(crate::tr("文件超过 30 MB，请用默认程序打开", "The file is over 30 MB; open it with the default app").into());
    }
    let mut child = Command::new("/usr/bin/textutil")
        .args(["-format", format, "-convert", "html", "-encoding", "UTF-8", "-strip", "-noload", "-nostore", "-stdout", "--"])
        .arg(written)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn()
        .map_err(|e| crate::trf!("无法生成文档预览，请用默认程序打开：{e}", "Could not build a document preview; open it with the default app: {e}"))?;
    let mut bytes = Vec::new();
    let read = child.stdout.take().unwrap().take((MAX_DOCX_PREVIEW + 1) as u64).read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > MAX_DOCX_PREVIEW {
        let _ = child.kill();
        let _ = child.wait();
        return Err(if bytes.len() > MAX_DOCX_PREVIEW {
            crate::tr("文档预览内容过大，请用默认程序打开", "The document preview is too large; open it with the default app").into()
        } else { crate::tr("无法读取文档预览，请用默认程序打开", "Could not read the document preview; open it with the default app").into() });
    }
    let status = child.wait().map_err(|e| crate::trf!("无法生成文档预览，请用默认程序打开：{e}", "Could not build a document preview; open it with the default app: {e}"))?;
    // textutil can report a corrupt document on stderr while returning success with empty stdout.
    if !status.success() || bytes.is_empty() {
        return Err(crate::tr("无法预览这个文档，请用默认程序打开", "Cannot preview this document; open it with the default app").into());
    }
    let html = String::from_utf8(bytes).map_err(|_| crate::tr("文档预览文字解码失败，请用默认程序打开", "Could not decode the document preview text; open it with the default app").to_string())?;
    if !html.contains("<html") || !html.contains("<body") || !html.contains("</html>") {
        return Err(crate::tr("无法预览这个文档，请用默认程序打开", "Cannot preview this document; open it with the default app").into());
    }
    Ok(html)
}

pub fn save_markdown(path: &str, expected: &str, text: &str) -> Result<(), String> {
    let written = Path::new(path);
    let ext = written.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    if !written.is_absolute() || !matches!(ext.as_str(), "md" | "markdown" | "mdown") {
        return Err(crate::tr("只能保存已打开的 Markdown 文件", "Only an open Markdown file can be saved").into());
    }
    if expected.len() > MAX_EDIT || text.len() > MAX_EDIT {
        return Err(crate::tr("文件超过 2 MB，请用默认程序编辑", "The file is over 2 MB; edit it with the default app").into());
    }
    // Follow a link to its target, so an atomic save does not replace the symlink itself.
    let target = written.canonicalize().map_err(|e| crate::trf!("读不了 {path}：{e}", "Cannot read {path}: {e}"))?;
    let meta = std::fs::metadata(&target).map_err(|e| crate::trf!("读不了 {path}：{e}", "Cannot read {path}: {e}"))?;
    if !meta.is_file() || meta.permissions().readonly() {
        return Err(crate::trf!("文件不可写：{path}", "The file is not writable: {path}"));
    }
    if meta.len() > MAX_EDIT as u64 {
        return Err(crate::tr("文件超过 2 MB，请用默认程序编辑", "The file is over 2 MB; edit it with the default app").into());
    }
    let current = std::fs::read(&target).map_err(|e| crate::trf!("读不了 {path}：{e}", "Cannot read {path}: {e}"))?;
    if current != expected.as_bytes() {
        return Err(crate::tr("文件已被其他程序修改；你的修改已保留，请复制需要的内容后重新载入并合并", "Another program changed the file. Your edits are kept: copy what you need, reload, and merge.").into());
    }
    let tmp = target.with_file_name(format!(".{}.shifu-{}.tmp", target.file_name().unwrap().to_string_lossy(), std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).map_err(|e| crate::trf!("保存不了 {path}：{e}", "Cannot save {path}: {e}"))?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.set_permissions(meta.permissions())?;
        drop(file);
        std::fs::rename(&tmp, &target)
    })();
    if result.is_err() { let _ = std::fs::remove_file(&tmp); }
    result.map_err(|e| crate::trf!("保存不了 {path}：{e}", "Cannot save {path}: {e}"))
}

/// A file dropped onto a terminal: the webview gets its bytes but not its path, so keep a copy in `dir` and hand
/// back that path. The name keeps its stem and extension; spaces and shell characters become `-`, so the path can be
/// typed into a prompt as is.
pub fn save_drop(dir: &Path, name: &str, bytes: &[u8], stamp: u64) -> Result<String, String> {
    let base = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let clean: String = base
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' })
        .collect();
    let clean = if clean.trim_matches(|c| c == '-' || c == '.').is_empty() { "dropped".to_string() } else { clean };
    std::fs::create_dir_all(dir).map_err(|e| crate::trf!("建不了 {}：{e}", "Cannot create {}: {e}", dir.display()))?;
    let path = dir.join(format!("{stamp}-{clean}"));
    std::fs::write(&path, bytes).map_err(|e| crate::trf!("存不了 {}：{e}", "Cannot save {}: {e}", path.display()))?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_files_are_told_from_binary_ones_for_the_open_fallback() {
        let dir = std::env::temp_dir().join(format!("shifu-files-text-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let csr = dir.join("developer-id.csr");
        std::fs::write(&csr, "-----BEGIN CERTIFICATE REQUEST-----\nMIIC\n-----END CERTIFICATE REQUEST-----\n").unwrap();
        let bin = dir.join("blob.bin");
        std::fs::write(&bin, [0u8, 1, 2, 255, 0]).unwrap();
        let utf = dir.join("中文.log");
        std::fs::write(&utf, "日志：正常\n").unwrap();
        assert!(looks_like_text(&csr));
        assert!(looks_like_text(&utf));
        assert!(!looks_like_text(&bin));
        assert!(!looks_like_text(&dir.join("missing")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn docx_preview_keeps_chinese_and_tables_without_modifying_the_document() {
        let dir = std::env::temp_dir().join(format!("shifu-word-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let package = dir.join("package");
        std::fs::create_dir_all(package.join("word")).unwrap();
        std::fs::create_dir_all(package.join("_rels")).unwrap();
        std::fs::write(package.join("[Content_Types].xml"), r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#).unwrap();
        std::fs::write(package.join("_rels/.rels"), r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#).unwrap();
        std::fs::write(package.join("word/document.xml"), r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>中文报告</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>客户</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>项目</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>甲公司</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>验证结果</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr/></w:body></w:document>"#).unwrap();
        let document = dir.join("中文 报告（预览）.DOCX");
        let result = Command::new("/usr/bin/zip").args(["-q", "-r"])
            .arg(&document).arg(".").current_dir(&package).output().unwrap();
        assert!(result.status.success() && document.is_file());
        let original = std::fs::read(&document).unwrap();
        let preview = docx_preview(document.to_str().unwrap()).unwrap();
        for text in ["中文报告", "客户", "项目", "甲公司", "验证结果", "<table"] {
            assert!(preview.contains(text), "missing {text}");
        }
        assert_eq!(std::fs::read(&document).unwrap(), original);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn docx_preview_rejects_wrong_paths_directories_and_oversized_files() {
        let dir = std::env::temp_dir().join(format!("shifu-word-invalid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(docx_preview("relative.docx").is_err());
        assert!(docx_preview(dir.join("missing.docx").to_str().unwrap()).is_err());
        let text = dir.join("document.txt");
        std::fs::write(&text, "plain text").unwrap();
        assert!(docx_preview(text.to_str().unwrap()).is_err());
        let folder = dir.join("directory.docx");
        std::fs::create_dir(&folder).unwrap();
        assert!(docx_preview(folder.to_str().unwrap()).is_err());
        let large = dir.join("large.docx");
        std::fs::File::create(&large).unwrap().set_len(MAX_READ + 1).unwrap();
        assert!(docx_preview(large.to_str().unwrap()).unwrap_err().contains("默认程序"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn word_preview_reads_rtf_and_doc_through_their_own_textutil_format() {
        let dir = std::env::temp_dir().join(format!("shifu-word-formats-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.txt");
        std::fs::write(&source, "旧版文档正文\n第二段").unwrap();
        for format in ["rtf", "doc", "odt"] {
            let document = dir.join(format!("旧 版.{}", format.to_uppercase()));
            let made = Command::new("/usr/bin/textutil").args(["-convert", format, "-output"]).arg(&document).arg(&source).output().unwrap();
            assert!(made.status.success() && document.is_file(), "textutil could not make {format}");
            let original = std::fs::read(&document).unwrap();
            let preview = docx_preview(document.to_str().unwrap()).unwrap();
            assert!(preview.contains("旧版文档正文") && preview.contains("第二段"), "{format}: {preview}");
            assert_eq!(std::fs::read(&document).unwrap(), original);
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn word_preview_accepts_only_word_processor_extensions() {
        for (path, format) in [("/a/b.docx", Some("docx")), ("/a/b.DOC", Some("doc")), ("/a/b.rtf", Some("rtf")), ("/a/b.odt", Some("odt")), ("/a/b.wordml", Some("wordml")), ("/a/b.rtfd", None), ("/a/b.xlsx", None), ("/a/doc", None)] {
            assert_eq!(word_format(Path::new(path)), format, "{path}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn docx_preview_rejects_a_corrupt_document_even_when_textutil_exits_successfully() {
        let path = std::env::temp_dir().join(format!("shifu-corrupt-word-{}.docx", std::process::id()));
        std::fs::write(&path, b"This is not a Word document.").unwrap();
        assert!(docx_preview(path.to_str().unwrap()).unwrap_err().contains("默认程序"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn saves_markdown_without_overwriting_a_newer_file() {
        let dir = std::env::temp_dir().join(format!("shifu-edit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("中文.MD");
        std::fs::write(&path, "# 原文\r\n").unwrap();
        save_markdown(path.to_str().unwrap(), "# 原文\r\n", "# 修改后\r\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# 修改后\r\n");
        assert!(save_markdown(path.to_str().unwrap(), "# 原文\r\n", "过期修改").unwrap_err().contains("其他程序"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# 修改后\r\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn markdown_save_rejects_partial_oversized_or_non_markdown_files() {
        let dir = std::env::temp_dir().join(format!("shifu-edit-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("large.md");
        let original = "x".repeat(2 * 1024 * 1024 + 1);
        std::fs::write(&path, &original).unwrap();
        assert!(save_markdown(path.to_str().unwrap(), "x", "partial").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::write(&path, "small").unwrap();
        assert!(save_markdown(path.to_str().unwrap(), "small", &original).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "small");
        let text = dir.join("plain.txt");
        std::fs::write(&text, "text").unwrap();
        assert!(save_markdown(text.to_str().unwrap(), "text", "changed").is_err());
        assert!(save_markdown(dir.join("missing.md").to_str().unwrap(), "", "new").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn markdown_save_preserves_permissions_and_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("shifu-edit-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("real.md");
        std::fs::write(&target, "old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.join("link.md");
        symlink(&target, &link).unwrap();
        save_markdown(link.to_str().unwrap(), "old", "new").unwrap();
        assert!(link.is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(save_markdown(link.to_str().unwrap(), "new", "no").is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dropped_file_keeps_a_typeable_name() {
        let dir = std::env::temp_dir().join(format!("shifu-drops-{}", std::process::id()));
        let path = save_drop(&dir, "截屏2026-11-07 23.10.11 (2).png", b"png", 7).unwrap();
        assert_eq!(path, dir.join("7-截屏2026-11-07-23.10.11--2-.png").to_string_lossy());
        assert_eq!(std::fs::read(&path).unwrap(), b"png");
        assert!(save_drop(&dir, "../../etc/x y.txt", b"", 8).unwrap().ends_with("/8-x-y.txt"));
        assert!(save_drop(&dir, "", b"", 9).unwrap().ends_with("/9-dropped"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resolves_home_relative_and_absolute_and_drops_missing() {
        let dir = std::env::temp_dir().join(format!("shifu-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/a.md"), "x").unwrap();
        let real = dir.canonicalize().unwrap();
        let base = real.to_string_lossy().to_string();
        let file = format!("{base}/sub/a.md");

        assert_eq!(resolve("sub/a.md", &base, "/nowhere"), Some(Resolved { path: file.clone(), is_dir: false }));
        assert_eq!(resolve("./sub/../sub/a.md", &base, "/nowhere"), Some(Resolved { path: file.clone(), is_dir: false }));
        assert_eq!(resolve("~/sub/a.md", "/nowhere", &base), Some(Resolved { path: file.clone(), is_dir: false }));
        assert_eq!(resolve(&file, "/nowhere", "/nowhere"), Some(Resolved { path: file, is_dir: false }));
        assert_eq!(resolve("sub", &base, "/nowhere").map(|r| r.is_dir), Some(true));
        assert_eq!(resolve("sub/missing.md", &base, "/nowhere"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn open_refuses_relative_missing_and_option_like_targets() {
        assert!(open("relative/a.md").is_err());
        assert!(open("/definitely/not/here.md").is_err());
        assert!(open("-a Calculator").is_err());
    }
}
