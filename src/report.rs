//! Reports back (#366): work one conversation hands another with `shifu tell` comes back to it when it is done, so
//! the person is not the messenger between them. The turn a told message starts is marked (`handed`); when that turn
//! finishes, its closing line is queued to the sender (`report_back`). Only a `shifu tell` from another conversation
//! counts: a turn the person starts reports nothing, a `shifu ask` has its own `shifu reply`, and a report is never a
//! told message, so it starts no report of its own. A task can turn its reports off (`quiet_reports` in tasks.json).

use crate::agent::{self, Agent, Kind, Res};
use crate::status::Status;
use crate::inbox::Input;
use std::path::{Path, PathBuf};

/// Where a conversation's current turn keeps who handed it: a dot file, so the inbox's own scans pass over it.
fn mark(home: &Path, name: &str) -> Res<PathBuf> {
    if !agent::is_safe_name(name) {
        return Err("invalid conversation name".into());
    }
    Ok(home.join("inbox").join(name).join(".handed"))
}

/// The person or another conversation started `name`'s new turn with `started`, the queued message the turn's prompt
/// matched (none when it matched none). Remembers the sender when it was a `shifu tell` from another conversation,
/// and forgets any earlier one otherwise.
pub fn handed(home: &Path, name: &str, started: Option<&Input>) -> Res<()> {
    let path = mark(home, name)?;
    let sender = started
        .filter(|input| input.id.starts_with("tell-"))
        .and_then(|input| input.from.as_deref())
        .filter(|from| *from != name && agent::is_safe_name(from));
    match sender {
        Some(from) => {
            if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
            std::fs::write(&path, from).map_err(|e| e.to_string())
        }
        None => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    }
}

/// What a report says: who it is from (as `shifu tell` marks it, so the record and the reader both know), then the
/// closing line of the turn.
pub fn text(name: &str, closing: Option<&str>) -> String {
    let closing = closing.map(str::trim).filter(|c| !c.is_empty());
    match closing {
        Some(c) => crate::trf!("（{name}转来）做完了你交代的事：{c}", "(from {name}) Done with what you handed over: {c}"),
        None => crate::trf!(
            "（{name}转来）做完了你交代的事，没留结束语；用 shifu read {name} 看它最后的输出。",
            "(from {name}) Done with what you handed over, with no closing line; see its last output with shifu read {name}.",
        ),
    }
}

