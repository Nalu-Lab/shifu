use shifu::{bridge, commands, computer, hook, sidebar};
use std::process::ExitCode;

const USAGE: &str = "shifu — 多 agent 终端工作台

用法:
  shifu                        打开工作台（没有会话就建一个）
  shifu new <agent> [目录] [-- 额外参数...]
                               开一个 agent：claude、codex 或任意命令名
                               --focus 建好后切到它
  shifu ls                     列出所有 agent
  shifu agents [--json]        这台 Mac 上找到哪些 Agent CLI、是否登录、怎么回报状态（含 agents.json 里自己加的）
  shifu jump                   跳到最急的在等你的 agent（先批准，再提问，再做完的）
  shifu status [--json]        Shifu 应用里每个对话在干什么、等了多久、在等什么、最后一句
  shifu tell <对话> [--from 谁] <话>
                               往停着的对话发消息；加 --queue --id <ID> 可向原会话排队追加
  shifu ask <对话> [--wait 秒] <问题>
                               问另一个对话并等它用 shifu reply 回答；等不到时答复自动送回你的对话
  shifu reply <提问编号> <答复>   回答别的对话用 shifu ask 问你的问题
  shifu read <对话> [行数]       看另一个对话最近显示的内容，不用去屏幕上打开它
  shifu inbox <对话> [消息ID] [--cancel]
                               查看追加消息回执，或取消尚未送入的消息
  shifu stepfun                用 Step Plan 订阅开始或继续 StepFun 会话
  shifu qwen                   用百炼 Token Plan 开始或继续 Qwen Code 会话
  shifu resume <对话名>         恢复进程已退出的桌面会话
  shifu workspace help         Git 工作区、并行撞车提示、合并环节与只读回收计划
  shifu help                   显示这段
  shifu sign [--task 任务] [--commit 提交] [--changes] 检查了什么…
                               记一次签字（在对话里签的是这个对话，对话外签的是你）；shifu signs [任务] 列出
  shifu added [--context]      Shifu 加给你的 Agent 的所有东西（hook 文件、改过的配置、启动参数、加进对话的文字）和怎么去掉
  shifu version                这份命令行的源码指纹，桌面应用用它核对两者是否配套
  shifu computer help          看窗口、点击、输入（macOS，不依赖 Orca）
  shifu find help              按用户的描述找本机文件：拖进 Shifu 的、微信收到的、下载的、Spotlight
  shifu browser help           浏览器 DOM、标签页、截图（Playwright）
  shifu web help               多个 Agent 并行查网页：按本机内存限额、排队、用完释放
  shifu remote help            从手机连接桌面应用里的现有会话

快捷键（在 Shifu 的 tmux 里，先按 Ctrl-b）:
  j  跳到等你的 agent    s  光标回侧栏    n  新建 agent";

/// Restore an exited desktop agent without restarting the application or another live pane.
fn cmd_resume(args: &[String]) -> Result<(), String> {
    let name = args.first().ok_or("用法：shifu resume <对话名>")?;
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let user_home = var("HOME").unwrap_or_default();
    let cfg = shifu::app_session::Config {
        home: var("SHIFU_HOME").map(Into::into).unwrap_or_else(|| std::path::Path::new(&user_home).join(".shifu/app")),
        socket: var("SHIFU_SOCKET").unwrap_or_else(|| "shifu-app".into()),
        // This CLI itself runs, so it stands in for the app's bundled copy when nothing is set.
        shifu_bin: shifu::clis::resolve_shifu(
            var("SHIFU_APP_SHIFU").as_deref(),
            std::env::current_exe().ok().as_deref(),
            &user_home,
            &var("PATH").unwrap_or_default(),
        )
        .unwrap_or_else(|| "shifu".into()),
        user_statusline: shifu::app_statusline::user_command_from_file(&std::path::Path::new(&user_home).join(".claude/settings.json")),
    };
    shifu::app_session::resume_agent(&cfg, name)
}

/// 会建、改或发东西的子命令：第一个参数是 -h/--help 时只打印用法，不能把它当成对话名或 agent 名。
fn subcommand_usage(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "new" => commands::NEW_USAGE,
        "tell" => "用法: shifu tell <对话名或话题里的几个字> [--from 谁] <要说的话>\n  加 --queue --id <ID> [--expires-at 秒] [--stop-file 路径] 可向原会话排队追加",
        "resume" => "用法: shifu resume <对话名>\n  恢复进程已退出的桌面会话",
        "inbox" => "用法: shifu inbox <对话名> [消息ID] [--cancel]",
        "act" => "用法: shifu act jump|right|below|own|even|finder|resume|close <名字> [页]",
        "status" => "用法: shifu status [--json]",
        "ask" => "用法: shifu ask <对话> [--wait 秒] <问题>",
        "reply" => "用法: shifu reply <提问编号> <答复>",
        "read" => "用法: shifu read <对话> [行数]",
        "agents" => shifu::clis::AGENTS_USAGE,
        "added" => shifu::added::USAGE,
        "sign" | "signs" => shifu::sign::USAGE,
        _ => return None,
    })
}

