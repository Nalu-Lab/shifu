//! Reports back (#366): work one conversation hands another with `shifu tell` comes back to it when it is done, so
//! the person is not the messenger between them. The turn a told message starts is marked (`handed`); when that turn
//! finishes, its closing line is queued to the sender (`report_back`). Only a `shifu tell` from another conversation
//! counts: a turn the person starts reports nothing, a `shifu ask` has its own `shifu reply`, and a report is never a
//! told message, so it starts no report of its own. Only a Team task reports back (taskmode.rs: a Simple task, the
//! default, is Shifu as it was before), and a Team task can turn its reports off (`quiet_reports` in tasks.json).

use crate::agent::{self, Agent, Kind, Res};
use crate::inbox::{Input, SentAs};
use crate::status::Status;
use std::path::{Path, PathBuf};

/// Who handed a turn over: the sender as it was then (a name can be reused by a later conversation, so its start
/// time is kept too) and the worker's session the turn runs in.
#[derive(serde::Serialize, serde::Deserialize)]
struct Handed {
    from: String,
    from_created_at: u64,
    session_id: Option<String>,
}

/// Where a conversation's current turn keeps who handed it: a dot file, so the inbox's own scans pass over it.
fn mark(home: &Path, name: &str) -> Res<PathBuf> {
    if !agent::is_safe_name(name) {
        return Err("invalid conversation name".into());
    }
    Ok(home.join("inbox").join(name).join(".handed"))
}

