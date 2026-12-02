//! 命令实现：new、ls、jump、打开工作台。

use crate::actions::{self, Action};
use crate::agent::{self, Agent, Kind, Res, now_secs, shifu_home};
use crate::launch::{OPENCODE_PLUGIN, PI_EXTENSION, agent_command_with, antigravity_config, claude_hooks_json, codebuddy_hooks_json, kimi_config, status_script};
use crate::menu::record_recent;
use crate::status::{Status, format_age};
use crate::tabs::tally_text;
use crate::tmux::{SESSION, SIDEBAR_WIDTH, Tmux, sidebar_command};
use std::io::{self, Write};
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub struct NewArgs {
    pub agent: String,
    pub dir: Option<String>,
    pub focus: bool,
    pub extra: Vec<String>,
}

pub const NEW_USAGE: &str = "用法: shifu new <agent> [目录] [--focus] [-- 额外参数...]
  <agent>   claude、codex 或任意命令名
  [目录]    默认当前目录
  --focus   建好后切到它
  --        之后的参数原样交给 agent";

pub const NEW_USAGE_EN: &str = "usage: shifu new <agent> [dir] [--focus] [-- extra args...]
  <agent>   claude, codex or any command name
  [dir]     defaults to the current directory
  --focus   switch to it once it is up
  --        arguments after it go to the agent as they are";

fn new_usage() -> &'static str {
    crate::lang::tr(NEW_USAGE, NEW_USAGE_EN)
}

/// `Ok(None)` 表示用户要看用法（-h / --help），调用方打印 [`NEW_USAGE`]，不建会话。
pub fn parse_new(args: &[String]) -> Res<Option<NewArgs>> {
    let mut positional: Vec<String> = Vec::new();
    let mut focus = false;
    let mut extra = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--" => {
                extra.extend(iter.by_ref().cloned());
            }
            "--focus" => focus = true,
            "-h" | "--help" => return Ok(None),
            // 不认识的选项不能当成 agent 名或目录，否则会开出 help-<目录> 这样的会话
            a if a.starts_with('-') && a.len() > 1 => {
                return Err(crate::trf!("shifu new 不认识选项 {a:?}；给 agent 的参数请放在 -- 后面\n{}", "shifu new does not know the option {a:?}; put arguments for the agent after --\n{}", new_usage()));
            }
            _ => positional.push(arg.clone()),
        }
    }
    let mut positional = positional.into_iter();
    let agent = positional.next().filter(|a| !a.is_empty()).ok_or(new_usage())?;
    let dir = positional.next().filter(|d| !d.is_empty());
    if let Some(extra_arg) = positional.next() {
        return Err(crate::trf!("多余的参数 {extra_arg:?}；额外参数请放在 -- 后面", "Extra argument {extra_arg:?}; put extra arguments after --"));
    }
    Ok(Some(NewArgs { agent, dir, focus, extra }))
}

/// 相对路径按当前目录解析，`~/` 展开；不存在就报错。
fn resolve_dir(dir: Option<&str>) -> Res<PathBuf> {
    let cwd = std::env::current_dir().map_err(|e| crate::trf!("取不到当前目录: {e}", "Cannot get the current directory: {e}"))?;
    let raw = match dir {
        None => return Ok(cwd),
        Some(d) => d,
    };
    let expanded = match raw.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(raw),
    };
    let full = cwd.join(expanded);
    let canonical = full.canonicalize().map_err(|e| crate::trf!("目录 {} 不可用: {e}", "Directory {} is not usable: {e}", full.display()))?;
    if canonical.is_dir() { Ok(canonical) } else { Err(crate::trf!("{} 不是目录", "{} is not a directory", canonical.display())) }
}

pub fn shifu_exe() -> Res<PathBuf> {
    std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| crate::trf!("找不到 shifu 自己的路径: {e}", "Cannot find shifu's own path: {e}"))
}

