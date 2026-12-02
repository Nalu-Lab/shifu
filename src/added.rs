//! Read-only inventory for the home selected by the CLI. No setup, hooks, agents or login shell run.
use crate::agent::{Kind, Res, shifu_home};
use crate::{agents_spec, app_session, clis, commands, hook, lang::tr, launch, user_agents};
use serde::Serialize;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "用法: shifu added [--context] [--json]\n  列出生成的文件、用户配置中的钩子、默认启动命令和注入的说明。--context 显示固定说明的原文。默认查看桌面端；设 SHIFU_HOME 可查看其他工作台。";
pub const USAGE_EN: &str = "usage: shifu added [--context] [--json]\n  List generated files, hooks in user settings, default launch commands and injected notes. Use --context for the full static notes. Defaults to the desktop home. Set SHIFU_HOME for another workbench.";

#[derive(Serialize)]
struct Report {
    home: PathBuf,
    permissions: launch::Permissions,
    own_files: Vec<File>,
    your_files: Vec<UserFile>,
    agent_definitions: File,
    launches: Vec<Launch>,
    context: Vec<Note>,
    warnings: Vec<String>,
}

#[derive(Serialize)]
struct File { path: PathBuf, present: bool, purpose: &'static str }

impl File {
    fn new(path: PathBuf, purpose: &'static str) -> Self {
        Self { present: path.is_file(), path, purpose }
    }
}

#[derive(Serialize)]
struct UserFile {
    path: PathBuf,
    hooks: &'static str,
    backup: PathBuf,
    backup_present: bool,
    remove: &'static str,
}

#[derive(Serialize)]
struct Launch { agent: String, command: String }

#[derive(Serialize)]
struct Note {
    when: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

fn kimi_hooks(text: &str, shifu: &str) -> Option<bool> {
    let table: toml::Table = text.parse().ok()?;
    let Some(hooks) = table.get("hooks") else { return Some(false) };
    Some(hooks.as_array()?.iter().any(|hook| {
        let (Some(event), Some(command)) = (hook.get("event").and_then(toml::Value::as_str), hook.get("command").and_then(toml::Value::as_str)) else { return false };
        if !launch::KIMI_EVENTS.contains(&event) { return false; }
        let Some(word) = command.strip_suffix(&format!(" hook kimi {event}")) else { return false };
        // Hook writers quote a single executable. Also recognize a previous installation of the CLI.
        let path = unquote_word(word);
        let binary = Path::new(&path);
        launch::sh_word(&path) == word && (path == shifu || binary.file_name().is_some_and(|name|
            name == "shifu" || Some(name) == Path::new(shifu).file_name()))
    }))
}

fn unquote_word(word: &str) -> String {
    word.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(word).replace("'\\''", "'")
}

fn antigravity_hooks(text: &str) -> Option<bool> {
    if text.trim().is_empty() { return Some(false); }
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let Some(group) = value.as_object()?.get("shifu-status") else { return Some(false) };
    Some(group.as_object()?.iter().any(|(event, entries)| {
        let is_hook = |entry: &serde_json::Value| entry["type"] == "command" && entry["command"].as_str()
            .is_some_and(|command| {
                let Some((_, invocation)) = command.split_once("; then ") else { return false };
                let Some((word, _)) = invocation.split_once(&format!(" hook antigravity {event};")) else { return false };
                let binary = unquote_word(word);
                command == launch::antigravity_hook_command(&binary, event)
            });
        entries.as_array().is_some_and(|entries| entries.iter().any(|entry| {
            is_hook(entry) || entry["hooks"].as_array().is_some_and(|hooks| hooks.iter().any(is_hook))
        }))
    }))
}

fn user_file(kind: Kind, detect: impl FnOnce(&str) -> Option<bool>, remove: &'static str) -> UserFile {
    let path = commands::agent_hook_path(kind);
    let hooks = match app_session::read_bounded_record(&path, 4 * 1024 * 1024, "config too large") {
        Ok(bytes) => match std::str::from_utf8(&bytes).ok().and_then(detect) {
            Some(true) => "present", Some(false) => "absent", None => "unknown",
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "absent",
        Err(_) => "unknown",
    };
    let backup = path.with_added_extension("before-shifu");
    UserFile { path, hooks, backup_present: backup.is_file(), backup, remove }
}

fn collect(context: bool) -> Res<Report> {
    let home = shifu_home();
    let user = std::env::var("HOME").unwrap_or_default();
    let socket = std::env::var("SHIFU_SOCKET").unwrap_or_default();
    let desktop = app_session::app_socket(&socket)
        || (!socket.is_empty() && std::env::var("SHIFU_APP_SOCKET").ok().as_ref() == Some(&socket))
        || home == Path::new(&user).join(".shifu/app");
    let inherited = std::env::var("PATH").unwrap_or_default();
    let path = if desktop {
        let cached = app_session::read_optional_text(&home.join("shell-path")).ok().flatten();
        clis::merge_paths(&[cached.as_deref().unwrap_or("").trim(), &inherited, &clis::fallback_dirs(&user).join(":")])
    } else {
        crate::node_runtime::with_managed(&inherited, &user)
    };
    let path = crate::tmux::without_orca_bin(&path);
    let exe = commands::shifu_exe()?;
    let shifu = if desktop {
        clis::resolve_shifu(std::env::var("SHIFU_APP_SHIFU").ok().as_deref(), Some(&exe), &user, &path).unwrap_or_else(|| "shifu".into())
    } else { exe.to_string_lossy().into_owned() };

    let permissions = launch::permissions_readonly(&home);
    let (users, warnings) = user_agents::load_from(&user_agents::path_in(&home));
    let mut launches = Vec::new();
    for found in clis::detect_with(&path, &users).into_iter().filter(|f| f.path.is_some()) {
        let spec = agents_spec::AGENTS.iter().find(|s| s.id == found.kind);
        let kind = spec.map_or(Kind::Other, |s| s.kind);
        let command = spec.map_or(found.kind.as_str(), |s| s.commands[0]);
        let settings = commands::agent_hook_path(kind);
        let line = launch::agent_command_with(kind, command, &shifu, &settings.to_string_lossy(), &[], permissions, Some(&users));
        launches.push(Launch { agent: found.kind, command: line });
    }

    let own_files = vec![
        File::new(commands::agent_hook_path(Kind::Claude), tr("Claude 状态钩子；桌面端还添加状态栏", "Claude status hooks and, on desktop, the status line")),
        File::new(home.join("statusline.sh"), tr("桌面端 Claude 状态栏脚本", "Desktop Claude status line script")),
        File::new(commands::agent_hook_path(Kind::CodeBuddy), tr("CodeBuddy 状态钩子", "CodeBuddy status hooks")),
        File::new(commands::agent_hook_path(Kind::OpenCode), tr("opencode 状态插件", "opencode status plugin")),
        File::new(commands::agent_hook_path(Kind::Pi), tr("Pi 状态扩展", "Pi status extension")),
        File::new(home.join("stepfun/extension.mjs"), tr("StepFun 的 Pi 扩展", "StepFun Pi extension")),
        File::new(home.join("stepfun/catalog.json"), tr("StepFun 模型目录", "StepFun model catalog")),
        File::new(home.join("qwen/shifu-settings.json"), tr("Qwen Code 设置和状态钩子", "Qwen Code settings and status hooks")),
    ];
    let your_files = vec![
        user_file(Kind::Kimi, |s| kimi_hooks(s, &shifu), tr("移除调用 Shifu 的 Kimi 钩子条目。", "Remove the Kimi hook entries that call Shifu.")),
        user_file(Kind::Antigravity, antigravity_hooks, tr("移除 Shifu 创建的 shifu-status 组。", "Remove the shifu-status group created by Shifu.")),
    ];
    let notes = vec![
        Note { when: tr("会话间通信指南。随下列电脑或任务说明一起发送。", "Conversation commands accompany the computer guide or a task note."),
            text: context.then(|| hook::talk_note_for(&shifu)) },
        Note { when: tr("电脑操作指南。新的 Claude、Codex 会话启动时，以及新 Kimi 会话第一次提交提示时发送。", "Computer guide at the start of a new Claude or Codex session, or on the first prompt of a new Kimi session."),
            text: if context { Some(hook::computer_note()?) } else { None } },
        Note { when: tr("任务说明按会话生成，指向 goals/<任务>.md。新的普通任务成员会收到；Claude 或 Codex 清空、压缩或恢复时也会收到。常驻角色使用各自文件夹中的说明。",
                "Task notes are generated per conversation and point to goals/<task>.md. Members receive them at startup, including after clear, compaction or resume for Claude and Codex. Resident roles use instructions in their own folders."), text: None },
    ];
    let agent_definitions = File::new(user_agents::path_in(&home), tr("自定义 Agent，由用户维护", "User-maintained agent definitions"));
    Ok(Report { home, permissions, own_files, your_files, agent_definitions, launches, context: notes, warnings })
}

fn state(s: &str) -> &'static str {
    match s {
        "present" => tr("有", "present"), "absent" => tr("无", "absent"), _ => tr("无法判断", "unknown"),
    }
}

fn printable(text: &str) -> String {
    text.chars().map(|ch| if ch.is_control() { ch.escape_default().to_string() } else { ch.to_string() }).collect()
}

fn show_file(out: &mut impl Write, file: &File) -> io::Result<()> {
    writeln!(out, "  [{}] {}  {}", state(if file.present { "present" } else { "absent" }), printable(&file.path.to_string_lossy()), file.purpose)
}

fn show(out: &mut impl Write, report: Report) -> io::Result<()> {
    writeln!(out, "{}  {}", tr("Shifu 主目录", "Shifu home"), printable(&report.home.to_string_lossy()))?;
    writeln!(out, "\n{}", tr("Shifu 生成的文件（删除后，对应的启动程序会重建）", "Generated files (their launchers recreate them when needed)"))?;
    for file in &report.own_files { show_file(out, file)?; }
    writeln!(out, "\n{}", tr("用户配置中的 Shifu 钩子", "Shifu hooks in user settings"))?;
    for file in &report.your_files {
        writeln!(out, "  [{}] {}  {}", state(file.hooks), printable(&file.path.to_string_lossy()), file.remove)?;
        if file.backup_present { writeln!(out, "    {}  {}", tr("首次修改前的备份", "First backup"), printable(&file.backup.to_string_lossy()))?; }
    }
    writeln!(out, "\n{}", tr("自定义 Agent 列表（删除相应条目可移除）", "Custom agents (remove an entry to stop offering it)"))?;
    show_file(out, &report.agent_definitions)?;
    let perms = match report.permissions { launch::Permissions::Own => "own", launch::Permissions::Bypass => "bypass" };
    writeln!(out, "\n{} ({perms})", tr("已安装 Agent 的默认启动命令", "Default launch commands for installed agents"))?;
    if report.launches.is_empty() { writeln!(out, "  {}", tr("未找到已安装的 Agent。", "No installed agents found."))?; }
    for launch in report.launches { writeln!(out, "  {}  {}", launch.agent, printable(&launch.command))?; }
    writeln!(out, "\n{}", tr("启动时注入的说明", "Startup notes"))?;
    for note in report.context {
        writeln!(out, "  {}", note.when)?;
        if let Some(text) = note.text { writeln!(out, "    {}", printable(&text))?; }
    }
    writeln!(out, "  {}", tr("从 Shifu 外直接启动 Agent 可跳过 Shifu 的启动参数和会话说明。", "Starting the agent outside Shifu omits these launch arguments and startup notes."))?;
    for warning in report.warnings { writeln!(io::stderr().lock(), "shifu: {}", printable(&warning))?; }
    Ok(())
}


pub fn run(args: &[String]) -> Res<()> {
    let (mut context, mut json) = (false, false);
    for arg in args {
        match arg.as_str() {
            "--context" => context = true, "--json" => json = true,
            "-h" | "--help" => return commands::write_report(|out| writeln!(out, "{}", tr(USAGE, USAGE_EN))),
            _ => return Err(crate::trf!("shifu added 不认识 {arg:?}。{}", "Unknown shifu added option {arg:?}. {}", tr(USAGE, USAGE_EN))),
        }
    }
    let report = collect(context)?;
    commands::write_report(|out| {
        if json {
            serde_json::to_writer_pretty(&mut *out, &report)?;
            writeln!(out)
        } else {
            show(out, report)
        }
    })
}
