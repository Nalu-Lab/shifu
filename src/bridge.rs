//! 给 Shifu 外面的人用的两条命令：`shifu status` 看每个对话在干什么，`shifu tell` 往一个对话里发一句话。
//! 项目经理（Shifu 里常驻的那个 Claude）和 Grok Bot 这类能在本机跑命令的助手都靠它们跟 Shifu 协作。
//! 没设 SHIFU_HOME 时看的是桌面应用（`~/.shifu/app`，tmux 服务 `shifu-app`），不是旧的终端版。

use crate::agent::{self, Res, now_secs, shifu_home};
use crate::status::{Status, format_age};
use crate::tmux::Tmux;
use crate::topic::{clean_title, hostname};
use serde::Serialize;
use serde_json::Value;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    /// Shifu 内部名（`claude-Workspace-3`），`tell` 用它最稳。
    pub name: String,
    pub kind: String,
    /// 显示名：用户起的名字，否则对话话题，否则内部名。
    pub title: String,
    pub task: Option<String>,
    pub task_id: Option<String>,
    pub task_title: Option<String>,
    pub status: Status,
    /// 进入当前状态的时刻（Unix 秒）。
    pub since: u64,
    pub last_message: Option<String>,
    /// 它在等什么（问的问题、要批准的命令、回复的收尾那句）；不在等人时没有。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    pub cwd: String,
    pub progress: Option<crate::supervision::Progress>,
    pub progress_error: Option<String>,
    /// Messages sent to it that are still waiting to go in (`inbox::waiting`); none when nothing waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queued: Option<Queued>,
    #[serde(skip)]
    pub pane: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Queued {
    pub count: usize,
    /// When the oldest one was queued (Unix seconds).
    pub oldest: u64,
    /// Why the oldest has not gone in, as the delivery loop last saw it.
    pub reason: Option<String>,
}

/// A message waiting this long is reported in `shifu status`: delivery normally takes a few seconds.
pub const STUCK_AFTER: u64 = 60;

/// 没设 SHIFU_HOME 就指向桌面应用。只在单线程的命令行开头调用。
pub fn default_to_app() {
    if std::env::var_os("SHIFU_HOME").is_none_or(|v| v.is_empty()) {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".shifu/app");
        // SAFETY: 命令行在派发命令之前调用，那时只有主线程。
        unsafe {
            std::env::set_var("SHIFU_HOME", home);
            std::env::set_var("SHIFU_SOCKET", "shifu-app");
        }
    }
}