/// Why `shifu new <command>` cannot start: the program it would run is not on `path` (the PATH the new pane gets).
/// Says which command was not found and how to install it (the agent table's one-line installer and install page,
/// an agents.json entry's `install_url`), so nothing is created for an agent that would exit at once. `None` when
/// it is there, and for `terminal`.
pub fn missing_agent(command: &str, dir: &std::path::Path, path: &str, user_home: &str, users: &[crate::user_agents::UserAgent]) -> Option<String> {
    use crate::agents_spec::Launch;
    use crate::clis::{find_program, is_executable};
    if command == "terminal" {
        return None;
    }
    let spec = crate::agents_spec::of_kind(Kind::of_command(command));
    let (program, label, install, url) = match spec {
        Some(spec) if spec.launch == Launch::Shifu => {
            // Found as `shifu agents` finds it (Qwen's `SHIFU_QWEN_BIN`), or its program is there and only StepFun's
            // runtime is missing, which `shifu stepfun` explains itself.
            let found = crate::clis::detect_with(path, &[]).into_iter().find(|f| f.kind == spec.id)?;
            if found.path.is_some() || find_program(path, spec.detect).is_some() {
                return None;
            }
            (spec.detect.first().copied().unwrap_or(spec.id).to_string(), spec.label.to_string(), crate::clis::install_command(spec.id, spec.install_command), Some(spec.install_url.to_string()))
        }
        Some(spec) => (spec.commands[0].to_string(), spec.label.to_string(), crate::clis::install_command(spec.id, spec.install_command), Some(spec.install_url.to_string())),
        None => {
            let (program, _) = crate::agents_spec::plain_launch_with(command, users);
            let user = users.iter().find(|u| u.id == command);
            let row = crate::agents_spec::of_command(command).filter(|s| s.kind == Kind::Other);
            let label = user.map(|u| u.label.clone()).or(row.map(|s| s.label.to_string())).unwrap_or_else(|| program.clone());
            let install = row.and_then(|s| crate::clis::install_command(s.id, s.install_command));
            let url = user.and_then(|u| u.install_url.clone()).or(row.map(|s| s.install_url.to_string()));
            (program, label, install, url)
        }
    };
    let found = if program.contains('/') { is_executable(&dir.join(&program)) } else { find_program(path, &[program.as_str()]).is_some() };
    if found {
        return None;
    }
    let install = install.map(|c| crate::clis::install_line_here(&c, path, user_home));
    let url = url.filter(|u| !u.is_empty());
    let mut text = if label == program {
        crate::trf!("没找到 {program} 命令，没有开新对话。", "The {program} command was not found; no conversation was started.")
    } else {
        crate::trf!("没找到 {program} 命令：{label} 可能还没装（或不在 PATH 里），没有开新对话。", "The {program} command was not found: {label} may not be installed (or is not on your PATH). No conversation was started.")
    };
    match (&install, &url) {
        (Some(line), _) => text.push_str(&crate::trf!("\n在终端里运行下面的命令装好，再运行 shifu new {command}：\n  {line}", "\nInstall it by running this in a terminal, then run shifu new {command} again:\n  {line}")),
        (None, Some(url)) => text.push_str(&crate::trf!("\n按安装说明装好，再运行 shifu new {command}：{url}", "\nInstall it as its guide says, then run shifu new {command} again: {url}")),
        (None, None) => text.push_str(crate::lang::tr("\n检查命令名是否拼对；shifu agents 列出这台 Mac 上找到的 Agent。", "\nCheck the command's spelling; shifu agents lists the agents found on this Mac.")),
    }
    if let (Some(_), Some(url)) = (&install, &url) {
        text.push_str(&crate::trf!("\n安装说明：{url}", "\nInstall guide: {url}"));
    }
    Some(text)
}

