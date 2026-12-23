//! Desktop task operations. Membership is shared with the CLI, independently of agent working directories.
pub use shifu::taskfile::{Task, TaskFile, read, file_path};

/// Every desktop write marks the file as this app's (`TaskFile::desktop_shares_lock`), so the CLI places
/// conversations only while no older app has rewritten it since.
pub fn write(cfg: &Config, file: &TaskFile) -> Res<()> {
    let mut file = file.clone();
    file.desktop_shares_lock = true;
    shifu::taskfile::write(cfg, &file)
}

/// At start: mark the task list as this app's at once, not only at its first change (`write`).
pub fn mark_shared(cfg: &Config) -> Res<()> {
    let _held = lock(cfg)?;
    let file = read(cfg)?.unwrap_or_default();
    if !file.desktop_shares_lock { write(cfg, &file)?; }
    Ok(())
}
use shifu::taskfile::{canonical_dir, move_agent_file, new_task_mode, now_ms, unique_id, lock, NEW_TASK_QUIET};
use crate::config::Config;
use crate::{layout, session};
use serde::Serialize;
use shifu::agent::{self, Res};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `file` with the tasks that are not in `before` (just made) given `mode()`, read only when there are any.
fn with_mode(mut file: TaskFile, before: &[String], cfg: &Config) -> TaskFile {
    let made = file.tasks.iter_mut().filter(|t| !before.contains(&t.id) && !t.setup);
    for task in made { task.mode = new_task_mode(cfg, &task.project); }
    file
}

/// Model and effort picked for a new agent; `None` leaves each to the CLI's default.
#[derive(Clone, Copy, Default)]
pub struct Pick<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
}

/// What the frontend gets after a change, plus the name of the agent the change started (if any).
#[derive(Serialize)]
pub struct Changed {
    pub file: TaskFile,
    pub agent: Option<String>,
}

/// An agent as far as grouping is concerned.
pub struct AgentRef {
    pub name: String,
    pub cwd: String,
    pub created_at: u64,
}

fn dir_name(path: &str) -> String {
    Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path).to_string()
}

fn newest<'a>(tasks: impl Iterator<Item = &'a Task>) -> Option<&'a Task> {
    tasks.max_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)))
}

/// Puts every agent that is in no task into one: the project's newest task, or a new task named after the folder.
/// A task the setup checklist made (`setup`) never takes one: a conversation started in that folder (`shifu new` in
/// Home) is the user's work and gets a task of its own, shown with their projects (#313).
/// With an empty `file` this is the A1 migration (one task per folder). Also repairs a `current` that points nowhere.
pub fn adopt_orphans(mut file: TaskFile, agents: &[AgentRef], now_ms: u64) -> TaskFile {
    let mut orphans: Vec<&AgentRef> =
        agents.iter().filter(|a| !file.tasks.iter().any(|t| t.agents.contains(&a.name))).collect();
    // Oldest first, so a folder's task is born at its oldest agent and later ones join it.
    orphans.sort_by(|a, b| (a.created_at, &a.name).cmp(&(b.created_at, &b.name)));
    for a in orphans {
        let home = newest(file.tasks.iter().filter(|t| t.project == a.cwd && !t.setup)).map(|t| t.id.clone());
        match home.and_then(|id| file.tasks.iter_mut().find(|t| t.id == id)) {
            Some(task) => task.agents.push(a.name.clone()),
            None => {
                let id = unique_id(&file.tasks, now_ms);
                file.tasks.push(Task {
                    id,
                    project: a.cwd.clone(),
                    name: dir_name(&a.cwd),
                    auto_name: true,
                    created_at: a.created_at,
                    agents: vec![a.name.clone()],
                    setup: false, quiet_reports: NEW_TASK_QUIET, mode: None,
                });
            }
        }
    }
    if file.current.as_ref().is_none_or(|c| !file.tasks.iter().any(|t| &t.id == c)) {
        file.current = newest(file.tasks.iter()).map(|t| t.id.clone());
    }
    file
}

/// Mends names that point at the wrong agent. An agent's record can be deleted outside the app (`shifu act close`
/// in one of its sessions, say) while a task still lists its name; a later agent could then get the same name and
/// belong to two tasks (11-21: claude-Workspace-10 in both LLL and Nalu Lab). `gone(name)` says the record no
/// longer exists: such names are dropped. A name still in several tasks stays only in the newest task made no
/// later than its agent (the one it was created into or added to), else in the newest task.
pub fn repair_names(mut file: TaskFile, agents: &[AgentRef], gone: impl Fn(&str) -> bool) -> TaskFile {
    for t in &mut file.tasks {
        t.agents.retain(|name| !gone(name));
    }
    for a in agents {
        let owners: Vec<&Task> = file.tasks.iter().filter(|t| t.agents.contains(&a.name)).collect();
        if owners.len() < 2 {
            continue;
        }
        let keep = newest(owners.iter().copied().filter(|t| t.created_at <= a.created_at))
            .or_else(|| newest(owners.iter().copied()))
            .map(|t| t.id.clone());
        for t in &mut file.tasks {
            if Some(&t.id) != keep.as_ref() {
                t.agents.retain(|name| name != &a.name);
            }
        }
    }
    file.pending_cli_tabs.retain(|name, id| file.tasks.iter().any(|t| t.id == *id && t.agents.contains(name)));
    for (task_id, order) in file.agent_order.iter_mut() {
        if let Some(task) = file.tasks.iter().find(|t| &t.id == task_id) {
            order.retain(|name| task.agents.contains(name));
        }
    }
    file
}

/// "任务 N" ("Task N" in English), N = the project's task count plus one.
pub fn default_name(file: &TaskFile, project: &str) -> String {
    crate::trf!("任务 {}", "Task {}", file.tasks.iter().filter(|t| t.project == project).count() + 1)
}

/// Drops the task. When it was the current one, the newest task of the same project takes over, else the newest
/// task anywhere, else nothing.
pub fn remove_task(mut file: TaskFile, id: &str) -> TaskFile {
    let Some(gone) = file.tasks.iter().find(|t| t.id == id).cloned() else { return file };
    file.tasks.retain(|t| t.id != id);
    if let Some(order) = file.task_order.get_mut(&gone.project) {
        order.retain(|task_id| task_id != id);
        if order.is_empty() {
            file.task_order.remove(&gone.project);
        }
    }
    file.agent_order.remove(id);
    if file.current.as_deref() == Some(id) {
        let next = newest(file.tasks.iter().filter(|t| t.project == gone.project)).or_else(|| newest(file.tasks.iter()));
        file.current = next.map(|t| t.id.clone());
    }
    file
}

