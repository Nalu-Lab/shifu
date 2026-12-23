//! Local desktop sidebar commands. Folder paths, task IDs and conversation names are distinct.
use crate::agent::{self, Res};
use crate::app_session::Config;
use crate::taskfile::{self, Task, TaskFile};
use std::path::Path;

pub fn usage() -> &'static str {
    crate::lang::tr(
        "用法: shifu tree [--json] | where [对话名] [--json]\n  shifu task create <任务名> --project <目录> [--json]\n  shifu task rename <任务ID> <新名称> [--json]\n  shifu move [对话名] --task <任务名或ID> [--project <目录>] [--json]\n    省略对话名时移动当前对话。可从「我的 Bot」移出，进程和工作目录不变。\n  shifu new <agent> [工作目录] --task <任务名或ID> [--project <目录>] [--json]",
        "usage: shifu tree [--json] | where [conversation] [--json]\n  shifu task create <name> --project <folder> [--json]\n  shifu task rename <task-id> <new-name> [--json]\n  shifu move [conversation] --task <name-or-id> [--project <folder>] [--json]\n    Omit the name to move this conversation, including one from My Bots. Its process and directory stay the same.\n  shifu new <agent> [cwd] --task <name-or-id> [--project <folder>] [--json]",
    )
}

fn project(file: &TaskFile, folder: &str) -> Res<String> {
    // A bare sidebar label must not silently resolve to an unrelated child of the caller's cwd.
    if !folder.contains('/') && !matches!(folder, "." | "..") {
        let mut paths = file.tasks.iter().map(|t| &t.project)
            .filter(|p| Path::new(p).file_name().is_some_and(|n| n == folder));
        if let Some(first) = paths.next() {
            if paths.any(|other| other != first) {
                return Err(crate::trf!("项目目录 {folder:?} 重名，请用绝对路径。", "Ambiguous project {folder:?}. Use an absolute path."));
            }
            return Ok(first.clone());
        }
    }
    taskfile::canonical_dir(folder)
}

fn target<'a>(file: &'a TaskFile, key: &str, folder: Option<&str>) -> Res<&'a Task> {
    let path = folder.map(|p| project(file, p)).transpose()?;
    let mut matches = file.tasks.iter().filter(|t| {
        (t.id == key || t.name == key) && path.as_ref().is_none_or(|p| p == &t.project)
    });
    let task = matches.next().ok_or_else(|| crate::trf!("没有任务 {key:?}，请用 shifu tree 查看。", "No task {key:?}. Check shifu tree."))?;
    if matches.next().is_some() {
        return Err(crate::trf!("任务 {key:?} 重名，请用 --project 或 shifu tree 中的任务 ID。", "Ambiguous task {key:?}. Use --project or a task ID from shifu tree."));
    }
    Ok(task)
}

fn ensure_user_task(cfg: &Config, path: &str, setup: bool) -> Res<()> {
    if setup || crate::taskmode::is_own_dir(&cfg.home, path) {
        return Err(crate::lang::tr("请选择普通任务，不能以安装任务或「我的 Bot」为目标。", "Choose a regular task. Setup and My Bots cannot be destinations.").into());
    }
    Ok(())
}

/// Held from before name reservation until membership is visible to the first startup hook.
pub(crate) struct Destination {
    _lock: std::fs::File,
    file: TaskFile,
    id: String,
}

impl Destination {
    pub fn resolve(cfg: &Config, key: &str, folder: Option<&str>) -> Res<Self> {
        let lock = taskfile::lock(cfg)?;
        let file = taskfile::read(cfg)?.unwrap_or_default();
        let task = target(&file, key, folder)?;
        ensure_user_task(cfg, &task.project, task.setup)?;
        Ok(Self { _lock: lock, id: task.id.clone(), file })
    }

    pub fn task(&self) -> &Task {
        self.file.tasks.iter().find(|t| t.id == self.id).expect("resolved while locked")
    }