pub fn cmd_new(args: &[String]) -> Res<()> {
    let Some(parsed) = parse_new(args)? else {
        println!("{}", new_usage());
        return Ok(());
    };
    let dir = resolve_dir(parsed.dir.as_deref())?;
    let tmux = Tmux::from_env();
    let in_app = crate::app_session::is_app_server(&tmux);
    // An agent that is not installed would exit at once and leave an exited entry behind: say how to install it
    // instead, before anything is written (even the permissions settled below). The pane gets this PATH (the tmux
    // server is started from here). Inside the app, the app's own PATH and checks apply.
    let users = crate::user_agents::load().0;
    if !in_app {
        let path = std::env::var("PATH").unwrap_or_default();
        let user_home = std::env::var("HOME").unwrap_or_default();
        if let Some(missing) = missing_agent(&parsed.agent, &dir, &path, &user_home, &users) {
            return Err(missing);
        }
    }
    // Read before anything is written into SHIFU_HOME: a home this version has not seen is judged by what is in it.
    let perms = crate::launch::permissions();
    if in_app {
        // Run from inside the desktop app (an agent starting another): the conversation gets its own session, as
        // the app makes them, so the app can open it. The workbench layout here left it unopenable.
        let cfg = crate::app_session::cli_config();
        let name = crate::app_session::create_agent_with(&cfg, &parsed.agent, &dir.to_string_lossy(), None, None, &parsed.extra)?;
        println!("{}", crate::trf!("已开 {name}，在 Shifu 窗口里打开它。", "Started {name}; open it in the Shifu window."));
        return Ok(());
    }
    let shifu = shifu_exe()?;
    let shifu_str = shifu.to_string_lossy().to_string();
    let caller_cwd = std::env::current_dir().unwrap_or_else(|_| dir.clone());

    let kind = Kind::of_command(&parsed.agent);
    let settings_path = write_claude_hooks(kind, &shifu_str)?;
    let now = now_secs();
    let (record, launching) = agent::reserve(&[], &parsed.agent, &dir, |name| Agent {
        name,
        kind,
        command: parsed.agent.clone(),
        cwd: dir.to_string_lossy().to_string(),
        created_at: now,
        status: Status::Starting,
        status_since: now,
        window_id: None,
        pane_id: None,
        session_id: None,
        last_message: None, waiting_for: None, approval: None,
        model: None,
        effort: None,
        label: None,
    })?;
    let name = record.name.clone();
    let launch = agent_command_with(kind, &parsed.agent, &shifu_str, &settings_path, &parsed.extra, perms, Some(&users));
    // After the name's `Launch` (lock order in `agent::Launch`), from the look at the server through the new
    // pane's record or its rollback; see `Tmux::start_lock`.
    let starting = match tmux.start_lock().and_then(|lock| tmux.ensure_session(&caller_cwd, &shifu).map(|()| lock)) {
        Ok(lock) => lock,
        Err(e) => {
            agent::release(&record)?;
            return Err(e);
        }
    };
    let window_id = match open_agent_window(&tmux, &shifu_str, &record, &launch) {
        Ok((window_id, _)) => window_id,
        Err(e) => {
            agent::release(&record)?;
            return Err(e);
        }
    };
    drop((starting, launching));
    if let Err(e) = record_recent(&record.cwd) {
        eprintln!("{}", crate::trf!("shifu: 最近目录没记上: {e}", "shifu: could not record the recent directory: {e}"));
    }

    if parsed.focus {
        tmux.run(["select-window", "-t", &window_id])?;
    } else {
        println!("{}", crate::trf!("已开 {name}。运行 shifu 打开工作台。", "Started {name}. Run shifu to open the workbench."));
    }
    Ok(())
}