/// A task in `project` named after its folder, holding `agent`, which leaves every other task.
pub fn new_task_with_agent(mut file: TaskFile, project: &str, agent: &str, now_ms: u64, now_secs: u64) -> TaskFile {
    for t in &mut file.tasks {
        t.agents.retain(|a| a != agent);
    }
    let name = Path::new(project).file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| !n.is_empty());
    let (name, auto_name) = match name {
        Some(n) => (n, false),
        None => (default_name(&file, project), true),
    };
    let id = unique_id(&file.tasks, now_ms);
    file.tasks.push(Task { id, project: project.to_string(), name, auto_name, created_at: now_secs, agents: vec![agent.to_string()], setup: false, quiet_reports: NEW_TASK_QUIET, mode: None });
    file
}

/// Stores the order the sidebar was dragged into. The frontend sends the whole displayed order, so nothing here has
/// to reconstruct it: paths that are no project of any task are dropped, repeats collapse to their first place, and
/// folders left out keep the newest-first default. No task, agent or layout is touched.
pub fn project_order_file(mut file: TaskFile, paths: &[String]) -> TaskFile {
    let mut order: Vec<String> = Vec::new();
    for path in paths {
        if file.tasks.iter().any(|t| &t.project == path) && !order.iter().any(|p| p == path) {
            order.push(path.clone());
        }
    }
    file.project_order = order;
    file
}

fn task_order_file(mut file: TaskFile, project: &str, ids: &[String]) -> TaskFile {
    let mut order = Vec::new();
    for id in ids {
        if file.tasks.iter().any(|t| t.project == project && &t.id == id) && !order.contains(id) {
            order.push(id.clone());
        }
    }
    if order.is_empty() {
        file.task_order.remove(project);
    } else {
        file.task_order.insert(project.to_string(), order);
    }
    file
}

fn agent_order_file(mut file: TaskFile, task_id: &str, names: &[String]) -> TaskFile {
    let Some(task) = file.tasks.iter().find(|t| t.id == task_id) else { return file };
    let mut order = Vec::new();
    for name in names {
        if task.agents.contains(name) && !order.contains(name) {
            order.push(name.clone());
        }
    }
    if order.is_empty() {
        file.agent_order.remove(task_id);
    } else {
        file.agent_order.insert(task_id.to_string(), order);
    }
    file
}

/// Notices when the task list on disk changes, whoever wrote it (#415): the page reads the list at start and after
/// its own commands, so a change made outside the app (another Shifu command, a conversation editing the file)
/// would otherwise not show until a restart. Compares the file's modification time and length at each look.
#[derive(Default)]
pub struct FileWatch(Option<Option<(std::time::SystemTime, u64)>>);

impl FileWatch {
    /// Whether `path` changed since the last look; the first look only takes note. A file that appears, goes
    /// away or cannot be read counts as a change of what was there.
    pub fn changed(&mut self, path: &Path) -> bool {
        let now = std::fs::metadata(path).ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
        matches!(self.0.replace(now), Some(before) if before != now)
    }
}

/// Every change reads, edits and writes `tasks.json` while holding the lock; commands may arrive in parallel.
/// Starting an agent (tmux, the CLI: up to seconds) happens outside it, so loading and editing the task list never
/// waits on a launch; `launching` counts those in flight.
#[derive(Default)]
pub struct Tasks {
    launching: AtomicUsize,
    /// Opening a pinned role (项目经理, 每日分析, a bot): its lookup and its creation are one step.
    pinned: Mutex<()>,
}

/// Counts a launch in flight while held.
struct Launching<'a>(&'a AtomicUsize);

impl<'a> Launching<'a> {
    fn start(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Launching(count)
    }
}

impl Drop for Launching<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Tasks {
    fn current_file(cfg: &Config) -> Res<TaskFile> {
        Ok(read(cfg)?.unwrap_or_default())
    }

    /// A newer CLI move can land while the dock is saving the previous layout.
    pub fn tabs_applied(&self, cfg: &Config, applied: std::collections::BTreeMap<String, String>) -> Res<()> {
        let _held = lock(cfg)?;
        let mut file = Self::current_file(cfg)?;
        let before = file.pending_cli_tabs.len();
        file.pending_cli_tabs.retain(|name, id| applied.get(name) != Some(id));
        if file.pending_cli_tabs.len() != before { write(cfg, &file)?; }
        Ok(())
    }

    /// Startup: read the file (or migrate from the existing agents) and adopt agents that belong to no task.
    pub fn load(&self, cfg: &Config) -> Res<TaskFile> {
        let _held = lock(cfg)?;
        let file = Self::current_file(cfg)?;
        let (agents, _) = agent::list();
        let refs: Vec<AgentRef> =
            agents.into_iter().map(|a| AgentRef { name: a.name, cwd: a.cwd, created_at: a.created_at }).collect();
        // A record that cannot be read is not gone: only a missing file drops its name.
        let repaired = repair_names(file.clone(), &refs, |name| !agent::is_safe_name(name) || matches!(agent::load(name), Ok(None)));
        // An agent being launched has a record but is not in the file until its launch finishes: not an orphan.
        let adopted = if self.launching.load(Ordering::SeqCst) == 0 {
            let before: Vec<String> = repaired.tasks.iter().map(|t| t.id.clone()).collect();
            // A task made for a conversation started outside the app (`shifu new`) starts in the default mode too.
            with_mode(adopt_orphans(repaired, &refs, now_ms()), &before, cfg)
        } else { repaired };
        if adopted != file {
            write(cfg, &adopted)?;
        }
        Ok(adopted)
    }

    /// New task in `project` with its first agent; becomes the current task.
    pub fn create(&self, cfg: &Config, project: &str, name: &str, kind: &str, pick: Pick) -> Res<Changed> {
        self.create_via(cfg, project, name, |project| session::create_offered_agent(cfg, kind, project, pick.model, pick.effort))
    }

    /// `create` for the setup checklist's install or sign-in terminal: the task is marked `setup`.
    pub fn create_setup(&self, cfg: &Config, project: &str, name: &str, kind: &str, pick: Pick) -> Res<Changed> {
        self.create_marked(cfg, project, name, true, |project| session::create_offered_agent(cfg, kind, project, pick.model, pick.effort))
    }

    fn create_via(&self, cfg: &Config, project: &str, name: &str, launch: impl FnOnce(&str) -> Res<String>) -> Res<Changed> {
        self.create_marked(cfg, project, name, false, launch)
    }

