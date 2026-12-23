//! Sidebar membership shared by the desktop and local CLI.
use crate::app_session::{Config, write_atomic};
use crate::agent::Res;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Lock a stable sibling because the JSON file is atomically replaced on every write. Hidden, so that it never
/// counts as an earlier version's use of the home (`launch::used_before`).
pub fn lock(cfg: &Config) -> Res<std::fs::File> {
    std::fs::create_dir_all(&cfg.home).map_err(|e| e.to_string())?;
    let path = cfg.home.join(".tasks.lock");
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    file.lock().map_err(|e| format!("lock {}: {e}", path.display()))?;
    Ok(file)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    /// Absolute project folder; the default working directory, independent of membership.
    pub project: String,
    pub name: String,
    /// The name was made by the app (empty name at creation, or a folder name from the migration), so the
    /// frontend shows the first agent's topic instead. Renaming it by hand turns this off.
    /// Old files have no such field; serde's default for a bool would be false, so it says `true` itself.
    #[serde(default = "yes")]
    pub auto_name: bool,
    pub created_at: u64,
    #[serde(default)]
    pub agents: Vec<String>,
    /// Made by the setup checklist for an install or sign-in terminal (`Tasks::create_setup`), in the home folder,
    /// not by the user for their work: the first-run guide does not count it and New Task does not start there
    /// (#313). A task the user makes in the same folder is theirs as usual.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup: bool,
    /// Its conversations do not report back by themselves when they finish work another one handed them with
    /// `shifu tell` (#366, `crate::report`), and its lead is not told when a conversation joins. A task made from
    /// now on starts quiet (`NEW_TASK_QUIET`, #393), written out as `true`; the person turns reports on from the
    /// team bar. A task with no such field was made before that and keeps reporting, as it did (`false` is not
    /// written, so turning reports on for a new task reads the same as an old task).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet_reports: bool,
    /// `"team"` turns on the team features (`crate::taskmode`); none, or anything else, is Simple. A string, not an
    /// enum, so a mode a later version adds cannot make this file unreadable to an earlier one.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::taskmode::loose")]
    pub mode: Option<String>,
}

impl Task {
    /// Whether the task works as a team (`crate::taskmode`).
    pub fn is_team(&self) -> bool {
        crate::taskmode::is_team_mode(self.mode.as_deref())
    }
}

/// The mode a new task in `project` starts in: Team when the person chose that as the default (`task_mode` in the
/// settings.json of the home the task list is in), except in a pinned role's or resident bot's folder.
pub fn new_task_mode(cfg: &Config, project: &str) -> Option<String> {
    if crate::taskmode::is_own_dir(&cfg.home, project) { return None; }
    crate::launch::team_by_default_in(&cfg.home.join("settings.json")).then(|| crate::taskmode::TEAM.to_string())
}

/// What `quiet_reports` a task starts with: reports back are off until the person turns them on (#393). Every place
/// that makes a task uses this, so a task made by the app, the CLI or a placement starts the same way.
pub const NEW_TASK_QUIET: bool = true;

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskFile {
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    /// The sidebar's dragged order of project folders, by path. The display sorts by it first; folders it does not
    /// name keep the newest-first default, so an old file without it looks exactly as before.
    #[serde(default)]
    pub project_order: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub task_order: BTreeMap<String, Vec<String>>,
    /// The sidebar's dragged order of a task's conversations, by task id. Tasks it does not name keep the
    /// status-first default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agent_order: BTreeMap<String, Vec<String>>,
    /// CLI placements awaiting the desktop dock, by conversation. The latest destination wins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pending_cli_tabs: BTreeMap<String, String>,
    /// Set by every write of a desktop app that takes `lock` and ends on Delete Task only what the person confirmed.
    /// An older app rewrites the file without it (and without that lock), so the CLI places or creates tasks only
    /// while it is there (`placement::require_desktop`): a running older app can neither overwrite such a change nor
    /// end a conversation the CLI moved into a task it is deleting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desktop_shares_lock: bool,
}

/// `t-<ms>`, bumped until it is not taken.
pub fn unique_id(tasks: &[Task], mut now_ms: u64) -> String {
    loop {
        let id = format!("t-{now_ms}");
        if !tasks.iter().any(|t| t.id == id) {
            return id;
        }
        now_ms += 1;
    }
}

/// Gives a task a name by hand: trimmed, never empty, and no longer the app's own (`auto_name` off). Returns the name
/// it had. The one place a rename is made, for the app's menu and `shifu task rename`; the caller holds `lock` and
/// writes the file.
pub fn rename_task(file: &mut TaskFile, task_id: &str, name: &str) -> Res<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("task name is empty".to_string());
    }
    let task = file.tasks.iter_mut().find(|t| t.id == task_id).ok_or_else(|| format!("no task {task_id}"))?;
    task.auto_name = false;
    Ok(std::mem::replace(&mut task.name, name.to_string()))
}