/// Claude 的 hooks 文件（每次启动前重写，内容固定）；返回它的路径。其他 kind 不用，路径照给。
/// Claude 和 CodeBuddy 各写一份自己的 hooks 文件（Claude 那份应用还会加 statusLine，不能给 CodeBuddy 用）。
/// opencode 的插件、Pi 的扩展写在 `SHIFU_HOME` 下，返回那个文件。
/// Kimi 的 hooks 写进用户自己的 `~/.kimi-code/config.toml`（见 `launch::kimi_config`），返回那个路径。
pub fn write_claude_hooks(kind: Kind, shifu: &str) -> Res<String> {
    let (file, text) = match kind {
        Kind::CodeBuddy => ("codebuddy-hooks.json", Some(pretty(&codebuddy_hooks_json(shifu))?)),
        Kind::Claude => ("claude-hooks.json", Some(pretty(&claude_hooks_json(shifu))?)),
        Kind::Kimi => return install_kimi_hooks(shifu),
        Kind::Antigravity => return install_antigravity_hooks(shifu),
        Kind::OpenCode => return write_status_script("opencode/shifu-status.js", OPENCODE_PLUGIN, shifu),
        Kind::Pi => return write_status_script("pi/shifu-status.mjs", PI_EXTENSION, shifu),
        _ => ("claude-hooks.json", None),
    };
    let path = shifu_home().join(file);
    if let Some(text) = text {
        // Whole or not at all: several launches at once rewrite it while another reads it (`statusline::install`),
        // and a half-written file read as "not valid JSON" failed that launch.
        crate::app_session::write_atomic(&path, &text)?;
    }
    Ok(path.to_string_lossy().to_string())
}

/// opencode's plugin and Pi's extension live under `SHIFU_HOME`, rewritten at every start with this shifu's path.
/// Written whole (temporary file, then rename) since other sessions may be loading it.
fn write_status_script(file: &str, template: &str, shifu: &str) -> Res<String> {
    let path = shifu_home().join(file);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| crate::trf!("建 {} 失败: {e}", "Creating {} failed: {e}", dir.display()))?;
    }
    crate::app_session::write_atomic(&path, &status_script(template, shifu))?;
    Ok(path.to_string_lossy().to_string())
}

fn pretty(value: &serde_json::Value) -> Res<String> {
    serde_json::to_string_pretty(value).map_err(|e| e.to_string())
}

fn install_antigravity_hooks(shifu: &str) -> Res<String> {
    let dir = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".gemini/config");
    let path = dir.join("hooks.json");
    let user = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(crate::trf!("读 {} 失败: {e}", "Reading {} failed: {e}", path.display())),
    };
    if let Some(text) = antigravity_config(&user, shifu)? {
        std::fs::create_dir_all(&dir).map_err(|e| crate::trf!("建 {} 失败: {e}", "Creating {} failed: {e}", dir.display()))?;
        keep_first_backup(&dir.join("hooks.json.before-shifu"), &user, &path)?;
        crate::app_session::write_atomic(&path, &text)
            .map_err(|e| crate::trf!("写 {} 失败: {e}", "Writing {} failed: {e}", path.display()))?;
    }
    Ok(path.to_string_lossy().to_string())
}

/// The user's own file as it was before Shifu first changed it, kept once: created only if there is none yet
/// (`create_new`), so two launches at once cannot both write it; a failed write removes it, so no half copy stays.
fn keep_first_backup(backup: &std::path::Path, user: &str, of: &std::path::Path) -> Res<()> {
    use std::io::Write;
    if user.is_empty() {
        return Ok(());
    }
    let failed = |e: std::io::Error| crate::trf!("备份 {} 失败: {e}", "Backing up {} failed: {e}", of.display());
    let mut file = match std::fs::OpenOptions::new().write(true).create_new(true).open(backup) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(e) => return Err(failed(e)),
    };
    file.write_all(user.as_bytes()).inspect_err(|_| { let _ = std::fs::remove_file(backup); }).map_err(failed)
}