/// Keep task identity separate from its display name: two tasks can share a name.
fn apply_tasks(rows: &mut [Row], file: &Value) {
    for t in file["tasks"].as_array().into_iter().flatten() {
        let Some(name) = t["name"].as_str() else { continue };
        let members: Vec<&str> = t["agents"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let automatic = t["auto_name"].as_bool() == Some(true);
        let title = if automatic {
            members.iter().find_map(|member| rows.iter().find(|row| row.name == *member).map(|row| row.title.as_str())).unwrap_or(name)
        } else { name }.to_string();
        for row in rows.iter_mut().filter(|row| members.contains(&row.name.as_str())) {
            // The legacy field still means a user-named task for CLI matching.
            if !automatic { row.task = Some(name.to_string()); }
            row.task_id = t["id"].as_str().map(str::to_string);
            row.task_title = Some(title.clone());
        }
    }
}

pub fn rows() -> Vec<Row> {
    let (agents, _) = agent::list();
    if agents.is_empty() {
        return Vec::new();
    }
    let tmux = Tmux::from_env();
    let snapshot = tmux.pane_snapshot(&agents);
    let mut rows: Vec<Row> = agents
        .into_iter()
        .map(|a| {
            let dir = Path::new(&a.cwd).file_name().and_then(|n| n.to_str()).unwrap_or(&a.cwd).to_string();
            let topic = a.pane_id.as_ref().and_then(|p| snapshot.titles.get(p)).and_then(|t| clean_title(t, &dir, hostname()));
            let mut status = a.effective_status(&snapshot.panes);
            // A fresh Codex session emits SessionStart only after its first prompt. Verify the visible
            // empty welcome composer before allowing that prompt; a live process alone is not readiness.
            if status == Status::Starting && a.kind == agent::Kind::Codex && a.session_id.is_none()
                && let Some(pane) = a.pane_id.as_deref()
                && codex_welcome(&tmux, pane)
            {
                status = Status::Idle;
            }
            let (progress, progress_error) = match crate::supervision::read(&shifu_home(), &a) {
                Ok(value) => (value, None), Err(error) => (None, Some(error)),
            };
            Row {
                progress, progress_error,
                title: a.label.clone().or(topic).unwrap_or_else(|| a.name.clone()),
                task: None,
                task_id: None,
                task_title: None,
                status,
                since: a.status_since,
                kind: a.kind.as_str().to_string(),
                last_message: a.last_message.clone(),
                waiting_for: a.waiting_for.clone().filter(|_| status.is_waiting()),
                cwd: a.cwd.clone(),
                pane: a.pane_id.clone(),
                queued: crate::inbox::waiting(&shifu_home(), &a.name).ok().flatten()
                    .map(|(count, oldest, reason)| Queued { count, oldest, reason }),
                name: a.name,
            }
        })
        .collect();
    if let Ok(text) = std::fs::read_to_string(shifu_home().join("tasks.json"))
        && let Ok(file) = serde_json::from_str::<Value>(&text)
    {
        apply_tasks(&mut rows, &file);
    }
    rows
}

/// Whether `pane` shows a Codex conversation nobody has typed in yet, waiting at its empty welcome composer.
pub fn codex_welcome(tmux: &Tmux, pane: &str) -> bool {
    tmux.run(["capture-pane", "-p", "-t", pane]).is_ok_and(|screen| codex_startup_prompt(&screen))
}

fn codex_startup_prompt(screen: &str) -> bool {
    screen.contains(">_ OpenAI Codex (")
        && screen.contains("To get started, describe a task")
        && screen.lines().any(|line| line.trim() == "› Ask Codex to do anything")
        && screen.contains("? for shortcuts")
        && !["esc to interrupt", "Do you trust", "Would you like", "Enter to confirm", "› 1."]
            .iter().any(|text| screen.contains(text))
}

const GROUPS: [(Status, &str); 6] = [
    (Status::NeedsApproval, "等你批准"),
    (Status::NeedsReply, "等你回复"),
    (Status::Running, "在干活"),
    (Status::Starting, "启动中"),
    (Status::Idle, "空闲"),
    (Status::Exited, "已结束"),
];

/// "N 条消息排队 X 没送进去：why", once the oldest has waited `STUCK_AFTER`.
fn stuck_line(row: &Row, now: u64) -> Option<String> {
    let q = row.queued.as_ref()?;
    let waited = now.saturating_sub(q.oldest);
    if waited < STUCK_AFTER {
        return None;
    }
    let why = match q.reason.as_deref() {
        Some(crate::inbox::WAIT_COMPOSER) => "输入框里有字，或 Shifu 认不出它的输入框".to_string(),
        Some(crate::inbox::WAIT_PANE) => "它的窗格现在显示的是别的东西".to_string(),
        Some(other) if other.starts_with(crate::inbox::WAIT_STATE) => format!("对话现在是 {}", other.trim_start_matches(crate::inbox::WAIT_STATE).trim()),
        Some(other) => other.to_string(),
        None => "还没轮到它（桌面应用开着时会送）".to_string(),
    };
    Some(format!("⚠ {} 条消息排队 {} 没送进去：{why}（shifu inbox {} 查看或取消）", q.count, format_age(waited), row.name))
}

fn one_line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max { flat } else { format!("{}…", flat.chars().take(max).collect::<String>()) }
}