fn wants_help(args: &[String]) -> bool {
    matches!(args.get(1).map(String::as_str), Some("-h" | "--help"))
}

fn dispatch(args: &[String]) -> Result<(), String> {
    if let Some(usage) = args.first().and_then(|c| subcommand_usage(c)).filter(|_| wants_help(args)) {
        println!("{usage}");
        return Ok(());
    }
    match args.first().map(String::as_str) {
        None => commands::cmd_open(),
        Some("new") => commands::cmd_new(&args[1..]),
        Some("ls") => commands::cmd_ls(),
        Some("agents") => {
            bridge::default_to_app();
            shifu::clis::cmd_agents(&args[1..])
        }
        Some("jump") => commands::cmd_jump(),
        Some("computer") => computer::run(&args[1..]),
        Some("browser") => shifu::browser::run(&args[1..]),
        Some("find") => shifu::find::run(&args[1..]),
        Some("web") => shifu::web::run(&args[1..]),
        Some("remote") => shifu::remote::run(&args[1..]),
        Some("stepfun") => shifu::stepfun::run(&args[1..]),
        Some("qwen") => shifu::qwen::run(&args[1..]),
        Some("workspace") => shifu::workspace::run(&args[1..]),
        Some("tally") => commands::cmd_tally(),
        Some("act") => commands::cmd_act(&args[1..]),
        Some("status") => {
            bridge::default_to_app();
            bridge::cmd_status(&args[1..])
        }
        Some("tell") => {
            bridge::default_to_app();
            bridge::cmd_tell(&args[1..])
        }
        Some("resume") => {
            bridge::default_to_app();
            cmd_resume(&args[1..])
        }
        Some("inbox") => {
            bridge::default_to_app();
            bridge::cmd_inbox(&args[1..])
        }
        Some("ask") => {
            bridge::default_to_app();
            bridge::cmd_ask(&args[1..])
        }
        Some("reply") => {
            bridge::default_to_app();
            bridge::cmd_reply(&args[1..])
        }
        Some("read") => {
            bridge::default_to_app();
            bridge::cmd_read(&args[1..])
        }
        Some("sidebar") => sidebar::run(),
        Some("sign") => {
            bridge::default_to_app();
            shifu::sign::cmd_sign(&args[1..])
        }
        Some("signs") => {
            bridge::default_to_app();
            shifu::sign::cmd_signs(&args[1..])
        }
        Some("added") => {
            bridge::default_to_app();
            shifu::added::cmd_added(&args[1..])
        }
        Some("version") => {
            println!("{}", shifu::SOURCE);
            Ok(())
        }
        Some("help" | "-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("不认识的命令 {other:?}。运行 shifu help 看用法。")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn help_flag_is_usage_for_commands_that_create_or_send() {
        for cmd in ["new", "tell", "resume", "inbox", "act", "status", "ask", "reply", "read", "agents"] {
            assert!(subcommand_usage(cmd).is_some(), "{cmd}");
            assert!(wants_help(&s(&[cmd, "--help"])));
            assert!(wants_help(&s(&[cmd, "-h"])));
        }
        // 只有紧跟子命令的 --help 才算：发给对话的话里可以出现 --help
        assert!(!wants_help(&s(&["tell", "codex-1", "试试", "--help"])));
    }

    #[test]
    fn help_dispatch_does_not_touch_sessions() {
        for cmd in ["new", "tell", "resume", "inbox", "act", "status", "ask", "reply", "read", "agents"] {
            assert_eq!(dispatch(&s(&[cmd, "--help"])), Ok(()), "{cmd}");
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // hook 必须永远 exit 0 且不输出，单独走，不进统一的错误打印
    if args.first().map(String::as_str) == Some("hook") {
        hook::run(args.get(1).map(String::as_str).unwrap_or(""), args.get(2).map(String::as_str).unwrap_or(""));
        return ExitCode::SUCCESS;
    }
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("shifu: {e}");
            ExitCode::FAILURE
        }
    }
}
