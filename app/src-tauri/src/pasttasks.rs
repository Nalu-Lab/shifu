//! The local Past Tasks display preference: its read-only check, and opening a deliverable from it.
use crate::{config::Config, search::SearchCache};
use shifu::{agent::Res, app_session::past};
use std::path::{Path, PathBuf};

pub use past::Check;

/// Whether task `id` may go to Past Tasks (`kept` none), or still belongs there with the mark it was moved with.
pub fn check(cfg: &Config, id: &str, kept: Option<&str>) -> Res<Check> {
    past::check(cfg, id, kept, &|session| SearchCache::open_questions_packed_too(session))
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

    /// The app's own check of a task whose conversation Codex has packed away, moved and then kept. It runs in a process
    /// with a home of its own, where the only tmux is a script that answers `list-panes`.
    #[test]
    fn a_task_whose_transcript_is_packed_moves_and_stays_unless_a_question_is_open() {
        use crate::test_dir::{self, TmuxServer};
        use std::os::unix::fs::PermissionsExt;
        const CHILD: &str = "SHIFU_PACKED_TASK_TEST";
        if std::env::var_os(CHILD).is_none() {
            let name = format!("shifu-packed-task-{}", std::process::id());
            let server = TmuxServer::new(shifu::tmux::find_tmux_bin(), name.clone());
            let home = test_dir::issue(&name, &server).unwrap();
            let tmux = home.join("tmux");
            fs::write(&tmux, "#!/bin/sh\n[ \"$5\" = list-panes ]\n").unwrap();
            fs::set_permissions(&tmux, fs::Permissions::from_mode(0o700)).unwrap();
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            let out = server.env(&mut command)
                .args(["--exact", "pasttasks::tests::a_task_whose_transcript_is_packed_moves_and_stays_unless_a_question_is_open", "--nocapture"])
                .env(CHILD, "1").env("HOME", home.path()).env("CODEX_HOME", home.join("codex"))
                .env("SHIFU_HOME", home.path()).env("SHIFU_SOCKET", server.name()).env("SHIFU_TMUX", tmux)
                .output().unwrap();
            assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        // SAFETY: getppid has no preconditions.
        let (socket, home) = test_dir::issued(unsafe { libc::getppid() }).unwrap();
        let day = home.join("codex/sessions/2026/12/20");
        fs::create_dir_all(&day).unwrap();
        fs::create_dir(home.join("agents")).unwrap();
        fs::write(home.join("agents/data.json"), serde_json::json!({"name":"data","kind":"codex","command":"codex","cwd":"/fixture","created_at":1,
            "status":"exited","status_since":1,"window_id":null,"pane_id":null,"session_id":"s1","last_message":null,"turn_done":false,"asleep":true}).to_string()).unwrap();
        fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-1","project":"/fixture","name":"Example","created_at":1,"agents":["data"]}]}"#).unwrap();
        let cfg = Config { home, socket, shifu_bin: "/fixture/shifu".into(), user_statusline: None };
        let look = |kept: Option<&str>| { let found = check(&cfg, "t-1", kept).unwrap(); (found.fingerprint, found.reasons, found.unclear) };
        let transcript = |more: &str| fs::write(day.join("rollout-2026-12-20T10-00-00-s1.jsonl.zst"),
            zstd::stream::encode_all(format!("{}\n{more}", r#"{"type":"session_meta","payload":{"id":"s1"}}"#).as_bytes(), 3).unwrap()).unwrap();
        let (mark, reasons, unclear) = look(None);
        assert!(reasons.is_empty());
        assert_eq!(unclear, ["data: unanswered questions cannot be verified"], "no transcript at all");
        transcript("");
        for kept in [None, Some(&*mark)] { assert_eq!(look(kept), (mark.clone(), vec![], vec![])); }
        transcript(concat!(r#"{"type":"response_item","payload":{"type":"function_call","name":"request_user_input","call_id":"q","arguments":"{\"questions\":[{\"id\":\"a\",\"title\":\"Which day?\"}]}"}}"#, "\n"));
        for kept in [None, Some(&*mark)] { assert_eq!(look(kept), (mark.clone(), vec!["data: an answer is pending".to_string()], vec![])); }
    }
}
