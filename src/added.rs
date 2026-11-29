//! `shifu added`: everything Shifu adds to the agents it runs, in one place, with how to take each away.
//! Built from the code that adds them (the hook writers, `launch::agent_command`, `hook`'s context notes), so the
//! list cannot drift from what Shifu really does. Reads only; it changes nothing.

use crate::agent::{Kind, Res, shifu_home};
use crate::agents_spec::AGENTS;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "用法: shifu added [--context] [--json]
  列出 Shifu 加给你的 Agent 的所有东西：它自己的 hook 文件、改过的你自己的配置、启动时加的参数、加进对话的文字，
  以及每一样怎么去掉。只读，不改任何东西。
  --context  再把加进新对话开头的文字原样印出来
  --json     机读";

#[derive(Serialize)]
pub struct Added {
    /// Files only Shifu reads or hands to an agent it starts.
    pub own_files: Vec<Item>,
    /// The person's own agent config files that Shifu put its hooks into.
    pub your_files: Vec<Item>,
    /// How each installed agent is started: the exact command line, Shifu's additions included.
    pub launches: Vec<Launch>,
    /// Text Shifu puts at the start of a new conversation.
    pub context: Vec<Note>,
}

#[derive(Serialize)]
pub struct Item {
    pub path: String,
    pub present: bool,
    pub what: String,
    pub remove: String,
}

#[derive(Serialize)]
pub struct Launch {
    pub agent: String,
    pub command: String,
}

#[derive(Serialize)]
pub struct Note {
    pub what: String,
    pub agents: String,
    /// Length of `text` when it is the text itself; `None` when it differs by conversation (the task's goal).
    pub chars: Option<usize>,
    pub text: String,
}

fn item(path: PathBuf, what: &str, remove: &str) -> Item {
    Item { present: path.exists(), path: path.to_string_lossy().into_owned(), what: what.into(), remove: remove.into() }
}

fn user_home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn kimi_config() -> PathBuf {
    std::env::var("KIMI_CODE_HOME").ok().filter(|d| !d.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| user_home().join(".kimi-code")).join("config.toml")
}

fn antigravity_hooks() -> PathBuf {
    user_home().join(".gemini/config/hooks.json")
}

/// The file `commands::write_claude_hooks` hands to an agent of this kind, without writing it.
fn hook_file(home: &Path, kind: Kind) -> PathBuf {
    match kind {
        Kind::CodeBuddy => home.join("codebuddy-hooks.json"),
        Kind::Kimi => kimi_config(),
        Kind::Antigravity => antigravity_hooks(),
        Kind::OpenCode => home.join("opencode/shifu-status.js"),
        Kind::Pi => home.join("pi/shifu-status.mjs"),
        _ => home.join("claude-hooks.json"),
    }
}

/// Whether one of the person's config files holds Shifu's hooks (a command running `<shifu> hook <kind> …`).
fn holds_shifu_hooks(path: &Path, kind: &str) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.contains(&format!(" hook {kind} ")))
}

pub fn collect(shifu: &str, installed: &[(Kind, String)]) -> Res<Added> {
    let home = shifu_home();
    let own_files = vec![
        item(home.join("claude-hooks.json"), "Claude Code 的状态 hooks 和 statusLine，启动时用 --settings 传入；你的 ~/.claude/settings.json 不动",
            "不经 Shifu 启动的 Claude 不读它；删掉即可，下次经 Shifu 启动会重写"),
        item(home.join("statusline.sh"), "Claude 的状态栏：先跑你自己设置的 statusLine，再记下额度给 Shifu 看",
            "同上"),
        item(home.join("codebuddy-hooks.json"), "CodeBuddy 的状态 hooks，启动时用 --settings 传入", "同上"),
        item(home.join("opencode/shifu-status.js"), "opencode 的状态插件，经 OPENCODE_CONFIG_CONTENT 加载；~/.config/opencode 不动", "同上"),
        item(home.join("pi/shifu-status.mjs"), "Pi 的状态扩展，经 --extension 加载；你的 Pi 设置不动", "同上"),
    ];
    let kimi = kimi_config();
    let antigravity = antigravity_hooks();
    let backup = |path: &Path| path.with_file_name(format!("{}.before-shifu", path.file_name().unwrap_or_default().to_string_lossy()));
    let your_files = vec![
        Item {
            present: holds_shifu_hooks(&kimi, "kimi"),
            path: kimi.to_string_lossy().into_owned(),
            what: "Kimi 只从这个文件读 hooks，所以 Shifu 把它的状态 hooks 加了进去（命令里含 \"hook kimi\"）".into(),
            remove: format!("删掉命令含 \"hook kimi\" 的 hooks 条目；或用 Shifu 第一次改之前的原样 {} 还原", backup(&kimi).display()),
        },
        Item {
            present: holds_shifu_hooks(&antigravity, "antigravity"),
            path: antigravity.to_string_lossy().into_owned(),
            what: "Antigravity 只从这个文件读 hooks，所以 Shifu 加了自己的一组（命令里含 \"hook antigravity\"）".into(),
            remove: format!("删掉命令含 \"hook antigravity\" 的那组；或用原样 {} 还原", backup(&antigravity).display()),
        },
    ];
    let perms = crate::launch::permissions();
    let launches = installed.iter().map(|(kind, command)| {
        let hooks = hook_file(&home, *kind).to_string_lossy().into_owned();
        Launch { agent: command.clone(), command: crate::launch::agent_command(*kind, command, shifu, &hooks, &[], perms) }
    }).collect();
    let note = |what: &str, agents: &str, text: String| Note { what: what.into(), agents: agents.into(), chars: Some(text.chars().count()), text };
    let context = vec![
        note("怎么找 Shifu 里别的对话（shifu status / read / ask / tell）", "新开的 Claude、Codex、Kimi 对话；/clear、压缩、恢复后再给一次", crate::hook::talk_note()?),
        note("电脑操作指南（截图、点击、浏览器、找文件的规矩）", "新开的 Claude、Codex、Kimi 对话", crate::hook::computer_note()?),
        Note { what: "所在任务的终点、重点和清单，以及怎么勾清单、记录".into(), agents: "对话属于某个任务、且任务有 goals/<任务>.md 时".into(),
            chars: None, text: format!("内容是那个任务的 {}，每个任务不同", home.join("goals/<任务>.md").display()) },
    ];
    Ok(Added { own_files, your_files, launches, context })
}