/// `<KIMI_CODE_HOME or ~/.kimi-code>/config.toml` gets Shifu's hooks, written only when they are missing or point at
/// another shifu. The first time, the file as it was is kept beside it as `config.toml.before-shifu`.
fn install_kimi_hooks(shifu: &str) -> Res<String> {
    let dir = match std::env::var("KIMI_CODE_HOME").ok().filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".kimi-code"),
    };
    let path = dir.join("config.toml");
    let shown = path.display();
    // Empty when Kimi has never been set up; it then says no model is set.
    let user = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(crate::trf!("读 {shown} 失败: {e}", "Reading {shown} failed: {e}")),
    };
    if let Some(text) = kimi_config(&user, shifu)? {
        std::fs::create_dir_all(&dir).map_err(|e| crate::trf!("建 {} 失败: {e}", "Creating {} failed: {e}", dir.display()))?;
        keep_first_backup(&dir.join("config.toml.before-shifu"), &user, &path)?;
        // Kimi reads it at start; another launch may be starting one right now.
        crate::app_session::write_atomic(&path, &text).map_err(|e| crate::trf!("写 {shown} 失败: {e}", "Writing {shown} failed: {e}"))?;
    }
    Ok(path.to_string_lossy().to_string())
}

/// 给 agent 开一个新窗口（§4.2 第 2–5 步）：起命令、设窗格选项、左边开侧栏、把窗口号和窗格号写回文件。
/// 失败时关掉半成品窗口再返回错误；agent 文件留不留由调用方决定。返回（window_id, pane_id）。
pub fn open_agent_window(tmux: &Tmux, shifu: &str, record: &Agent, launch: &str) -> Res<(String, String)> {
    let name = &record.name;
    let created = tmux.run([
        "new-window",
        "-d",
        "-P",
        "-F",
        "#{window_id} #{pane_id}",
        "-t",
        &format!("={SESSION}:"),
        "-n",
        name,
        "-c",
        &record.cwd,
        "-e",
        &format!("SHIFU_ID={name}"),
        launch,
    ])?;
    let (window_id, pane_id) = match created.split_once(' ') {
        Some((w, p)) => (w.to_string(), p.to_string()),
        None => return Err(crate::trf!("tmux new-window 输出看不懂: {created:?}", "Cannot make sense of tmux new-window's output: {created:?}")),
    };

    let finish = || -> Res<()> {
        // 锁住再重新读一遍再写：别盖掉 hook 刚写的、正在写的状态
        {
            let _lock = agent::lock()?;
            let current = agent::load(name)?.unwrap_or_else(|| record.clone());
            agent::save(&Agent { window_id: Some(window_id.clone()), pane_id: Some(pane_id.clone()), ..current })?;
        }
        tmux.run(["set-option", "-p", "-t", &pane_id, "@shifu_status", agent::initial_tab_status(record.kind).name()])?;
        tmux.run(["set-option", "-p", "-t", &pane_id, "remain-on-exit", "on"])?;
        tmux.run(["set-option", "-w", "-t", &window_id, "allow-rename", "off"])?;
        tmux.run(["set-option", "-w", "-t", &window_id, "automatic-rename", "off"])?;
        tmux.run(["split-window", "-h", "-b", "-l", SIDEBAR_WIDTH, "-t", &pane_id, &sidebar_command(shifu)])?;
        tmux.run(["select-pane", "-t", &pane_id])?;
        Ok(())
    };
    if let Err(e) = finish() {
        // 半成品窗口留着只会让侧栏里多一个不能用的 agent
        if tmux.run(["kill-window", "-t", &window_id]).is_ok() {
            // The window is gone: take its ids back off the record (if they are still ours) and say it exited, so
            // a new launch's `agent::release` can remove it and a failed resume can be resumed again.
            let _lock = agent::lock()?;
            if let Some(current) = agent::load(name)?.filter(|c| c.pane_id.as_deref() == Some(pane_id.as_str())) {
                agent::save(&Agent { pane_id: None, window_id: None, status: Status::Exited, status_since: now_secs(), ..current })?;
            }
        }
        return Err(crate::trf!("agent 窗口没建好（命令可能一启动就退出了）: {e}", "The agent window was not set up (the command may have exited right after starting): {e}"));
    }
    Ok((window_id, pane_id))
}

/// A filter such as `head` can finish before a read-only report. Other output errors still reach the caller.
pub(crate) fn write_report(write: impl FnOnce(&mut io::StdoutLock<'_>) -> io::Result<()>) -> Res<()> {
    let mut out = io::stdout().lock();
    match write(&mut out).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(crate::trf!("写出会话列表失败：{error}", "Writing the session list failed: {error}")),
    }
}