    pub fn assign(self, cfg: &Config, name: &str) -> Res<()> {
        place(cfg, self.file, name, &self.id)
    }
}

/// Placement writes need the task list of a desktop app that shares the lock (`TaskFile::desktop_shares_lock`).
pub(crate) fn require_desktop(file: &TaskFile) -> Res<()> {
    if file.desktop_shares_lock { return Ok(()); }
    Err(crate::lang::tr(
        "Shifu 桌面版还没打开过，或正在运行旧版本：请打开或重启 Shifu 后再试。",
        "The Shifu app has not been opened yet, or an older version of it is running: open or restart Shifu, then try again.",
    ).into())
}

// Store membership and its tab request in one atomic write. The desktop may be closed.
fn place(cfg: &Config, file: TaskFile, name: &str, id: &str) -> Res<()> {
    require_desktop(&file)?;
    let mut file = taskfile::move_agent_file(file, name, id);
    file.pending_cli_tabs.insert(name.into(), id.into());
    taskfile::write(cfg, &file)
}

pub(crate) fn rollback(cfg: &Config, name: &str) -> Res<()> {
    let _lock = taskfile::lock(cfg)?;
    if agent::load(name)?.is_some() { return Ok(()); }
    let mut file = taskfile::read(cfg)?.unwrap_or_default();
    file.pending_cli_tabs.remove(name);
    for task in &mut file.tasks {
        task.agents.retain(|a| a != name);
    }
    taskfile::write(cfg, &file)
}

fn create(cfg: &Config, file: &mut TaskFile, folder: &str, name: &str) -> Res<String> {
    require_desktop(file)?;
    let path = taskfile::canonical_dir(&project(file, folder)?)?;
    ensure_user_task(cfg, &path, false)?;
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) { return Err(usage().into()); }
    if file.tasks.iter().any(|t| t.project == path && t.name == name) {
        let task = target(file, name, Some(&path))?;
        ensure_user_task(cfg, &path, task.setup)?;
        return Ok(task.id.clone());
    }
    let id = taskfile::unique_id(&file.tasks, taskfile::now_ms());
    file.tasks.push(Task {
        id: id.clone(), mode: taskfile::new_task_mode(cfg, &path), project: path,
        name: name.into(), auto_name: false, created_at: agent::now_secs(), agents: vec![],
        quiet_reports: taskfile::NEW_TASK_QUIET, setup: false,
    });
    taskfile::write(cfg, file)?;
    Ok(id)
}

/// `shifu task rename <ID> <name>`: the same change as renaming in the sidebar (`taskfile::rename_task`).
fn rename(cfg: &Config, file: &mut TaskFile, id: &str, name: &str) -> Res<(String, Task)> {
    require_desktop(file)?;
    if name.trim().is_empty() || name.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) { return Err(usage().into()); }
    let task = file.tasks.iter().find(|t| t.id == id)
        .ok_or_else(|| crate::trf!("没有任务 {id:?}，请用 shifu tree 查看。", "No task {id:?}. Check shifu tree."))?;
    ensure_user_task(cfg, &task.project, task.setup)?;
    let old = taskfile::rename_task(file, id, name)?;
    taskfile::write(cfg, file)?;
    Ok((old, file.tasks.iter().find(|t| t.id == id).expect("renamed").clone()))
}

pub(crate) fn show(task: &Task, conversation: Option<(&str, &str)>, json: bool) {
    if json {
        let mut data = serde_json::json!({"project":task.project, "task":task.name, "task_id":task.id});
        if let Some((name, cwd)) = conversation {
            data["name"] = name.into();
            data["cwd"] = cwd.into();
        }
        println!("{data}");
    } else {
        println!("{} → {} [{}]", task.project, task.name, task.id);
        if let Some((name, cwd)) = conversation { println!("  {name}  cwd={cwd}"); }
    }
}