    fn create_marked(&self, cfg: &Config, project: &str, name: &str, setup: bool, launch: impl FnOnce(&str) -> Res<String>) -> Res<Changed> {
        let project = canonical_dir(project)?;
        // The file lock is taken before the launch stops counting, so no `load` sees the new agent as an orphan.
        let (agent, _held) = {
            let _launching = Launching::start(&self.launching);
            let agent = launch(&project)?;
            (agent, lock(cfg)?)
        };
        let mut file = Self::current_file(cfg)?;
        let (name, auto_name) = match name.trim() {
            "" => (default_name(&file, &project), true),
            n => (n.to_string(), false),
        };
        let id = unique_id(&file.tasks, now_ms());
        let mode = if setup { None } else { new_task_mode(cfg, &project) };
        file.tasks.push(Task { id: id.clone(), project, name, auto_name, created_at: agent::now_secs(), agents: vec![agent.clone()], setup, quiet_reports: NEW_TASK_QUIET, mode });
        file.current = Some(id);
        write(cfg, &file)?;
        Ok(Changed { file, agent: Some(agent) })
    }

    /// A conversation dropped on a folder that has no task yet: a new task there, named after the folder, takes it
    /// over from its old task. No new session starts.
    pub fn create_with_agent(&self, cfg: &Config, project: &str, agent: &str) -> Res<TaskFile> {
        agent::check_name(agent)?;
        let _held = lock(cfg)?;
        let project = canonical_dir(project)?;
        let file = Self::current_file(cfg)?;
        if !file.tasks.iter().any(|t| t.agents.iter().any(|a| a == agent)) {
            return Err(format!("no agent {agent}"));
        }
        let mut file = new_task_with_agent(file, &project, agent, now_ms(), agent::now_secs());
        if let Some(made) = file.tasks.last_mut() { made.mode = new_task_mode(cfg, &project); }
        write(cfg, &file)?;
        Ok(file)
    }

    pub fn add_agent(&self, cfg: &Config, task_id: &str, kind: &str, pick: Pick) -> Res<Changed> {
        self.add_agent_via(cfg, task_id, |project| session::create_offered_agent(cfg, kind, project, pick.model, pick.effort))
    }

    /// A task deleted while its new agent was starting leaves that agent without a task: the next `load` adopts it
    /// into a task of its folder, as any orphan.
    fn add_agent_via(&self, cfg: &Config, task_id: &str, launch: impl FnOnce(&str) -> Res<String>) -> Res<Changed> {
        let project = {
            let _held = lock(cfg)?;
            let file = Self::current_file(cfg)?;
            file.tasks.iter().find(|t| t.id == task_id).ok_or_else(|| format!("no task {task_id}"))?.project.clone()
        };
        let (agent, _held) = {
            let _launching = Launching::start(&self.launching);
            let agent = launch(&project)?;
            (agent, lock(cfg)?)
        };
        let mut file = Self::current_file(cfg)?;
        let task = file.tasks.iter_mut().find(|t| t.id == task_id).ok_or_else(|| format!("no task {task_id}"))?;
        task.agents.push(agent.clone());
        write(cfg, &file)?;
        Ok(Changed { file, agent: Some(agent) })
    }

    /// A pinned role's task (the one whose project is `dir`): created the first time, given an agent again after it
    /// was ended, left alone while it has one. Two opens at once give one task.
    pub fn open_pinned(&self, cfg: &Config, dir: &str, name: &str, kind: &str, pick: Pick) -> Res<Changed> {
        self.open_pinned_via(cfg, dir, name, |project| session::create_offered_agent(cfg, kind, project, pick.model, pick.effort))
    }

    fn open_pinned_via(&self, cfg: &Config, dir: &str, name: &str, launch: impl FnOnce(&str) -> Res<String>) -> Res<Changed> {
        let _pinned = self.pinned.lock().unwrap_or_else(|e| e.into_inner());
        let file = self.load(cfg)?;
        match file.tasks.iter().find(|t| t.project == dir) {
            // Ending it (the tab's 叉) leaves the task empty; a click on the row starts it again.
            Some(t) if t.agents.is_empty() => {
                let id = t.id.clone();
                self.add_agent_via(cfg, &id, launch)
            }
            Some(_) => Ok(Changed { file, agent: None }),
            None => self.create_via(cfg, dir, name, launch),
        }
    }

    pub fn rename(&self, cfg: &Config, task_id: &str, name: &str) -> Res<TaskFile> {
        let _held = lock(cfg)?;
        let mut file = Self::current_file(cfg)?;
        shifu::taskfile::rename_task(&mut file, task_id, name)?;
        write(cfg, &file)?;
        Ok(file)
    }

    pub fn set_current(&self, cfg: &Config, task_id: &str) -> Res<TaskFile> {
        let _held = lock(cfg)?;
        let mut file = Self::current_file(cfg)?;
        if !file.tasks.iter().any(|t| t.id == task_id) {
            return Err(format!("no task {task_id}"));
        }
        file.current = Some(task_id.to_string());
        write(cfg, &file)?;
        Ok(file)
    }

    /// Ends the task's agents, deletes its layout and the task. If an agent cannot be ended the task stays (the
    /// agents already ended are gone from it on the next try, since a missing record counts as ended).
    /// `expected`: the conversations the person confirmed ending. When the task holds any other by now (an agent
    /// moved one in with `shifu move` while the menu was open), nothing is ended and the task stays.
    pub fn delete(&self, cfg: &Config, task_id: &str, expected: Option<&[String]>) -> Res<TaskFile> {
        let _held = lock(cfg)?;
        let file = Self::current_file(cfg)?;
        let task = file.tasks.iter().find(|t| t.id == task_id).ok_or_else(|| format!("no task {task_id}"))?;
        // A name no record can have (not `is_safe_name`) has nothing to end.
        let live = task.agents.iter().filter(|name| agent::is_safe_name(name)).map(|name| Ok((name, agent::load(name)?.is_some())))
            .collect::<Res<Vec<_>>>()?.into_iter().filter(|(_, live)| *live).map(|(name, _)| name).collect::<Vec<_>>();
        if let Some(other) = unconfirmed(&live, expected) {
            return Err(crate::trf!(
                "任务里多了对话 {other}，没有删除。请再看一下再删。",
                "{other} joined the task since you chose Delete; nothing was ended. Check the task and delete it again."
            ));
        }
        for name in live {
            session::kill_agent(name)?;
        }
        layout::remove(cfg, task_id)?;
        let file = remove_task(file, task_id);
        write(cfg, &file)?;
        Ok(file)
    }

    /// Ends one agent and takes its name off its task, as `shifu end` does. One that is gone counts as ended, as in
    /// `delete`: that command may have ended it in the seconds End could be undone (#548).
    pub fn kill_agent(&self, cfg: &Config, name: &str) -> Res<TaskFile> {
        let end = || if agent::load(name)?.is_some() { session::kill_agent(name) } else { Ok(()) };
        shifu::taskfile::end_agent(cfg, name, true, end).map(|(file, ())| file)
    }