/// `name`'s turn just finished (`finished` is its record after the Stop). If a `shifu tell` from another conversation
/// started it, the closing line goes back to that conversation, queued like any message. Returns the sender told.
pub fn report_back(home: &Path, name: &str, finished: &Agent) -> Res<Option<String>> {
    let path = mark(home, name)?;
    let Ok(from) = std::fs::read_to_string(&path) else { return Ok(None) };
    // Once: a later Stop of the same turn reports nothing again.
    let _ = std::fs::remove_file(&path);
    let from = from.trim().to_string();
    if !agent::is_safe_name(&from) || from == name || quiet(home, name) {
        return Ok(None);
    }
    let Some(sender) = load(home, &from) else { return Ok(None) };
    // Only a conversation whose input box the queue can check takes a queued message, and only while it is there.
    if !matches!(sender.kind, Kind::Claude | Kind::Codex) || !matches!(sender.status, Status::Running | Status::Idle | Status::NeedsReply) {
        return Ok(None);
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let id = format!("report-{}-{stamp}", std::process::id());
    crate::inbox::enqueue_from(home, &sender, &id, &text(name, finished.last_message.as_deref()), Some(name), None, None)?;
    Ok(Some(from))
}

/// A conversation's record under `home` (the hook's home is the app's), none when it is gone or unreadable.
fn load(home: &Path, name: &str) -> Option<Agent> {
    let text = std::fs::read_to_string(home.join("agents").join(format!("{name}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

/// The task `name` belongs to turned reports off.
fn quiet(home: &Path, name: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct File { #[serde(default)] tasks: Vec<Task> }
    #[derive(serde::Deserialize)]
    struct Task { #[serde(default)] agents: Vec<String>, #[serde(default)] quiet_reports: bool }
    let Ok(Some(text)) = crate::app_session::read_optional_text(&home.join("tasks.json")) else { return false };
    let Ok(file) = serde_json::from_str::<File>(&text) else { return false };
    file.tasks.iter().any(|t| t.quiet_reports && t.agents.iter().any(|a| a == name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str, kind: Kind, status: Status) -> Agent {
        Agent {
            name: name.to_string(), kind, command: kind.as_str().to_string(), cwd: "/w".to_string(), created_at: 1,
            status, status_since: 1, window_id: None, pane_id: Some("%1".to_string()), session_id: Some(format!("s-{name}")),
            last_message: None, waiting_for: None, approval: None, model: None, effort: None,
            label: None, turn_done: false, prompted: None, asleep: false, rev: 0,
        }
    }

    fn told(from: Option<&str>, id: &str) -> Input {
        let mut input: Input = serde_json::from_value(serde_json::json!({
            "id": id, "agent": "worker", "pane": "%1", "cwd": "/w", "agent_created_at": 1, "created_at": 1,
            "text": "do it", "phase": "received",
        })).unwrap();
        input.from = from.map(str::to_string);
        input
    }

    #[test]
    fn a_told_turn_reports_its_closing_line_back_once_and_nothing_else_does() {
        let root = std::env::temp_dir().join(format!("shifu-report-{}", std::process::id()));
        let home = root.as_path();
        let save = |a: &Agent| {
            std::fs::create_dir_all(home.join("agents")).unwrap();
            std::fs::write(home.join("agents").join(format!("{}.json", a.name)), serde_json::to_string(a).unwrap()).unwrap();
        };
        save(&agent("lead", Kind::Claude, Status::Running));
        let mut worker = agent("worker", Kind::Codex, Status::NeedsReply);
        worker.last_message = Some("Fixed both issues; tests pass.".into());

        handed(home, "worker", Some(&told(Some("lead"), "tell-1-2"))).unwrap();
        assert_eq!(report_back(home, "worker", &worker).unwrap().as_deref(), Some("lead"));
        assert_eq!(report_back(home, "worker", &worker).unwrap(), None, "once per turn");
        let queued: Vec<serde_json::Value> = std::fs::read_dir(home.join("inbox/lead")).unwrap().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap()).collect();
        assert_eq!(queued.len(), 1);
        assert!(queued[0]["id"].as_str().unwrap().starts_with("report-"));
        assert_eq!(queued[0]["from"], "worker");
        assert!(queued[0]["text"].as_str().unwrap().contains("Fixed both issues; tests pass."));

        // The person's own prompt, an ask, a message from nobody or from itself: no report.
        for started in [None, Some(told(Some("lead"), "ask-1-2")), Some(told(None, "tell-1-3")), Some(told(Some("worker"), "tell-1-4"))] {
            handed(home, "worker", started.as_ref()).unwrap();
            assert_eq!(report_back(home, "worker", &worker).unwrap(), None);
        }
        // A newer turn the person started forgets the sender of an older one.
        handed(home, "worker", Some(&told(Some("lead"), "tell-1-5"))).unwrap();
        handed(home, "worker", None).unwrap();
        assert_eq!(report_back(home, "worker", &worker).unwrap(), None);

        // A task that turned reports off.
        std::fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t","project":"/w","name":"t","created_at":1,"agents":["lead","worker"],"quiet_reports":true}]}"#).unwrap();
        handed(home, "worker", Some(&told(Some("lead"), "tell-1-6"))).unwrap();
        assert_eq!(report_back(home, "worker", &worker).unwrap(), None);
        std::fs::remove_file(home.join("tasks.json")).unwrap();

        // A sender that has ended cannot take it.
        save(&agent("lead", Kind::Claude, Status::Exited));
        handed(home, "worker", Some(&told(Some("lead"), "tell-1-7"))).unwrap();
        assert_eq!(report_back(home, "worker", &worker).unwrap(), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_report_names_its_sender_the_way_tell_does() {
        let said = text("worker", Some(" Done.\n"));
        assert!(said == "(from worker) Done with what you handed over: Done." || said == "（worker转来）做完了你交代的事：Done.", "{said}");
        assert!(text("worker", None).contains("shifu read worker"));
    }
}