pub fn cmd_ls() -> Res<()> {
    let (agents, problems) = agent::list();
    for p in problems {
        eprintln!("shifu: {p}");
    }
    write_report(|out| {
        if agents.is_empty() {
            return writeln!(out, "{}", crate::lang::tr("还没有 agent。用 shifu new claude 开一个。", "No agents yet. Start one with shifu new claude."));
        }
        let panes = Tmux::from_env().panes();
        let now = now_secs();
        for entry in agent::sorted_entries(agents, &panes) {
            let a = &entry.agent;
            let label = entry.status.label();
            // 状态文字是中文，每字占两格，补到 8 格宽对齐
            let pad = " ".repeat(8usize.saturating_sub(label.chars().count() * 2));
            writeln!(
                out, "{:<28} {:<6} {}{} {:<6} {}",
                a.name, a.kind.as_str(), label, pad, format_age(now.saturating_sub(a.status_since)), a.cwd
            )?;
        }
        Ok(())
    })
}

pub fn cmd_jump() -> Res<()> {
    let tmux = Tmux::from_env();
    let (agents, _) = agent::list();
    let entries = agent::sorted_entries(agents, &tmux.panes());
    match entries.iter().find(|e| e.status.is_waiting()) {
        Some(entry) => actions::jump(&tmux, entry.window.as_deref(), &entry.agent),
        None => {
            let message = crate::lang::tr("没有在等你的 agent", "No agent is waiting for you");
            if tmux.run(["display-message", message]).is_err() {
                println!("{message}");
            }
            Ok(())
        }
    }
}

/// 标签栏右边的计数：多少个在等你批准、多少个在等你回复。要快，不查 git。
pub fn cmd_tally() -> Res<()> {
    let (agents, _) = agent::list();
    let entries = agent::sorted_entries(agents, &Tmux::from_env().panes());
    let count = |status: Status| entries.iter().filter(|e| e.status == status).count();
    print!("{}", tally_text(count(Status::NeedsApproval), count(Status::NeedsReply)));
    Ok(())
}

/// `shifu act <动作> <名字>`：菜单和按键共用的动作入口。
pub fn cmd_act(args: &[String]) -> Res<()> {
    let (Some(action), Some(name), None) = (args.first(), args.get(1), args.get(3)) else {
        return Err(crate::lang::tr("用法: shifu act jump|right|below|own|even|finder|resume|close <名字> [页]", "usage: shifu act jump|right|below|own|even|finder|resume|close <name> [page]").to_string());
    };
    let action = Action::parse(action).ok_or_else(|| crate::trf!("不认识的动作 {action:?}", "Unknown action {action:?}"))?;
    let tmux = Tmux::from_env();
    let shifu = shifu_exe()?.to_string_lossy().to_string();
    // 菜单会把打开它的那一页带进来；命令行直接调用时才去问 tmux 当前页
    let page = match args.get(2) {
        Some(page) => page.clone(),
        None => actions::current_window(&tmux)?,
    };
    actions::run(&tmux, &shifu, action, name, &page)
}