/// A new turn began: whatever handed the one before is forgotten first, before anything that can fail, so a turn
/// the person starts never reports to an earlier sender.
pub fn forget(home: &Path, name: &str) -> Res<()> {
    match std::fs::remove_file(mark(home, name)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// `worker`'s new turn started with `started`, the queued message its prompt matched (none when it matched none).
/// When that was a `shifu tell` from another conversation, the sender is kept for the turn's end.
pub fn handed(home: &Path, worker: &Agent, started: Option<&Input>) -> Res<()> {
    forget(home, &worker.name)?;
    let Some(input) = started.filter(|input| input.sent_as == Some(SentAs::Tell)) else { return Ok(()) };
    let Some(from) = input.from.as_deref().filter(|from| *from != worker.name && agent::is_safe_name(from)) else { return Ok(()) };
    // The sender as it was when the message was queued; one queued before that was kept reports nothing.
    let Some(from_created_at) = input.from_created_at else { return Ok(()) };
    let path = mark(home, &worker.name)?;
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    let handed = Handed { from: from.to_string(), from_created_at, session_id: worker.session_id.clone() };
    crate::app_session::write_atomic(&path, &serde_json::to_string(&handed).map_err(|e| e.to_string())?)
}

/// What a report says: who it is from (as `shifu tell` marks it, so the record and the reader both know), then the
/// closing message of the turn.
/// At most what the queue takes (`inbox::MAX_TEXT`): a longer closing message keeps its end, where the result is.
pub fn text(name: &str, closing: Option<&str>) -> String {
    // The queue takes no control characters but new lines and tabs: CRLF and lone CRs become new lines.
    let clean = closing.map(|c| c.replace("\r\n", "\n").replace('\r', "\n").chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t').collect::<String>());
    let closing = clean.as_deref().map(str::trim).filter(|c| !c.is_empty());
    let whole = said(name, closing);
    if whole.len() <= LIMIT { return whole; }
    let Some(closing) = closing else { return whole };
    let room = LIMIT.saturating_sub(said(name, Some("… ")).len());
    let mut start = closing.len().saturating_sub(room);
    while !closing.is_char_boundary(start) { start += 1; }
    said(name, Some(&format!("… {}", &closing[start..])))
}

/// What a report may take of the queue's limit, leaving room for a prefix the queue adds.
const LIMIT: usize = crate::inbox::MAX_TEXT - 512;

fn said(name: &str, closing: Option<&str>) -> String {
    match closing {
        Some(c) => crate::trf!("（{name}转来）做完了你交代的事：{c}", "(from {name}) Done with what you handed over: {c}"),
        None => crate::trf!(
            "（{name}转来）做完了你交代的事，没留结束语；用 shifu read {name} 看它最后的输出。",
            "(from {name}) Done with what you handed over, with no closing line; see its last output with shifu read {name}.",
        ),
    }
}

/// `finished`'s turn just ended, with `closing` as this Stop's own closing message (none when it gave none). If a
/// `shifu tell` from another conversation started that turn, the closing message goes back to that same
/// conversation, queued like any message. Returns the sender told.
pub fn report_back(home: &Path, finished: &Agent, closing: Option<&str>) -> Res<Option<String>> {
    let name = finished.name.as_str();
    let path = mark(home, name)?;
    let Ok(text_saved) = std::fs::read_to_string(&path) else { return Ok(None) };
    // Once: a later Stop of the same turn reports nothing again.
    forget(home, name)?;
    let Ok(handed) = serde_json::from_str::<Handed>(&text_saved) else { return Ok(None) };
    // The turn it was handed in: the same session of this conversation.
    if handed.session_id != finished.session_id || handed.from == name {
        return Ok(None);
    }
    // Reports off for its task, or no telling whether they are: nothing goes.
    if quiet(home, name) != Some(false) {
        return Ok(None);
    }
    // The same conversation that sent it, not a later one given its name.
    let Some(sender) = load(home, &handed.from).filter(|s| s.created_at == handed.from_created_at) else { return Ok(None) };
    // Only a conversation whose input box the queue can check takes a queued message, and only while it is there.
    if !matches!(sender.kind, Kind::Claude | Kind::Codex) || !matches!(sender.status, Status::Running | Status::Idle | Status::NeedsReply) {
        return Ok(None);
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let id = format!("report-{}-{stamp}", std::process::id());
    crate::inbox::enqueue_sent(home, &sender, &id, &text(name, closing), Some(name), SentAs::Report, None, None)?;
    Ok(Some(handed.from))
}

/// A conversation's record under `home` (the hook's home is the app's), none when it is gone or unreadable.
pub(crate) fn load(home: &Path, name: &str) -> Option<Agent> {
    let text = std::fs::read_to_string(home.join("agents").join(format!("{name}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whether `name` reports nothing back: `Some(false)` only when it is in a Team task that did not turn reports
/// off; `Some(true)` in a Simple task, outside any task, or with no task file at all; `None` when the file or the
/// task's switch cannot be read. Read loosely, so another task's entry cannot make this one's unreadable.
/// The hook asks the same before telling a lead that a conversation joined, and for what the start notes promise.
pub(crate) fn quiet(home: &Path, name: &str) -> Option<bool> {
    let text = match crate::app_session::read_optional_text(&home.join("tasks.json")) {
        Ok(None) => return Some(true),
        Ok(Some(text)) => text,
        Err(_) => return None,
    };
    let file: serde_json::Value = serde_json::from_str(&text).ok()?;
    let (mut quiet, mut team) = (false, false);
    for task in file.get("tasks")?.as_array()? {
        let member = task.get("agents").and_then(|a| a.as_array()).is_some_and(|a| a.iter().any(|m| m.as_str() == Some(name)));
        if !member { continue; }
        // Only a Team task reports back by itself; Simple is Shifu as before (taskmode.rs).
        if !crate::taskmode::is_team_in(home, task) {
            quiet = true;
            continue;
        }
        team = true;
        match task.get("quiet_reports") {
            None => {}
            Some(serde_json::Value::Bool(b)) => quiet |= b,
            Some(_) => return None,
        }
    }
    Some(quiet || !team)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str, kind: Kind, status: Status, created_at: u64) -> Agent {
        Agent {
            name: name.to_string(), kind, command: kind.as_str().to_string(), cwd: "/w".to_string(), created_at,
            status, status_since: 1, window_id: None, pane_id: Some("%1".to_string()), session_id: Some(format!("s-{name}")),
            last_message: None, waiting_for: None, approval: None, model: None, effort: None,
            label: None, turn_done: false, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
        }
    }

    fn sent(from: Option<&str>, id: &str, sent_as: Option<SentAs>) -> Input {
        let mut input: Input = serde_json::from_value(serde_json::json!({
            "id": id, "agent": "worker", "pane": "%1", "cwd": "/w", "agent_created_at": 1, "created_at": 1,
            "text": "do it", "phase": "received",
        })).unwrap();
        input.from = from.map(str::to_string);
        input.sent_as = sent_as;
        input.from_created_at = from.map(|_| 5);
        input
    }

    struct Home(PathBuf);
    impl Drop for Home {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    impl Home {
        fn new(tag: &str) -> Home {
            let root = crate::test_common::test_dir::root().join(format!("shifu-report-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("agents")).unwrap();
            // Both in a Team task, which reports back (taskmode.rs).
            std::fs::write(root.join("tasks.json"), r#"{"tasks":[{"id":"t","mode":"team","agents":["lead","worker"]}]}"#).unwrap();
            Home(root)
        }
        fn save(&self, a: &Agent) {
            std::fs::write(self.0.join("agents").join(format!("{}.json", a.name)), serde_json::to_string(a).unwrap()).unwrap();
        }
        fn reports(&self) -> Vec<serde_json::Value> {
            std::fs::read_dir(self.0.join("inbox/lead")).map(|d| d.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap()).collect()).unwrap_or_default()
        }
    }

    const TELL: Option<SentAs> = Some(SentAs::Tell);

    #[test]
    fn a_told_turn_reports_its_own_closing_message_back_once() {
        let home = Home::new("once");
        home.save(&agent("lead", Kind::Claude, Status::Running, 5));
        let worker = agent("worker", Kind::Codex, Status::NeedsReply, 7);
        // A queued tell with an id the caller chose still counts: it is the kind that does, not the id.
        handed(&home.0, &worker, Some(&sent(Some("lead"), "my-own-id", TELL))).unwrap();
        assert_eq!(report_back(&home.0, &worker, Some("Fixed both issues; tests pass.")).unwrap().as_deref(), Some("lead"));
        assert_eq!(report_back(&home.0, &worker, Some("again")).unwrap(), None, "once per turn");
        let reports = home.reports();
        assert_eq!(reports.len(), 1);
        assert_eq!((&reports[0]["from"], &reports[0]["sent_as"]), (&serde_json::json!("worker"), &serde_json::json!("report")));
        assert!(reports[0]["text"].as_str().unwrap().ends_with("Fixed both issues; tests pass."));
        // A Stop without a closing message says so; it never quotes an earlier turn's.
        let earlier = Agent { last_message: Some("an earlier turn's result".into()), ..worker.clone() };
        handed(&home.0, &earlier, Some(&sent(Some("lead"), "tell-2", TELL))).unwrap();
        report_back(&home.0, &earlier, None).unwrap();
        let texts: Vec<String> = home.reports().iter().map(|r| r["text"].as_str().unwrap().to_string()).collect();
        assert!(texts.iter().any(|t| t.contains("shifu read worker")) && !texts.iter().any(|t| t.contains("earlier turn")), "{texts:?}");
    }

    #[test]
    fn nothing_reports_that_was_not_a_tell_from_this_sender_in_this_turn() {
        let home = Home::new("never");
        home.save(&agent("lead", Kind::Claude, Status::Running, 5));
        let worker = agent("worker", Kind::Codex, Status::NeedsReply, 7);
        // The person's own prompt, an ask (whatever its id), a report, an older message without a kind, one from
        // nobody or from itself.
        for started in [None, Some(sent(Some("lead"), "tell-1", Some(SentAs::Ask))), Some(sent(Some("lead"), "tell-2", Some(SentAs::Report))),
            Some(sent(Some("lead"), "tell-3", None)), Some(sent(None, "tell-4", TELL)), Some(sent(Some("worker"), "tell-5", TELL))] {
            handed(&home.0, &worker, started.as_ref()).unwrap();
            assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap(), None);
        }
        // A newer turn: the earlier handover is gone even when the new one's receipt never comes.
        handed(&home.0, &worker, Some(&sent(Some("lead"), "tell-6", TELL))).unwrap();
        forget(&home.0, "worker").unwrap();
        assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap(), None);
        // Another session of the worker (it was restarted meanwhile).
        handed(&home.0, &worker, Some(&sent(Some("lead"), "tell-7", TELL))).unwrap();
        let restarted = Agent { session_id: Some("s-other".into()), ..worker.clone() };
        assert_eq!(report_back(&home.0, &restarted, Some("done")).unwrap(), None);
        // The sender's name now belongs to a later conversation: given before the turn began, or after.
        home.save(&agent("lead", Kind::Claude, Status::Running, 99));
        handed(&home.0, &worker, Some(&sent(Some("lead"), "tell-8", TELL))).unwrap();
        assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap(), None);
        home.save(&agent("lead", Kind::Claude, Status::Running, 5));
        handed(&home.0, &worker, Some(&sent(Some("lead"), "tell-8b", TELL))).unwrap();
        home.save(&agent("lead", Kind::Claude, Status::Running, 99));
        assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap(), None);
        // A message queued before the sender's start time was kept.
        home.save(&agent("lead", Kind::Claude, Status::Running, 5));
        let older = Input { from_created_at: None, ..sent(Some("lead"), "tell-8c", TELL) };
        handed(&home.0, &worker, Some(&older)).unwrap();
        assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap(), None);
        // A sender that has ended cannot take it.
        home.save(&agent("lead", Kind::Claude, Status::Exited, 5));
        handed(&home.0, &worker, Some(&sent(Some("lead"), "tell-9", TELL))).unwrap();
        home.save(&agent("lead", Kind::Claude, Status::Exited, 5));
        assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap(), None);
        assert!(home.reports().is_empty());
    }

    #[test]
    fn reports_switched_off_or_unreadable_send_nothing() {
        let home = Home::new("quiet");
        home.save(&agent("lead", Kind::Claude, Status::Running, 5));
        let worker = agent("worker", Kind::Codex, Status::NeedsReply, 7);
        let tasks = home.0.join("tasks.json");
        let mine = r#"{"id":"t","project":"/w","name":"t","created_at":1,"mode":"team","agents":["lead","worker"],"quiet_reports":true}"#;
        for file in [
            format!(r#"{{"tasks":[{mine}]}}"#),
            // Another task's broken entry does not unlock this one.
            format!(r#"{{"tasks":[{mine},{{"id":"u","agents":null}}]}}"#),
            // Unreadable: no telling, so nothing goes.
            "{not json".to_string(),
            r#"{"tasks":[{"id":"t","mode":"team","agents":["worker"],"quiet_reports":"yes"}]}"#.to_string(),
            r#"{"tasks":[{"id":"t","mode":"team","agents":["worker"],"quiet_reports":null}]}"#.to_string(),
            // Simple mode (no mode recorded, as every task before Team mode existed, or "simple"): as before
            // reports back existed, nothing goes by itself.
            r#"{"tasks":[{"id":"t","agents":["lead","worker"]}]}"#.to_string(),
            r#"{"tasks":[{"id":"t","mode":"simple","agents":["lead","worker"]}]}"#.to_string(),
            // In no task, or no task file at all.
            r#"{"tasks":[{"id":"u","mode":"team","agents":["lead"]}]}"#.to_string(),
            // A pinned role's or resident bot's task is Simple whatever it says (taskmode.rs).
            format!(r#"{{"tasks":[{{"id":"t","mode":"team","project":"{}","agents":["lead","worker"]}}]}}"#, home.0.join("pm").display()),
            format!(r#"{{"tasks":[{{"id":"t","mode":"team","project":"{}","agents":["lead","worker"]}}]}}"#, home.0.join("bots/cat").display()),
        ] {
            std::fs::write(&tasks, &file).unwrap();
            handed(&home.0, &worker, Some(&sent(Some("lead"), "tell-1", TELL))).unwrap();
            assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap(), None, "{file}");
        }
        std::fs::remove_file(&tasks).unwrap();
        handed(&home.0, &worker, Some(&sent(Some("lead"), "tell-0", TELL))).unwrap();
        assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap(), None, "no task file");
        // A Team task with reports switched on (or never set): it goes.
        std::fs::write(&tasks, r#"{"tasks":[{"id":"t","mode":"team","agents":["lead","worker"]},{"id":"u","agents":null}]}"#).unwrap();
        handed(&home.0, &worker, Some(&sent(Some("lead"), "tell-2", TELL))).unwrap();
        assert_eq!(report_back(&home.0, &worker, Some("done")).unwrap().as_deref(), Some("lead"));
    }

    #[test]
    fn a_report_names_its_sender_the_way_tell_does() {
        let said = text("worker", Some(" Done.\n"));
        assert!(said == "(from worker) Done with what you handed over: Done." || said == "（worker转来）做完了你交代的事：Done.", "{said}");
        assert!(text("worker", None).contains("shifu read worker"));
        // A closing message longer than the queue takes keeps its end, within the limit, on a character boundary.
        let long = format!("{}\nVerdict: ready", "汉字 and words ".repeat(2000));
        let said = text("worker", Some(&long));
        assert!(said.len() <= crate::inbox::MAX_TEXT && said.ends_with("Verdict: ready"), "{}", said.len());
        // Windows line ends and stray control characters would make the queue refuse it.
        assert!(text("worker", Some("First line\r\nFinal verdict\u{7}")).ends_with("First line\nFinal verdict"));
    }
}