    /// Dragging an agent's tab onto another task changes only its ownership: the agent keeps running and no
    /// layout file is touched. `current` stays put, so the dock keeps showing whatever it was showing.
    pub fn move_agent(&self, cfg: &Config, name: &str, to_id: &str) -> Res<TaskFile> {
        agent::check_name(name)?;
        let _held = lock(cfg)?;
        let file = Self::current_file(cfg)?;
        if !file.tasks.iter().any(|t| t.id == to_id) {
            return Err(format!("no task {to_id}"));
        }
        let file = move_agent_file(file, name, to_id);
        write(cfg, &file)?;
        Ok(file)
    }

    /// Dragging a project folder onto another changes only the sidebar order. `current` stays put: which layout is
    /// on screen is a view, not a place in the list.
    pub fn reorder_projects(&self, cfg: &Config, paths: &[String]) -> Res<TaskFile> {
        let _held = lock(cfg)?;
        let file = project_order_file(Self::current_file(cfg)?, paths);
        write(cfg, &file)?;
        Ok(file)
    }

    pub fn reorder_tasks(&self, cfg: &Config, project: &str, ids: &[String]) -> Res<TaskFile> {
        let _held = lock(cfg)?;
        let file = task_order_file(Self::current_file(cfg)?, project, ids);
        write(cfg, &file)?;
        Ok(file)
    }

    pub fn reorder_agents(&self, cfg: &Config, task_id: &str, names: &[String]) -> Res<TaskFile> {
        let _held = lock(cfg)?;
        let file = agent_order_file(Self::current_file(cfg)?, task_id, names);
        write(cfg, &file)?;
        Ok(file)
    }

    /// The task's Team mode switch: on, its stored order names the lead again; off, the order stays stored. Also
    /// says whether the task was Simple and is Team now, the one change the conversations are told about.
    pub fn set_team(&self, cfg: &Config, task_id: &str, team: bool) -> Res<(TaskFile, bool)> {
        let _held = lock(cfg)?;
        let mut file = Self::current_file(cfg)?;
        let task = file.tasks.iter_mut().find(|t| t.id == task_id).ok_or("no such task")?;
        // A pinned role or resident bot stays Simple: its row has no switch to turn Team off again.
        if team && shifu::taskmode::is_own_dir(&cfg.home, &task.project) {
            return Err("A pinned role or resident bot always stays in Simple mode".into());
        }
        let turned_on = team && !task.is_team();
        task.mode = Some(if team { shifu::taskmode::TEAM } else { "simple" }.to_string());
        write(cfg, &file)?;
        Ok((file, turned_on))
    }

    /// The team bar's "Reports back" switch (#366): `quiet` stops the task's conversations reporting back.
    pub fn set_quiet_reports(&self, cfg: &Config, task_id: &str, quiet: bool) -> Res<TaskFile> {
        let _held = lock(cfg)?;
        let mut file = Self::current_file(cfg)?;
        let task = file.tasks.iter_mut().find(|t| t.id == task_id).ok_or("no such task")?;
        task.quiet_reports = quiet;
        write(cfg, &file)?;
        Ok(file)
    }
}