pub fn cmd_open() -> Res<()> {
    let tmux = Tmux::from_env();
    let cwd = std::env::current_dir().map_err(|e| crate::trf!("取不到当前目录: {e}", "Cannot get the current directory: {e}"))?;
    {
        let _starting = tmux.start_lock()?;
        tmux.ensure_session(&cwd, &shifu_exe()?)?;
    }
    if tmux.inside() {
        println!("{}", crate::lang::tr("已经在 Shifu 里了。prefix j 跳到等你的 agent，prefix n 新建。", "Already in Shifu. prefix j jumps to a waiting agent, prefix n starts a new one."));
        return Ok(());
    }
    Err(tmux.exec_attach())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parse_new_basic() {
        let p = parse_new(&s(&["claude"])).unwrap().unwrap();
        assert_eq!(p, NewArgs { agent: "claude".into(), dir: None, focus: false, extra: vec![] });
    }

    #[test]
    fn parse_new_dir_focus_extra() {
        let p = parse_new(&s(&["sh", "/tmp/x/中文 目录", "--focus", "--", "-c", "sleep 600"])).unwrap().unwrap();
        assert_eq!(p.agent, "sh");
        assert_eq!(p.dir.as_deref(), Some("/tmp/x/中文 目录"));
        assert!(p.focus);
        assert_eq!(p.extra, s(&["-c", "sleep 600"]));
    }

    #[test]
    fn parse_new_tmux_binding_form_with_empty_dir() {
        let p = parse_new(&s(&["claude", "", "--focus"])).unwrap().unwrap();
        assert_eq!(p.dir, None);
        assert!(p.focus);
    }

    #[test]
    fn parse_new_errors() {
        assert!(parse_new(&s(&[])).is_err());
        assert!(parse_new(&s(&["claude", "/a", "/b"])).is_err());
    }

    #[test]
    fn help_shows_usage_instead_of_opening_an_agent() {
        for args in [&["--help"][..], &["-h"], &["claude", "--help"], &["claude", "~/proj", "-h"]] {
            assert_eq!(parse_new(&s(args)).unwrap(), None, "{args:?}");
        }
    }

    #[test]
    fn unknown_options_are_rejected_not_used_as_names() {
        for args in [&["--version"][..], &["-v"], &["claude", "--model"], &["claude", "-x", "~/proj"]] {
            assert!(parse_new(&s(args)).is_err(), "{args:?}");
        }
    }

    #[test]
    fn help_after_double_dash_belongs_to_agent() {
        let p = parse_new(&s(&["claude", "--", "--help"])).unwrap().unwrap();
        assert_eq!(p.agent, "claude");
        assert_eq!(p.extra, s(&["--help"]));
    }

    #[test]
    fn focus_after_double_dash_belongs_to_agent() {
        let p = parse_new(&s(&["codex", "--", "--focus"])).unwrap().unwrap();
        assert!(!p.focus);
        assert_eq!(p.extra, s(&["--focus"]));
    }

    #[test]
    fn an_agent_that_is_not_installed_is_named_with_how_to_install_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("shifu-missing-agent-{}", std::process::id()));
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let path = empty.to_string_lossy().to_string();
        let home = root.to_string_lossy().to_string();

        let codex = missing_agent("codex", &root, &path, &home, &[]).expect("codex is not on this PATH");
        assert!(codex.contains("codex") && codex.contains("Codex") && codex.contains("npm install -g @openai/codex"), "{codex}");
        assert!(codex.contains("https://"), "the install page too: {codex}");
        let unknown = missing_agent("no-such-agent-xyz", &root, &path, &home, &[]).expect("an unknown program");
        assert!(unknown.contains("no-such-agent-xyz") && unknown.contains("shifu agents"), "{unknown}");
        let user = crate::user_agents::UserAgent {
            id: "mybot".into(), label: "My Bot".into(), command: "mybot-cli".into(), args: vec![], install_url: Some("https://example.com/mybot".into()),
        };
        let mine = missing_agent("mybot", &root, &path, &home, std::slice::from_ref(&user)).expect("an agents.json entry's program");
        assert!(mine.contains("mybot-cli") && mine.contains("My Bot") && mine.contains("https://example.com/mybot"), "{mine}");
        assert_eq!(missing_agent("terminal", &root, &path, &home, &[]), None);

        for name in ["codex", "mybot-cli", "run.sh"] {
            let p = bin.join(name);
            std::fs::write(&p, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = bin.to_string_lossy().to_string();
        assert_eq!(missing_agent("codex", &root, &path, &home, &[]), None);
        assert_eq!(missing_agent("mybot", &root, &path, &home, &[user]), None);
        assert_eq!(missing_agent("bin/run.sh", &root, "", &home, &[]), None, "a path is checked from the folder it starts in");
        assert!(missing_agent("bin/gone.sh", &root, "", &home, &[]).is_some());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