/// 按急迫程度分组，组里等得最久的在前。
pub fn status_text(rows: &[Row], now: u64) -> String {
    if rows.is_empty() {
        return "Shifu 里没有对话。".to_string();
    }
    let mut out = String::new();
    for (status, heading) in GROUPS {
        let mut group: Vec<&Row> = rows.iter().filter(|r| r.status == status).collect();
        if group.is_empty() {
            continue;
        }
        group.sort_by_key(|r| r.since);
        out.push_str(&format!("{heading}（{}）\n", group.len()));
        for r in group {
            let task = r.task.as_deref().map(|t| format!("  任务「{t}」")).unwrap_or_default();
            out.push_str(&format!("  {}{}  {}  {}  [{}]\n", r.title, task, r.kind, format_age(now.saturating_sub(r.since)), r.name));
            if let Some(what) = r.waiting_for.as_deref() {
                out.push_str(&format!("    在等：{}\n", one_line(what, 140)));
            }
            if let Some(last) = r.last_message.as_deref().filter(|l| !l.trim().is_empty()) {
                out.push_str(&format!("    最后一句：{}\n", one_line(last, 140)));
            }
            if let Some(line) = stuck_line(r, now) {
                out.push_str(&format!("    {line}\n"));
            }
        }
    }
    out.trim_end().to_string()
}

/// 内部名完全一样的优先；否则显示名或任务名里含这几个字（不分大小写），只能有一个。
pub fn resolve<'a>(rows: &'a [Row], query: &str) -> Res<&'a Row> {
    if let Some(r) = rows.iter().find(|r| r.name == query) {
        return Ok(r);
    }
    let q = query.to_lowercase();
    let hits: Vec<&Row> = rows
        .iter()
        .filter(|r| r.title.to_lowercase().contains(&q) || r.task.as_deref().is_some_and(|t| t.to_lowercase().contains(&q)))
        .collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("没有叫「{query}」的对话。shifu status 看全部。")),
        many => Err(format!(
            "「{query}」对上了 {} 个对话，用方括号里的名字指定：{}",
            many.len(),
            many.iter().map(|r| format!("{}[{}]", r.title, r.name)).collect::<Vec<_>>().join("、")
        )),
    }
}

/// 只往停着的对话里发：在干活的会被插话，等批准的会把这句话当成对批准框的回答。
pub fn can_tell(r: &Row) -> Res<()> {
    match r.status {
        Status::Idle | Status::NeedsReply => Ok(()),
        Status::Running => Err(format!("「{}」还在干活，等它停下再发，不然会插进它手上的事。", r.title)),
        Status::NeedsApproval => Err(format!("「{}」在等 用户 批准，先处理批准再发。", r.title)),
        Status::Starting => Err(format!("「{}」还在启动，稍后再发。", r.title)),
        Status::Exited => Err(format!("「{}」已经结束了。", r.title)),
    }
}

pub fn message(from: Option<&str>, text: &str) -> String {
    match from {
        Some(f) => format!("（{f}转来）{text}"),
        None => text.to_string(),
    }
}

/// 用括号粘贴把整段话放进输入框（多行也不会提前提交），再按回车。
pub fn send(tmux: &Tmux, pane: &str, text: &str) -> Res<()> {
    let buffer = format!("shifu-tell-{}", pane.trim_start_matches('%'));
    tmux.run(["set-buffer", "-b", &buffer, "--", text])?;
    tmux.run(["paste-buffer", "-p", "-d", "-b", &buffer, "-t", pane])?;
    // 粘贴和回车贴得太近时，有的输入框还没收完粘贴就收到回车。
    std::thread::sleep(std::time::Duration::from_millis(300));
    tmux.run(["send-keys", "-t", pane, "Enter"]).map(|_| ())
}

pub fn cmd_status(args: &[String]) -> Res<()> {
    let rows = rows();
    let report = match args.first().map(String::as_str) {
        Some("--json") => serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?,
        None => {
            let now = now_secs();
            let mut text = status_text(&rows, now);
            if let Some(signed) = crate::sign::status_section(&shifu_home(), now) {
                text.push_str(&format!("\n{signed}"));
            }
            text
        }
        Some(other) => return Err(format!("shifu status 不认识 {other:?}；可以加 --json")),
    };
    crate::commands::write_report(|out| writeln!(out, "{report}"))
}