/// The first conversation `delete` would end that the person did not confirm (`expected`), if any.
fn unconfirmed<'a>(live: &[&'a String], expected: Option<&[String]>) -> Option<&'a String> {
    expected.and_then(|expected| live.iter().copied().find(|name| !expected.contains(name)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_task_list_written_outside_the_app_is_noticed_once_and_its_first_look_is_not_a_change() {
        let dir = crate::test_dir::root().join(format!("shifu-tasks-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tasks.json");
        let mut watch = FileWatch::default();
        assert!(!watch.changed(&path), "the first look only takes note, even of a missing file");
        std::fs::write(&path, r#"{"tasks":[]}"#).unwrap();
        assert!(watch.changed(&path), "a file that appears");
        assert!(!watch.changed(&path), "nothing new since");
        std::fs::write(&path, r#"{"tasks":[{"id":"t-1"}]}"#).unwrap();
        assert!(watch.changed(&path), "a longer file");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::write(&path, r#"{"tasks":[{"id":"t-2"}]}"#).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
        assert!(watch.changed(&path), "same length, written again");
        std::fs::remove_file(&path).unwrap();
        assert!(watch.changed(&path), "a file that goes away");
        assert!(!watch.changed(&path));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    use super::*;
    use shifu::taskfile::forget_agent;

    fn aref(name: &str, cwd: &str, created_at: u64) -> AgentRef {
        AgentRef { name: name.into(), cwd: cwd.into(), created_at }
    }

    fn task(id: &str, project: &str, created_at: u64, agents: &[&str]) -> Task {
        Task {
            id: id.into(),
            project: project.into(),
            name: id.into(),
            auto_name: true,
            created_at,
            agents: agents.iter().map(|s| s.to_string()).collect(),
            setup: false, quiet_reports: false, mode: None,
        }
    }

    #[test]
    fn migration_makes_one_task_per_folder_named_after_it() {
        let agents = [
            aref("claude-a", "/w/alpha", 100),
            aref("codex-a", "/w/alpha", 150),
            aref("claude-b", "/w/中文 beta", 200),
        ];
        let got = adopt_orphans(TaskFile::default(), &agents, 5_000);
        assert_eq!(got.tasks.len(), 2);
        let alpha = got.tasks.iter().find(|t| t.project == "/w/alpha").unwrap();
        assert_eq!((alpha.name.as_str(), alpha.created_at), ("alpha", 100));
        assert!(alpha.auto_name);
        assert_eq!(alpha.agents, ["claude-a", "codex-a"]);
        let beta = got.tasks.iter().find(|t| t.project == "/w/中文 beta").unwrap();
        assert_eq!(beta.name, "中文 beta");
        assert_ne!(alpha.id, beta.id);
        assert_eq!(got.current.as_deref(), Some(beta.id.as_str()));
    }

    #[test]
    fn orphan_joins_the_newest_task_of_its_folder() {
        let file = TaskFile {
            current: Some("t-1".into()),
            tasks: vec![task("t-1", "/w/a", 10, &["x"]), task("t-2", "/w/a", 20, &["y"]), task("t-3", "/w/b", 30, &["z"])],
            ..Default::default()
        };
        let agents = [aref("x", "/w/a", 1), aref("y", "/w/a", 2), aref("z", "/w/b", 3), aref("lost", "/w/a", 4)];
        let got = adopt_orphans(file, &agents, 9);
        assert_eq!(got.tasks[0].agents, ["x"]);
        assert_eq!(got.tasks[1].agents, ["y", "lost"]);
        assert_eq!(got.tasks[2].agents, ["z"]);
        assert_eq!(got.current.as_deref(), Some("t-1"));
    }

    #[test]
    fn orphan_in_a_folder_without_tasks_gets_a_new_task_with_a_fresh_id() {
        let file = TaskFile { current: Some("t-9".into()), tasks: vec![task("t-9", "/w/a", 10, &["x"])], ..Default::default() };
        let got = adopt_orphans(file, &[aref("x", "/w/a", 1), aref("n", "/w/new", 2)], 9);
        assert_eq!(got.tasks.len(), 2);
        assert_eq!(got.tasks[1].name, "new");
        // "t-9" is taken, so the id is bumped.
        assert_eq!(got.tasks[1].id, "t-10");
    }

    #[test]
    fn a_task_made_for_an_orphan_takes_the_default_mode_and_older_tasks_keep_theirs() {
        let (cfg, _) = scratch("orphan-mode");
        std::fs::write(cfg.home.join("settings.json"), r#"{"task_mode":"team"}"#).unwrap();
        let bot = cfg.home.join("bots").join("cat").to_string_lossy().into_owned();
        let file = TaskFile { current: Some("t-9".into()), tasks: vec![task("t-9", "/w/a", 10, &["x"])], ..Default::default() };
        let before: Vec<String> = file.tasks.iter().map(|t| t.id.clone()).collect();
        let got = with_mode(adopt_orphans(file, &[aref("x", "/w/a", 1), aref("n", "/w/new", 2), aref("b", &bot, 3)], 9), &before, &cfg);
        let modes: Vec<_> = got.tasks.iter().map(|t| (t.project.as_str(), t.mode.as_deref())).collect();
        // The resident bot's new task stays Simple whatever the default.
        assert_eq!(modes, [("/w/a", None), ("/w/new", Some("team")), (bot.as_str(), None)]);
        let _ = std::fs::remove_dir_all(&cfg.home);
    }

    #[test]
    fn a_mode_that_is_not_a_string_reads_as_simple_and_keeps_the_file_readable() {
        let file: TaskFile = serde_json::from_str(r#"{"tasks":[{"id":"a","project":"/w","name":"a","created_at":1,"mode":true},
            {"id":"b","project":"/w","name":"b","created_at":1,"mode":"team"}]}"#).unwrap();
        assert_eq!((file.tasks[0].is_team(), file.tasks[1].is_team()), (false, true));
    }

    #[test]
    fn nothing_changes_when_every_agent_already_has_a_task() {
        let file = TaskFile { current: Some("t-1".into()), tasks: vec![task("t-1", "/w/a", 10, &["x"])], ..Default::default() };
        assert_eq!(adopt_orphans(file.clone(), &[aref("x", "/w/a", 1)], 9), file);
        // Explicit CLI placement wins even when the conversation runs in a subfolder.
        assert_eq!(adopt_orphans(file.clone(), &[aref("x", "/w/a/game", 1)], 9), file);
    }

    #[test]
    fn a_current_that_points_nowhere_is_moved_to_the_newest_task() {
        let file = TaskFile { current: Some("t-gone".into()), tasks: vec![task("t-1", "/w/a", 10, &[]), task("t-2", "/w/b", 20, &[])], ..Default::default() };
        assert_eq!(adopt_orphans(file, &[], 9).current.as_deref(), Some("t-2"));
    }

    #[test]
    fn a_dropped_agent_makes_a_task_named_after_the_folder() {
        let file = TaskFile { current: Some("t-1".into()), tasks: vec![task("t-1", "/w/a", 1, &["p", "q"])], ..Default::default() };
        let file = new_task_with_agent(file, "/w/LLM", "q", 5, 6);
        assert_eq!(file.tasks[0].agents, vec!["p".to_string()]);
        let made = &file.tasks[1];
        assert_eq!((made.project.as_str(), made.name.as_str(), made.auto_name), ("/w/LLM", "LLM", false));
        assert_eq!(made.agents, vec!["q".to_string()]);
        assert_eq!(file.current.as_deref(), Some("t-1"));
    }

    #[test]
    fn default_name_counts_only_the_projects_own_tasks() {
        let file = TaskFile { current: None, tasks: vec![task("t-1", "/w/a", 1, &[]), task("t-2", "/w/b", 2, &[]), task("t-3", "/w/a", 3, &[])], ..Default::default() };
        assert_eq!(default_name(&file, "/w/a"), "任务 3");
        assert_eq!(default_name(&file, "/w/c"), "任务 1");
    }

    fn three() -> TaskFile {
        TaskFile {
            current: Some("t-2".into()),
            tasks: vec![task("t-1", "/w/a", 10, &["p"]), task("t-2", "/w/a", 20, &["q"]), task("t-3", "/w/b", 30, &["r"])],
            ..Default::default()
        }
    }

    #[test]
    fn deleting_the_current_task_moves_to_the_newest_in_its_project_then_to_any() {
        let got = remove_task(three(), "t-2");
        assert_eq!(got.current.as_deref(), Some("t-1"));
        assert_eq!(got.tasks.len(), 2);
        let got = remove_task(remove_task(three(), "t-1"), "t-2");
        assert_eq!(got.current.as_deref(), Some("t-3"));
        let got = remove_task(got, "t-3");
        assert_eq!((got.current, got.tasks.len()), (None, 0));
    }

    #[test]
    fn deleting_another_task_keeps_the_current_one() {
        let got = remove_task(three(), "t-3");
        assert_eq!(got.current.as_deref(), Some("t-2"));
        assert_eq!(remove_task(three(), "t-nope"), three());
    }

    #[test]
    fn forgetting_an_agent_removes_its_name_everywhere() {
        let got = forget_agent(three(), "q");
        assert!(got.tasks[1].agents.is_empty());
        assert_eq!(got.tasks[0].agents, ["p"]);
    }

    #[test]
    fn file_round_trips_and_matches_the_spec_shape() {
        let dir = crate::test_dir::root().join(format!("shifu-tasks-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Config { home: dir.clone(), socket: "s".into(), shifu_bin: "shifu".into(), user_statusline: None };
        assert_eq!(read(&cfg).unwrap(), None);
        let file = TaskFile { current: Some("t-1".into()), tasks: vec![task("t-1", "/w/中文", 7, &["claude-a"])], ..Default::default() };
        write(&cfg, &file).unwrap();
        // The desktop marks what it writes as its own (`write`), for the CLI.
        assert_eq!(read(&cfg).unwrap(), Some(TaskFile { desktop_shares_lock: true, ..file }));
        let spec = r#"{ "current": "t-1762430000000",
            "tasks": [{ "id": "t-1762430000000", "project": "/abs/p", "name": "修登录", "created_at": 1, "agents": ["claude-xxx"] }] }"#;
        std::fs::write(dir.join("tasks.json"), spec).unwrap();
        let got = read(&cfg).unwrap().unwrap();
        assert_eq!(got.tasks[0].name, "修登录");
        // A B1 file has no `auto_name`; those tasks count as auto-named.
        assert!(got.tasks[0].auto_name);
        std::fs::write(dir.join("tasks.json"), spec.replace("\"agents\"", "\"auto_name\": false, \"agents\"")).unwrap();
        assert!(!read(&cfg).unwrap().unwrap().tasks[0].auto_name);
        std::fs::write(dir.join("tasks.json"), "{oops").unwrap();
        assert!(read(&cfg).unwrap_err().contains("tasks.json"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn moving_an_agent_changes_only_its_task() {
        let got = move_agent_file(three(), "q", "t-1");
        assert_eq!(got.tasks[0].agents, ["p", "q"]);
        assert!(got.tasks[1].agents.is_empty());
        assert_eq!(got.tasks[2].agents, ["r"]);
        assert_eq!(got.current.as_deref(), Some("t-2"));
    }

    #[test]
    fn dropping_an_agent_on_its_own_task_changes_nothing() {
        assert_eq!(move_agent_file(three(), "q", "t-2"), three());
    }

    #[test]
    fn moving_to_a_missing_task_or_without_a_name_changes_nothing() {
        assert_eq!(move_agent_file(three(), "q", "t-nope"), three());
        assert_eq!(move_agent_file(three(), "", "t-1"), three());
    }

    #[test]
    fn a_dragged_order_is_stored_and_names_only_real_projects_once() {
        let got = project_order_file(three(), &["/w/b".into(), "/w/a".into(), "/w/ghost".into(), "/w/b".into()]);
        assert_eq!(got.project_order, ["/w/b", "/w/a"]);
        // Reordering is a view change: no task, agent or current moved.
        assert_eq!(got.tasks, three().tasks);
        assert_eq!(got.current, three().current);
    }

    #[test]
    fn an_empty_order_hands_the_sidebar_back_to_the_newest_first_default() {
        let mut file = three();
        file.project_order = vec!["/w/b".into()];
        assert!(project_order_file(file, &[]).project_order.is_empty());
    }

    #[test]
    fn a_file_written_before_dragging_existed_reads_with_no_manual_order() {
        let file: TaskFile = serde_json::from_str(r#"{"current":null,"tasks":[]}"#).unwrap();
        assert!(file.project_order.is_empty());
        assert!(file.task_order.is_empty());
    }

    #[test]
    fn a_task_order_is_saved_for_its_own_project_and_cleaned_up_on_delete() {
        let file = three();
        let got = task_order_file(file.clone(), "/w/a", &["t-1".into(), "t-3".into(), "t-1".into(), "t-2".into()]);
        assert_eq!(got.task_order["/w/a"], ["t-1", "t-2"]);
        assert_eq!(got.tasks, file.tasks);
        assert_eq!(got.current, file.current);
        let got: TaskFile = serde_json::from_str(&serde_json::to_string(&got).unwrap()).unwrap();
        let got = remove_task(got, "t-1");
        assert_eq!(got.task_order["/w/a"], ["t-2"]);
        assert!(remove_task(got, "t-2").task_order.is_empty());
    }

    #[test]
    fn an_agent_order_keeps_only_the_tasks_own_agents_and_goes_with_the_task() {
        let mut file = three();
        file.tasks[0].agents = vec!["p".into(), "s".into(), "u".into()];
        let got = agent_order_file(file.clone(), "t-1", &["u".into(), "q".into(), "p".into(), "u".into()]);
        assert_eq!(got.agent_order["t-1"], ["u", "p"]);
        assert_eq!(got.tasks, file.tasks);
        assert!(agent_order_file(file.clone(), "t-missing", &["p".into()]).agent_order.is_empty());
        let got: TaskFile = serde_json::from_str(&serde_json::to_string(&got).unwrap()).unwrap();
        assert!(remove_task(got, "t-1").agent_order.is_empty());
    }

    /// #548: whatever still goes by the name of a conversation ended here, by End or with its task, must not reach
    /// another one: the next launches pass over it for a day. And End for one that ended meanwhile is no error. In a
    /// child test process with a home and a tmux server issued to it.
    #[test]
    fn a_name_freed_by_end_or_delete_task_is_not_given_out_for_a_day() {
        const CHILD: &str = "SHIFU_FREED_NAME_TEST";
        const TEST: &str = "tasks::tests::a_name_freed_by_end_or_delete_task_is_not_given_out_for_a_day";
        if std::env::var_os(CHILD).is_none() {
            let tmux = shifu::tmux::find_tmux_bin();
            let (home, server) = {
                let name = format!("shifu-freed-name-{}", std::process::id());
                let server = crate::test_dir::TmuxServer::new(tmux.clone(), name.clone());
                (crate::test_dir::issue(&name, &server).unwrap(), server)
            };
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            let out = server.env(&mut command).args(["--exact", TEST, "--nocapture"]).env(CHILD, "1")
                .env("SHIFU_HOME", &*home).env("SHIFU_SOCKET", server.name()).env("SHIFU_TMUX", &tmux).output().unwrap();
            assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        // SAFETY: getppid has no preconditions.
        let (socket, home) = crate::test_dir::issued(unsafe { libc::getppid() }).unwrap_or_else(|why| panic!("refusing to run: {why}"));
        let tmux = |args: &[&str]| {
            let out = std::process::Command::new(shifu::tmux::find_tmux_bin()).args(["-L", &socket, "-f", "/dev/null"]).args(args).output().unwrap();
            assert!(out.status.success(), "tmux {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap()
        };
        // Another session, so that the server goes on once the conversations are gone.
        tmux(&["new-session", "-d", "-s", "keep", "sleep 600"]);
        let panes = || tmux(&["list-panes", "-a", "-F", "#{pane_id}"]).lines().count();
        // Stands for the CLI that starts each conversation's program.
        let shifu_bin = home.join("stand-in");
        std::fs::write(&shifu_bin, "#!/bin/sh\nexec sleep 600\n").unwrap();
        std::fs::set_permissions(&shifu_bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let project = home.join("proj");
        std::fs::create_dir(&project).unwrap();
        let cfg = Config { home: home.clone(), socket: socket.clone(), shifu_bin: shifu_bin.to_string_lossy().into_owned(), user_statusline: None };
        let start = || session::create_agent(&cfg, "sh", project.to_str().unwrap(), None, None).unwrap();

        let names = ["sh-proj", "sh-proj-2"];
        assert_eq!((names.map(|_| start()), panes()), (names.map(String::from), 3));
        let file = TaskFile { tasks: vec![task("t-1", "/w", 1, &names[..1]), task("t-2", "/w", 2, &names[1..])], ..Default::default() };
        write(&cfg, &file).unwrap();
        // Launched days ago: only their end can make the names recent.
        let days_old = |name: &str| {
            let lock = std::fs::File::options().write(true).open(home.join(format!("agents/.launch-{name}.lock"))).unwrap();
            lock.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 3600)).unwrap();
        };
        names.map(days_old);
        let tasks = Tasks::default();
        assert!(tasks.kill_agent(&cfg, names[0]).unwrap().tasks[0].agents.is_empty());
        // As when `shifu end` ended it in the seconds End could be undone.
        tasks.kill_agent(&cfg, names[0]).unwrap();
        assert_eq!(tasks.delete(&cfg, "t-2", Some(&[names[1].to_string()])).unwrap().tasks.len(), 1);
        assert_eq!((agent::list().0.len(), panes()), (0, 1), "both have ended");

        assert_eq!(start(), "sh-proj-3");
        for name in names {
            days_old(name);
            assert_eq!(start(), name);
        }
    }

    #[test]
    fn a_name_left_by_a_deleted_agent_is_dropped_and_a_reused_one_stays_with_its_own_task() {
        // "q" was deleted outside the app while t-1 listed it; a new "q" was then created with t-2.
        let mut file = three();
        file.tasks[0].agents.push("q".into());
        file.tasks[0].agents.push("old".into());
        file.agent_order.insert("t-1".into(), vec!["q".into(), "p".into(), "old".into()]);
        let agents = [aref("p", "/w/a", 10), aref("q", "/w/a", 20), aref("r", "/w/b", 30)];
        let got = repair_names(file, &agents, |name| name == "old");
        assert_eq!(got.tasks[0].agents, ["p"]);
        assert_eq!(got.tasks[1].agents, ["q"]);
        assert_eq!(got.agent_order["t-1"], ["p"]);
        // Nothing to mend: unchanged.
        assert_eq!(repair_names(got.clone(), &agents, |_| false), got);
    }

    #[test]
    fn a_stray_agent_is_adopted_and_old_duplicates_are_repaired() {
        let mut file = three();
        file.tasks[2].agents.push("q".into()); // "q" was mistakenly in two tasks
        let got = move_agent_file(file, "q", "t-1");
        assert_eq!(got.tasks[0].agents, ["p", "q"]);
        assert!(got.tasks[1].agents.is_empty());
        assert_eq!(got.tasks[2].agents, ["r"]);
        // A second, unrelated drag on the repaired file still works.
        let got = move_agent_file(got, "stray", "t-3");
        assert_eq!(got.tasks[2].agents, ["r", "stray"]);
    }

    #[test]
    fn starting_marks_a_task_list_an_older_app_left_unmarked() {
        let (cfg, _) = scratch("mark-shared");
        shifu::taskfile::write(&cfg, &three()).unwrap();
        assert!(!read(&cfg).unwrap().unwrap().desktop_shares_lock);
        super::mark_shared(&cfg).unwrap();
        let got = read(&cfg).unwrap().unwrap();
        assert!(got.desktop_shares_lock);
        assert_eq!(TaskFile { desktop_shares_lock: false, ..got }, three());
    }

    #[test]
    fn delete_ends_only_what_the_person_confirmed() {
        let (p, q) = ("p".to_string(), "q".to_string());
        // Confirmed on an empty task, and a conversation was moved in since: refused.
        assert_eq!(super::unconfirmed(&[&p], Some(&[])), Some(&p));
        assert_eq!(super::unconfirmed(&[&p, &q], Some(&[p.clone()])), Some(&q));
        // The same members, or fewer (one ended meanwhile): goes ahead. No list (an older caller): as before.
        assert_eq!(super::unconfirmed(&[&p], Some(&[p.clone(), q.clone()])), None);
        assert_eq!(super::unconfirmed(&[&p, &q], None), None);
    }

    #[test]
    fn acknowledging_a_cli_tab_never_consumes_a_later_move() {
        let (cfg, _) = scratch("cli-tabs");
        let mut file = three();
        file.pending_cli_tabs = [("p".into(), "t-1".into()), ("q".into(), "t-2".into())].into();
        write(&cfg, &file).unwrap();
        Tasks::default().tabs_applied(&cfg, [("p".into(), "t-3".into()), ("q".into(), "t-2".into())].into()).unwrap();
        assert_eq!(read(&cfg).unwrap().unwrap().pending_cli_tabs, [("p".into(), "t-1".into())].into());
        std::fs::remove_dir_all(cfg.home).unwrap();
    }

    fn scratch(tag: &str) -> (Config, String) {
        let home = crate::test_dir::root().join(format!("shifu-tasks-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let project = project.canonicalize().unwrap().to_string_lossy().into_owned();
        (Config { home, socket: "s".into(), shifu_bin: "shifu".into(), user_statusline: None }, project)
    }

    #[test]
    fn a_slow_launch_does_not_hold_up_loading_or_editing_the_task_list() {
        let (cfg, project) = scratch("slow-launch");
        let tasks = Tasks::default();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (started, starts) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|threads| {
            let (tasks, cfg, project) = (&tasks, &cfg, &project);
            let launch = threads.spawn(move || tasks.create_via(cfg, project, "slow", move |_| {
                started.send(()).unwrap();
                held.recv().ok();
                Ok("shifu-test-slow-launch".to_string())
            }));
            starts.recv().unwrap();
            // tmux is still starting the agent: the window's own reads and edits answer at once.
            let (done, finished) = std::sync::mpsc::channel();
            threads.spawn(move || {
                done.send(tasks.load(cfg).map(|f| f.tasks.len())).unwrap();
            });
            let loaded = finished.recv_timeout(std::time::Duration::from_secs(2)).expect("load waited for the launch");
            assert_eq!(loaded, Ok(0));
            release.send(()).unwrap();
            let changed = launch.join().unwrap().unwrap();
            assert_eq!(changed.agent.as_deref(), Some("shifu-test-slow-launch"));
            let file = read(cfg).unwrap().unwrap();
            assert_eq!(file.tasks.len(), 1);
            assert_eq!(file.tasks[0].agents, ["shifu-test-slow-launch"]);
        });
        let _ = std::fs::remove_dir_all(&cfg.home);
    }

    #[test]
    fn turning_team_on_says_so_only_when_the_task_was_simple() {
        let (cfg, project) = scratch("set-team");
        let tasks = Tasks::default();
        let made = tasks.create_via(&cfg, &project, "t", |_| Ok("shifu-test-set-team".to_string())).unwrap();
        let id = made.file.current.unwrap();
        let on = |team| tasks.set_team(&cfg, &id, team).map(|(file, turned_on)| (file.tasks[0].is_team(), turned_on)).unwrap();
        assert_eq!(on(true), (true, true));
        assert_eq!(on(true), (true, false), "already Team: nobody is told again");
        assert_eq!(on(false), (false, false));
        assert_eq!(on(true), (true, true));
        assert!(tasks.set_team(&cfg, "nope", true).is_err());
        let _ = std::fs::remove_dir_all(&cfg.home);
    }

    /// Reports back (#393): a task made now starts with them off, stored as `quiet_reports: true`, and the team bar
    /// turns them on; a task stored before that has no such field and keeps reporting, through every load and save.
    #[test]
    fn a_new_task_starts_with_reports_off_and_an_older_one_keeps_them_on() {
        let (cfg, project) = scratch("quiet-default");
        let tasks = Tasks::default();
        let old = r#"{"current":"t-old","tasks":[{"id":"t-old","project":"/w/old","name":"old","created_at":1,"agents":[],"mode":"team"}]}"#;
        std::fs::write(cfg.home.join("tasks.json"), old).unwrap();
        let made = tasks.create_via(&cfg, &project, "t", |_| Ok("shifu-test-quiet-default".to_string())).unwrap();
        let id = made.file.current.clone().unwrap();
        let stored = || -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(cfg.home.join("tasks.json")).unwrap()).unwrap() };
        let quiet_of = |file: &serde_json::Value, id: &str| file["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap().get("quiet_reports").cloned();
        assert_eq!(quiet_of(&stored(), &id), Some(serde_json::Value::Bool(true)), "a new task is stored quiet");
        assert_eq!(quiet_of(&stored(), "t-old"), None, "the older task is written back as it was: reports on");
        // Turned on from the team bar: stored as an older task is, and read as on.
        let on = tasks.set_quiet_reports(&cfg, &id, false).unwrap();
        assert!(!on.tasks.iter().find(|t| t.id == id).unwrap().quiet_reports);
        assert_eq!(quiet_of(&stored(), &id), None);
        // A task made for a dropped conversation or a conversation in no task starts quiet too; tasks already there
        // keep their setting.
        let file = TaskFile { current: Some("t-1".into()), tasks: vec![task("t-1", "/w/a", 1, &["p", "q"])], ..Default::default() };
        let dropped = new_task_with_agent(file.clone(), "/w/LLM", "q", 5, 6);
        assert_eq!(dropped.tasks.iter().map(|t| t.quiet_reports).collect::<Vec<_>>(), [false, true]);
        let adopted = adopt_orphans(file, &[aref("p", "/w/a", 1), aref("q", "/w/a", 1), aref("n", "/w/new", 2)], 9);
        assert_eq!(adopted.tasks.iter().map(|t| t.quiet_reports).collect::<Vec<_>>(), [false, true]);
        let _ = std::fs::remove_dir_all(&cfg.home);
    }

    #[test]
    fn a_pinned_role_or_resident_bot_never_becomes_team() {
        let (cfg, _) = scratch("own-simple");
        std::fs::write(cfg.home.join("settings.json"), r#"{"task_mode":"team"}"#).unwrap();
        let tasks = Tasks::default();
        let mut ids = vec![];
        for folder in ["pm", "bots/cat"] {
            let dir = cfg.home.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            let dir = dir.canonicalize().unwrap().to_string_lossy().into_owned();
            let made = tasks.create_via(&cfg, &dir, "", |_| Ok(format!("shifu-test-own-{}", folder.replace('/', "-")))).unwrap();
            // Team is the default for new tasks, but not here.
            assert!(!made.file.tasks.last().unwrap().is_team(), "{folder}");
            let id = made.file.current.unwrap();
            assert!(tasks.set_team(&cfg, &id, true).is_err(), "{folder}");
            ids.push(id);
        }
        // A "team" written there by hand reads as Simple.
        let mut file = read(&cfg).unwrap().unwrap();
        for task in &mut file.tasks { task.mode = Some("team".into()); }
        write(&cfg, &file).unwrap();
        assert!(read(&cfg).unwrap().unwrap().tasks.iter().all(|t| !t.is_team()));
        assert_eq!(tasks.set_team(&cfg, &ids[0], false).map(|(f, on)| (f.tasks[0].is_team(), on)), Ok((false, false)));
        let _ = std::fs::remove_dir_all(&cfg.home);
    }

    #[test]
    fn two_opens_of_a_pinned_role_at_once_give_one_task() {
        let (cfg, project) = scratch("pinned");
        let tasks = Tasks::default();
        let launches = std::sync::atomic::AtomicUsize::new(0);
        let launch = |_: &str| {
            let n = launches.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(150));
            Ok(format!("shifu-test-pinned-{n}"))
        };
        std::thread::scope(|threads| {
            let a = threads.spawn(|| tasks.open_pinned_via(&cfg, &project, "PM", launch));
            let b = threads.spawn(|| tasks.open_pinned_via(&cfg, &project, "PM", launch));
            a.join().unwrap().unwrap();
            b.join().unwrap().unwrap();
        });
        let file = read(&cfg).unwrap().unwrap();
        assert_eq!(file.tasks.iter().filter(|t| t.project == project).count(), 1, "{:?}", file.tasks);
        let _ = std::fs::remove_dir_all(&cfg.home);
    }

    #[test]
    fn a_conversation_started_where_setup_made_a_task_gets_a_personal_task() {
        let install = Task { setup: true, quiet_reports: false, mode: None, ..task("t-1", "/Users/me", 1, &["terminal-install"]) };
        let file = TaskFile { current: Some("t-1".into()), tasks: vec![install.clone()], ..Default::default() };
        let got = adopt_orphans(file, &[aref("codex-a", "/Users/me", 5), aref("codex-b", "/Users/me", 6)], 9);
        assert_eq!(got.tasks[0], install, "the setup task takes no conversation");
        assert_eq!(got.tasks.len(), 2);
        let own = &got.tasks[1];
        assert_eq!((own.project.as_str(), own.setup, own.agents.as_slice()), ("/Users/me", false, &["codex-a".to_string(), "codex-b".to_string()][..]));
    }

    #[test]
    fn a_setup_terminal_s_task_is_marked_and_the_user_s_own_in_the_same_folder_is_not() {
        let (cfg, project) = scratch("setup");
        let tasks = Tasks::default();
        tasks.create_marked(&cfg, &project, "Install Codex", true, |_| Ok("shifu-test-setup".to_string())).unwrap();
        tasks.create_via(&cfg, &project, "", |_| Ok("shifu-test-own".to_string())).unwrap();
        let file = read(&cfg).unwrap().unwrap();
        assert_eq!(file.tasks.iter().map(|t| t.setup).collect::<Vec<_>>(), [true, false]);
        // Only a setup task carries the field, so files read by older builds look as before.
        let text = std::fs::read_to_string(cfg.home.join("tasks.json")).unwrap();
        assert_eq!(text.matches("\"setup\"").count(), 1, "{text}");
        let _ = std::fs::remove_dir_all(&cfg.home);
    }
}
