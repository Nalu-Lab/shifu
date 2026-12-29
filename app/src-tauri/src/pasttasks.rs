//! Read-only eligibility for the local Past Tasks display preference.
mod history;
use crate::config::Config;
use history::Histories;
use serde::Serialize;
use serde_json::Value;
use shifu::{agent::{self, Agent, Res}, app_session, taskfile};
use std::{collections::hash_map::DefaultHasher, fs, hash::{Hash, Hasher}, io::Read, path::{Path, PathBuf}};

#[derive(Serialize)]
pub struct Check {
    pub fingerprint: String,
    pub reasons: Vec<String>,
}

fn bytes(path: &Path) -> Res<Option<Vec<u8>>> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 4 * 1024 * 1024 {
        return Err("Pending state cannot be verified".into());
    }
    let mut data = Vec::new();
    fs::File::open(path).map_err(|e| e.to_string())?.take(4 * 1024 * 1024 + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() > 4 * 1024 * 1024 { return Err("Pending state cannot be verified".into()); }
    Ok(Some(data))
}

fn entries(path: &Path) -> Res<Vec<PathBuf>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {},
        Ok(_) => return Err("Pending state cannot be verified".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    }
    let mut paths = fs::read_dir(path).map_err(|e| e.to_string())?.map(|entry| entry.map(|e| e.path()).map_err(|e| e.to_string())).collect::<Res<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}

/// Hash only local state into the preference, never transcripts or message bodies.
fn snapshot(cfg: &Config, task: &taskfile::Task, members: &[Agent]) -> Res<(String, Vec<String>)> {
    let mut hash = DefaultHasher::new();
    shifu::topic::hostname().hash(&mut hash);
    cfg.home.hash(&mut hash);
    cfg.socket.hash(&mut hash);
    serde_json::to_vec(task).map_err(|e| e.to_string())?.hash(&mut hash);
    let mut reasons = Vec::new();
    let mut add = |path: &Path| -> Res<Option<Vec<u8>>> {
        let data = bytes(path)?;
        path.hash(&mut hash);
        data.hash(&mut hash);
        Ok(data)
    };
    for member in members {
        add(&cfg.home.join("agents").join(format!("{}.json", member.name)))?;
        add(&cfg.home.join("supervision").join(format!("{}.json", member.name)))?;
        if let Some(wait) = member.wait.current.as_ref() {
            if let Some(data) = add(&cfg.home.join("snoozes").join(format!("{}.json", wait.id)))? {
                let _: shifu::snooze::Snooze = serde_json::from_slice(&data).map_err(|_| "Reminder state cannot be verified".to_string())?;
            }
        }
        for path in entries(&cfg.home.join("inbox").join(&member.name))? {
            if path.extension().is_none_or(|ext| ext != "json") { continue; }
            if let Some(data) = add(&path)? {
                let value: Value = serde_json::from_slice(&data).map_err(|_| "Message state cannot be verified".to_string())?;
                match value["phase"].as_str() {
                    Some("received" | "cancelled") => {},
                    Some("queued" | "delivering" | "written" | "unknown") => reasons.push(format!("{}: messages are pending or delivery is unconfirmed", member.name)),
                    _ => return Err("Message state cannot be verified".into()),
                }
            }
        }
    }
    // Include question records and their receipts; malformed records never mean no question.
    for path in entries(&cfg.home.join("asks"))? {
        if path.extension().is_some_and(|ext| ext == "lock" || ext == "wait") { continue; }
        if let Some(data) = add(&path)? {
            if path.extension().is_some_and(|ext| ext == "json") {
                let _: Value = serde_json::from_slice(&data).map_err(|_| "Question state cannot be verified".to_string())?;
            }
        }
    }
    add(&cfg.home.join("signoffs").join(format!("{}.jsonl", task.id)))?;
    match shifu::sign::task_state(&cfg.home, &task.id)? {
        Some(shifu::sign::SignState::AwaitingMasterSignoff) => reasons.push("Awaiting your sign-off".into()),
        Some(shifu::sign::SignState::ChangesRequested) => reasons.push("Changes requested at sign-off".into()),
        _ => {},
    }

    Ok((format!("{:016x}", hash.finish()), reasons))
}