/// Moves an agent (by its session name) into `to_id`: it belongs to exactly one task afterwards, and an agent
/// that belonged to no task is adopted too. `current` stays put — which task's layout is on screen is a view,
/// not ownership (APP-SPEC-B1). Dragging onto its own task is a no-op.
pub fn move_agent_file(mut file: TaskFile, name: &str, to_id: &str) -> TaskFile {
    if name.is_empty() || !file.tasks.iter().any(|t| t.id == to_id) {
        return file;
    }
    let owner = file.tasks.iter().find(|t| t.agents.iter().any(|a| a == name)).map(|t| t.id.clone());
    if owner.as_deref() == Some(to_id) {
        return file;
    }
    file.pending_cli_tabs.remove(name);
    for t in &mut file.tasks {
        t.agents.retain(|a| a != name);
    }
    file.tasks.iter_mut().find(|t| t.id == to_id).expect("target was checked").agents.push(name.to_string());
    file
}

pub fn file_path(cfg: &Config) -> std::path::PathBuf {
    cfg.home.join("tasks.json")
}

pub fn read(cfg: &Config) -> Res<Option<TaskFile>> {
    let path = file_path(cfg);
    let Some(text) = crate::app_session::read_optional_text(&path)
        .map_err(|e| format!("read {} failed: {e}", path.display()))? else { return Ok(None) };
    let mut file: TaskFile = serde_json::from_str(&text).map_err(|e| format!("{} is not valid: {e}", path.display()))?;
    // A pinned role's or resident bot's task is Simple (`crate::taskmode`): a "team" stored there reads as no mode,
    // so the window and every command here treat it as Simple too.
    for task in &mut file.tasks {
        if crate::taskmode::is_own_dir(&cfg.home, &task.project) { task.mode = None; }
    }
    Ok(Some(file))
}

pub fn write(cfg: &Config, file: &TaskFile) -> Res<()> {
    let text = serde_json::to_string_pretty(file).map_err(|e| format!("encode tasks failed: {e}"))?;
    write_atomic(&file_path(cfg), &text)
}

/// Takes a conversation off its task and out of the saved orders, with a tab asked for it (`pending_cli_tabs`) that
/// has not opened yet.
pub fn forget_agent(mut file: TaskFile, name: &str) -> TaskFile {
    for order in file.agent_order.values_mut() {
        order.retain(|a| a != name);
    }
    for t in &mut file.tasks {
        t.agents.retain(|a| a != name);
    }
    file.pending_cli_tabs.remove(name);
    file
}

/// Ends one conversation and takes its name off its task: the app's End and `shifu end` (#548). `end` ends it, while
/// the task list is locked; when it refuses, nothing is written. `desktop`: the app writes, which marks the list as
/// its own (`TaskFile::desktop_shares_lock`); a CLI write leaves that mark as it is.
pub fn end_agent<T>(cfg: &Config, name: &str, desktop: bool, end: impl FnOnce() -> Res<T>) -> Res<(TaskFile, T)> {
    crate::agent::check_name(name)?;
    let _held = lock(cfg)?;
    let ended = end()?;
    let mut file = forget_agent(read(cfg)?.unwrap_or_default(), name);
    file.desktop_shares_lock |= desktop;
    write(cfg, &file)?;
    Ok((file, ended))
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn canonical_dir(path: &str) -> Res<String> {
    let dir = Path::new(path).canonicalize().map_err(|e| format!("directory {path} unusable: {e}"))?;
    if !dir.is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }
    Ok(dir.to_string_lossy().to_string())
}

#[cfg(test)]
mod rename_tests {
    use super::*;

    fn task(id: &str, name: &str) -> Task {
        Task { id: id.into(), project: "/p".into(), name: name.into(), auto_name: true, created_at: 1, agents: vec![],
               setup: false, quiet_reports: false, mode: None }
    }

    #[test]
    fn rename_trims_clears_auto_name_and_touches_one_task() {
        let mut file = TaskFile { tasks: vec![task("a", ""), task("b", "B")], ..Default::default() };
        assert_eq!(rename_task(&mut file, "a", "  New ").unwrap(), "");
        assert_eq!((file.tasks[0].name.as_str(), file.tasks[0].auto_name), ("New", false));
        assert_eq!(file.tasks[1], task("b", "B"));
    }

    #[test]
    fn rename_refuses_an_empty_name_and_an_unknown_id_and_changes_nothing() {
        let mut file = TaskFile { tasks: vec![task("a", "A")], ..Default::default() };
        let before = file.clone();
        assert!(rename_task(&mut file, "a", "  ").is_err());
        assert!(rename_task(&mut file, "zz", "X").is_err());
        assert_eq!(file, before);
    }
}
