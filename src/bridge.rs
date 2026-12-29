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

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Row {
    /// Shifu 内部名（`claude-Workspace-3`），`tell` 用它最稳。
    pub name: String,
    pub kind: String,
    /// 显示名：用户起的名字，否则对话话题，否则内部名。
    pub title: String,
    /// Explicit label or actual pane topic, before falling back to the internal conversation name.
    #[serde(skip)]
    pub(crate) member_title: Option<String>,
    pub task: Option<String>,
    pub task_id: Option<String>,
    pub task_title: Option<String>,
    /// It leads its task of several conversations (#355): the first in the task's own order (`task_lead`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lead: bool,
    pub status: Status,
    /// Ended because Shifu put it to sleep to free memory (#361): a message wakes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asleep: bool,
    /// 进入当前状态的时刻（Unix 秒）。
    pub since: u64,
    pub last_message: Option<String>,
    /// 它在等什么（问的问题、要批准的命令、回复的收尾那句）；不在等人时没有。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    /// What it waits on the person for (`none` when it waits on nobody, or on a wait from before kinds were recorded).
    #[serde(default)]
    pub wait_kind: crate::status::WaitKind,
    /// The id of that wait (`Agent::wait`); absent when there is none. A later answer names it, so a stale one can be
    /// refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_id: Option<String>,
    /// "Not now": the person put this wait aside until then (Unix seconds; `snooze`). Absent when it is not snoozed or
    /// its time has come. `status` still says what it waits on; the text lists it under Snoozed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<u64>,
    /// "Done, let it rest": the person ended the wait of its finished turn (`rest`). It then waits on nobody: `status`
    /// is `idle`, with no wait.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rested: bool,
    /// The question it asked the person and waits on (`shifu ask --you`), filled by `shifu status` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<crate::ask_you::Pending>,
    /// Its task's latest sign-off (`shifu sign`), filled by `shifu status --json` only; absent when the task has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_signoff: Option<crate::sign::TaskSignoff>,
    pub cwd: String,
    pub progress: Option<crate::supervision::Progress>,
    pub progress_error: Option<String>,
    /// What its pane's process tree takes (#285); filled by `shifu status` only, `null` when it has no live pane.
    #[serde(default)]
    pub memory: Option<crate::memory::Usage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<crate::inbox::Queued>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue_unreadable: bool,
    /// Why Shifu's idle sleep last left it awake during the wait it is in (#513), from the sleep log
    /// (`sleep_log`); filled by `shifu status` only, absent when it was not refused since that wait began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_awake: Option<crate::sleep_log::KeptAwake>,
    #[serde(skip)]
    pub pane: Option<String>,
    /// Its pane's process, from the same tmux query as its status.
    #[serde(skip)]
    pub pane_pid: Option<i32>,
    /// Local delivery checks only. Neither identifier belongs in the public status response.
    #[serde(skip)]
    created_at: u64,
    #[serde(skip)]
    session_id: Option<String>,
}

/// Set when `default_to_app` chose the app's home because SHIFU_HOME was not set: `shifu status` then also shows
/// the terminal workbench's conversations (`terminal_rows`), which `shifu new` outside the app starts in `~/.shifu`.
static CHOSE_APP_HOME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 没设 SHIFU_HOME 就指向桌面应用。只在单线程的命令行开头调用。
pub fn default_to_app() {
    if std::env::var_os("SHIFU_HOME").is_none_or(|v| v.is_empty()) {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".shifu/app");
        // SAFETY: 命令行在派发命令之前调用，那时只有主线程。
        unsafe {
            std::env::set_var("SHIFU_HOME", home);
            std::env::set_var("SHIFU_SOCKET", "shifu-app");
        }
        CHOSE_APP_HOME.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// How long `status` waits for the terminal workbench's list: it is extra, and never holds back the app's.
const TERMINAL_DEADLINE: std::time::Duration = std::time::Duration::from_secs(1);

/// The terminal workbench's part of `shifu status`: its conversations, and a note when some or all of them could not
/// be listed (so "none" is never said for a list that was not read).
#[derive(Debug, Default)]
pub struct TerminalPart {
    pub rows: Vec<Row>,
    pub signoffs: Option<String>,
    pub note: Option<String>,
}

/// What `status --terminal-part` reports for its home (internal: the child `terminal_part` runs): its conversations,
/// how many records could not be read, and why the records folder could not be read at all.
#[derive(Debug, Default, Serialize, serde::Deserialize)]
struct TerminalReport {
    rows: Vec<Row>,
    unreadable: usize,
    error: Option<String>,
}

#[derive(Serialize, serde::Deserialize)]
struct TerminalStatus {
    #[serde(flatten)]
    conversations: TerminalReport,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signoffs: Option<String>,
}

/// `TerminalReport` for this process's home. A missing `agents/` folder is an empty list; any other error reading
/// it is reported, as is each record `agent::list` could not use.
fn terminal_report() -> TerminalReport {
    let dir = shifu_home().join("agents");
    match std::fs::read_dir(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return TerminalReport::default(),
        Err(e) => return TerminalReport { error: Some(format!("{}: {e}", dir.display())), ..TerminalReport::default() },
        Ok(_) => {}
    }
    let (agents, problems) = agent::list();
    // Measured here, where its tmux server's pane pids are known; the report carries only the figures.
    let rows = status_rows(agents);
    TerminalReport { rows, unreadable: problems.len(), error: None }
}

/// The conversations `shifu new` started in the terminal workbench (`~/.shifu`, tmux server `shifu`), when this run
/// looks at the app's home only because SHIFU_HOME was unset. Everything about its records is read by this same CLI
/// with that home set (`status --terminal-part`), within `TERMINAL_DEADLINE`, so nothing here switches homes or
/// reads them unbounded; only a missing `agents/` folder is known here, without starting anything.
fn terminal_part() -> TerminalPart {
    if !CHOSE_APP_HOME.load(std::sync::atomic::Ordering::Relaxed) {
        return TerminalPart::default();
    }
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".shifu");
    if matches!(home.join("agents").try_exists(), Ok(false)) && matches!(home.join("signoffs").try_exists(), Ok(false)) {
        return TerminalPart::default();
    }
    let failed = |why: String| TerminalPart {
        rows: Vec::new(),
        signoffs: None,
        note: Some(crate::trf!("终端工作台的对话这次没列出来（{why}）；运行 shifu ls 看。", "The terminal workbench's conversations could not be listed this time ({why}); run shifu ls to see them.")),
    };
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return failed(e.to_string()),
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["status", TERMINAL_PART_ARG]).env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "shifu").stdin(std::process::Stdio::null());
    let limits = crate::subprocess::Limits { timeout: TERMINAL_DEADLINE, max_bytes: 4 * 1024 * 1024, own_group: true };
    let out = match crate::subprocess::run(&mut cmd, &limits) {
        Ok(out) => out,
        Err(e) => return failed(e.to_string()),
    };
    if out.timed_out() {
        return failed(crate::trf!("{} 秒内没读完", "not read within {} s", TERMINAL_DEADLINE.as_secs()));
    }
    if !out.status.is_some_and(|s| s.success()) || out.stdout_truncated {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err.lines().next().unwrap_or("").trim().trim_start_matches("shifu: ");
        return failed(if first.is_empty() { crate::lang::tr("出错了", "it failed").to_string() } else { first.to_string() });
    }
    let TerminalStatus { conversations: report, signoffs } = match serde_json::from_slice::<TerminalStatus>(&out.stdout) {
        Ok(report) => report,
        Err(e) => return failed(e.to_string()),
    };
    if let Some(error) = report.error {
        return failed(error);
    }
    let unreadable = report.unreadable;
    let note = (unreadable > 0).then(|| crate::trf!(
        "{} 里有 {unreadable} 条对话记录读不了；shifu ls 会说明原因。",
        "{unreadable} conversation record(s) in {} could not be read; shifu ls says why.",
        home.join("agents").display()
    ));
    TerminalPart { rows: report.rows, signoffs, note }
}

/// `status`'s internal argument for `terminal_part`'s child.
const TERMINAL_PART_ARG: &str = "--terminal-part";

/// `status_text` for the app's conversations, then the terminal workbench's under their own heading, with its note.
/// With none in the app, only the terminal's part: a newcomer who ran `shifu new` sees the conversation they just
/// started, and a terminal list that could not be read is never summed up as "no conversations".
pub fn status_text_with_terminal(app: &[Row], terminal: &TerminalPart, now: u64) -> String {
    status_sections(app, None, terminal, now)
}

fn status_sections(app: &[Row], app_signoffs: Option<String>, terminal: &TerminalPart, now: u64) -> String {
    let mut app_text = status_text(app, now);
    if let Some(signs) = &app_signoffs { app_text.push_str(&format!("\n\n{signs}")); }
    if terminal.rows.is_empty() && terminal.note.is_none() && terminal.signoffs.is_none() { return app_text; }
    let mut section = crate::lang::tr(
        "终端工作台里的对话（shifu new 开的；运行 shifu 打开它）：",
        "In the terminal workbench (started with shifu new; run shifu to open it):",
    ).to_string();
    if !terminal.rows.is_empty() {
        section.push('\n');
        section.push_str(&status_text(&terminal.rows, now));
    }
    if let Some(note) = &terminal.note {
        section.push_str(&format!("\n  {note}"));
    }
    if let Some(signs) = &terminal.signoffs { section.push_str(&format!("\n\n{signs}")); }
    if app.is_empty() && app_signoffs.is_none() { section } else { format!("{app_text}\n\n{section}") }
}