pub fn cmd_tell(args: &[String]) -> Res<()> {
    let mut from = None;
    let mut queued = false;
    let mut id = None;
    let mut expires_at = None;
    let mut stop_file = None;
    let mut rest = Vec::new();
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if a == "--queue" {
            queued = true;
        } else if a == "--stop-file" {
            stop_file = Some(std::path::PathBuf::from(iter.next().ok_or("--stop-file requires a path")?));
        } else if a == "--expires-at" {
            expires_at = Some(iter.next().ok_or("--expires-at requires Unix seconds")?.parse::<u64>().map_err(|_| "invalid --expires-at")?);
        } else if a == "--id" {
            id = Some(iter.next().ok_or("--id needs a message id")?.clone());
        } else if a == "--from" {
            from = Some(iter.next().ok_or("--from 后面要写是谁")?.clone());
        } else {
            rest.push(a.clone());
        }
    }
    let (Some(target), true) = (rest.first(), rest.len() > 1) else {
        return Err("用法: shifu tell <对话名或话题里的几个字> [--from 谁] <要说的话>".to_string());
    };
    let text = rest[1..].join(" ");
    let rows = rows();
    let row = resolve(&rows, target)?;
    if queued {
        let mut agent = agent::load(&row.name)?.ok_or("conversation disappeared")?;
        agent.status = row.status;
        let id = id.unwrap_or_else(|| format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
        let input = crate::inbox::enqueue(&shifu_home(), &agent, &id, &message(from.as_deref(), &text), expires_at, stop_file.as_deref())?;
        return print_input_receipt(&input);
    }
    if id.is_some() || expires_at.is_some() || stop_file.is_some() { return Err("--id, --expires-at and --stop-file require --queue".into()); }
    let has_session = agent::load(&row.name)?.is_some_and(|a| a.session_id.as_deref().is_some_and(|s| !s.is_empty()));
    if matches!(row.kind.as_str(), "claude" | "codex") && has_session {
        // Through the queue: it waits for an empty input box and checks the text before pressing Enter.
        // A Codex that has never been prompted has no session to check receipts against; it keeps the direct send.
        let input = enqueue_to(row, &message(from.as_deref(), &text))?;
        println!("{}", delivery_report(row, &await_delivery(&input, 20)));
        return Ok(());
    }
    can_tell(row)?;
    let pane = row.pane.as_deref().ok_or_else(|| format!("「{}」没有终端窗格", row.title))?;
    send(&Tmux::from_env(), pane, &message(from.as_deref(), &text))?;
    println!("已发给「{}」[{}]", row.title, row.name);
    Ok(())
}

fn new_id(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{prefix}-{}-{nanos}", std::process::id())
}

fn enqueue_to(row: &Row, text: &str) -> Res<crate::inbox::Input> {
    let mut agent = agent::load(&row.name)?.ok_or("conversation disappeared")?;
    agent.status = row.status;
    crate::inbox::enqueue(&shifu_home(), &agent, &new_id("tell"), text, None, None)
}