pub fn run(args: &[String]) -> Res<()> {
    let cfg = crate::app_session::cli_config();
    let mut words = vec![];
    let (mut folder, mut key, mut json) = (None, None, false);
    let mut iter = args.iter().map(String::as_str);
    while let Some(arg) = iter.next() {
        match arg {
            "--json" if !json => json = true,
            "--project" if folder.is_none() => folder = Some(iter.next().filter(|s| !s.is_empty() && !s.starts_with('-')).ok_or(usage())?),
            "--task" if key.is_none() => key = Some(iter.next().filter(|s| !s.is_empty() && !s.starts_with('-')).ok_or(usage())?),
            _ if arg.starts_with('-') => return Err(usage().into()),
            _ => words.push(arg),
        }
    }
    let change = matches!(words.first(), Some(&"task" | &"move"));
    // A task written into a home the app has not opened yet would look like an earlier version's use there, and the
    // app's first start would then save Bypass instead of asking (`launch::settle_permissions_in`). Settle it first,
    // as the app does before anything writes into its home.
    let _lock = change.then(|| taskfile::lock(&cfg)).transpose()?;
    // Under the task lock, so two first commands cannot both find the home unsettled and one take the other's write
    // for an earlier version's use.
    if change { crate::launch::settle_permissions_before_write(&cfg.home)?; }
    let mut file = taskfile::read(&cfg)?.unwrap_or_default();
    match (words.as_slice(), folder, key) {
        (["tree"], None, None) => {
            if json { println!("{}", serde_json::to_string(&file).map_err(|e| e.to_string())?); }
            else {
                let mut groups = std::collections::BTreeMap::new();
                for task in &file.tasks { groups.entry(&task.project).or_insert_with(Vec::new).push(task); }
                for (path, tasks) in groups {
                    println!("{path}");
                    for task in tasks { println!("  {} [{}]  {}", task.name, task.id, task.agents.join(", ")); }
                }
            }
        }
        (["task", "create", name], Some(path), None) => {
            let id = create(&cfg, &mut file, path, name)?;
            show(file.tasks.iter().find(|t| t.id == id).unwrap(), None, json);
        }
        (["task", "rename", id, name], None, None) => {
            let (old, task) = rename(&cfg, &mut file, id, name)?;
            if json {
                println!("{}", serde_json::json!({"project":task.project, "task":task.name, "task_id":task.id, "old_name":old}));
            } else {
                println!("{old:?} → {:?} [{}]", task.name, task.id);
            }
        }
        (["where"] | ["where", _], None, None) | (["move"] | ["move", _], _, Some(_)) => {
            let name = words.get(1).map(|s| s.to_string()).or_else(|| std::env::var("SHIFU_ID").ok())
                .ok_or(crate::lang::tr("在 Shifu 外请指定对话名。", "Pass a conversation name outside Shifu."))?;
            agent::check_name(&name)?;
            let record = agent::load(&name)?.ok_or_else(|| crate::trf!("找不到对话 {name}", "No conversation {name}"))?;
            let owner = file.tasks.iter().find(|t| t.agents.contains(&name))
                .ok_or_else(|| crate::trf!("对话 {name} 尚无侧栏任务", "No sidebar task for {name}"))?;
            if let Some(key) = key {
                // Like dragging a tab out of My Bots, leave the pinned task and its folder in place.
                if owner.setup {
                    return Err(crate::lang::tr("不能移出安装任务中的对话。", "Cannot move a conversation out of a setup task.").into());
                }
                let dest = target(&file, key, folder)?;
                ensure_user_task(&cfg, &dest.project, dest.setup)?;
                if owner.id != dest.id {
                    place(&cfg, file.clone(), &name, &dest.id)?;
                }
                show(dest, Some((&name, &record.cwd)), json);
            } else { show(owner, Some((&name, &record.cwd)), json); }
        }
        _ => return Err(usage().into()),
    }
    Ok(())
}