pub fn check(cfg: &Config, id: &str) -> Res<Check> {
    if id.is_empty() || id.len() > 128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("Task identity is invalid".into());
    }
    let file = taskfile::read(cfg)?.ok_or("Task list is unavailable")?;
    let task = file.tasks.iter().find(|task| task.id == id).ok_or("Task no longer exists")?;
    if file.tasks.iter().any(|other| other.id != task.id && other.agents.iter().any(|name| task.agents.contains(name))) {
        return Err("Task membership conflicts with another task".into());
    }
    let mut members = Vec::new();
    for name in &task.agents {
        agent::check_name(name)?;
        members.push(agent::load(name)?.ok_or_else(|| format!("{name}: conversation record is unavailable"))?);
    }
    let (fingerprint, mut reasons) = snapshot(cfg, task, &members)?;
    let root = crate::limits::codex_sessions_dir();
    let histories = std::cell::OnceCell::new();
    let questions = |record: &Agent| -> Res<()> {
        if record.kind != agent::Kind::Codex { return Ok(()); }
        let id = record.session_id.as_deref().ok_or("Original session identity is unavailable")?;
        let sources = histories.get_or_init(|| Histories::find(&root, &members).ok());
        match sources.as_ref().and_then(|s| s.questions(id).ok()) {
            Some(0) => Ok(()),
            Some(_) => Err(format!("{}: an answer is pending", record.name)),
            None => Err(format!("{}: unanswered questions cannot be verified", record.name)),
        }
    };
    for member in &members {
        if let Err(reason) = app_session::past_task_ready(member, &questions) { reasons.push(reason); }
    }
    // Include changes to an earlier member and new competing files while later members were checked.
    if reasons.is_empty() && let Some(Some(before)) = histories.get()
        && Histories::find(&root, &members).ok().as_ref() != Some(before)
    {
        return Err("Task changed during the check".into());
    }
    let after = taskfile::read(cfg)?.ok_or("Task list is unavailable")?;
    let now = after.tasks.iter().find(|task| task.id == id).ok_or("Task no longer exists")?;
    if snapshot(cfg, now, &members)?.0 != fingerprint { return Err("Task changed during the check".into()); }
    Ok(Check { fingerprint, reasons })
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
    pub(super) fn fixture(tag: &str) -> (crate::test_dir::TestDir, Config, taskfile::Task, Vec<Agent>) {
        let dir = crate::test_dir::TestDir::create(crate::test_dir::root().join(format!("past-tasks-{tag}"))).unwrap();
        let cfg = Config { home: dir.path().to_path_buf(), socket: "past-tasks-private".into(), shifu_bin: "/fixture/shifu".into(), user_statusline: None };
        let task = serde_json::from_value(serde_json::json!({"id":"t-1", "project":"/fixture/project", "name":"Same name", "created_at":1, "agents":["data"]})).unwrap();
        let member: Agent = serde_json::from_value(serde_json::json!({"name":"data", "kind":"codex", "command":"codex", "cwd":"/fixture/project", "created_at":1,
            "status":"exited", "status_since":1, "window_id":null, "pane_id":null, "session_id":"original", "last_message":null, "turn_done":false, "asleep":true})).unwrap();
        fs::create_dir(cfg.home.join("agents")).unwrap();
        fs::write(cfg.home.join("agents/data.json"), serde_json::to_vec(&member).unwrap()).unwrap();
        (dir, cfg, task, vec![member])
    }
    #[test]
    fn local_fingerprint_keeps_identity_and_detects_new_messages_without_writes() {
        let (_dir, cfg, task, members) = fixture("identity");
        let (before, reasons) = snapshot(&cfg, &task, &members).unwrap();
        assert!(reasons.is_empty());
        let same = snapshot(&cfg, &task, &members).unwrap();
        assert_eq!(same.0, before);
        fs::create_dir_all(cfg.home.join("inbox/data")).unwrap();
        let path = cfg.home.join("inbox/data/message.json");
        let text = br#"{"phase":"unknown"}"#;
        fs::write(&path, text).unwrap();
        let changed = snapshot(&cfg, &task, &members).unwrap();
        assert_ne!(changed.0, before);
        assert!(changed.1[0].contains("data: messages"));
        assert_eq!(fs::read(path).unwrap(), text);
        let mut other = cfg.clone(); other.socket = "another-mac".into();
        assert_ne!(snapshot(&other, &task, &members).unwrap().0, changed.0);
    }
    #[test]
    fn every_unresolved_delivery_phase_and_unreadable_input_protects_the_task() {
        let (_dir, cfg, task, members) = fixture("inbox");
        fs::create_dir_all(cfg.home.join("inbox/data")).unwrap();
        let path = cfg.home.join("inbox/data/message.json");
        for phase in ["queued", "delivering", "written", "unknown"] {
            fs::write(&path, format!(r#"{{"phase":"{phase}"}}"#)).unwrap();
            assert!(!snapshot(&cfg, &task, &members).unwrap().1.is_empty());
        }
        for phase in ["received", "cancelled"] {
            fs::write(&path, format!(r#"{{"phase":"{phase}"}}"#)).unwrap();
            assert!(snapshot(&cfg, &task, &members).unwrap().1.is_empty());
        }
        fs::write(&path, "{").unwrap();
        assert!(snapshot(&cfg, &task, &members).is_err());
    }
    #[test]
    fn recorded_signoff_is_separate_from_waiting_for_signoff_and_damage_is_unknown() {
        let (_dir, cfg, task, members) = fixture("signoffs");
        fs::create_dir(cfg.home.join("signoffs")).unwrap();
        let path = cfg.home.join("signoffs/t-1.jsonl");
        fs::write(&path, "{\"task_id\":\"t-1\",\"by\":\"data\",\"verdict\":\"approved\",\"at\":1,\"task\":\"Task\",\"checked\":\"Checked rows\",\"commit\":null}\n").unwrap();
        assert_eq!(snapshot(&cfg, &task, &members).unwrap().1, ["Awaiting your sign-off"]);
        fs::write(&path, "{\"task_id\":\"t-1\",\"by\":null,\"verdict\":\"approved\",\"at\":2,\"task\":\"Task\",\"checked\":\"Accepted rows\",\"commit\":null}\n").unwrap();
        assert!(snapshot(&cfg, &task, &members).unwrap().1.is_empty());
        fs::write(&path, "{broken").unwrap();
        assert!(snapshot(&cfg, &task, &members).is_err());
    }
    #[test]
    fn unreadable_state_and_symlinks_are_never_treated_as_empty() {
        use std::os::unix::fs::symlink;
        let (_dir, cfg, task, members) = fixture("unknown");
        fs::create_dir(cfg.home.join("asks")).unwrap();
        fs::write(cfg.home.join("asks/ask-you-1.json"), "{").unwrap();
        assert!(snapshot(&cfg, &task, &members).is_err());
        fs::remove_file(cfg.home.join("asks/ask-you-1.json")).unwrap();
        symlink(cfg.home.join("agents/data.json"), cfg.home.join("asks/ask-you-1.json")).unwrap();
        assert!(snapshot(&cfg, &task, &members).is_err());
    }    #[test]
    fn deliverable_gate_resolves_symlinks_and_never_launches_runnable_or_unknown_targets() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let (_dir, cfg, _, _) = fixture("deliverables");
        let document = cfg.home.join("result.csv"); fs::write(&document, "id,value\n1,2\n").unwrap();
        fs::set_permissions(&document, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(deliverable_target(document.to_str().unwrap()).unwrap().1);
        let script = cfg.home.join("run.command"); fs::write(&script, "fixture never executed").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let misleading = cfg.home.join("report.pdf"); symlink(&script, &misleading).unwrap();
        assert!(!deliverable_target(misleading.to_str().unwrap()).unwrap().1);
        let candidates = cfg.home.join("candidate.noindex"); fs::create_dir(&candidates).unwrap();
        let bundle = candidates.join("Program.app"); fs::create_dir(&bundle).unwrap();
        assert!(!deliverable_target(bundle.to_str().unwrap()).unwrap().1);
        let unknown = cfg.home.join("unknown.bin"); fs::write(&unknown, "not a recognized document").unwrap();
        assert!(!deliverable_target(unknown.to_str().unwrap()).unwrap().1);
        assert!(deliverable_target("https://example.com/document.pdf").is_err());
        assert!(deliverable_target(cfg.home.join("missing.pdf").to_str().unwrap()).is_err());
    }

}

#[cfg(test)]
mod history_tests;