/// The desktop app sends queued messages; wait a little for it so the sender learns whether it went in.
fn await_delivery(input: &crate::inbox::Input, seconds: u64) -> crate::inbox::Input {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    let mut last = input.clone();
    while std::time::Instant::now() < end {
        match crate::inbox::receipt(&shifu_home(), &input.agent, &input.id) {
            Ok(now) if now.phase != crate::inbox::Phase::Queued && now.phase != crate::inbox::Phase::Delivering => return now,
            Ok(now) => last = now,
            Err(_) => break,
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    last
}

fn delivery_report(row: &Row, input: &crate::inbox::Input) -> String {
    use crate::inbox::Phase;
    let who = format!("「{}」[{}]", row.title, row.name);
    match input.phase {
        Phase::Written | Phase::Received => format!("已送进{who}"),
        Phase::Queued | Phase::Delivering => format!("已排队，{who}输入框空出来、Shifu 桌面版开着时送进去（编号 {}，shifu inbox {} {} 查）", input.id, input.agent, input.id),
        Phase::Cancelled => format!("没送进{who}：{}", input.reason.as_deref().unwrap_or("已取消")),
        Phase::Unknown => format!("不确定是否送进{who}：{}。去那个对话看一眼，别重发", input.reason.as_deref().unwrap_or("送的过程被打断")),
    }
}

#[derive(Serialize, serde::Deserialize)]
struct Ask {
    id: String,
    /// The asking conversation, when the question came from inside Shifu.
    asker: Option<String>,
    asker_title: String,
    target_title: String,
    /// The start of the question, so a late answer says what it answers.
    #[serde(default)]
    question: String,
    /// The `shifu ask` process waiting for the answer; once it has gone, the answer is queued to the asker.
    pid: u32,
}

fn asks_dir() -> Res<std::path::PathBuf> {
    let dir = shifu_home().join("asks");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn ask_files(id: &str) -> Res<(std::path::PathBuf, std::path::PathBuf)> {
    if !id.starts_with("ask-") || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(format!("不是提问编号：{id}"));
    }
    let dir = asks_dir()?;
    Ok((dir.join(format!("{id}.json")), dir.join(format!("{id}.reply"))))
}

fn self_command() -> String {
    std::env::current_exe().ok().and_then(|p| p.to_str().map(crate::launch::sh_quote)).unwrap_or_else(|| "shifu".into())
}

fn question_text(asker_title: &str, id: &str, question: &str) -> String {
    format!("（{asker_title}问你，编号 {id}）{question}\n\n答完运行 {} reply {id} \"你的答复\"，答复会直接回到它那里。", self_command())
}

/// `shifu ask`: put a question to another conversation and wait for its `shifu reply`.
pub fn cmd_ask(args: &[String]) -> Res<()> {
    let mut wait = 100u64;
    let mut rest = Vec::new();
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if a == "--wait" {
            wait = iter.next().and_then(|v| v.parse().ok()).ok_or("--wait 后面写秒数")?;
        } else {
            rest.push(a.clone());
        }
    }
    let (Some(target), true) = (rest.first(), rest.len() > 1) else {
        return Err("用法: shifu ask <对话> [--wait 秒] <问题>".into());
    };
    let question = rest[1..].join(" ");
    let rows = rows();
    let row = resolve(&rows, target)?;
    let asker = std::env::var("SHIFU_ID").ok().filter(|n| !n.is_empty());
    if asker.as_deref() == Some(row.name.as_str()) {
        return Err("不能问自己".into());
    }
    let asker_title = asker.as_deref()
        .map(|n| rows.iter().find(|r| r.name == n && r.title != n).map_or(n.to_string(), |r| format!("{n}（{}）", r.title)))
        .unwrap_or_else(|| "Shifu 外的程序".into());
    let id = new_id("ask");
    let (record, reply) = ask_files(&id)?;
    let ask = Ask { id: id.clone(), asker, asker_title: asker_title.clone(), target_title: row.title.clone(),
        question: question.chars().take(80).collect(), pid: std::process::id() };
    crate::app_session::write_atomic(&record, &serde_json::to_string(&ask).map_err(|e| e.to_string())?)?;
    let input = enqueue_to(row, &question_text(&asker_title, &id, &question))?;
    let sent = await_delivery(&input, wait.min(20));
    if matches!(sent.phase, crate::inbox::Phase::Cancelled | crate::inbox::Phase::Unknown) {
        println!("{}", delivery_report(row, &sent));
        return Ok(());
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(wait);
    loop {
        // Checked once more after the deadline: a reply written before this process exits is never lost.
        if let Ok(answer) = std::fs::read_to_string(&reply) {
            println!("「{}」回复：\n{answer}", row.title);
            return Ok(());
        }
        if std::time::Instant::now() >= end { break; }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    if ask.asker.is_some() {
        println!("「{}」还没回（编号 {id}）。它回复后会自动送进你这个对话，不用守着。", row.title);
    } else {
        println!("「{}」还没回（编号 {id}）。回复后存在 {}", row.title, reply.display());
    }
    Ok(())
}

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// `shifu reply`: answer a `shifu ask`. A waiting asker gets it at once; otherwise it is queued to the asker.
pub fn cmd_reply(args: &[String]) -> Res<()> {
    let (Some(id), true) = (args.first(), args.len() > 1) else {
        return Err("用法: shifu reply <提问编号> <答复>".into());
    };
    let answer = args[1..].join(" ");
    if answer.trim().is_empty() { return Err("答复是空的".into()); }
    let (record, reply) = ask_files(id)?;
    let ask: Ask = serde_json::from_str(&std::fs::read_to_string(&record).map_err(|_| format!("没有编号 {id} 的提问"))?)
        .map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&reply)
        .map_err(|_| format!("编号 {id} 已经回复过了"))?;
    file.write_all(answer.as_bytes()).map_err(|e| e.to_string())?;
    drop(file);
    if alive(ask.pid) {
        println!("已回给{}（它正在等）", ask.asker_title);
        return Ok(());
    }
    let Some(asker) = ask.asker.as_deref() else {
        println!("已存下答复；提问的程序已经不在等了");
        return Ok(());
    };
    let rows = rows();
    let row = rows.iter().find(|r| r.name == asker).ok_or_else(|| format!("提问的对话 {asker} 已经不在了；答复存在 {}", reply.display()))?;
    let input = enqueue_to(row, &format!("（{}回复你之前的提问「{}」）{answer}", ask.target_title, ask.question))?;
    println!("{}", delivery_report(row, &await_delivery(&input, 20)));
    Ok(())
}

/// `shifu read`: the last lines another conversation shows, so an agent never has to open it on screen.
pub fn cmd_read(args: &[String]) -> Res<()> {
    let (Some(target), true) = (args.first(), args.len() <= 2) else {
        return Err("用法: shifu read <对话> [行数]".into());
    };
    let lines: u32 = match args.get(1) { Some(n) => n.parse().map_err(|_| "行数要是数字")?, None => 80 };
    let rows = rows();
    let row = resolve(&rows, target)?;
    let pane = row.pane.as_deref().ok_or_else(|| format!("「{}」没有终端窗格", row.title))?;
    let start = format!("-{}", lines.clamp(1, 2000));
    let screen = Tmux::from_env().run(["capture-pane", "-J", "-p", "-S", &start, "-t", pane])?;
    println!("「{}」[{}] {}\n{}", row.title, row.name, row.status.label(), screen.trim_end());
    Ok(())
}

fn print_input_receipt(input: &crate::inbox::Input) -> Res<()> {
    println!("{}", serde_json::json!({"id": input.id, "agent": input.agent, "phase": input.phase, "reason": input.reason}));
    Ok(())
}

pub fn cmd_inbox(args: &[String]) -> Res<()> {
    if args.len() == 1 {
        let rows = crate::inbox::recent(&shifu_home(), &args[0])?;
        println!("{}", serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if !(args.len() == 2 || args.len() == 3 && args[2] == "--cancel") {
        return Err("usage: shifu inbox <exact conversation name> [message id] [--cancel]".into());
    }
    let input = if args.len() == 3 { crate::inbox::cancel(&shifu_home(), &args[0], &args[1])? }
        else { crate::inbox::receipt(&shifu_home(), &args[0], &args[1])? };
    print_input_receipt(&input)
}

#[cfg(test)]
mod stuck_tests {
    use super::*;

    fn with_queue(oldest: u64, reason: Option<&str>) -> Row {
        Row {
            name: "codex-review".into(), kind: "codex".into(), title: "codex review".into(), task: None, task_id: None, task_title: None,
            status: Status::NeedsReply, since: 0, last_message: None, waiting_for: None, cwd: "/w".into(), progress: None, progress_error: None,
            queued: Some(Queued { count: 2, oldest, reason: reason.map(Into::into) }), pane: None,
        }
    }

    #[test]
    fn a_message_waiting_over_a_minute_is_reported_with_its_reason() {
        assert_eq!(stuck_line(&with_queue(1000, Some(crate::inbox::WAIT_COMPOSER)), 1030), None, "a few seconds is normal");
        let line = stuck_line(&with_queue(100, Some(crate::inbox::WAIT_COMPOSER)), 1000).unwrap();
        assert!(line.contains("2 条消息") && line.contains("认不出它的输入框") && line.contains("shifu inbox codex-review"), "{line}");
        let busy = stuck_line(&with_queue(100, Some(&format!("{} needs_approval", crate::inbox::WAIT_STATE))), 1000).unwrap();
        assert!(busy.contains("对话现在是 needs_approval"), "{busy}");
        assert!(stuck_line(&with_queue(100, None), 1000).unwrap().contains("还没轮到"));
        let text = status_text(&[with_queue(100, Some(crate::inbox::WAIT_PANE))], 1000);
        assert!(text.contains("⚠ 2 条消息排队"), "{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, title: &str, task: Option<&str>, status: Status, since: u64, last: Option<&str>) -> Row {
        Row {
            name: name.into(),
            kind: "claude".into(),
            title: title.into(),
            task: task.map(Into::into),
            task_id: None,
            task_title: None,
            progress: None,
            progress_error: None,
            status,
            since,
            last_message: last.map(Into::into),
            waiting_for: None,
            cwd: "/w".into(),
            pane: Some("%1".into()),
            queued: None,
        }
    }

    #[test]
    fn task_identity_and_automatic_titles_survive_the_remote_list() {
        let mut rows = [
            row("a", "自动话题", None, Status::NeedsReply, 1, None),
            row("b", "第二个Agent", None, Status::Running, 2, None),
            row("c", "另一个话题", None, Status::Idle, 3, None),
            row("loose", "独立会话", None, Status::Idle, 4, None),
        ];
        apply_tasks(&mut rows, &serde_json::json!({"tasks": [
            {"id": "t1", "name": "自动任务", "auto_name": true, "agents": ["missing", "a", "b"]},
            {"id": "t2", "name": "自动话题", "auto_name": false, "agents": ["c"]},
        ]}));
        let json = serde_json::to_value(&rows).unwrap();
        assert_eq!(json[0]["task_id"], "t1");
        assert_eq!(json[1]["task_id"], "t1");
        assert_eq!(json[0]["task_title"], "自动话题");
        assert_eq!(json[1]["task_title"], "自动话题");
        assert!(json[0]["task"].is_null());
        assert_eq!(json[2]["task_id"], "t2");
        assert_eq!(json[2]["task"], "自动话题");
        assert!(json[3]["task_id"].is_null());
    }

    #[test]
    fn status_groups_by_urgency_oldest_first() {
        let rows = [
            row("c-1", "相册云同步", Some("游戏"), Status::Running, 900, None),
            row("c-2", "股市", None, Status::NeedsReply, 500, Some("看完了，\n结论是  跌")),
            Row { waiting_for: Some("Bash：npm publish".into()), ..row("c-3", "Kimi 接入", None, Status::NeedsApproval, 990, None) },
            row("c-4", "旧的", None, Status::NeedsReply, 100, None),
        ];
        let text = status_text(&rows, 1000);
        let order: Vec<&str> = ["等你批准（1）", "Kimi 接入", "在等：Bash：npm publish", "等你回复（2）", "旧的", "股市", "最后一句：看完了， 结论是 跌", "在干活（1）", "相册云同步  任务「游戏」"]
            .into_iter()
            .collect();
        let mut at = 0;
        for want in order {
            let found = text[at..].find(want).unwrap_or_else(|| panic!("{want:?} not after {at} in\n{text}"));
            at += found;
        }
    }

    #[test]
    fn resolve_by_exact_name_then_unique_words() {
        let rows = [
            row("claude-W", "相册云端同步", None, Status::Idle, 0, None),
            row("claude-W-2", "股市暴跌", Some("运营"), Status::Idle, 0, None),
            row("codex-W", "股市日报", None, Status::Idle, 0, None),
        ];
        assert_eq!(resolve(&rows, "claude-W").unwrap().name, "claude-W");
        assert_eq!(resolve(&rows, "相册").unwrap().name, "claude-W");
        assert_eq!(resolve(&rows, "运营").unwrap().name, "claude-W-2");
        let many = resolve(&rows, "股市").unwrap_err();
        assert!(many.contains("2 个") && many.contains("[claude-W-2]") && many.contains("[codex-W]"), "{many}");
        assert!(resolve(&rows, "没有").is_err());
    }

    #[test]
    fn only_stopped_conversations_take_a_message() {
        for s in [Status::Idle, Status::NeedsReply] {
            assert!(can_tell(&row("a", "a", None, s, 0, None)).is_ok());
        }
        for s in [Status::Running, Status::NeedsApproval, Status::Starting, Status::Exited] {
            assert!(can_tell(&row("a", "a", None, s, 0, None)).is_err(), "{s:?}");
        }
    }

    #[test]
    fn a_relayed_message_says_who_sent_it() {
        assert_eq!(message(Some("项目经理"), "接着做云同步"), "（项目经理转来）接着做云同步");
        assert_eq!(message(None, "接着做"), "接着做");
    }
}