/// Keep task identity separate from its display name: two tasks can share a name.
/// A task's lead (#355): the first of its conversations in its dragged order (`agent_order`), else in the order they
/// started (`agents`), skipping one that no longer `exists`. The app's `taskLead` (app/src/tasks.ts) is the same rule.
pub(crate) fn task_lead<'a>(order: &[&'a str], agents: &[&'a str], exists: impl Fn(&str) -> bool) -> Option<&'a str> {
    order.iter().chain(agents).copied().find(|name| agents.contains(name) && exists(name))
}

fn strings(value: &Value) -> Vec<&str> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

fn apply_tasks(rows: &mut [Row], file: &Value) {
    for t in file["tasks"].as_array().into_iter().flatten() {
        let Some(name) = t["name"].as_str() else { continue };
        let members = strings(&t["agents"]);
        let present = |member: &str| rows.iter().any(|row| row.name == member);
        let order = t["id"].as_str().map(|id| strings(&file["agent_order"][id])).unwrap_or_default();
        // A task of one conversation has no lead to speak of, and a Simple task has none at all.
        let team = crate::taskmode::is_team(t) && members.iter().filter(|m| present(m)).count() > 1;
        let lead = team.then(|| task_lead(&order, &members, present)).flatten()
            .map(str::to_string);
        let automatic = t["auto_name"].as_bool() == Some(true);
        let title = if automatic {
            members.iter().find_map(|member| rows.iter().find(|row| row.name == *member).map(|row| row.title.as_str())).unwrap_or(name)
        } else { name }.to_string();
        for row in rows.iter_mut().filter(|row| members.contains(&row.name.as_str())) {
            // The legacy field still means a user-named task for CLI matching.
            if !automatic { row.task = Some(name.to_string()); }
            row.task_id = t["id"].as_str().map(str::to_string);
            row.task_title = Some(title.clone());
            row.lead = lead.as_deref() == Some(row.name.as_str());
        }
    }
}

pub fn rows() -> Vec<Row> {
    rows_of(agent::list().0, false)
}

fn status_rows(agents: Vec<agent::Agent>) -> Vec<Row> {
    let mut rows = rows_of(agents, true);
    add_memory(&mut rows);
    add_kept_awake(&mut rows, &shifu_home());
    rows
}

/// For each conversation waiting on a reply or let rest (and awake), the reason idle sleep gave when it last refused it, when
/// that is the latest thing the sleep log says of it and came after this wait began (`Row::kept_awake`). The log is
/// read only when such a conversation is there.
fn add_kept_awake(rows: &mut [Row], home: &Path) {
    let waiting = |r: &Row| (r.status == Status::NeedsReply || r.rested) && !r.asleep;
    if !rows.iter().any(waiting) {
        return;
    }
    let latest = crate::sleep_log::latest(home);
    for r in rows.iter_mut().filter(|r| waiting(r)) {
        r.kept_awake = latest.get(&r.name)
            .filter(|e| e.event == crate::sleep_log::Event::KeptAwake && e.at >= r.since)
            .map(|e| crate::sleep_log::KeptAwake { at: e.at, reason: e.reason.clone() });
    }
}

/// `rows` for records already read.
fn rows_of(agents: Vec<agent::Agent>, include_queue: bool) -> Vec<Row> {
    if agents.is_empty() {
        return Vec::new();
    }
    let tmux = Tmux::from_env();
    let snapshot = tmux.pane_snapshot(&agents);
    let home = shifu_home();
    let snoozes = crate::snooze::Snoozes::load(&home);
    let rests = crate::rest::Rests::of(&home);
    let now = now_secs();
    let mut rows: Vec<Row> = agents
        .into_iter()
        .map(|a| {
            let dir = Path::new(&a.cwd).file_name().and_then(|n| n.to_str()).unwrap_or(&a.cwd).to_string();
            let topic = a.pane_id.as_ref().and_then(|p| snapshot.titles.get(p)).and_then(|t| clean_title(t, &dir, hostname()));
            let member_title = a.label.clone().filter(|label| !label.is_empty()).or(topic);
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
            let pane_pid = a.pane_id.as_ref().and_then(|p| snapshot.pids.get(p)).copied();
            // Let rest, it is shown as waiting on nobody. Its record still says it finished a turn, and that is what
            // sleep, closing and messages go by.
            let marked = crate::rest::marked(&home, &a, status);
            let ask = (include_queue || marked).then(|| rests.ask(&a, status)).flatten();
            let rested = marked && ask.is_none();
            let shown = if rested { Status::Idle } else { status };
            let (wait_kind, wait_id) = a.wait_shown(shown);
            let snoozed_until = snoozes.of(&a, shown, now);
            let queue = if include_queue { crate::inbox::queued(&home, &a, pane_pid) } else { Ok(None) };
            let ask = ask.filter(|_| include_queue);
            Row {
                queue_unreadable: queue.is_err(),
                queued: queue.unwrap_or_default(),
                kept_awake: None,
                progress, progress_error,
                title: member_title.clone().unwrap_or_else(|| a.name.clone()),
                member_title,
                task: None,
                task_id: None,
                task_title: None,
                lead: false,
                asleep: a.asleep && status == Status::Exited,
                status: shown,
                since: a.status_since,
                kind: a.kind.as_str().to_string(),
                last_message: a.last_message.clone(),
                waiting_for: a.waiting_for.clone().filter(|_| shown.is_waiting()),
                wait_kind,
                wait_id,
                snoozed_until,
                rested,
                ask,
                task_signoff: None,
                cwd: a.cwd.clone(),
                memory: None,
                pane_pid,
                pane: a.pane_id.clone(),
                created_at: a.created_at,
                session_id: a.session_id,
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
    // Codex 0.171 dropped the "To get started, describe a task" line under its header (it draws its logo there),
    // so the header and the empty box with its footer are what a fresh one shows in every version.
    screen.contains(">_ OpenAI Codex (")
        // `»` from the Codex with the "← for agents" footer, `›` before it (see `inbox::composer_line`).
        && screen.lines().any(|line| matches!(line.trim(), "› Ask Codex to do anything" | "» Ask Codex to do anything"))
        && screen.contains("? for shortcuts")
        && !["esc to interrupt", "Do you trust", "Would you like", "Enter to confirm", "› 1."]
            .iter().any(|text| screen.contains(text))
}

const GROUPS: [(Status, &str, &str); 6] = [
    (Status::NeedsApproval, "等你批准", "Needs approval"),
    (Status::NeedsReply, "等你回复", "Needs reply"),
    (Status::Running, "在干活", "Working"),
    (Status::Starting, "启动中", "Starting"),
    (Status::Idle, "空闲", "Idle"),
    (Status::Exited, "已结束", "Ended"),
];

fn one_line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max { flat } else { format!("{}…", flat.chars().take(max).collect::<String>()) }
}

/// Since when `row` is as the text dates and orders it: its status, or, while it waits on the person with a question of
/// `shifu ask --you`, that question, which has waited since it was asked, whatever turns ended since (#563).
fn waiting_since(row: &Row) -> u64 {
    row.ask.as_ref().map(|ask| ask.at).filter(|&at| at > 0 && row.status == Status::NeedsReply).unwrap_or(row.since)
}

/// 按急迫程度分组，组里等得最久的在前。
pub fn status_text(rows: &[Row], now: u64) -> String {
    if rows.is_empty() {
        return crate::lang::tr("Shifu 里没有对话。", "No conversations in Shifu.").to_string();
    }
    // A snoozed wait ("Not now", `snooze`) is listed on its own after the waits on the person, soonest back first.
    let snoozed = |r: &&Row| r.snoozed_until.is_some_and(|until| until > now);
    let mut groups: Vec<(&str, Vec<&Row>)> = Vec::new();
    for (status, zh, en) in GROUPS {
        let mut group: Vec<&Row> = rows.iter().filter(|r| r.status == status && !snoozed(r)).collect();
        group.sort_by_key(|r| waiting_since(r));
        groups.push((crate::lang::tr(zh, en), group));
        if status == Status::NeedsReply {
            let mut group: Vec<&Row> = rows.iter().filter(snoozed).collect();
            group.sort_by_key(|r| (r.snoozed_until, r.since));
            groups.push((crate::lang::tr("稍后再说", "Snoozed"), group));
        }
    }
    let mut out = String::new();
    for (heading, group) in groups {
        if group.is_empty() {
            continue;
        }
        out.push_str(&crate::trf!("{heading}（{}）\n", "{heading} ({})\n", group.len()));
        for r in group {
            let task = r.task.as_deref().map(|t| crate::trf!("  任务「{t}」", "  task \"{t}\"")).unwrap_or_default();
            // An automatic task name is not in `task`; the lead mark still says which task it leads.
            let task = match (r.lead, r.task.as_deref(), r.task_title.as_deref()) {
                (false, _, _) => task,
                (true, Some(_), _) | (true, None, None) => format!("{task}{}", crate::lang::tr("（组长）", " (lead)")),
                (true, None, Some(t)) => crate::trf!("  任务「{t}」的组长", "  lead of task \"{t}\""),
            };
            let memory = r.memory.map(|m| format!("  {}", crate::memory::format_bytes(m.bytes))).unwrap_or_default();
            let asleep = if r.asleep { crate::lang::tr("  睡着（发消息会叫醒）", "  asleep (a message wakes it)") } else { "" };
            out.push_str(&format!("  {}{}  {}  {}{memory}{asleep}  [{}]\n", r.title, task, r.kind, format_age(now.saturating_sub(waiting_since(r))), r.name));
            if r.queue_unreadable {
                out.push_str(crate::lang::tr("    无法读取消息队列。\n", "    Could not read the message queue.\n"));
            }
            if let Some(q) = &r.queued && now.saturating_sub(q.oldest) > 60 {
                let age = format_age(now.saturating_sub(q.oldest));
                let why = q.reason.description();
                out.push_str(&crate::trf!("    消息排队 {} 条，最早一条已等 {age}（{why}）。\n",
                    "    Messages queued: {}. Oldest has waited {age} ({why}).\n", q.count));
            }
            if let Some(kept) = &r.kept_awake {
                let secs = now.saturating_sub(kept.at);
                let when = if secs < 60 { crate::lang::tr("刚刚", "just now").to_string() } else { crate::trf!("{}前", "{} ago", format_age(secs)) };
                out.push_str(&crate::trf!("    没让它睡（{when}）：{}\n", "    Kept awake ({when}): {}\n", one_line(&kept.reason, 200)));
            }
            if let Some(until) = r.snoozed_until.filter(|&until| until > now) {
                let back = format_age((until - now).max(60));
                out.push_str(&crate::trf!("    稍后再说：{back}后回到「在等你」\n", "    Snoozed: back in Waiting for you in {back}\n"));
            }
            if r.rested {
                out.push_str(crate::lang::tr("    做完了，让它歇着：这一轮不再等你\n", "    Done, let it rest: its finished turn no longer waits for you\n"));
            }
            if let Some(what) = r.waiting_for.as_deref() {
                out.push_str(&crate::trf!("    在等：{}\n", "    Waiting on: {}\n", one_line(what, 140)));
            }
            if let Some(ask) = &r.ask {
                out.push_str(&crate::ask_you::status_lines(ask));
            }
            if let Some(id) = r.wait_id.as_deref() {
                let kind = r.wait_kind.name();
                out.push_str(&crate::trf!("    等待编号：{id}（{kind}）\n", "    Wait id: {id} ({kind})\n"));
            }
            if let Some(last) = r.last_message.as_deref().filter(|l| !l.trim().is_empty()) {
                out.push_str(&crate::trf!("    最后一句：{}\n", "    Last said: {}\n", one_line(last, 140)));
            }
        }
    }
    out.trim_end().to_string()
}

/// Each live conversation's memory: one `ps` for all of them, none when no conversation has a live pane.
pub fn add_memory(rows: &mut [Row]) {
    if rows.iter().any(|r| r.status != Status::Exited && r.pane_pid.is_some()) {
        apply_memory(rows, &crate::memory::Procs::snapshot());
    }
}

/// Sums each live conversation's pane tree in `procs`. An exited one has none: its old pane may be gone or reused.
fn apply_memory(rows: &mut [Row], procs: &crate::memory::Procs) {
    for r in rows.iter_mut().filter(|r| r.status != Status::Exited) {
        r.memory = r.pane_pid.and_then(|pid| procs.measure(pid));
    }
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
        [] => Err(crate::trf!("没有叫「{query}」的对话。shifu status 看全部。", "No conversation called \"{query}\". shifu status lists them all.")),
        many => Err(crate::trf!(
            "「{query}」对上了 {} 个对话，用方括号里的名字指定：{}",
            "\"{query}\" matches {} conversations; name one by what is in brackets: {}",
            many.len(),
            many.iter().map(|r| format!("{}[{}]", r.title, r.name)).collect::<Vec<_>>().join(crate::lang::tr("、", ", "))
        )),
    }
}

/// 只往停着的对话里发：在干活的会被插话，等批准的会把这句话当成对批准框的回答。
pub fn can_tell(r: &Row) -> Res<()> {
    match r.status {
        Status::Idle | Status::NeedsReply => Ok(()),
        Status::Running => Err(crate::trf!("「{}」还在干活，等它停下再发，不然会插进它手上的事。", "\"{}\" is still working; send when it stops, or it would cut into what it is doing.", r.title)),
        Status::NeedsApproval => Err(crate::trf!("「{}」在等 用户 批准，先处理批准再发。", "\"{}\" is waiting for the user's approval; deal with that first.", r.title)),
        Status::Starting => Err(crate::trf!("「{}」还在启动，稍后再发。", "\"{}\" is still starting; send it later.", r.title)),
        Status::Exited => Err(crate::trf!("「{}」已经结束了。", "\"{}\" has ended.", r.title)),
    }
}

pub fn message(from: Option<&str>, text: &str) -> String {
    match from {
        Some(f) => crate::trf!("（{f}转来）{text}", "(from {f}) {text}"),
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

fn signoff_report(rows: &[Row]) -> Option<String> {
    match crate::sign::status_section(&shifu_home(), rows) {
        Ok(signs) => (!signs.is_empty()).then_some(signs),
        Err(e) => Some(crate::trf!("签字不可读：{e}", "Sign-offs unavailable: {e}")),
    }
}

pub fn cmd_status(args: &[String]) -> Res<()> {
    let measured = || status_rows(agent::list().0);
    let report = match args.first().map(String::as_str) {
        Some("--json") => {
            let mut rows = measured();
            crate::sign::apply_task_signoffs(&shifu_home(), &mut rows);
            serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?
        }
        Some(TERMINAL_PART_ARG) => {
            let conversations = terminal_report();
            let signoffs = signoff_report(&conversations.rows);
            serde_json::to_string(&TerminalStatus { conversations, signoffs }).map_err(|e| e.to_string())?
        }
        None => {
            let rows = measured();
            let text = status_sections(&rows, signoff_report(&rows), &terminal_part(), now_secs());
            // The Mac's memory only when it is tight, so a calm Mac's status stays as short as before.
            let host = crate::memory::Host::read();
            if host.pressure == crate::memory::Pressure::Normal { text } else { format!("{text}\n\n{}", host.summary()) }
        }
        Some(other) => return Err(crate::trf!("shifu status 不认识 {other:?}；可以加 --json", "shifu status does not know {other:?}; it takes --json")),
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
            from = Some(iter.next().ok_or_else(|| crate::lang::tr("--from 后面要写是谁", "--from needs a name"))?.clone());
        } else {
            rest.push(a.clone());
        }
    }
    let (Some(target), true) = (rest.first(), rest.len() > 1) else {
        return Err(crate::lang::tr("用法: shifu tell <对话名或话题里的几个字> [--from 谁] <要说的话>", "usage: shifu tell <conversation name or words from its topic> [--from who] <message>").to_string());
    };
    let text = rest[1..].join(" ");
    // Only `shifu reply`, checked to come from the person, sends the answer to a question asked of the person.
    if crate::ask_you::looks_like_answer(&text) {
        return Err(crate::lang::tr("「Answer to ask-…」是你本人答复用的格式，只能用 shifu reply 送出",
            "\"Answer to ask-…\" is the form of the person's answer; only shifu reply sends it").into());
    }
    let rows = wake_for_message(rows(), target, id.as_deref())?;
    let row = resolve(&rows, target)?;
    // Who sends it (#359): the calling conversation, else what --from says. The text names the sender too, so a
    // message from another conversation never arrives as if the person had typed it.
    // Only a conversation of this Shifu counts: SHIFU_ID can be inherited from elsewhere (a test, another home).
    let caller = std::env::var("SHIFU_ID").ok().filter(|n| *n != row.name && rows.iter().any(|r| r.name == *n));
    let sender = caller.clone().or_else(|| from.clone());
    // A message with a fixed --id keeps its text as given: re-sending that id must match what was queued before.
    let from = if id.is_some() { from } else { from.or(caller) };
    if queued {
        let agent = recipient(row)?;
        let id = id.unwrap_or_else(|| format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
        let input = crate::inbox::enqueue_sent(&shifu_home(), &agent, &id, &message(from.as_deref(), &text), sender.as_deref(),
            crate::inbox::SentAs::Tell, expires_at, stop_file.as_deref())?;
        return print_input_receipt(&input);
    }
    if id.is_some() || expires_at.is_some() || stop_file.is_some() { return Err("--id, --expires-at and --stop-file require --queue".into()); }
    let has_session = recipient(row)?.session_id.as_deref().is_some_and(|s| !s.is_empty());
    if queue_takes(&row.kind) && has_session {
        // Through the queue: it waits for an empty input box and checks the text before pressing Enter.
        // A Codex that has never been prompted has no session to check receipts against; it keeps the direct send.
        let input = enqueue_to(row, &message(from.as_deref(), &text), sender.as_deref(), Some(crate::inbox::SentAs::Tell))?;
        println!("{}", delivery_report(row, &awaited(row, &input, 20)));
        return Ok(());
    }
    can_tell(row)?;
    let pane = row.pane.as_deref().ok_or_else(|| crate::trf!("「{}」没有终端窗格", "\"{}\" has no terminal pane", row.title))?;
    send(&Tmux::from_env(), pane, &message(from.as_deref(), &text))?;
    println!("{}", crate::trf!("已发给「{}」[{}]", "Sent to \"{}\" [{}]", row.title, row.name));
    Ok(())
}

/// A typed topic may resolve to someone else after a wake. Keep the selected member, native
/// conversation and task fixed while the pane changes. Never infer a successful wake from Idle.
/// One whose program still runs, and has not shown the conversation, stays Starting with its wake pending: a message
/// is then queued for it, and the queue holds it until the conversation is proven back (#637).
pub(crate) fn woken(rows: Vec<Row>, target: &str) -> Res<Vec<Row>> {
    let row = resolve(&rows, target)?;
    let home = shifu_home();
    if !queue_takes(&row.kind) || !row.asleep && !crate::app_session::wake::pending(&home, &row.name) {
        return Ok(rows);
    }
    let name = &row.name;
    let title = &row.title;
    let before = recipient(row)?;
    if !crate::app_session::restartable(&before) {
        return Err(crate::app_session::original_changed());
    }
    eprintln!("{}", crate::trf!("正在接回「{title}」…", "Resuming \"{title}\"…"));
    let back = crate::app_session::wake_for_delivery(&crate::app_session::cli_config(), &before)?;
    let latest = self::rows();
    let now = resolve(&latest, target)?;
    if &now.name != name || now.session_id != row.session_id || now.created_at != row.created_at
        || now.kind != row.kind || now.cwd != row.cwd || now.task_id != row.task_id
        || back && crate::app_session::wake::pending(&home, name)
        || !(matches!(now.status, Status::Idle | Status::NeedsReply | Status::Running) || !back && now.status == Status::Starting)
    {
        return Err(crate::app_session::original_changed());
    }
    Ok(latest)
}

fn recipient(row: &Row) -> Res<agent::Agent> {
    let mut a = agent::load(&row.name)?.ok_or_else(crate::app_session::original_changed)?;
    if a.created_at != row.created_at || a.session_id != row.session_id || a.kind.as_str() != row.kind
        || a.cwd != row.cwd || a.pane_id != row.pane {
        return Err(crate::app_session::original_changed());
    }
    a.status = row.status;
    Ok(a)
}

fn wake_for_message(rows: Vec<Row>, target: &str, id: Option<&str>) -> Res<Vec<Row>> {
    let selected = resolve(&rows, target)?;
    let name = selected.name.clone();
    woken(rows, target).map_err(|e| {
        // A retry with the same id can already have a receipt. Never call it unqueued
        // unless we could actually rule one out.
        let status = match id {
            Some(id) => crate::inbox::submission_status(&shifu_home(), &name, id),
            None => crate::lang::tr("本次消息未入队。", "Not queued.").to_owned(),
        };
        format!("{e} {status}")
    })
}

/// The agents whose input box the queue can check (`inbox::enqueue`). Every other kind gets a message pasted
/// straight into its pane, once it has stopped (`can_tell`).
pub(crate) fn queue_takes(kind: &str) -> bool {
    matches!(kind, "claude" | "codex")
}

pub(crate) fn new_id(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{prefix}-{}-{nanos}", std::process::id())
}

/// Queues `text` for `row`; `sent_as` says what kind of message it is (#366), none for an answer delivered late.
fn enqueue_to(row: &Row, text: &str, from: Option<&str>, sent_as: Option<crate::inbox::SentAs>) -> Res<crate::inbox::Input> {
    let agent = recipient(row)?;
    match sent_as {
        Some(kind) => crate::inbox::enqueue_sent(&shifu_home(), &agent, &new_id("tell"), text, from, kind, None, None),
        None => crate::inbox::enqueue_from(&shifu_home(), &agent, &new_id("tell"), text, from, None, None),
    }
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

/// `await_delivery` for a report to the sender, with the reason a message still queued is held (`with_head_reason`).
pub(crate) fn awaited(row: &Row, input: &crate::inbox::Input, seconds: u64) -> crate::inbox::Input {
    let last = await_delivery(input, seconds);
    match agent::load(&row.name) {
        Ok(Some(agent)) => with_head_reason(&shifu_home(), &agent, row.pane_pid, last),
        _ => last,
    }
}

/// The app notes why it holds a queue on the queue's first message only. A message still queued behind that one
/// is held for the same reason, so its report takes it from there.
fn with_head_reason(home: &Path, agent: &agent::Agent, pane_pid: Option<i32>, mut input: crate::inbox::Input) -> crate::inbox::Input {
    use crate::inbox::{Phase, QueueWait};
    if input.phase == Phase::Queued && input.queue_wait.is_none() {
        input.queue_wait = crate::inbox::queued(home, agent, pane_pid).ok().flatten()
            .map(|queue| queue.reason).filter(|why| *why != QueueWait::Unchecked);
    }
    input
}

pub(crate) fn delivery_report(row: &Row, input: &crate::inbox::Input) -> String {
    use crate::inbox::Phase;
    let who = format!("「{}」[{}]", row.title, row.name);
    match input.phase {
        Phase::Received => crate::trf!("{who} 已收到消息。", "Received by {who}."),
        Phase::Written | Phase::Delivering | Phase::Unknown => {
            let why = match input.phase {
                Phase::Written => crate::lang::tr("已写入终端，正在等接收回执", "Written to the terminal, awaiting a receipt"),
                Phase::Delivering => crate::lang::tr("正在投递", "Delivery in progress"),
                _ => input.reason.as_deref().unwrap_or(crate::lang::tr("投递过程被打断", "Delivery was interrupted")),
            };
            crate::trf!("送达未确认。{why}。请先查看{who}和收件记录，避免重复发送（shifu inbox {} {}）。", "Delivery unconfirmed. {why}. Check {who} and its receipt before resending (shifu inbox {} {}).", input.agent, input.id)
        }
        // A recorded reason means the app looked and held it: say so, so the sender does not report it as received.
        Phase::Queued if input.queue_wait.is_some() => {
            let why = input.queue_wait.map_or("", crate::inbox::QueueWait::description);
            crate::trf!("已排队，{who} 还未收到消息。{why}。可查收件记录（编号 {}，shifu inbox {} {}）。", "Queued for {who}. Delivery is waiting because {why}. Check the receipt (id {}, shifu inbox {} {}).", input.id, input.agent, input.id)
        }
        Phase::Queued => crate::trf!("已排队，{who}输入框空出来、Shifu 桌面版开着时送进去（编号 {}，shifu inbox {} {} 查）", "Queued. Delivery to {who} requires an empty input box and the Shifu app to be open (id {}, check with shifu inbox {} {})", input.id, input.agent, input.id),
        Phase::Cancelled => crate::trf!("发给{who}的消息已取消。{}", "Message to {who} cancelled. {}", input.reason.as_deref().unwrap_or("")),
    }
}

#[derive(Clone, Debug, Serialize, serde::Deserialize)]
pub(crate) struct Ask {
    pub(crate) id: String,
    /// The asking conversation, when the question came from inside Shifu.
    pub(crate) asker: Option<String>,
    pub(crate) asker_title: String,
    /// The asked conversation's name (#359); older records have only its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) target: Option<String>,
    pub(crate) target_title: String,
    /// The start of the question, so a late answer says what it answers; the whole question for one asked of the
    /// person (`you`).
    #[serde(default)]
    pub(crate) question: String,
    /// The `shifu ask` process that asked. Kept for reading by hand; whether it still waits is told by its lock
    /// on `<id>.wait`, not by this PID, which the system can give to another process.
    pub(crate) pid: u32,
    /// Asked of the person (`shifu ask --you`, `ask_you`), not of another conversation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) you: bool,
    /// The answers it offers (`--option`), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) options: Vec<String>,
    /// The asker's session when it asked: an answer goes only to that conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) session: Option<String>,
    /// When the asking member was created: its name can belong to another one by the time of the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) created: Option<u64>,
    /// The process in the asker's pane when it asked: a program started again there is another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pane_pid: Option<i32>,
    /// How many turns of that session had ended when it asked (`inbox::turns_ended`): the question is shown once the
    /// turn that asked has ended too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) turns: Option<u64>,
    /// How many turns of that session had started when it asked (`inbox::turns_started`): with `turns`, tells the
    /// turn that asked from a later one even when the asking turn never reported its end (#459). Absent in records
    /// written before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) started: Option<u64>,
    /// How many prompts the person had written there when it asked (`agent::WaitRecord::person`): the question is open
    /// until they write another (`ask_you::still_open`, #563). Absent in records written before it was kept, where turn
    /// starts are not reported, and when the asker's pane did not say who asked (`ask_you::cmd_ask`): the question is
    /// then open only until any other turn starts or ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) person: Option<u64>,
    /// When it was asked (Unix seconds); 0 in records written before it was kept.
    #[serde(default)]
    pub(crate) at: u64,
}

fn asks_dir() -> Res<std::path::PathBuf> {
    asks_dir_in(&shifu_home())
}

pub(crate) fn asks_dir_in(home: &Path) -> Res<std::path::PathBuf> {
    let dir = home.join("asks");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn ask_files(id: &str) -> Res<(std::path::PathBuf, std::path::PathBuf)> {
    if !id.starts_with("ask-") || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(crate::trf!("不是提问编号：{id}", "Not a question id: {id}"));
    }
    let dir = asks_dir()?;
    Ok((dir.join(format!("{id}.json")), dir.join(format!("{id}.reply"))))
}

fn self_command() -> String {
    std::env::current_exe().ok().and_then(|p| p.to_str().map(crate::launch::sh_quote)).unwrap_or_else(|| "shifu".into())
}

fn question_text(asker_title: &str, id: &str, question: &str) -> String {
    crate::trf!("（{asker_title}问你，编号 {id}）{question}\n\n答完运行 {} reply {id} \"你的答复\"，答复会直接回到它那里。", "({asker_title} asks you, id {id}) {question}\n\nWhen you have the answer, run {} reply {id} \"your answer\"; it goes straight back to the one who asked.", self_command())
}

/// `shifu ask`: put a question to another conversation and wait for its `shifu reply`.
pub fn cmd_ask(args: &[String]) -> Res<()> {
    if args.iter().any(|a| a == "--you") {
        return crate::ask_you::cmd_ask(args);
    }
    let mut wait = 100u64;
    let mut rest = Vec::new();
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if a == "--wait" {
            wait = iter.next().and_then(|v| v.parse().ok()).ok_or_else(|| crate::lang::tr("--wait 后面写秒数", "--wait needs seconds"))?;
        } else {
            rest.push(a.clone());
        }
    }
    let (Some(target), true) = (rest.first(), rest.len() > 1) else {
        return Err(crate::lang::tr("用法: shifu ask <对话> [--wait 秒] <问题>", "usage: shifu ask <conversation> [--wait seconds] <question>").into());
    };
    let question = rest[1..].join(" ");
    let own = std::env::var("SHIFU_ID").ok();
    let rows = rows();
    // Read before the target is woken: that can take long enough for the asker to go on to another conversation.
    let asking = own.as_deref().and_then(|n| rows.iter().find(|r| r.name == n)).cloned();
    let rows = wake_for_message(rows, target, None)?;
    let row = resolve(&rows, target)?;
    // As in `tell`: only a conversation of this Shifu is an asker.
    let asker = own.filter(|n| rows.iter().any(|r| r.name == *n));
    if asker.as_deref() == Some(row.name.as_str()) {
        return Err(crate::lang::tr("不能问自己", "cannot ask yourself").into());
    }
    let asker_title = asker.as_deref()
        .map(|n| rows.iter().find(|r| r.name == n && r.title != n).map_or(n.to_string(), |r| format!("{n}（{}）", r.title)))
        .unwrap_or_else(|| crate::lang::tr("Shifu 外的程序", "a program outside Shifu").into());
    // Checked before anything is recorded: a kind the queue cannot take gets the question pasted in, as `tell` does.
    let direct = if queue_takes(&row.kind) { None } else {
        can_tell(row)?;
        Some(row.pane.as_deref().ok_or_else(|| crate::trf!("「{}」没有终端窗格", "\"{}\" has no terminal pane", row.title))?)
    };
    let id = new_id("ask");
    let (record, reply) = ask_files(&id)?;
    // Held until this process ends: while it is held, `shifu reply` knows someone may still take the answer.
    let waiting = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(reply.with_extension("wait"))
        .map_err(|e| e.to_string())?;
    waiting.lock().map_err(|e| e.to_string())?;
    let ask = Ask { id: id.clone(), asker, asker_title: asker_title.clone(), target: Some(row.name.clone()), target_title: row.title.clone(),
        question: question.chars().take(80).collect(), pid: std::process::id(), you: false, options: Vec::new(),
        session: asking.as_ref().and_then(|r| r.session_id.clone()).filter(|s| !s.is_empty()),
        created: asking.as_ref().map(|r| r.created_at), pane_pid: asking.and_then(|r| r.pane_pid),
        turns: None, started: None, person: None, at: now_secs() };
    crate::app_session::write_atomic(&record, &serde_json::to_string(&ask).map_err(|e| e.to_string())?)?;
    let text = question_text(&asker_title, &id, &question);
    if let Some(pane) = direct {
        // Nothing confirms a direct send; the answer comes back through `shifu reply` all the same.
        send(&Tmux::from_env(), pane, &text)?;
    } else {
        let sent = await_delivery(&enqueue_to(row, &text, ask.asker.as_deref(), Some(crate::inbox::SentAs::Ask))?, wait.min(20));
        if matches!(sent.phase, crate::inbox::Phase::Cancelled | crate::inbox::Phase::Unknown) {
            println!("{}", delivery_report(row, &sent));
            return Ok(());
        }
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(wait);
    loop {
        // Checked once more after the deadline, still under the lock: a reply is either claimed here (marked
        // `.got`) or, once the lock is released, handed on by `shifu reply`; never neither, never both.
        if let Ok(answer) = std::fs::read_to_string(&reply) {
            if let Err(e) = std::fs::write(reply.with_extension("got"), "") {
                // Not claimed: `shifu reply` hands it on once the lock is released.
                drop(waiting);
                return Err(e.to_string());
            }
            // Released before printing, so a reader slow to drain this output never holds up `shifu reply`.
            drop(waiting);
            let text = crate::trf!("「{}」回复：\n{answer}", "\"{}\" replied:\n{answer}", row.title);
            let mut out = std::io::stdout().lock();
            let printed = writeln!(out, "{text}").and_then(|()| out.flush());
            drop(out);
            return printed.or_else(|e| hand_on_unprinted(&ask, &answer, &reply, e));
        }
        if std::time::Instant::now() >= end { break; }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    drop(waiting);
    let asker_kind = ask.asker.as_deref().and_then(|name| rows.iter().find(|r| r.name == name)).map(|r| r.kind.as_str());
    if ask.asker.is_some() {
        println!("{}", unanswered_note(&row.title, &id, asker_kind.is_none_or(queue_takes), &reply));
    } else {
        println!("{}", crate::trf!("「{}」还没回（编号 {id}）。回复后存在 {}", "\"{}\" has not answered yet (id {id}). The answer will be saved in {}", row.title, reply.display()));
    }
    Ok(())
}

/// What `shifu ask` tells an asking conversation whose wait ran out. A Claude or Codex asker gets the answer through
/// its queue whenever it comes. Any other kind gets it pasted in only if it has stopped by then (`late_answer_direct`),
/// so it is also told where the answer is saved.
fn unanswered_note(target: &str, id: &str, queued: bool, reply: &Path) -> String {
    if queued {
        return crate::trf!("「{target}」还没回（编号 {id}）。它回复后会自动送进你这个对话，不用守着。", "\"{target}\" has not answered yet (id {id}). Its answer will come into this conversation by itself; no need to wait.");
    }
    crate::trf!("「{target}」还没回（编号 {id}）。它回复时你这个对话已经停下的话，答复会送进来；还在干活就不会送，答复存在 {}，到时去读。",
        "\"{target}\" has not answered yet (id {id}). Its answer comes into this conversation only if this conversation has stopped when it answers; otherwise it is saved in {}, so read it there.", reply.display())
}

/// What a late answer says in the asking conversation. An answer too long for the queue is already saved whole in
/// the reply file, so the message points there instead.
fn late_answer(ask: &Ask, answer: &str, reply: &Path) -> String {
    let full = crate::trf!("（{}回复你之前的提问「{}」）{answer}", "({} answers your question \"{}\") {answer}", ask.target_title, ask.question);
    if full.len() <= crate::inbox::MAX_TEXT { return full; }
    crate::trf!("（{}回复你之前的提问「{}」）答复太长，全文在 {}，先读完再处理。", "({} answers your question \"{}\") The answer is long; the full text is in {}. Read it first.",
        ask.target_title, ask.question, reply.display())
}

/// Whether `row`, the member of the asker's name, is proven to be the conversation that asked: only that one may read the
/// question and the answer. The member's creation time and the session must be those in the question's record. Without a
/// session then and now, Claude and Codex prove nothing, for they name every conversation; a kind that reports none is the
/// same one while the launch that asked still runs, which its pane's process tells. A record from an older `shifu` has
/// none of this and proves nothing.
fn asked_by(ask: &Ask, row: &Row) -> bool {
    let named = |id: &Option<String>| id.clone().filter(|id| !id.is_empty());
    ask.created == Some(row.created_at) && match (named(&ask.session), named(&row.session_id)) {
        (None, None) => !queue_takes(&row.kind) && ask.pane_pid.is_some() && ask.pane_pid == row.pane_pid,
        (asked, now) => asked == now,
    }
}

/// The asker claimed the answer but could not print it (its output was closed): `shifu reply` already counts it
/// as taken, so the asker itself queues it into its conversation, as a late answer would be; outside Shifu it
/// stays saved in the reply file.
fn hand_on_unprinted(ask: &Ask, answer: &str, reply: &Path, error: std::io::Error) -> Res<()> {
    let saved = crate::trf!("答复没能输出（{error}），存在 {}", "Could not print the answer ({error}); it is saved in {}", reply.display());
    let Some(asker) = ask.asker.as_deref() else { return Err(saved) };
    let rows = rows();
    let row = rows.iter().find(|r| r.name == asker).ok_or_else(|| saved.clone())?;
    if !queue_takes(&row.kind) {
        // This conversation is the one running `shifu ask`, so its input box is not free to paste into.
        return Err(saved);
    }
    if !asked_by(ask, row) {
        return Err(crate::trf!("{saved}。没有排队送进「{}」：它可能已经不是当初提问的那个对话。", "{saved}. It was not queued into {}, which may no longer be the conversation that asked.", ask.asker_title));
    }
    // An answer is in the record from its reply file (`record`), so its delivery names no sender.
    let input = enqueue_to(row, &late_answer(ask, answer, reply), None, None).map_err(|e| format!("{saved}; {e}"))?;
    Err(crate::trf!("答复没能输出（{error}），已排队送进这个对话（编号 {}）", "Could not print the answer ({error}); it is queued into this conversation (id {})", input.id))
}

/// A late answer for an asker the queue cannot take: pasted into its pane once it has stopped, as `shifu tell`
/// does. Otherwise the answer stays in the reply file and the report tells the answerer where; that is not a
/// failed reply (the answer is recorded and counts as given), so only a send that goes wrong is an error.
fn late_answer_direct(row: &Row, text: &str, reply: &Path) -> Res<String> {
    let saved = reply.display();
    if let Err(why) = can_tell(row) {
        return Ok(if row.status == Status::Exited {
            crate::trf!("{why}答复没送进去，存在 {saved}。", "{why} The answer was not sent in; it is saved in {saved}.")
        } else {
            crate::trf!("{why}答复没送进去，存在 {saved}；等它停下后用 shifu tell {} 告诉它。", "{why} The answer was not sent in; it is saved in {saved}. Tell it with shifu tell {} once it stops.", row.name)
        });
    }
    let failed = |why: String| crate::trf!("{why}。答复存在 {saved}", "{why}. The answer is saved in {saved}");
    let pane = row.pane.as_deref().ok_or_else(|| failed(crate::trf!("「{}」没有终端窗格", "\"{}\" has no terminal pane", row.title)))?;
    send(&Tmux::from_env(), pane, text).map_err(failed)?;
    Ok(crate::trf!("已发给「{}」[{}]", "Sent to \"{}\" [{}]", row.title, row.name))
}

/// Put the answer in place whole: written to a temp file, then linked in, so a reader never sees half of it and
/// only the first answer wins.
pub(crate) fn write_reply(id: &str, reply: &Path, answer: &str) -> Res<()> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = reply.with_file_name(format!(".{id}.{}.{seq}.reply.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e| e.to_string())?;
    let linked = file.write_all(answer.as_bytes()).and_then(|()| std::fs::hard_link(&tmp, reply));
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(crate::trf!("编号 {id} 已经回复过了", "Question {id} was already answered")),
        Err(e) => Err(e.to_string()),
    }
}

/// Whether the asking `shifu ask` took the answer. Waits for it to finish its current look (it holds the lock
/// while it looks, never while it prints), so an answer that lands right at its deadline is decided one way or
/// the other. Once it has claimed the answer, getting it to the asker (printed, or queued) is the asker's job. A dead or
/// reused PID cannot fool this: the lock goes away with the process that held it.
fn asker_took(reply: &Path) -> Res<bool> {
    match std::fs::OpenOptions::new().write(true).open(reply.with_extension("wait")) {
        Ok(file) => { file.lock().map_err(|e| e.to_string())?; }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    Ok(reply.with_extension("got").exists())
}

/// `shifu reply`: answer a `shifu ask`. A waiting asker gets it at once; otherwise it is queued to the asker.
pub fn cmd_reply(args: &[String]) -> Res<()> {
    let (Some(id), true) = (args.first(), args.len() > 1) else {
        return Err(crate::lang::tr("用法: shifu reply <提问编号> <答复>", "usage: shifu reply <question id> <answer>").into());
    };
    let answer = args[1..].join(" ");
    if answer.trim().is_empty() { return Err(crate::lang::tr("答复是空的", "the answer is empty").into()); }
    let (record, reply) = ask_files(id)?;
    let ask: Ask = serde_json::from_str(&std::fs::read_to_string(&record).map_err(|_| crate::trf!("没有编号 {id} 的提问", "No question with id {id}"))?)
        .map_err(|e| e.to_string())?;
    if ask.you {
        return crate::ask_you::cmd_reply(&ask, &answer);
    }
    write_reply(id, &reply, &answer)?;
    if asker_took(&reply)? {
        println!("{}", crate::trf!("已回给{}（它正在等）", "Answered {} (it is waiting)", ask.asker_title));
        return Ok(());
    }
    let Some(asker) = ask.asker.as_deref() else {
        println!("{}", crate::lang::tr("已存下答复；提问的程序已经不在等了", "Answer saved; the program that asked is no longer waiting"));
        return Ok(());
    };
    let rows = rows();
    let row = rows.iter().find(|r| r.name == asker).ok_or_else(|| crate::trf!("提问的对话 {asker} 已经不在了；答复存在 {}", "The conversation that asked, {asker}, is gone; the answer is saved in {}", reply.display()))?;
    if !asked_by(&ask, row) {
        // The answer is recorded and counts as given, as one for an asker that is still at work (`late_answer_direct`).
        println!("{}", crate::trf!("没送进去：「{}」可能已经不是当初提问的那个对话。答复存在 {}；确认还是它的话，用 shifu tell {} 发给它。",
            "Not sent in: {} may no longer be the conversation that asked. The answer is saved in {}; if that is still the conversation that asked, send it with shifu tell {}.",
            ask.asker_title, reply.display(), row.name));
        return Ok(());
    }
    let text = late_answer(&ask, &answer, &reply);
    if !queue_takes(&row.kind) {
        println!("{}", late_answer_direct(row, &text, &reply)?);
        return Ok(());
    }
    let input = enqueue_to(row, &text, None, None)?;
    println!("{}", delivery_report(row, &awaited(row, &input, 20)));
    Ok(())
}

/// `shifu read`: the last lines another conversation shows, so an agent never has to open it on screen.
pub fn cmd_read(args: &[String]) -> Res<()> {
    let (Some(target), true) = (args.first(), args.len() <= 2) else {
        return Err(crate::lang::tr("用法: shifu read <对话> [行数]", "usage: shifu read <conversation> [lines]").into());
    };
    let lines: u32 = match args.get(1) { Some(n) => n.parse().map_err(|_| crate::lang::tr("行数要是数字", "lines must be a number"))?, None => 80 };
    let rows = rows();
    let row = resolve(&rows, target)?;
    let pane = row.pane.as_deref().ok_or_else(|| crate::trf!("「{}」没有终端窗格", "\"{}\" has no terminal pane", row.title))?;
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
mod tests {
    use super::*;

    #[test]
    fn a_fresh_codex_welcome_is_recognized_with_either_prompt_mark() {
        let welcome = |mark: &str| format!(">_ OpenAI Codex (v0.200.0)\n\nTo get started, describe a task or try one of these commands:\n\n{mark} Ask Codex to do anything\n\n  ? for shortcuts");
        assert!(codex_startup_prompt(&welcome("›")));
        assert!(codex_startup_prompt(&welcome("»")));
        assert!(!codex_startup_prompt(&welcome("»").replace("Ask Codex to do anything", "half-typed")));
        assert!(!codex_startup_prompt(&format!("{}\nDo you trust the files in this folder?", welcome("»"))));
        // Codex 0.171: no "To get started" line, its logo in its place, and only the shortcuts hint below the box.
        let logo = ">_ OpenAI Codex (v0.171.0-alpha.13.2)\n   ~/Desktop/Workspace/nalu-dev\n\n        ⣀⣤⣤⣤⣀⣀\n     ⣠⣶⣿⣿⣿⣿⣿⣿\n\n› Ask Codex to do anything\n  ? for shortcuts";
        assert!(codex_startup_prompt(logo));
        assert!(!codex_startup_prompt(&logo.replace("Ask Codex to do anything", "half-typed")));
        assert!(!codex_startup_prompt(&format!("{logo}\nesc to interrupt")));
    }

    #[test]
    fn status_says_which_ended_conversations_are_asleep() {
        let rows = [Row { asleep: true, ..row("claude-a", "Docs", None, Status::Exited, 100, None) }, row("claude-b", "Gone", None, Status::Exited, 100, None)];
        let text = status_text(&rows, 200);
        let word = crate::lang::tr("睡着（发消息会叫醒）", "asleep (a message wakes it)");
        assert!(text.lines().any(|l| l.contains("[claude-a]") && l.contains(word)), "{text}");
        assert!(!text.lines().any(|l| l.contains("[claude-b]") && l.contains(word)), "{text}");
    }

    fn row(name: &str, title: &str, task: Option<&str>, status: Status, since: u64, last: Option<&str>) -> Row {
        Row {
            name: name.into(),
            kind: "claude".into(),
            title: title.into(),
            member_title: Some(title.into()),
            task: task.map(Into::into),
            task_id: None,
            task_title: None,
            lead: false,
            progress: None,
            progress_error: None,
            status,
            asleep: false,
            since,
            last_message: last.map(Into::into),
            waiting_for: None,
            wait_kind: Default::default(),
            wait_id: None,
            snoozed_until: None,
            rested: false,
            ask: None,
            task_signoff: None,
            cwd: "/w".into(),
            queued: None,
            queue_unreadable: false,
            kept_awake: None,
            memory: None,
            pane: Some("%1".into()),
            pane_pid: Some(1),
            created_at: 1,
            session_id: None,
        }
    }

    /// Why idle sleep left a conversation awake (#513): from the sleep log, under a conversation waiting on a reply
    /// whose latest entry is a refusal since its wait began; nothing for one that slept or was woken since, for a
    /// refusal from an earlier wait, or for one that is not waiting on a reply.
    #[test]
    fn status_says_why_idle_sleep_kept_a_waiting_conversation_awake() {
        use crate::sleep_log::{Event, record_in};
        let home = crate::test_common::test_dir::TestDir::new("status-kept-awake");
        let grant = "claude-a holds a computer-use approval that is still live, which waking it from sleep would end; it was left running";
        record_in(home.path(), 1500, Event::KeptAwake, "claude-a", grant).unwrap();
        record_in(home.path(), 1500, Event::KeptAwake, "claude-b", "claude-b still has background tasks running").unwrap();
        record_in(home.path(), 1600, Event::Slept, "claude-b", "").unwrap();
        record_in(home.path(), 1500, Event::KeptAwake, "claude-c", "from an earlier wait").unwrap();
        record_in(home.path(), 1500, Event::KeptAwake, "claude-d", "a refusal while it waited").unwrap();
        let mut rows = [
            row("claude-a", "Grant", None, Status::NeedsReply, 1000, None),
            row("claude-b", "Slept since", None, Status::NeedsReply, 1000, None),
            row("claude-c", "New wait", None, Status::NeedsReply, 2000, None),
            row("claude-d", "Working now", None, Status::Running, 1000, None),
        ];
        add_kept_awake(&mut rows, home.path());
        assert_eq!(rows[0].kept_awake, Some(crate::sleep_log::KeptAwake { at: 1500, reason: grant.into() }));
        assert!(rows[1..].iter().all(|r| r.kept_awake.is_none()), "{rows:?}");
        let json = serde_json::to_value(&rows[0]).unwrap();
        assert_eq!(json["kept_awake"], serde_json::json!({"at": 1500, "reason": grant}));
        assert!(serde_json::to_value(&rows[1]).unwrap().get("kept_awake").is_none());
        let text = status_text(&rows, 1500 + 12 * 60);
        let line = crate::trf!("    没让它睡（{}前）：{grant}", "    Kept awake ({} ago): {grant}", format_age(12 * 60));
        assert!(text.lines().any(|l| l == line), "{text}");
        assert_eq!(text.matches(crate::lang::tr("没让它睡", "Kept awake")).count(), 1, "{text}");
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
            {"id": "t1", "name": "自动任务", "auto_name": true, "mode": "team", "agents": ["missing", "a", "b"]},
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
        // The first conversation that still exists leads a task of several; a task of one has no lead (#355).
        assert_eq!((json[0]["lead"].as_bool(), json[1].get("lead"), json[2].get("lead")), (Some(true), None, None));
    }

    #[test]
    fn the_dragged_order_names_the_lead_and_status_marks_it() {
        let mut rows = [
            row("a", "写代码", None, Status::Running, 1, None),
            row("b", "审查", None, Status::Idle, 2, None),
            row("c", "测试", None, Status::Idle, 3, None),
        ];
        apply_tasks(&mut rows, &serde_json::json!({
            "tasks": [{"id": "t1", "name": "大任务", "auto_name": false, "mode": "team", "agents": ["a", "b", "c"]}],
            // An order may name a conversation of another task, or only some of its own.
            "agent_order": {"t1": ["x", "c", "a"]},
        }));
        assert_eq!(rows.iter().map(|r| r.lead).collect::<Vec<_>>(), [false, false, true]);
        let text = status_text(&rows, 10);
        assert!(text.contains("测试  任务「大任务」（组长）"), "{text}");
        assert!(text.contains("审查  任务「大任务」  claude"), "{text}");
        // A task with an automatic name: the mark names the task it leads.
        let mut rows = [row("a", "写代码", None, Status::Running, 1, None), row("b", "审查", None, Status::Idle, 2, None)];
        apply_tasks(&mut rows, &serde_json::json!({"tasks": [{"id": "t2", "name": "任务 2", "auto_name": true, "mode": "team", "agents": ["a", "b"]}]}));
        let text = status_text(&rows, 10);
        assert!(text.contains("写代码  任务「写代码」的组长  claude"), "{text}");
        // A Simple task (no mode recorded, as every task before Team mode existed) has no lead to mark.
        let mut rows = [row("a", "写代码", None, Status::Running, 1, None), row("b", "审查", None, Status::Idle, 2, None)];
        apply_tasks(&mut rows, &serde_json::json!({"tasks": [{"id": "t3", "name": "小任务", "auto_name": false, "agents": ["a", "b"]}],
            "agent_order": {"t3": ["b"]}}));
        assert_eq!(rows.iter().map(|r| r.lead).collect::<Vec<_>>(), [false, false]);
        assert!(!status_text(&rows, 10).contains("组长"));
        assert_eq!(task_lead(&[], &["gone", "b"], |n| n != "gone"), Some("b"));
        assert_eq!(task_lead(&["x"], &[], |_| true), None);
    }

    #[test]
    fn queue_warning_starts_after_a_minute_and_works_in_the_terminal_section() {
        let mut worker = row("a", "a", None, Status::Idle, 1, None);
        worker.queued = Some(crate::inbox::Queued {
            count: 2, oldest: 100, reason: crate::inbox::QueueWait::Approval,
        });
        let terminal = TerminalPart { rows: vec![worker], ..TerminalPart::default() };
        assert!(!status_text_with_terminal(&[], &terminal, 160).contains("排队"));
        let text = status_text_with_terminal(&[], &terminal, 161);
        assert!(text.contains("消息排队 2 条"));
        assert!(text.contains("对话正在等待批准"));
        assert!(!status_text_with_terminal(&[], &terminal, 99).contains("排队"));
    }

    #[test]
    fn a_snoozed_wait_is_listed_as_snoozed_in_text_and_json_until_its_time() {
        let snoozed = Row {
            waiting_for: Some("Merge it?".into()),
            wait_id: Some("w-00aa-2".into()),
            snoozed_until: Some(1000 + 2 * 3600),
            ..row("c-1", "Login", None, Status::NeedsReply, 900, None)
        };
        let other = row("c-2", "Docs", None, Status::NeedsReply, 950, None);
        let text = status_text(&[snoozed.clone(), other.clone()], 1000);
        let heading = |zh: &'static str, en: &'static str, n: usize| crate::trf!("{}（{n}）", "{} ({n})", crate::lang::tr(zh, en));
        let lines: Vec<&str> = text.lines().collect();
        let reply = lines.iter().position(|l| *l == heading("等你回复", "Needs reply", 1)).unwrap_or_else(|| panic!("{text}"));
        let asleep = lines.iter().position(|l| *l == heading("稍后再说", "Snoozed", 1)).unwrap_or_else(|| panic!("{text}"));
        assert!(lines[reply + 1].ends_with("[c-2]") && lines[asleep + 1].ends_with("[c-1]") && reply < asleep, "{text}");
        let back = crate::trf!("    稍后再说：{}后回到「在等你」", "    Snoozed: back in Waiting for you in {}", format_age(2 * 3600));
        assert_eq!(lines[asleep + 2], back, "{text}");
        let json = serde_json::to_value([&snoozed, &other]).unwrap();
        assert_eq!((json[0]["status"].as_str(), json[0]["snoozed_until"].as_u64()), (Some("needs_reply"), Some(8200)));
        assert_eq!(json[1].get("snoozed_until"), None);
        // Its time has come: back under Needs reply, with no Snoozed group.
        let later = status_text(&[snoozed, other], 8200);
        assert!(later.contains(&heading("等你回复", "Needs reply", 2)) && !later.contains(crate::lang::tr("稍后再说", "Snoozed")), "{later}");
    }

    /// #563: the agent that asked goes on with other turns, so its last one ended just now.
    #[test]
    fn a_row_that_waits_on_a_question_is_ordered_and_dated_by_when_that_was_asked() {
        let ask = |at| Some(crate::ask_you::Pending { id: "ask-you-1-2".into(), question: "Merge it?".into(), options: vec![], at });
        let now = 1_000_000;
        let hours = |n: u64| now - n * 3600;
        let rows = [
            row("c-hour", "Docs", None, Status::NeedsReply, hours(1), None),
            Row { ask: ask(hours(48)), ..row("c-asks", "Lead", None, Status::NeedsReply, now, None) },
            // Its age is how long it has worked, or waited for that approval; no time was kept in a record by hand.
            Row { ask: ask(hours(48)), ..row("c-works", "Works", None, Status::Running, hours(2), None) },
            Row { ask: ask(hours(48)), ..row("c-approval", "Approval", None, Status::NeedsApproval, hours(3), None) },
            Row { ask: ask(0), ..row("c-undated", "Undated", None, Status::NeedsReply, hours(4), None) },
        ];
        let text = status_text(&rows, now);
        let shown: Vec<(&str, bool)> = text.lines().filter(|l| l.ends_with(']')).map(|line| {
            let name = line.rsplit_once('[').unwrap().1.trim_end_matches(']');
            let hours = match name { "c-hour" => 1, "c-asks" => 48, "c-works" => 2, "c-approval" => 3, _ => 4 };
            (name, line.contains(&format!("  {}  [", format_age(hours * 3600))))
        }).collect();
        assert_eq!(shown, [("c-approval", true), ("c-asks", true), ("c-undated", true), ("c-hour", true), ("c-works", true)], "{text}");
        // The JSON still says when its status began.
        assert_eq!(serde_json::to_value(&rows[1]).unwrap()["since"], now);
    }

    #[test]
    fn status_shows_the_wait_id_and_kind_in_text_and_json() {
        let waiting = Row {
            waiting_for: Some("Merge it?".into()),
            wait_kind: crate::status::WaitKind::TurnQuestion,
            wait_id: Some("w-0011223344556677-3".into()),
            ..row("c-1", "修登录", None, Status::NeedsReply, 900, None)
        };
        let working = row("c-2", "在干活的", None, Status::Running, 900, None);
        let text = status_text(&[waiting.clone(), working.clone()], 1000);
        let wait_line = crate::trf!("    等待编号：{}（turn_question）", "    Wait id: {} (turn_question)", "w-0011223344556677-3");
        let lines: Vec<&str> = text.lines().collect();
        let at = lines.iter().position(|l| *l == wait_line).unwrap_or_else(|| panic!("{text}"));
        // Under the line it adds to: the existing lines stay as they were.
        assert!(lines[at - 1].ends_with("Merge it?") && lines[at - 2].ends_with("[c-1]"), "{text}");
        assert_eq!(text.lines().filter(|l| l.contains("w-")).count(), 1, "{text}");
        let json = serde_json::to_value([&waiting, &working]).unwrap();
        assert_eq!((json[0]["wait_kind"].as_str(), json[0]["wait_id"].as_str()), (Some("turn_question"), Some("w-0011223344556677-3")));
        assert_eq!((json[1]["wait_kind"].as_str(), json[1].get("wait_id")), (Some("none"), None));
        // An older Shifu's JSON (no wait fields) still reads.
        let mut old = json[1].clone();
        old.as_object_mut().unwrap().remove("wait_kind");
        assert_eq!(serde_json::from_value::<Row>(old).unwrap().wait_kind, crate::status::WaitKind::None);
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
    fn status_shows_each_live_conversation_s_memory() {
        let mut rows = [
            Row { pane_pid: Some(10), ..row("c-1", "大的", None, Status::NeedsReply, 900, None) },
            Row { pane_pid: Some(20), ..row("c-2", "走了", None, Status::Exited, 500, None) },
            Row { pane_pid: Some(30), ..row("c-3", "没量到", None, Status::Running, 990, None) },
        ];
        // The agent (10) with an MCP server (11) and a browser under it (12); 20 is another, 30 is gone.
        let procs = crate::memory::Procs::parse("10 1 1048576 0.0\n11 10 524288 0.5\n12 11 0 0.5\n20 1 9 0.0\n");
        apply_memory(&mut rows, &procs);
        let m = rows[0].memory.unwrap();
        assert_eq!(m.processes, 3);
        // On macOS the footprint replaces RSS for processes it can read; these pids are not this test's.
        assert!(m.bytes > 0, "{m:?}");
        assert_eq!(rows[1].memory, None, "an exited conversation's old pane may be someone else's now");
        assert_eq!(rows[2].memory, None);
        rows[0].memory = Some(crate::memory::Usage { bytes: 1536 << 20, processes: 3, cpu: 1.0 });
        let text = status_text(&rows, 1000);
        assert!(text.contains("大的  claude  1分  1.5 GB  [c-1]"), "{text}");
        assert!(text.contains("没量到  claude  刚刚  [c-3]"), "{text}");
        let json = serde_json::to_value(&rows).unwrap();
        assert_eq!(json[0]["memory"]["bytes"], 1536u64 << 20);
        assert_eq!(json[0]["memory"]["processes"], 3);
        assert!(json[1]["memory"].is_null());
        assert!(json[0].get("pane_pid").is_none());
        assert_eq!(json[0]["name"], "c-1", "existing keys stay");
    }

    #[test]
    fn the_terminal_workbench_s_memory_comes_through_its_report() {
        let usage = crate::memory::Usage { bytes: 600 << 20, processes: 2, cpu: 0.0 };
        let report = TerminalReport { rows: vec![Row { memory: Some(usage), ..row("t-1", "终端里的", None, Status::NeedsReply, 900, None) }], unreadable: 0, error: None };
        let back: TerminalReport = serde_json::from_str(&serde_json::to_string(&report).unwrap()).unwrap();
        assert_eq!(back.rows[0].memory, Some(usage));
        // A report without the field (an older CLI) still reads, with no figure.
        let older: Row = serde_json::from_value({
            let mut v = serde_json::to_value(&back.rows[0]).unwrap();
            v.as_object_mut().unwrap().remove("memory");
            v
        }).unwrap();
        assert_eq!(older.memory, None);
        let text = status_text_with_terminal(&[], &TerminalPart { rows: back.rows, ..Default::default() }, 1000);
        assert!(text.contains("终端里的  claude  1分  600 MB  [t-1]"), "{text}");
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
    fn a_queued_report_names_the_reason_once_one_is_recorded() {
        let target = row("claude-a", "修登录", None, Status::Idle, 0, None);
        let mut input: crate::inbox::Input = serde_json::from_value(serde_json::json!({
            "id":"tell-1", "agent":"claude-a", "session_id":"s", "pane":"%1", "cwd":"/work",
            "agent_created_at":1, "created_at":1, "text":"hello", "phase":"queued"
        })).unwrap();
        // Not looked at yet (the app may be closed): the plain queued line.
        let plain = delivery_report(&target, &input);
        assert!(plain.starts_with("已排队，「修登录」[claude-a]") && plain.contains("shifu inbox claude-a tell-1"), "{plain}");
        input.queue_wait = Some(crate::inbox::QueueWait::Composer);
        let held = delivery_report(&target, &input);
        assert!(held.starts_with("已排队，「修登录」[claude-a] 还未收到消息"), "{held}");
        assert!(held.contains(crate::inbox::QueueWait::Composer.description()), "{held}");
        assert!(held.contains("编号 tell-1") && held.contains("shifu inbox claude-a tell-1"), "{held}");
        // Once it went in, a reason left on the record is not repeated.
        for phase in [crate::inbox::Phase::Delivering, crate::inbox::Phase::Written, crate::inbox::Phase::Unknown] {
            input.phase = phase;
            let result = delivery_report(&target, &input);
            assert!(result.starts_with("送达未确认") && result.contains("shifu inbox claude-a tell-1"), "{result}");
            assert!(!result.contains("已收到"));
        }
        input.phase = crate::inbox::Phase::Received;
        assert_eq!(delivery_report(&target, &input), "「修登录」[claude-a] 已收到消息。");
    }

    #[test]
    fn a_late_answer_for_an_asker_outside_the_queue_that_cannot_take_it_stays_saved() {
        let reply = Path::new("/tmp/asks/ask-1.reply");
        // Still working: reported, not an error, with where the answer is and how to pass it on.
        let asker = row("antigravity-a", "审代码", None, Status::Running, 0, None);
        let report = late_answer_direct(&asker, "answer", reply).unwrap();
        assert!(report.contains("/tmp/asks/ask-1.reply") && report.contains("shifu tell antigravity-a"), "{report}");
        // Ended: nothing will stop later, so no advice to tell it then.
        let ended = row("antigravity-a", "审代码", None, Status::Exited, 0, None);
        let report = late_answer_direct(&ended, "answer", reply).unwrap();
        assert!(report.contains("/tmp/asks/ask-1.reply") && !report.contains("shifu tell"), "{report}");
        // Stopped but without a pane: nothing to paste into, and the answer is still pointed at.
        let mut stopped = row("antigravity-a", "审代码", None, Status::Idle, 0, None);
        stopped.pane = None;
        let error = late_answer_direct(&stopped, "answer", reply).unwrap_err();
        assert!(error.contains("/tmp/asks/ask-1.reply"), "{error}");
    }

    #[test]
    fn an_asker_outside_the_queue_is_told_where_a_late_answer_is_saved() {
        let reply = Path::new("/tmp/asks/ask-1.reply");
        let queued = unanswered_note("修登录", "ask-1", true, reply);
        assert!(queued.contains("自动送进") && !queued.contains("ask-1.reply"), "{queued}");
        let direct = unanswered_note("修登录", "ask-1", false, reply);
        assert!(!direct.contains("自动送进") && direct.contains("/tmp/asks/ask-1.reply") && direct.contains("编号 ask-1"), "{direct}");
    }

    #[test]
    fn a_message_queued_behind_a_held_one_reports_the_reason_noted_on_the_first() {
        use crate::inbox::{Input, Phase, QueueWait};
        let home = crate::test_common::test_dir::root().join(format!("shifu-tell-behind-{}", std::process::id()));
        let dir = home.join("inbox/claude-a");
        std::fs::create_dir_all(&dir).unwrap();
        let agent: agent::Agent = serde_json::from_value(serde_json::json!({
            "name":"claude-a", "kind":"claude", "command":"claude", "status":"needs_approval", "status_since":1,
            "cwd":"/work", "created_at":1, "session_id":"s", "pane_id":"%1"
        })).unwrap();
        let receipt = |id: &str, at: u64, wait: Option<&str>| -> Input {
            let value = serde_json::json!({"id":id, "agent":"claude-a", "session_id":"s", "pane":"%1", "cwd":"/work",
                "agent_created_at":1, "created_at":at, "queued_at_ns":at, "text":"hello", "phase":"queued", "queue_wait":wait});
            std::fs::write(dir.join(format!("{id}.json")), value.to_string()).unwrap();
            serde_json::from_value(value).unwrap()
        };
        // The app has not looked at the queue yet: nothing to name, the plain queued line stays.
        let first = receipt("tell-1", 1, None);
        let target = row("claude-a", "修登录", None, Status::NeedsApproval, 0, None);
        assert_eq!(with_head_reason(&home, &agent, None, first.clone()).queue_wait, None);
        // The app held the first for an approval; the second, behind it, carries no reason of its own.
        receipt("tell-1", 1, Some("approval"));
        let second = with_head_reason(&home, &agent, None, receipt("tell-2", 2, None));
        assert_eq!(second.queue_wait, Some(QueueWait::Approval));
        let report = delivery_report(&target, &second);
        assert!(report.starts_with("已排队，「修登录」[claude-a]") && report.contains(QueueWait::Approval.description()), "{report}");
        assert!(report.contains("shifu inbox claude-a tell-2"), "{report}");
        // A message that went in is left as it is.
        let mut written = receipt("tell-3", 3, None);
        written.phase = Phase::Written;
        assert_eq!(with_head_reason(&home, &agent, None, written).queue_wait, None);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn only_claude_and_codex_go_through_the_queue() {
        assert!(queue_takes("claude") && queue_takes("codex"));
        // `inbox::enqueue` refuses these; `shifu ask` and `shifu tell` paste into their pane instead.
        for kind in ["antigravity", "kimi", "qwen", "opencode", "pi", "codebuddy", "stepfun", "other"] {
            assert!(!queue_takes(kind), "{kind}");
        }
    }

    #[test]
    fn a_relayed_message_says_who_sent_it() {
        assert_eq!(message(Some("项目经理"), "接着做云同步"), "（项目经理转来）接着做云同步");
        assert_eq!(message(None, "接着做"), "接着做");
    }

    #[test]
    fn status_shows_the_terminal_workbench_s_conversations_under_their_own_heading() {
        let app = [row("claude-app", "应用里的", None, Status::Idle, 900, None)];
        let part = |rows: &[Row], note: Option<&str>| TerminalPart { rows: rows.to_vec(), note: note.map(Into::into), ..Default::default() };
        let terminal = [row("codex-x", "终端里的", None, Status::Starting, 990, None)];
        assert_eq!(status_text_with_terminal(&app, &part(&[], None), 1000), status_text(&app, 1000));
        let only = status_text_with_terminal(&[], &part(&terminal, None), 1000);
        assert!(only.starts_with("终端工作台里的对话") && only.contains("[codex-x]") && !only.contains("没有对话"), "{only}");
        let both = status_text_with_terminal(&app, &part(&terminal, None), 1000);
        let (first, second) = both.split_once("\n\n终端工作台里的对话").expect(&both);
        assert!(first.contains("[claude-app]") && !first.contains("codex-x"), "{both}");
        assert!(second.contains("[codex-x]"), "{both}");
        // A list that could not be read is said so, never shown as "no conversations" alone.
        let unread = status_text_with_terminal(&[], &part(&[], Some("没列出来")), 1000);
        assert!(unread.starts_with("终端工作台里的对话") && unread.ends_with("\n  没列出来") && !unread.contains("没有对话"), "{unread}");
        let unread = status_text_with_terminal(&app, &part(&[], Some("没列出来")), 1000);
        assert!(unread.starts_with(&status_text(&app, 1000)) && unread.ends_with("\n  没列出来"), "{unread}");
        let partial = status_text_with_terminal(&[], &part(&terminal, Some("1 条读不了")), 1000);
        assert!(partial.contains("[codex-x]") && partial.ends_with("1 条读不了"), "{partial}");
        let parsed: Vec<Row> = serde_json::from_str(&serde_json::to_string(&terminal).unwrap()).unwrap();
        assert_eq!(parsed[0].name, "codex-x", "status --json reads back as rows");
    }
}
