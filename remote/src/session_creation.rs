//! Create registered desktop sessions through an approved device's encrypted channel.
use crate::lang::{tr, trf};
use serde::{Deserialize, Serialize};
use shifu::{agent, app_session, app_statusline, clis, tmux::Tmux};
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static CREATION: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
pub(crate) struct Project {
    path: String,
    name: String,
}

#[derive(Serialize)]
pub(crate) struct AgentChoice {
    kind: &'static str,
    name: &'static str,
    installed: bool,
}

#[derive(Serialize)]
pub(crate) struct Catalog {
    projects: Vec<Project>,
    agents: Vec<AgentChoice>,
}

#[derive(Deserialize, Default)]
struct Tasks {
    #[serde(default)]
    tasks: Vec<TaskProject>,
}
#[derive(Deserialize)]
struct TaskProject {
    project: String,
}

fn projects(home: &Path, agent_dirs: impl Iterator<Item = String>) -> super::Result<Vec<Project>> {
    let tasks: Tasks = match std::fs::read(home.join("tasks.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| trf!("远端项目记录无法读取：{e}", "Cannot read the remote's project records: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Tasks::default(),
        Err(e) => return Err(trf!("远端项目记录无法读取：{e}", "Cannot read the remote's project records: {e}")),
    };
    let paths: BTreeSet<_> = tasks.tasks.into_iter().map(|t| t.project).chain(agent_dirs)
        .filter(|path| Path::new(path).is_absolute())
        .filter_map(|path| Path::new(&path).canonicalize().ok())
        .filter(|path| path.is_dir())
        .collect();
    Ok(paths.into_iter().map(|path| Project {
        name: path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
        path: path.to_string_lossy().into_owned(),
    }).collect())
}

fn installed(command: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|dir| {
        std::fs::metadata(dir.join(command)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

pub(crate) fn catalog() -> super::Result<Catalog> {
    let (agents, _) = agent::list();
    Ok(Catalog {
        projects: projects(&agent::shifu_home(), agents.into_iter().map(|a| a.cwd))?,
        agents: [("claude", "Claude"), ("codex", "Codex")].into_iter().map(|(kind, name)| {
            AgentChoice {kind, name, installed: installed(kind)}
        }).collect(),
    })
}

/// The `shifu` command a new conversation is started with, chosen as the app chooses it (`clis::resolve_shifu`): the
/// one that came with this server comes before `~/.cargo/bin/shifu`, which the app neither puts there nor updates, so
/// it can be missing or too old to start anything. `server` is this program's own file: usually a link to
/// `Shifu.app/Contents/Resources/remote/shifu-remote`, with the command at `Resources/bin/shifu`; in a package or a
/// build folder the two are side by side.
fn shifu_bin(explicit: Option<&str>, server: Option<&Path>, user_home: &Path, path: &str) -> super::Result<String> {
    let folder = server.and_then(|s| s.canonicalize().ok()).and_then(|s| Some(s.parent()?.to_path_buf()));
    let own = folder.and_then(|dir| [dir.join("shifu"), dir.join("../bin/shifu")].into_iter().find(|p| clis::is_executable(p)))
        .and_then(|p| p.canonicalize().ok());
    clis::resolve_shifu(explicit, own.as_deref(), &user_home.to_string_lossy(), path)
        .ok_or_else(|| tr("远端找不到 shifu 命令，请在那台电脑上重新安装 Shifu", "The remote has no shifu command; install Shifu there again").into())
}

pub(crate) fn create(project: &str, kind: &str) -> super::Result<String> {
    let _held = CREATION.lock().map_err(|_| tr("远端新建服务需要重新启动", "The remote's session service needs a restart"))?;
    let values = catalog()?;
    if !values.projects.iter().any(|p| p.path == project) {
        return Err(tr("请选择远端已登记且仍存在的项目", "Choose a project the remote has registered and that still exists").into());
    }
    if !values.agents.iter().any(|a| a.kind == kind && a.installed) {
        return Err(tr("远端未安装所选Agent，请先完成安装", "The chosen agent is not installed on the remote; install it first").into());
    }
    let user_home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let config = app_session::Config {
        home: agent::shifu_home(),
        socket: Tmux::from_env().socket,
        shifu_bin: shifu_bin(
            std::env::var("SHIFU_APP_SHIFU").ok().as_deref(),
            std::env::current_exe().ok().as_deref(),
            &user_home,
            &std::env::var("PATH").unwrap_or_default(),
        )?,
        user_statusline: app_statusline::user_command_from_file(&user_home.join(".claude/settings.json")),
    };
    app_session::create_agent(&config, kind, project, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_uses_registered_existing_directories_and_preserves_corrupt_file_errors() {
        let home = std::env::temp_dir().join(format!("shifu-projects-{}", std::process::id()));
        std::fs::create_dir_all(home.join("中文 project")).unwrap();
        let project = home.join("中文 project").canonicalize().unwrap().to_string_lossy().into_owned();
        std::fs::write(home.join("tasks.json"), serde_json::json!({"tasks":[
            {"project":project}, {"project":home.join("missing")}, {"project":"relative"}
        ]}).to_string()).unwrap();
        let result = projects(&home, vec![project.clone()].into_iter()).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].path, project);
        assert_eq!(result[0].name, "中文 project");
        std::fs::write(home.join("tasks.json"), "broken").unwrap();
        assert!(projects(&home, std::iter::empty()).is_err());
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Started from the phone, a conversation died at once unless an up-to-date command was in `~/.cargo/bin` (#564).
    #[test]
    fn a_conversation_starts_with_the_command_that_came_with_the_server() {
        let made = std::env::temp_dir().join(format!("shifu-server-cli-{}", std::process::id()));
        std::fs::create_dir_all(&made).unwrap();
        let root = made.canonicalize().unwrap();
        let program = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let home = root.join("home");
        let chosen = |explicit: Option<&str>, server: &Path| shifu_bin(explicit, Some(server), &home, "");
        let is = |path: &Path| Ok(path.to_string_lossy().into_owned());

        // As the app sets it up: launchd runs a link, and the server and the command are in two folders of the app.
        let resources = root.join("Shifu.app/Contents/Resources");
        let in_app = program(resources.join("remote/shifu-remote"));
        let link = home.join(".shifu/remote/bin/shifu-remote");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&in_app, &link).unwrap();
        // No command anywhere is an error to show, not a conversation that dies.
        assert!(chosen(None, &link).unwrap_err().contains("shifu"));
        let old = program(home.join(".cargo/bin/shifu"));
        assert_eq!(chosen(None, &link), is(&old));
        let bundled = program(resources.join("bin/shifu"));
        assert_eq!(chosen(None, &link), is(&bundled));
        assert_eq!(chosen(None, &in_app), is(&bundled));

        // A package or a build folder has them side by side.
        let beside = program(root.join("package/bin/shifu"));
        assert_eq!(chosen(None, &program(root.join("package/bin/shifu-remote"))), is(&beside));

        // The override still wins, and a server whose own file is gone falls back to a separate command.
        let over = program(root.join("over/shifu"));
        assert_eq!(chosen(Some(&over.to_string_lossy()), &link), is(&over));
        std::fs::remove_file(&in_app).unwrap();
        assert_eq!(chosen(None, &link), is(&old));
        std::fs::remove_dir_all(root).unwrap();
    }
}