fn mark(present: bool) -> &'static str {
    if present { "有" } else { "无" }
}

pub fn render(added: &Added, with_context: bool) -> String {
    let mut out = vec!["Shifu 加给你的 Agent 的东西（只读；--context 看加进对话的原文，--json 机读）".to_string(), String::new()];
    out.push("一、Shifu 自己的文件（只在经 Shifu 启动时被加载）".into());
    for f in &added.own_files {
        out.push(format!("  [{}] {}\n       {}\n       去掉：{}", mark(f.present), f.path, f.what, f.remove));
    }
    out.push(String::new());
    out.push("二、改过的你自己的配置文件".into());
    for f in &added.your_files {
        if f.present {
            out.push(format!("  [改过] {}\n       {}\n       去掉：{}", f.path, f.what, f.remove));
        } else {
            out.push(format!("  [没改] {}", f.path));
        }
    }
    out.push(String::new());
    out.push("三、启动命令（装了的 Agent；每个对话另有环境变量 SHIFU_ID=<对话名>，以及找到 Agent 时的 PATH）".into());
    if added.launches.is_empty() {
        out.push("  （没找到装了的 Agent）".into());
    }
    for l in &added.launches {
        out.push(format!("  {}: {}", l.agent, l.command));
    }
    out.push(String::new());
    out.push("四、加进对话开头的文字".into());
    for n in &added.context {
        let size = n.chars.map(|c| format!("（{c} 字）")).unwrap_or_default();
        out.push(format!("  · {}{size}\n    给：{}", n.what, n.agents));
        if with_context {
            out.push(format!("    ---\n    {}\n    ---", n.text));
        }
    }
    out.join("\n")
}

pub fn cmd_added(args: &[String]) -> Res<()> {
    let (mut json, mut with_context) = (false, false);
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "--context" => with_context = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("shifu added 不认识 {other:?}\n{USAGE}")),
        }
    }
    let shifu = crate::commands::shifu_exe()?.to_string_lossy().into_owned();
    let path = crate::clis::agent_path().unwrap_or_else(|| std::env::var("PATH").unwrap_or_default());
    let found = crate::clis::detect(&path);
    let installed: Vec<(Kind, String)> = AGENTS.iter()
        .filter(|spec| found.iter().any(|f| f.kind == spec.id && f.path.is_some()))
        .map(|spec| (spec.kind, spec.commands[0].to_string()))
        .collect();
    let added = collect(&shifu, &installed)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&added).map_err(|e| e.to_string())?);
    } else {
        println!("{}", render(&added, with_context));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_lines_are_the_ones_shifu_really_runs() {
        let added = collect("/opt/shifu", &[(Kind::Claude, "claude".into()), (Kind::Pi, "pi".into())]).unwrap();
        let home = shifu_home();
        let claude = &added.launches[0];
        assert_eq!(claude.command, crate::launch::agent_command(Kind::Claude, "claude", "/opt/shifu",
            &home.join("claude-hooks.json").to_string_lossy(), &[], crate::launch::permissions()));
        assert!(claude.command.contains("--settings"));
        assert!(added.launches[1].command.contains("--extension") && added.launches[1].command.contains("pi/shifu-status.mjs"));
    }

    #[test]
    fn every_context_note_is_listed_with_its_real_text() {
        let added = collect("/opt/shifu", &[]).unwrap();
        assert_eq!(added.context[0].text, crate::hook::talk_note().unwrap());
        assert_eq!(added.context[1].text, crate::hook::computer_note().unwrap());
        let shown = render(&added, true);
        assert!(shown.contains(&added.context[1].text));
        assert!(!render(&added, false).contains(&added.context[1].text));
    }

    #[test]
    fn a_config_file_counts_as_changed_only_with_shifus_hook_command_in_it() {
        let dir = std::env::temp_dir().join(format!("shifu-added-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, "[[hooks]]\ncommand = \"/opt/shifu hook kimi SessionStart\"\n").unwrap();
        assert!(holds_shifu_hooks(&file, "kimi"));
        std::fs::write(&file, "model = \"k2\"\n").unwrap();
        assert!(!holds_shifu_hooks(&file, "kimi"));
        assert!(!holds_shifu_hooks(&dir.join("missing"), "kimi"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
