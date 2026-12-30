//! The local Past Tasks display preference: its read-only check, and opening a deliverable from it.
mod history;
use crate::config::Config;
use history::Histories;
use shifu::{agent::Res, app_session::past};
use std::path::{Path, PathBuf};

pub use past::Check;

/// Whether task `id` may go to Past Tasks (`kept` none), or still belongs there with the mark it was moved with.
pub fn check(cfg: &Config, id: &str, kept: Option<&str>) -> Res<Check> {
    let histories = Histories::under(crate::limits::codex_sessions_dir());
    let check = past::check(cfg, id, kept, &|session| histories.questions(session).map_err(|e| e.to_string()))?;
    // A move is of what was read: not of a history that changed, or got a second copy, while later members were checked.
    if kept.is_none() && check.reasons.is_empty() && check.unclear.is_empty() && !histories.unchanged() {
        return Err("Task changed during the check".into());
    }
    Ok(check)
}

/// Resolve the actual target immediately before handing a known document to LaunchServices.
/// Runnable, directory and uncertain types are revealed in Finder rather than launched.
pub fn deliverable_target(written: &str) -> Res<(PathBuf, bool)> {
    use std::os::unix::fs::PermissionsExt;
    let path = Path::new(written);
    if !path.is_absolute() { return Err("Deliverable must be a local absolute path".into()); }
    let actual = path.canonicalize().map_err(|e| e.to_string())?;
    let meta = actual.metadata().map_err(|e| e.to_string())?;
    let extension = actual.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
    let document = meta.is_file() && meta.permissions().mode() & 0o111 == 0 && matches!(extension.as_str(),
        "pdf" | "txt" | "md" | "markdown" | "csv" | "tsv" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" |
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "tif" | "tiff" | "json" | "log");
    Ok((actual, document))
}

pub fn open_deliverable(written: &str) -> Res<()> {
    let (actual, document) = deliverable_target(written)?;
    let actual = actual.to_str().ok_or("Deliverable path is not valid text")?;
    if document { crate::files::open(actual) } else { shifu::app_session::reveal(actual) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn deliverable_gate_resolves_symlinks_and_never_launches_runnable_or_unknown_targets() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = crate::test_dir::TestDir::create(crate::test_dir::root().join("past-tasks-deliverables")).unwrap();
        let home = dir.path();
        let document = home.join("result.csv"); fs::write(&document, "id,value\n1,2\n").unwrap();
        fs::set_permissions(&document, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(deliverable_target(document.to_str().unwrap()).unwrap().1);
        let script = home.join("run.command"); fs::write(&script, "fixture never executed").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let misleading = home.join("report.pdf"); symlink(&script, &misleading).unwrap();
        assert!(!deliverable_target(misleading.to_str().unwrap()).unwrap().1);
        let candidates = home.join("candidate.noindex"); fs::create_dir(&candidates).unwrap();
        let bundle = candidates.join("Program.app"); fs::create_dir(&bundle).unwrap();
        assert!(!deliverable_target(bundle.to_str().unwrap()).unwrap().1);
        let unknown = home.join("unknown.bin"); fs::write(&unknown, "not a recognized document").unwrap();
        assert!(!deliverable_target(unknown.to_str().unwrap()).unwrap().1);
        assert!(deliverable_target("https://example.com/document.pdf").is_err());
        assert!(deliverable_target(home.join("missing.pdf").to_str().unwrap()).is_err());
    }
}

#[cfg(test)]
mod history_tests;
