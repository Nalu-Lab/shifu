//! The asset protocol starts with nothing in scope (tauri.conf.json). A file tab opens only what it shows: a video,
//! audio file or Markdown image just that file; a web page the folder it sits in, so its relative CSS, scripts and
//! images load. Folder grants match with `requireLiteralLeadingDot`, so dot-files (.env, .git, .ssh) stay out.

use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum Grant {
    File(PathBuf),
    Folder(PathBuf),
}

/// The scope request reads the canonical path (symlinks and /tmp → /private/tmp resolved), so grant that one.
pub fn grant(path: &str, folder: bool) -> Result<Grant, String> {
    let written = Path::new(path);
    if !written.is_absolute() {
        return Err(format!("not an absolute path: {path}"));
    }
    let real = std::fs::canonicalize(written).map_err(|e| format!("{path}: {e}"))?;
    if !real.is_file() {
        return Err(format!("not a file: {path}"));
    }
    if !folder {
        return Ok(Grant::File(real));
    }
    match real.parent() {
        Some(dir) => Ok(Grant::Folder(dir.to_path_buf())),
        None => Ok(Grant::File(real)),
    }
}

#[tauri::command]
pub fn preview_allow(app: tauri::AppHandle, path: String, folder: bool) -> Result<(), String> {
    use tauri::Manager;
    let scope = app.asset_protocol_scope();
    match grant(&path, folder)? {
        Grant::File(file) => scope.allow_file(file),
        Grant::Folder(dir) => scope.allow_directory(dir, true),
    }
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_the_canonical_file_or_its_folder() {
        let dir = std::env::temp_dir().join(format!("shifu-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("index.html");
        std::fs::write(&page, "<p>hi</p>").unwrap();
        let real = std::fs::canonicalize(&page).unwrap();
        assert_eq!(grant(page.to_str().unwrap(), false), Ok(Grant::File(real.clone())));
        assert_eq!(grant(page.to_str().unwrap(), true), Ok(Grant::Folder(real.parent().unwrap().to_path_buf())));
        // Only files: a folder (or a missing path, or a relative one) opens nothing.
        assert!(grant(dir.to_str().unwrap(), true).is_err());
        assert!(grant(dir.join("missing.html").to_str().unwrap(), false).is_err());
        assert!(grant("index.html", false).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
