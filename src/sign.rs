//! Ordered task sign-offs. Only the CLI status report and the two sign commands read this history.
use crate::agent::{self, Res, shifu_home};
use crate::app_session::{read_bounded_record, write_durable_private};
use crate::lang::tr;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn usage() -> &'static str {
    tr(
        "用法: shifu sign [--task 任务] [--commit 提交] [--changes] 检查内容…\n师傅签字（由你本人在自己的终端里输入，不在 Shifu 的对话里）: shifu sign --master --task 任务 [选项] 检查内容…\nshifu signs [任务]\n师傅签字时由 macOS 进行本人认证；同一系统账户可以修改本地历史。",
        "usage: shifu sign [--task TASK] [--commit HASH] [--changes] WHAT-WAS-CHECKED…\nMaster sign-off (typed by you in a terminal of your own, not in a Shifu conversation): shifu sign --master --task TASK [options] WHAT-WAS-CHECKED…\nshifu signs [TASK]\nmacOS authenticates the owner when signing. The same OS account can edit the local history.",
    )
}

const MAX_HISTORY: usize = 4 * 1024 * 1024;

fn visible(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.len() <= limit && !text.chars().any(|c|
        c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

#[derive(Deserialize)]
struct Tasks {
    tasks: Vec<Task>,
}
#[derive(Deserialize)]
struct Task {
    id: String,
    name: String,
    #[serde(default)]
    agents: Vec<String>,
    #[serde(default = "legacy_auto_name")]
    auto_name: bool,
}

fn legacy_auto_name() -> bool {
    true
}

fn tasks(home: &Path) -> Res<Vec<Task>> {
    let path = home.join("tasks.json");
    let bytes = match read_bounded_record(&path, 4 * 1024 * 1024, "tasks file too large") {
        Ok(b) => b,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let mut tasks = serde_json::from_slice::<Tasks>(&bytes)
        .map_err(|e| e.to_string())?
        .tasks;
    let mut ids = std::collections::HashSet::new();
    for task in &mut tasks {
        if !valid_id(&task.id) || !ids.insert(task.id.clone()) {
            return Err(tr("任务 ID 无效或重复", "Invalid or duplicate task ID").into());
        }
        // Other task data predates sign-offs. Keep a stable, printable description.
        if !visible(&task.name, 512) {
            task.name = task.id.clone();
        }
    }
    Ok(tasks)
}

/// Use the same first conversation title as the app for an automatically named task.
fn apply_titles(tasks: &mut [Task], rows: &[crate::bridge::Row]) {
    for task in tasks.iter_mut().filter(|t| t.auto_name) {
        if let Some(title) = task.agents.iter().find_map(|name| {
            rows.iter()
                .find(|r| r.name == *name)
                .and_then(|row| row.member_title.as_ref())
                .filter(|title| visible(title, 512))
        }) {
            task.name = title.clone();
        }
    }
}

fn named_tasks(home: &Path) -> Res<Vec<Task>> {
    let mut list = tasks(home)?;
    if list.iter().any(|t| t.auto_name) {
        apply_titles(&mut list, &crate::bridge::rows());
    }
    Ok(list)
}

fn resolve<'a>(tasks: &'a [Task], wanted: Option<&str>, agent: Option<&str>) -> Res<&'a Task> {
    if agent.is_none() && wanted.is_none() {
        return Err(usage().into());
    }
    let mut choices: Vec<_> = tasks
        .iter()
        .filter(|t| agent.is_none_or(|a| t.agents.iter().any(|m| m == a)))
        .collect();
    if let Some(wanted) = wanted {
        if tasks.iter().any(|t| t.id == wanted) {
            choices.retain(|t| t.id == wanted);
        } else {
            choices.retain(|t| t.name == wanted);
        }
    }
    match choices.as_slice() {
        [one] => Ok(one),
        [] => Err(tr("未找到可签字的任务", "No matching task for this signer").into()),
        _ => Err(tr(
            "任务不唯一；请用 --task 指定任务 ID",
            "More than one task matches. Specify its ID with --task.",
        )
        .into()),
    }
}

/// A task as the task record (`crate::record`) needs it: id, shown name, its conversations.
pub(crate) struct TaskInfo {
    pub id: String,
    pub name: String,
    pub agents: Vec<String>,
}

/// The task `wanted` names (its id or shown name), else the one `agent` belongs to.
pub(crate) fn find_task(home: &Path, wanted: Option<&str>, agent: Option<&str>) -> Res<TaskInfo> {
    let list = named_tasks(home)?;
    let found: Vec<&Task> = match (wanted, agent) {
        (Some(w), _) if list.iter().any(|t| t.id == w) => list.iter().filter(|t| t.id == w).collect(),
        (Some(w), _) => list.iter().filter(|t| t.name == w).collect(),
        (None, Some(a)) => list.iter().filter(|t| t.agents.iter().any(|m| m == a)).collect(),
        (None, None) => Vec::new(),
    };
    match found.as_slice() {
        [task] => Ok(TaskInfo { id: task.id.clone(), name: task.name.clone(), agents: task.agents.clone() }),
        [] if wanted.is_some() => Err(tr("没有这个任务；可以写任务名或任务 ID", "No such task; give its name or its ID").into()),
        [] => Err(tr("这个对话不在任何任务里；写上任务名或任务 ID", "This conversation is in no task; give a task name or ID").into()),
        _ => Err(tr("不止一个任务叫这个名字；用任务 ID", "More than one task has this name; use its ID").into()),
    }
}

/// One sign-off for the task record: when, by whom, approved or not, what was checked, at which commit.
pub(crate) struct SignedRow {
    pub at: u64,
    pub by: Option<String>,
    pub approved: bool,
    pub checked: String,
    pub commit: Option<String>,
}

/// The task's sign-offs, oldest first; none when it has no history yet.
pub(crate) fn signed(home: &Path, task_id: &str) -> Res<Vec<SignedRow>> {
    Ok(read(home, task_id)?.into_iter().map(|r| SignedRow {
        at: r.at, by: r.by, approved: r.verdict == Verdict::Approved, checked: r.checked, commit: r.commit,
    }).collect())
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Verdict {
    Approved,
    Changes,
}
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
struct SignOff {
    at: u64,
    by: Option<String>,
    task_id: String,
    task: String,
    verdict: Verdict,
    checked: String,
    commit: Option<String>,
}
impl SignOff {
    fn validate(&self, id: &str) -> Res<()> {
        if self.task_id != id
            || !valid_id(id)
            || !visible(&self.task, 512)
            || !visible(&self.checked, 2048)
            || self
                .by
                .as_deref()
                .is_some_and(|name| name.len() > 255 || !agent::is_safe_name(name))
            || self.commit.as_deref().is_some_and(|c| {
                !(7..=40).contains(&c.len()) || !c.bytes().all(|b| b.is_ascii_hexdigit())
            })
        {
            return Err(tr("签字数据无效", "Invalid sign-off data").into());
        }
        Ok(())
    }

    fn description(&self) -> String {
        let signer = self.by.as_deref().map_or_else(
            || tr("师傅（本地记录）", "Master (local record)").to_owned(),
            |a| crate::trf!("对话 {a}", "Conversation {a}"),
        );
        let verdict = match self.verdict {
            Verdict::Approved => tr("通过", "approved"),
            Verdict::Changes => tr("要改", "changes requested"),
        };
        let hash = self
            .commit
            .as_ref()
            .map(|c| format!(" @{}", c.chars().take(7).collect::<String>()))
            .unwrap_or_default();
        format!("{signer} · {verdict} · {}{hash}", self.checked)
    }
}

fn history_path(home: &Path, id: &str) -> PathBuf {
    home.join("signoffs").join(format!("{id}.jsonl"))
}
fn read(home: &Path, id: &str) -> Res<Vec<SignOff>> {
    if !valid_id(id) {
        return Err(tr("任务 ID 无效", "Invalid task ID").into());
    }
    let path = history_path(home, id);
    let is_link = |p: &Path| {
        p.symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
    };
    if is_link(path.parent().unwrap()) || is_link(&path) {
        return Err(tr(
            "签字路径不能是符号链接",
            "Sign-off storage cannot be a symlink",
        )
        .into());
    }
    let bytes = match read_bounded_record(&path, MAX_HISTORY, "sign-off history too large") {
        Ok(b) => b,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let data = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    if !data.ends_with('\n') {
        return Err(tr("签字历史不完整", "Incomplete sign-off history").into());
    }
    data.lines()
        .enumerate()
        .map(|(index, line)| {
            let rec: SignOff = serde_json::from_str(line).map_err(|_| {
                crate::trf!(
                    "签字历史第 {} 行无效",
                    "Invalid sign-off history at line {}",
                    index + 1
                )
            })?;
            rec.validate(id)?;
            Ok(rec)
        })
        .collect()
}

/// What a task's sign-offs, checked as they are read, say to Past Tasks: how many its conversations have given, and whether
/// the latest one, a conversation's or the master's, asks for changes.
pub fn given(home: &Path, id: &str) -> Res<(usize, bool)> {
    let history = read(home, id)?;
    Ok((history.iter().filter(|record| record.by.is_some()).count(), history.last().is_some_and(|record| record.verdict == Verdict::Changes)))
}

fn append(home: &Path, rec: &SignOff, expected: Option<&[SignOff]>) -> Res<()> {
    rec.validate(&rec.task_id)?;
    let dir = home.join("signoffs");
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => fs::File::open(home)
            .and_then(|f| f.sync_all())
            .map_err(|e| e.to_string())?,
        Err(e)
            if e.kind() == ErrorKind::AlreadyExists
                && dir.symlink_metadata().is_ok_and(|m| m.is_dir()) => {}
        Err(e) => return Err(e.to_string()),
    }
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    let _lock = agent::lock_in(&dir)?;
    // Recheck task membership under the writer lock after any delay for master authentication.
    let current = tasks(home)?;
    resolve(&current, Some(&rec.task_id), rec.by.as_deref())?;
    let mut all = read(home, &rec.task_id)?;
    if expected.is_some_and(|history| history != all) {
        return Err(tr(
            "认证期间出现了新签字，请重新检查后签字",
            "Sign-offs changed during authentication. Review them and sign again.",
        )
        .into());
    }
    all.push(rec.clone());
    let mut out = String::new();
    for entry in all {
        out.push_str(&serde_json::to_string(&entry).map_err(|e| e.to_string())?);
        out.push('\n');
    }
    if out.len() > MAX_HISTORY {
        return Err(tr(
            "签字历史已达到大小上限",
            "Sign-off history reached its size limit",
        )
        .into());
    }
    write_durable_private(&history_path(home, &rec.task_id), &out)
}

/// Read the initial environment of the pane's *root*, not the environment supplied by the signing shell.
fn pane_owner(pid: i32) -> Option<String> {
    environment_owner(&initial_environment(pid)?)
}

/// Whether macOS shows `pid`'s arguments and nothing after them: no environment, and none of the strings the kernel
/// puts after it. So for its own binaries (`/bin/zsh`, `/bin/sh`, the root of a terminal conversation's pane), which
/// then say nothing of who they were started as (#537).
#[cfg(target_os = "macos")]
fn environment_hidden(pid: i32) -> bool {
    initial_environment(pid).is_some_and(|env| env.iter().all(|b| *b == 0))
}

/// Elsewhere every process's environment can be read.
#[cfg(not(target_os = "macos"))]
fn environment_hidden(_: i32) -> bool {
    false
}

/// When `pid` started, in Unix seconds; `None` when it cannot be told. Only needed where `environment_hidden` can
/// hold.
#[cfg(target_os = "macos")]
fn process_started(pid: i32) -> Option<u64> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a proc_bsdinfo of `size` bytes, what PROC_PIDTBSDINFO fills.
    let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (n == size).then_some(info.pbi_start_tvsec)
}

#[cfg(not(target_os = "macos"))]
fn process_started(_: i32) -> Option<u64> {
    None
}

/// The conversation of `home` whose record names `pane`, by its record's file name; `None` when no record does. Two
/// that do are refused: a record left from before a tmux restart can hold an id the new server gave another pane.
/// Files that are not records, and copies of one under another name, are left out, as `agent::list` leaves them out.
fn record_naming(home: &Path, pane: &str) -> Res<Option<String>> {
    let entries = match fs::read_dir(home.join("agents")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut found = None;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let file = entry.file_name();
        let Some(name) = file.to_str().and_then(|f| f.strip_suffix(".json")).filter(|n| agent::is_safe_name(n)) else {
            continue;
        };
        let Ok(bytes) = read_bounded_record(&entry.path(), 1024 * 1024, "agent record too large") else {
            continue;
        };
        let Ok(record) = serde_json::from_slice::<agent::Agent>(&bytes) else {
            continue;
        };
        if record.name == name && record.pane_id.as_deref() == Some(pane) && found.replace(name.to_owned()).is_some() {
            return Err("Ambiguous conversation identity".into());
        }
    }
    Ok(found)
}

/// Whether a process was started as part of a Shifu conversation (every launch sets `SHIFU_ID`), whatever its
/// own environment says now.
fn started_by_shifu(pid: i32) -> bool {
    initial_environment(pid).is_some_and(|env| env.split(|b| *b == 0).any(|v| v.starts_with(b"SHIFU_ID=")))
}

/// The NUL-separated environment a process was started with.
#[cfg(target_os = "linux")]
fn initial_environment(pid: i32) -> Option<Vec<u8>> {
    fs::read(format!("/proc/{pid}/environ")).ok()
}

fn environment_owner(bytes: &[u8]) -> Option<String> {
    let value = bytes
        .split(|b| *b == 0)
        .find_map(|v| v.strip_prefix(b"SHIFU_ID="))?;
    let name = std::str::from_utf8(value).ok()?;
    agent::is_safe_name(name).then(|| name.to_owned())
}

#[cfg(target_os = "macos")]
fn initial_environment(pid: i32) -> Option<Vec<u8>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut length = 0;
    // KERN_PROCARGS2 returns argc, the executable, NUL padding, argc strings, then the environment.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    } != 0
        || length > 4 * 1024 * 1024
    {
        return None;
    }
    let mut buf = vec![0; length];
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return None;
    }
    buf.truncate(length);
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?);
    let after_path = &buf[4..];
    let mut args = &after_path[after_path.iter().position(|b| *b == 0)?..];
    args = &args[args.iter().position(|b| *b != 0)?..];
    for _ in 0..usize::try_from(argc).ok()? {
        args = &args[args.iter().position(|b| *b == 0)? + 1..];
    }
    Some(args.to_vec())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn initial_environment(_: i32) -> Option<Vec<u8>> {
    None
}

fn tool_output(cmd: &mut Command, max_bytes: usize) -> Res<String> {
    use crate::subprocess::{Limits, run};
    let out = run(
        cmd,
        &Limits {
            timeout: std::time::Duration::from_secs(3),
            max_bytes,
            own_group: true,
        },
    )
    .map_err(|e| e.to_string())?;
    if !out.status.is_some_and(|s| s.success()) || out.stdout_truncated {
        return Err("Could not verify the Shifu pane".into());
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

/// Pre-origin releases recorded their tmux executable. The CLI workbench and app used separate standard sockets.
fn legacy_socket(home: &Path) -> PathBuf {
    let workbench = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|user| user.join(".shifu"));
    let name = if workbench.as_deref() == Some(home) {
        "shifu"
    } else {
        "shifu-app"
    };
    PathBuf::from(format!("/tmp/tmux-{}/{name}", unsafe { libc::getuid() }))
}

/// The tmux executable and server socket a home's conversations run on; `None` when the home never started one.
fn origin(home: &Path) -> Res<Option<(PathBuf, PathBuf)>> {
    // The server and executable are recorded at launch. Older installations used the standard desktop socket.
    let (bin, socket): (PathBuf, PathBuf) = match read_bounded_record(
        &home.join("tmux-origin.json"),
        16 * 1024,
        "tmux origin too large",
    ) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let bytes = match read_bounded_record(&home.join("tmux-bin"), 4096, "tmux path too long") {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e.to_string()),
            };
            let bin = std::str::from_utf8(&bytes)
                .map_err(|e| e.to_string())?
                .trim()
                .into();
            (bin, legacy_socket(home))
        }
        Err(e) => return Err(e.to_string()),
    };
    if !bin.is_absolute() || !socket.is_absolute() {
        return Err("Invalid tmux origin".into());
    }
    Ok(Some((bin, socket)))
}

/// The conversation of `home` this process runs in: a live pane of the home's own tmux server has it in its process
/// tree, the pane's root was started as that conversation, and its record names that pane. What the caller's own
/// environment says (`SHIFU_ID`) counts for nothing. Used for a conversation's sign-off.
pub(crate) fn signer(home: &Path) -> Res<String> {
    caller_conversation(home, false).map(|(name, _)| name)
}

/// `signer` for `shifu ask --you --withdraw`, to tell the conversation that asked (#518), which also tells a pane whose
/// root macOS shows no environment of (`environment_hidden`: a terminal conversation's shell, #537): that pane is the
/// conversation of the one record of `home` that names it (`record_naming`), and then comes with when its root
/// process started (Unix seconds), for `ask_you::withdraw` to hold against the question: a record can name a pane id
/// a restarted tmux server gave another pane since. The caller's own `SHIFU_ID`, `TMUX_PANE` and `TMUX` still count
/// for nothing.
pub(crate) fn withdrawer(home: &Path) -> Res<(String, Option<u64>)> {
    caller_conversation(home, true)
}

/// `signer`, and `withdrawer` when `by_record`.
fn caller_conversation(home: &Path, by_record: bool) -> Res<(String, Option<u64>)> {
    let (bin, socket) = origin(home)?.ok_or("No recorded tmux server")?;
    let ps = tool_output(
        Command::new("/bin/ps")
            .env_clear()
            .args(["-axo", "pid=,ppid=,rss="]),
        8 * 1024 * 1024,
    )?;
    let procs = crate::memory::Procs::parse(&ps);
    let panes = tool_output(
        Command::new(bin).env_clear().arg("-S").arg(socket).args([
            "list-panes",
            "-a",
            "-F",
            "#{pane_id} #{pane_pid} #{pane_dead}",
        ]),
        1024 * 1024,
    )?;
    let caller = std::process::id() as i32;
    let mut found = None;
    for line in panes.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [pane, pid, "0"] = fields.as_slice() else {
            continue;
        };
        let Ok(pid) = pid.parse::<i32>() else {
            continue;
        };
        if !procs.tree(pid).contains(&caller) {
            continue;
        }
        let (owner, started) = match pane_owner(pid) {
            Some(owner) => (owner, None),
            None if by_record && environment_hidden(pid) => match (record_naming(home, pane)?, process_started(pid)) {
                (Some(owner), Some(started)) => (owner, Some(started)),
                _ => continue,
            },
            None => continue,
        };
        let bytes = read_bounded_record(
            &home.join("agents").join(format!("{owner}.json")),
            1024 * 1024,
            "agent record too large",
        )
        .map_err(|e| e.to_string())?;
        let record: agent::Agent = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if record.name != owner {
            continue;
        }
        // The pane is the conversation's live identity: tmux never reuses a pane id while its server runs, and
        // `shifu act right`/`below`/`own` move the pane to another window without rewriting the record. The window
        // the record was created in says nothing about who is signing, so it is not compared.
        if record.pane_id.as_deref() != Some(pane) {
            continue;
        }
        if found.replace((owner, started)).is_some() {
            return Err("Ambiguous conversation identity".into());
        }
    }
    found.ok_or_else(|| "No matching live pane".into())
}

/// Who runs a command that acts on other conversations of `home` (`shifu end`, #548).
#[derive(Debug, PartialEq)]
pub(crate) enum Runner {
    /// The conversation whose live pane the command runs in (`signer`).
    Conversation(String),
    /// A person at a terminal of their own.
    Person,
}

/// Tells an agent from a person, and refuses when it cannot. A conversation is known only by its live pane
/// (`signer`). Everyone else must pass the check in front of a master sign-off (`master_refusal`): no Shifu
/// conversation or pane anywhere among its ancestors, its session or its terminals, and input typed at its own
/// controlling terminal, which a command run by an agent's tool does not have. As said there, it does not stop a
/// program of the same account that sets out to defeat it; such a program can end any process of the account anyway.
pub(crate) fn runner(home: &Path) -> Res<Runner> {
    runner_with(signer(home), || master_caller(home))
}

fn runner_with(conversation: Res<String>, caller: impl FnOnce() -> Res<Caller>) -> Res<Runner> {
    if let Ok(name) = conversation {
        return Ok(Runner::Conversation(name));
    }
    match caller().map(|caller| master_refusal(&caller)) {
        Ok(None) => Ok(Runner::Person),
        Ok(Some(Refusal::Conversation)) => Err(tr(
            "这里是 Shifu 对话，但无法核实是哪一个；没有动任何对话。Agent 要在它自己的 Shifu 窗格里运行（Shifu 终端里手动启动的不行），本人请用自己的终端或应用里的「结束」",
            "This runs inside a Shifu conversation that could not be verified; nothing was ended. An agent runs it from its own Shifu pane (not one started by hand in a Shifu terminal); a person uses a terminal of their own, or End in the app",
        )
        .into()),
        Ok(Some(Refusal::NoTerminal)) => Err(tr(
            "无法确认是谁在运行：既不是 Shifu 对话的窗格，也不是本人在自己的终端里直接输入；没有动任何对话",
            "Could not tell who runs this: it is neither a Shifu conversation's pane nor a person typing in a terminal of their own; nothing was ended",
        )
        .into()),
        Err(e) => Err(crate::trf!("无法确认是谁在运行，没有动任何对话：{e}", "Could not tell who runs this, so nothing was ended: {e}")),
    }
}

/// Whether `tmux`, chosen by the environment, is the server `home`'s conversations run on. On another one every
/// conversation of the home would look ended while its process goes on. False when the home does not say.
pub(crate) fn is_home_server(home: &Path, tmux: &crate::tmux::Tmux) -> Res<bool> {
    Ok(origin(home)?.is_some_and(|(_, socket)| tmux.is_at(&socket)))
}

/// Only verified membership in a workbench pane selects its home. Used before any text is localized.
pub fn caller_in_workbench(home: &Path) -> bool {
    signer(home).is_ok()
}

/// What a master sign-off knows about the process asking for it. Gathered by `master_caller`, judged by
/// `master_refusal`.
struct Caller {
    /// `SHIFU_ID` is in its environment, or was in the starting environment of a process in `lineage`.
    marked: bool,
    /// Its controlling terminal (`/dev/…`), if it has one.
    terminal: Option<String>,
    /// The terminal its standard input is, if it is one.
    stdin: Option<String>,
    /// Itself, its ancestors up to (not including) pid 1, and the leader of its session.
    lineage: Vec<i32>,
    /// Root process and terminal of every pane on the tmux servers of the Shifu homes.
    panes: Vec<(i32, String)>,
}

#[derive(Debug, PartialEq)]
enum Refusal {
    /// The caller runs inside a Shifu conversation.
    Conversation,
    /// The caller is not a person typing at a terminal.
    NoTerminal,
}

/// Whether a master sign-off may put the macOS authentication dialog on screen for this caller.
///
/// Threat model. The dialog is the gate: nothing is recorded as the master's unless the device owner approves it
/// with Touch ID or their password, and the dialog names the task and what is being signed. This check is in
/// front of the gate so that an agent running the documented command cannot make that dialog appear, with words
/// the agent chose, in front of a person who did not ask for it. A master signs from a terminal of their own
/// (Terminal, iTerm, a shell they opened), so the dialog is only shown to a caller that
///   - is not part of a Shifu conversation: no `SHIFU_ID` in its environment or in what its ancestors and session
///     leader were started with, and no pane of either Shifu home's tmux server (or of `SHIFU_HOME`'s) among them;
///   - has a controlling terminal that is not such a pane's, so a child an agent left in the background (parent
///     pid 1, out of the pane's process tree) is still recognised by the terminal it kept;
///   - reads its standard input from that same terminal, which a command run by an agent's tool does not, and
///     which stops a detached process from borrowing a terminal by redirecting from it.
///
/// It does not defend against a program that runs as the user and sets out to defeat it (one that allocates its
/// own terminal in a new session and hides `HOME`, or calls macOS authentication itself, or edits the history
/// file): the same account can already do all of that, as `usage` says. Against those, the person reading the
/// dialog and declining is the defence.
fn master_refusal(caller: &Caller) -> Option<Refusal> {
    let of_pane = |terminal: &Option<String>| {
        terminal.as_ref().is_some_and(|t| caller.panes.iter().any(|(_, tty)| tty == t))
    };
    if caller.marked
        || caller.panes.iter().any(|(root, _)| caller.lineage.contains(root))
        || of_pane(&caller.terminal)
        || of_pane(&caller.stdin)
    {
        return Some(Refusal::Conversation);
    }
    match (&caller.terminal, &caller.stdin) {
        (Some(terminal), Some(stdin)) if terminal == stdin => None,
        _ => Some(Refusal::NoTerminal),
    }
}

/// Every pane of the tmux server `home` records, as (root pid, terminal). None when that server is not running.
fn server_panes(home: &Path) -> Res<Vec<(i32, String)>> {
    let Some((bin, socket)) = origin(home)? else {
        return Ok(vec![]);
    };
    // Asking a socket nobody listens on would fail the same way as a server that refused to answer; only the
    // first means there are no panes.
    if let Err(e) = std::os::unix::net::UnixStream::connect(&socket)
        && matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused)
    {
        return Ok(vec![]);
    }
    let panes = tool_output(
        Command::new(bin).env_clear().arg("-S").arg(socket).args(["list-panes", "-a", "-F", "#{pane_pid} #{pane_tty}"]),
        1024 * 1024,
    )?;
    Ok(panes
        .lines()
        .filter_map(|line| {
            let (pid, tty) = line.split_once(' ')?;
            Some((pid.parse().ok()?, tty.to_owned()))
        })
        .collect())
}

/// From one `ps -axo pid=,ppid=,tty=` listing: `pid` and its ancestors below pid 1, and `pid`'s controlling
/// terminal. `None` when `pid` is not listed.
fn lineage_and_terminal(ps: &str, pid: i32) -> Option<(Vec<i32>, Option<String>)> {
    let mut parents = std::collections::HashMap::new();
    let mut terminal = None;
    for line in ps.lines() {
        let mut words = line.split_whitespace();
        let (Some(id), Some(parent)) = (
            words.next().and_then(|w| w.parse::<i32>().ok()),
            words.next().and_then(|w| w.parse::<i32>().ok()),
        ) else {
            continue;
        };
        parents.insert(id, parent);
        if id == pid {
            // `ps` prints `??` (macOS) or `?` (Linux) for a process without a controlling terminal.
            terminal = words.next().filter(|t| !t.starts_with('?') && *t != "-").map(|t| format!("/dev/{t}"));
        }
    }
    let mut lineage = vec![pid];
    let mut at = *parents.get(&pid)?;
    while at > 1 && !lineage.contains(&at) {
        lineage.push(at);
        at = parents.get(&at).copied().unwrap_or(0);
    }
    Some((lineage, terminal))
}

fn stdin_terminal() -> Option<String> {
    let mut name = [0 as libc::c_char; 1024];
    // SAFETY: the buffer outlives the call, which writes a NUL-terminated name of at most its length into it.
    if unsafe { libc::ttyname_r(0, name.as_mut_ptr(), name.len()) } != 0 {
        return None;
    }
    let name = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) };
    name.to_str().ok().map(str::to_owned)
}

/// Looks at this process for `master_refusal`. `home` is the home in effect; both standard homes are looked at
/// as well, so pointing `SHIFU_HOME` at the other one (or anywhere else) hides nothing.
fn master_caller(home: &Path) -> Res<Caller> {
    let pid = std::process::id() as i32;
    let ps = tool_output(Command::new("/bin/ps").env_clear().args(["-axo", "pid=,ppid=,tty="]), 8 * 1024 * 1024)?;
    let (mut lineage, terminal) = lineage_and_terminal(&ps, pid).ok_or("This process is not in the process list")?;
    // A child left behind by its parent is adopted by pid 1 but stays in the session it was started in.
    let session = unsafe { libc::getsid(0) };
    if session > 1 && !lineage.contains(&session) {
        lineage.push(session);
    }
    let mut homes = vec![home.to_path_buf()];
    if let Some(user) = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from) {
        for standard in [user.join(".shifu"), user.join(".shifu/app")] {
            if !homes.contains(&standard) {
                homes.push(standard);
            }
        }
    }
    let mut panes = vec![];
    for home in &homes {
        panes.extend(server_panes(home)?);
    }
    Ok(Caller {
        marked: std::env::var_os("SHIFU_ID").is_some() || lineage.iter().any(|pid| started_by_shifu(*pid)),
        terminal,
        stdin: stdin_terminal(),
        lineage,
        panes,
    })
}

/// Set (to anything) to make every master sign-off fail where the dialog would have appeared. It can only refuse:
/// tests use it so that no run of theirs can put a dialog on screen.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only the macOS commands use it
const NO_PROMPT: &str = "SHIFU_SIGN_NO_PROMPT";

#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only the macOS commands use it
fn unconfirmed() -> String {
    tr(
        "未获得本人认证；没有记录签字",
        "Device-owner authentication was not confirmed. No sign-off was recorded.",
    )
    .into()
}

#[cfg(target_os = "macos")]
fn authenticate(reason: &str) -> Res<()> {
    unsafe extern "C" {
        fn shifu_confirm_master(reason: *const std::ffi::c_char) -> bool;
    }
    if std::env::var_os(NO_PROMPT).is_some() {
        return Err(unconfirmed());
    }
    let reason = std::ffi::CString::new(reason).map_err(|e| e.to_string())?;
    // The string remains alive for the entire synchronous call; authentication returns one C bool.
    if unsafe { shifu_confirm_master(reason.as_ptr()) } {
        Ok(())
    } else {
        Err(unconfirmed())
    }
}
#[cfg(not(target_os = "macos"))]
fn authenticate(_: &str) -> Res<()> {
    Err(tr(
        "师傅签字需要 macOS 本人认证",
        "Master sign-offs require macOS device-owner authentication",
    )
    .into())
}

/// Refuses a caller that runs inside a Shifu conversation, judged as a master sign-off judges it (`master_refusal`:
/// `SHIFU_ID` in its own or its ancestors' starting environment, or a Shifu pane among its ancestors or terminals).
/// No dialog: used by `shifu reply` to a question asked of the person (`shifu ask --you`), which only the person
/// answers. A caller that cannot be examined is refused too.
pub(crate) fn refuse_conversation() -> Res<()> {
    refuse_conversation_with(master_caller(&shifu_home()))
}

fn refuse_conversation_with(caller: Res<Caller>) -> Res<()> {
    match caller.map(|caller| master_refusal(&caller)) {
        Ok(Some(Refusal::Conversation)) => Err(tr(
            "这个问题是问你本人的，只能由你在自己的终端或 Shifu 里回答，不能从 Shifu 对话里回答",
            "This question was asked of the person: only you answer it, from a terminal of your own or Shifu, not from a Shifu conversation",
        )
        .into()),
        Ok(_) => Ok(()),
        Err(e) => Err(crate::trf!(
            "无法确认回答的是你本人，没有记录答复：{e}",
            "Could not confirm that you are the one answering, so no answer was recorded: {e}"
        )),
    }
}

/// The person, typing in a terminal of their own (not a Shifu conversation, the same check as a master sign-off),
/// confirmed by macOS with Touch ID or their password. `reason` is what the dialog says is being approved. Used by
/// `shifu computer resume`, which only the person may run.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only the macOS commands use it
pub(crate) fn confirm_person(reason: &str) -> Res<()> {
    confirm_person_with(master_caller(&shifu_home()), reason, authenticate)
}

/// `confirm_person` with the caller and the dialog given: a conversation (or its children) is refused before any
/// dialog could open.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only the macOS commands use it
fn confirm_person_with(caller: Res<Caller>, reason: &str, authenticate: impl FnOnce(&str) -> Res<()>) -> Res<()> {
    match caller.map(|caller| master_refusal(&caller)) {
        Ok(None) => authenticate(reason),
        Ok(Some(Refusal::Conversation)) => Err(tr(
            "这一步只能由本人在自己的终端里输入，不能在 Shifu 对话里运行",
            "Only the person can do this, typing it in a terminal of their own, not in a Shifu conversation",
        )
        .into()),
        Ok(Some(Refusal::NoTerminal)) => Err(tr(
            "这一步要由本人在自己的终端窗口里直接输入命令",
            "The person types this themselves, directly in a terminal window of their own",
        )
        .into()),
        Err(e) => Err(crate::trf!(
            "无法确认这是本人的终端：{e}",
            "Could not confirm that this is the person's own terminal: {e}"
        )),
    }
}

/// As `confirm_person`, for a step the desktop app also runs when the person clicks its button (`shifu computer
/// permissions` from the readiness panel, which has no terminal of its own): a conversation and its children are still
/// refused before any dialog, and every other caller gets the macOS dialog, whose answer decides.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only the macOS commands use it
pub(crate) fn confirm_owner(reason: &str) -> Res<()> {
    confirm_owner_with(master_caller(&shifu_home()), reason, authenticate)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only the macOS commands use it
fn confirm_owner_with(caller: Res<Caller>, reason: &str, authenticate: impl FnOnce(&str) -> Res<()>) -> Res<()> {
    match caller.as_ref().map(master_refusal) {
        Ok(None | Some(Refusal::NoTerminal)) => authenticate(reason),
        // A conversation, or a caller that cannot be told apart: refused as `confirm_person` refuses it, no dialog.
        _ => confirm_person_with(caller, reason, |_| Err(unconfirmed())),
    }
}

/// The ID of the one task `agent` belongs to, from the task list alone: `Ok(None)` when it is in none, an error when
/// that cannot be told (the list unreadable, or the conversation in more than one task).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only the macOS commands use it
pub(crate) fn task_membership(home: &Path, agent: &str) -> Res<Option<String>> {
    let list = tasks(home)?;
    let found: Vec<&Task> = list.iter().filter(|t| t.agents.iter().any(|a| a == agent)).collect();
    match found.as_slice() {
        [] => Ok(None),
        [task] => Ok(Some(task.id.clone())),
        _ => Err(crate::trf!("{agent} 同时在 {} 个任务里", "{agent} is in {} tasks at once", found.len())),
    }
}

struct Options {
    task: Option<String>,
    commit: Option<String>,
    master: bool,
    verdict: Verdict,
    checked: String,
}

/// What-was-checked that is only a word someone types to see how the command is used: `shifu sign help` once
/// recorded a sign-off whose whole text was "help" (#442), and the history only appends.
fn asks_for_usage(checked: &str) -> bool {
    matches!(checked.trim().to_ascii_lowercase().as_str(), "help" | "usage")
}

/// The options of `shifu sign`, or `None` when the words ask for its usage instead of naming what was checked.
fn parse(args: &[String]) -> Res<Option<Options>> {
    let mut opt = Options {
        task: None,
        commit: None,
        master: false,
        verdict: Verdict::Approved,
        checked: String::new(),
    };
    let mut words = Vec::new();
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--" => {
                words.extend(args);
                break;
            }
            "--changes" => opt.verdict = Verdict::Changes,
            "--master" => opt.master = true,
            "--task" if opt.task.is_none() => {
                opt.task = Some(args.next().ok_or_else(|| usage().to_string())?.clone())
            }
            "--commit" if opt.commit.is_none() => {
                opt.commit = Some(
                    args.next()
                        .ok_or_else(|| usage().to_string())?
                        .to_ascii_lowercase(),
                )
            }
            _ if a.starts_with('-') => return Err(usage().into()),
            _ => words.push(a),
        }
    }
    opt.checked = words
        .into_iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    if asks_for_usage(&opt.checked) {
        return Ok(None);
    }
    if !visible(&opt.checked, 2048) || (opt.master && opt.task.is_none()) {
        return Err(usage().into());
    }
    Ok(Some(opt))
}

pub fn cmd_sign(args: &[String]) -> Res<()> {
    // Asked for usage: print it and record nothing, before any caller or task is looked at.
    let Some(opt) = parse(args)? else {
        return crate::commands::write_report(|out| writeln!(out, "{}", usage()));
    };
    let home = shifu_home();
    let by = if opt.master {
        // Never prompt the user for a master signature on behalf of an agent; see `master_refusal`. When the
        // caller cannot be examined, do not prompt either.
        match master_caller(&home).map(|caller| master_refusal(&caller)) {
            Ok(None) => {}
            Ok(Some(Refusal::Conversation)) => {
                return Err(tr(
                    "请从自己的终端进行师傅签字",
                    "Use your own terminal for a master sign-off",
                )
                .into());
            }
            Ok(Some(Refusal::NoTerminal)) => {
                return Err(tr(
                    "师傅签字要由你本人在自己的终端窗口里直接输入命令",
                    "Type a master sign-off yourself, directly in a terminal window of your own",
                )
                .into());
            }
            Err(e) => {
                return Err(crate::trf!(
                    "无法确认这是你自己的终端，没有记录签字：{e}",
                    "Could not confirm that this is your own terminal, so no sign-off was recorded: {e}"
                ));
            }
        }
        None
    } else {
        Some(signer(&home).map_err(|_| {
            tr(
                "无法核实对话身份；本人签字请使用 --master --task",
                "Could not verify a conversation. For a personal sign-off use --master --task.",
            )
        })?)
    };
    let rec = record(&home, opt, by, authenticate, agent::now_secs)?;
    crate::commands::write_report(|out| writeln!(out, "{}", rec.description()))
}

/// Records one sign-off: the master's (`by` is `None`) once `authenticate` has approved its description, a
/// conversation's at once.
fn record(
    home: &Path,
    opt: Options,
    by: Option<String>,
    authenticate: impl FnOnce(&str) -> Res<()>,
    now: impl FnOnce() -> u64,
) -> Res<SignOff> {
    let list = named_tasks(home)?;
    let task = resolve(&list, opt.task.as_deref(), by.as_deref())?;
    let mut rec = SignOff {
        at: 0,
        by,
        task_id: task.id.clone(),
        task: task.name.clone(),
        checked: opt.checked,
        verdict: opt.verdict,
        commit: opt.commit,
    };
    rec.validate(&task.id)?;
    let expected = if opt.master {
        let history = read(home, &task.id)?;
        let task = &rec.task;
        let id = &rec.task_id;
        let details = rec.description();
        authenticate(&crate::trf!(
            "在任务「{task}」({id}) 记录签字：{details}",
            "Record a sign-off for “{task}” ({id}): {details}"
        ))?;
        Some(history)
    } else {
        None
    };
    // The time of a sign-off is when it was given: the dialog can stay open for two minutes before the master
    // approves, and other sign-offs can be recorded meanwhile.
    rec.at = now();
    append(home, &rec, expected.as_deref())?;
    Ok(rec)
}

fn history_error(task: &Task, message: &str) -> String {
    let id = &task.id;
    let detail = if visible(message, 512) {
        message
    } else {
        tr("记录无效", "Invalid record")
    };
    crate::trf!(
        "任务 {id} 的签字不可读：{detail}",
        "Sign-offs unavailable for task {id}: {detail}"
    )
}

pub fn cmd_signs(args: &[String]) -> Res<()> {
    if args.len() > 1 {
        return Err(usage().into());
    }
    let home = shifu_home();
    let list = named_tasks(&home)?;
    let selected = match args.first() {
        Some(arg) => vec![resolve(&list, Some(arg), None)?],
        None => list.iter().collect(),
    };
    let mut lines = vec![];
    for task in selected {
        let records = match read(&home, &task.id) {
            Ok(records) => records,
            Err(e) if !args.is_empty() => return Err(history_error(task, &e)),
            Err(e) => {
                lines.push(history_error(task, &e));
                continue;
            }
        };
        if records.is_empty() {
            continue;
        }
        lines.push(format!("{} ({})", task.name, task.id));
        lines.extend(
            records
                .iter()
                .map(|s| format!("  {}  {}", s.at, s.description())),
        );
    }
    crate::commands::write_report(|out| {
        writeln!(
            out,
            "{}",
            if lines.is_empty() {
                tr("还没有签字", "No sign-offs yet").to_owned()
            } else {
                lines.join("\n")
            }
        )
    })
}

/// Where a task's sign-off stands, by its latest record: the rule `status_section` words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignState {
    /// A conversation signed last: the master's sign-off is what is left.
    AwaitingMasterSignoff,
    /// The master approved it.
    SignedOff,
    /// The master asked for changes.
    ChangesRequested,
}

impl SignState {
    fn of(record: &SignOff) -> SignState {
        match (&record.by, &record.verdict) {
            (Some(_), _) => SignState::AwaitingMasterSignoff,
            (None, Verdict::Approved) => SignState::SignedOff,
            (None, Verdict::Changes) => SignState::ChangesRequested,
        }
    }
}

/// A task's sign-off as `shifu status --json` gives it on each of the task's rows: the state and the latest record,
/// or why its history could not be read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskSignoff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SignState>,
    /// When the latest sign-off was recorded (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    /// The conversation that signed last; absent when it was the master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Puts each task's sign-off (`TaskSignoff`) on the rows of its conversations; each history is read once. A task
/// with no history gets none; one that cannot be read gets its error, as the text section words it.
pub(crate) fn apply_task_signoffs(home: &Path, rows: &mut [crate::bridge::Row]) {
    let unreadable = |e: String| Some(TaskSignoff {
        state: None, at: None, by: None, approved: None, checked: None, commit: None,
        error: Some(crate::trf!("签字不可读：{e}", "Sign-offs unavailable: {e}")),
    });
    // The task list as the text section checks it (valid, unique ids): a history is joined to a row only through it.
    let known = match tasks(home) {
        Ok(list) => list.into_iter().map(|t| t.id).collect::<std::collections::HashSet<_>>(),
        Err(e) => {
            let error = unreadable(e);
            for row in rows.iter_mut().filter(|r| r.task_id.is_some()) { row.task_signoff = error.clone(); }
            return;
        }
    };
    let mut found: std::collections::HashMap<String, Option<TaskSignoff>> = std::collections::HashMap::new();
    for row in rows.iter_mut() {
        let Some(id) = row.task_id.clone().filter(|id| known.contains(id)) else { continue };
        let signoff = found.entry(id.clone()).or_insert_with(|| match read(home, &id) {
            Ok(history) => history.last().map(|record| TaskSignoff {
                state: Some(SignState::of(record)),
                at: Some(record.at),
                by: record.by.clone(),
                approved: Some(record.verdict == Verdict::Approved),
                checked: Some(record.checked.clone()),
                commit: record.commit.clone(),
                error: None,
            }),
            Err(e) => unreadable(e),
        });
        row.task_signoff = signoff.clone();
    }
}

/// A task whose latest sign-off is a conversation's, so the master's is what is left: the app lists it read-only in
/// Waiting for you (decision queue step 5). Signing stays a `shifu sign --master` typed by the person in a terminal
/// of their own (`master_refusal`): nothing here signs, and the window offers no way to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AwaitingSignoff {
    pub task_id: String,
    /// The task's name when the conversation signed (the app names the task from its own list).
    pub task: String,
    /// When the conversation signed (Unix seconds).
    pub at: u64,
    /// The conversation that signed.
    pub by: String,
    /// What it says it checked.
    pub checked: String,
    /// Whether it approved; false when it signed with `--changes`.
    pub approved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

/// Every task in the task list awaiting the master's sign-off (`SignState::AwaitingMasterSignoff`), oldest first. A
/// history that cannot be read is skipped, as the app has nowhere to word its error; `shifu status` still does.
pub fn awaiting_master(home: &Path) -> Res<Vec<AwaitingSignoff>> {
    match home.join("signoffs").symlink_metadata() {
        Ok(found) if found.file_type().is_symlink() => {
            return Err(tr("签字路径不能是符号链接", "Sign-off storage cannot be a symlink").into());
        }
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    }
    let mut out: Vec<AwaitingSignoff> = tasks(home)?
        .into_iter()
        .filter_map(|task| {
            let record = read(home, &task.id).ok()?.pop()?;
            let by = record.by.clone().filter(|_| SignState::of(&record) == SignState::AwaitingMasterSignoff)?;
            let approved = record.verdict == Verdict::Approved;
            Some(AwaitingSignoff { task_id: task.id, task: record.task, at: record.at, by, checked: record.checked, approved, commit: record.commit })
        })
        .collect();
    out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.task_id.cmp(&b.task_id)));
    Ok(out)
}

pub(crate) fn status_section(home: &Path, rows: &[crate::bridge::Row]) -> Res<String> {
    // Not `try_exists`: it follows links, so a link to nowhere would read as "no sign-offs yet".
    match home.join("signoffs").symlink_metadata() {
        Ok(found) if found.file_type().is_symlink() => {
            return Err(tr("签字路径不能是符号链接", "Sign-off storage cannot be a symlink").into());
        }
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e.to_string()),
    }
    let mut lines = Vec::new();
    let mut list = tasks(home)?;
    apply_titles(&mut list, rows);
    for task in list {
        let history = match read(home, &task.id) {
            Ok(records) => records,
            Err(e) => {
                lines.push(history_error(&task, &e));
                continue;
            }
        };
        if let Some(record) = history.last() {
            let state = match SignState::of(record) {
                SignState::AwaitingMasterSignoff => tr("等待师傅签字", "awaiting master sign-off"),
                SignState::SignedOff => tr("已签字", "signed off"),
                SignState::ChangesRequested => tr("需要修改", "changes requested"),
            };
            lines.push(format!(
                "{} ({}) · {state} · {}",
                task.name,
                task.id,
                record.description()
            ));
        }
    }
    if lines.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        "{}\n{}",
        tr("任务签字", "Task sign-offs"),
        lines.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    fn fixture(tag: &str) -> PathBuf {
        let home = crate::test_common::test_dir::root().join(format!("shifu-sign-{tag}-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-1","name":"Game","agents":["a"]},{"id":"t-2","name":"Other","agents":["b"]}]}"#).unwrap();
        home
    }
    fn record(by: Option<&str>, verdict: Verdict) -> SignOff {
        SignOff {
            at: 100,
            by: by.map(str::to_owned),
            task_id: "t-1".into(),
            task: "Game".into(),
            checked: "Played a round".into(),
            commit: Some("1234567".into()),
            verdict,
        }
    }

    /// A terminal conversation's pane is told by the one record of its home that names it (#537).
    #[test]
    fn a_pane_is_the_conversation_of_the_one_record_that_names_it() {
        let home = crate::test_common::test_dir::TestDir::new("sign-record-naming");
        assert_eq!(record_naming(home.path(), "%1"), Ok(None), "a home with no records");
        let agents = home.join("agents");
        fs::create_dir(&agents).unwrap();
        let conversation = |file: &str, pane: &str| {
            let name = file.trim_end_matches(".json");
            fs::write(agents.join(file), serde_json::json!({
                "name":name,"kind":"other","command":"terminal","cwd":"/tmp","created_at":1,"status":"idle",
                "status_since":1,"pane_id":pane,"window_id":"@1"
            }).to_string()).unwrap();
        };
        conversation("terminal-a.json", "%1");
        conversation("terminal-b.json", "%2");
        // Not records: left out, whatever they say.
        conversation(".terminal-c.json", "%1");
        conversation("terminal-d.json.tmp", "%1");
        fs::write(agents.join("broken.json"), "{ not json").unwrap();
        fs::copy(agents.join("terminal-a.json"), agents.join("terminal-a-backup.json")).unwrap();
        assert_eq!(record_naming(home.path(), "%1"), Ok(Some("terminal-a".into())));
        assert_eq!(record_naming(home.path(), "%2"), Ok(Some("terminal-b".into())));
        assert_eq!(record_naming(home.path(), "%3"), Ok(None));
        // A record left from before a tmux restart names the pane too: nobody is told.
        conversation("terminal-e.json", "%1");
        assert!(record_naming(home.path(), "%1").is_err());
        assert_eq!(record_naming(home.path(), "%2"), Ok(Some("terminal-b".into())));
    }

    #[test]
    fn legacy_standard_homes_use_their_own_server() {
        let workbench = PathBuf::from(std::env::var_os("HOME").unwrap()).join(".shifu");
        assert_eq!(legacy_socket(&workbench).file_name().unwrap(), "shifu");
        assert_eq!(
            legacy_socket(&workbench.join("app")).file_name().unwrap(),
            "shifu-app"
        );
    }

    /// A person at Terminal: nothing of Shifu's around them, typing at the terminal they control.
    fn person() -> Caller {
        Caller {
            marked: false,
            terminal: Some("/dev/ttys001".into()),
            stdin: Some("/dev/ttys001".into()),
            lineage: vec![900, 800, 700],
            panes: vec![(4000, "/dev/ttys040".into()), (5000, "/dev/ttys050".into())],
        }
    }

    #[test]
    fn task_membership_tells_no_task_from_an_unknown_one() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-membership-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        assert_eq!(task_membership(&home, "a"), Ok(None), "no task list: in no task");
        std::fs::write(home.join("tasks.json"), "{ not json").unwrap();
        assert!(task_membership(&home, "a").is_err(), "an unreadable list is not 'no task'");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn confirming_the_owner_also_asks_a_caller_without_a_terminal_but_never_a_conversation() {
        let asked = std::cell::RefCell::new(Vec::<String>::new());
        let dialog = |reason: &str| { asked.borrow_mut().push(reason.to_string()); Ok(()) };
        for caller in [Caller { marked: true, ..person() }, Caller { lineage: vec![900, 4000], ..person() },
            Caller { terminal: Some("/dev/ttys040".into()), stdin: None, ..person() }] {
            assert!(confirm_owner_with(Ok(caller), "permissions", dialog).is_err());
        }
        assert!(confirm_owner_with(Err("no process list".into()), "permissions", dialog).is_err());
        assert!(asked.borrow().is_empty(), "no dialog was opened: {:?}", asked.borrow());
        // The desktop app's button (no terminal) and the person at a terminal get the dialog.
        assert!(confirm_owner_with(Ok(Caller { terminal: None, stdin: None, ..person() }), "permissions", dialog).is_ok());
        assert!(confirm_owner_with(Ok(person()), "permissions", dialog).is_ok());
        assert_eq!(*asked.borrow(), ["permissions", "permissions"]);
        assert!(confirm_owner_with(Ok(person()), "permissions", |_| Err("declined".into())).is_err());
    }

    #[test]
    fn confirming_the_person_refuses_a_conversation_before_any_dialog() {
        let asked = std::cell::RefCell::new(Vec::<String>::new());
        let dialog = |reason: &str| { asked.borrow_mut().push(reason.to_string()); Ok(()) };
        // From an agent's conversation, or a process it left behind in its pane: refused, no dialog.
        for caller in [Caller { marked: true, ..person() }, Caller { lineage: vec![900, 4000], ..person() },
            Caller { terminal: Some("/dev/ttys040".into()), stdin: None, ..person() }, Caller { stdin: None, ..person() }] {
            assert!(confirm_person_with(Ok(caller), "resume", dialog).is_err());
        }
        assert!(confirm_person_with(Err("no process list".into()), "resume", dialog).is_err());
        assert!(asked.borrow().is_empty(), "no dialog was opened: {:?}", asked.borrow());
        // The person at their own terminal gets the dialog, and its answer decides.
        assert!(confirm_person_with(Ok(person()), "resume", dialog).is_ok());
        assert_eq!(*asked.borrow(), ["resume"]);
        assert!(confirm_person_with(Ok(person()), "resume", |_| Err("declined".into())).is_err());
    }

    #[test]
    fn only_a_conversation_is_refused_an_answer_to_a_question_asked_of_the_person() {
        // Inside a conversation, by its mark, a pane among its ancestors, or a pane's terminal: refused.
        for caller in [Caller { marked: true, ..person() }, Caller { lineage: vec![900, 4000], ..person() },
            Caller { terminal: Some("/dev/ttys040".into()), stdin: None, ..person() },
            Caller { terminal: Some("/dev/ttys050".into()), stdin: Some("/dev/ttys050".into()), lineage: vec![900], ..person() }] {
            assert!(refuse_conversation_with(Ok(caller)).is_err());
        }
        // A caller that cannot be examined is refused too.
        assert!(refuse_conversation_with(Err("no process list".into())).is_err());
        // The person: at a terminal of their own, or a program of theirs with no terminal (the app), may answer.
        assert!(refuse_conversation_with(Ok(person())).is_ok());
        assert!(refuse_conversation_with(Ok(Caller { terminal: None, stdin: None, ..person() })).is_ok());
    }

    #[test]
    fn a_master_sign_off_prompts_a_person_at_their_own_terminal() {
        assert_eq!(master_refusal(&person()), None);
        // No Shifu server running at all changes nothing for them.
        assert_eq!(master_refusal(&Caller { panes: vec![], ..person() }), None);
    }

    #[test]
    fn a_master_sign_off_never_prompts_from_inside_a_conversation_of_either_home() {
        let inside = Some(Refusal::Conversation);
        assert_eq!(master_refusal(&Caller { marked: true, ..person() }), inside);
        // Under a pane of any listed server, whichever home it belongs to and whatever terminal the caller shows.
        for root in [4000, 5000] {
            let mut caller = person();
            caller.lineage.push(root);
            assert_eq!(master_refusal(&caller), inside);
        }
    }

    #[test]
    fn a_master_sign_off_never_prompts_for_a_child_an_agent_left_running_on_its_pane_terminal() {
        // Adopted by pid 1: no pane root among its ancestors and no mark, but the terminal is still the pane's.
        let orphan = Caller {
            terminal: Some("/dev/ttys050".into()),
            stdin: Some("/dev/ttys050".into()),
            lineage: vec![900],
            ..person()
        };
        assert_eq!(master_refusal(&orphan), Some(Refusal::Conversation));
        // Reading from the pane's terminal while controlled by another one is refused the same way.
        let borrowed = Caller { stdin: Some("/dev/ttys040".into()), ..person() };
        assert_eq!(master_refusal(&borrowed), Some(Refusal::Conversation));
    }

    #[test]
    fn a_master_sign_off_never_prompts_without_a_terminal_someone_is_typing_at() {
        let nobody = Some(Refusal::NoTerminal);
        // Detached from every terminal (a new session, a launchd job).
        assert_eq!(master_refusal(&Caller { terminal: None, stdin: None, ..person() }), nobody);
        // A command run by a tool: the terminal is inherited but input is a pipe or /dev/null.
        assert_eq!(master_refusal(&Caller { stdin: None, ..person() }), nobody);
        // Detached, with input redirected from a terminal that is not its own.
        assert_eq!(master_refusal(&Caller { terminal: None, ..person() }), nobody);
        assert_eq!(master_refusal(&Caller { stdin: Some("/dev/ttys002".into()), ..person() }), nobody);
    }

    #[test]
    fn the_process_list_gives_a_callers_ancestors_and_controlling_terminal() {
        let ps = "    1     0 ??\n  700     1 ??\n  800   700 ttys001\n  900   800 ttys001\n  950     1 ttys050\n  960   950 ??\n  970     1 ?\n";
        assert_eq!(lineage_and_terminal(ps, 900), Some((vec![900, 800, 700], Some("/dev/ttys001".into()))));
        // A child whose parent has gone: only itself, but still on the terminal it was started on.
        assert_eq!(lineage_and_terminal(ps, 950), Some((vec![950], Some("/dev/ttys050".into()))));
        assert_eq!(lineage_and_terminal(ps, 960), Some((vec![960, 950], None)));
        assert_eq!(lineage_and_terminal(ps, 970), Some((vec![970], None)));
        assert_eq!(lineage_and_terminal(ps, 999), None);
        // Linux names pseudo-terminals in a folder.
        assert_eq!(lineage_and_terminal("7 1 pts/3\n", 7), Some((vec![7], Some("/dev/pts/3".into()))));
    }

    #[test]
    fn status_reports_a_signoffs_folder_replaced_by_a_link_even_one_that_leads_nowhere() {
        let h = fixture("link");
        assert_eq!(status_section(&h, &[]).unwrap(), "");
        std::os::unix::fs::symlink(h.join("missing"), h.join("signoffs")).unwrap();
        let dangling = status_section(&h, &[]).unwrap_err();
        assert_eq!(dangling, tr("签字路径不能是符号链接", "Sign-off storage cannot be a symlink"));
        fs::create_dir(h.join("missing")).unwrap();
        assert_eq!(status_section(&h, &[]).unwrap_err(), dangling);
        assert!(append(&h, &record(Some("a"), Verdict::Approved), None).is_err());
        assert!(fs::read_dir(h.join("missing")).unwrap().next().is_none());
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn the_app_lists_only_tasks_awaiting_the_master_read_only() {
        let h = fixture("awaiting");
        assert_eq!(awaiting_master(&h).unwrap(), vec![], "no sign-offs yet");
        append(&h, &record(Some("a"), Verdict::Approved), None).unwrap();
        let mut other = record(Some("b"), Verdict::Changes);
        (other.task_id, other.task, other.at) = ("t-2".into(), "Other".into(), 50);
        append(&h, &other, None).unwrap();
        let listed = awaiting_master(&h).unwrap();
        assert_eq!(listed.iter().map(|s| (s.task_id.as_str(), s.by.as_str(), s.at)).collect::<Vec<_>>(), [("t-2", "b", 50), ("t-1", "a", 100)]);
        assert_eq!((listed[1].checked.as_str(), listed[1].commit.as_deref()), ("Played a round", Some("1234567")));
        assert_eq!((listed[0].approved, listed[1].approved), (false, true), "a conversation's --changes is told apart");
        // The master signed t-2 (in a terminal of their own): it leaves the list.
        let mut master = record(None, Verdict::Approved);
        (master.task_id, master.task, master.at) = ("t-2".into(), "Other".into(), 60);
        append(&h, &master, None).unwrap();
        assert_eq!(awaiting_master(&h).unwrap().iter().map(|s| s.task_id.as_str()).collect::<Vec<_>>(), ["t-1"]);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn status_json_carries_each_task_s_sign_off_state_on_its_rows() {
        let h = fixture("json-state");
        let row = |name: &str, task: Option<&str>| -> crate::bridge::Row {
            serde_json::from_value(serde_json::json!({
                "name": name, "kind": "claude", "title": name, "status": "idle", "since": 1, "cwd": "/w", "task_id": task,
            })).unwrap()
        };
        let mut rows = vec![row("a", Some("t-1")), row("a2", Some("t-1")), row("b", Some("t-2")), row("loose", None)];
        // No history anywhere: nothing added, and the JSON keeps its keys as before.
        apply_task_signoffs(&h, &mut rows);
        assert!(rows.iter().all(|r| r.task_signoff.is_none()));
        assert!(serde_json::to_value(&rows[0]).unwrap().get("task_signoff").is_none());
        // A conversation signed: the master's sign-off is awaited, on every row of that task.
        append(&h, &record(Some("a"), Verdict::Approved), None).unwrap();
        apply_task_signoffs(&h, &mut rows);
        let json = serde_json::to_value(&rows[1]).unwrap();
        assert_eq!(json["task_signoff"], serde_json::json!({
            "state": "awaiting_master_signoff", "at": 100, "by": "a", "approved": true, "checked": "Played a round", "commit": "1234567",
        }));
        assert_eq!(rows[0].task_signoff, rows[1].task_signoff);
        assert!(rows[2].task_signoff.is_none() && rows[3].task_signoff.is_none());
        // The text section and the JSON say the same.
        assert!(status_section(&h, &[]).unwrap().contains(tr("等待师傅签字", "awaiting master sign-off")));
        let history = read(&h, "t-1").unwrap();
        append(&h, &record(None, Verdict::Changes), Some(&history)).unwrap();
        apply_task_signoffs(&h, &mut rows);
        assert_eq!(rows[0].task_signoff.as_ref().unwrap().state, Some(SignState::ChangesRequested));
        assert_eq!(rows[0].task_signoff.as_ref().unwrap().by, None, "the master signed");
        let history = read(&h, "t-1").unwrap();
        append(&h, &record(None, Verdict::Approved), Some(&history)).unwrap();
        apply_task_signoffs(&h, &mut rows);
        assert_eq!(rows[0].task_signoff.as_ref().unwrap().state, Some(SignState::SignedOff));
        // A history that cannot be read says so, as the text does, instead of pretending there is none.
        fs::write(history_path(&h, "t-2"), "not json\n").unwrap();
        apply_task_signoffs(&h, &mut rows);
        let broken = rows[2].task_signoff.as_ref().unwrap();
        assert!(broken.state.is_none() && broken.error.as_deref().is_some_and(|e| !e.is_empty()), "{broken:?}");
        // Two tasks claiming one id: the text section refuses the list, and so does the JSON, on every task row.
        fs::write(h.join("tasks.json"), r#"{"tasks":[{"id":"t-1","name":"Game","agents":["a"]},{"id":"t-1","name":"Copy","agents":["b"]}]}"#).unwrap();
        apply_task_signoffs(&h, &mut rows);
        assert!(rows[..3].iter().all(|r| r.task_signoff.as_ref().is_some_and(|s| s.state.is_none() && s.error.is_some())), "{rows:?}");
        assert!(rows[3].task_signoff.is_none());
        assert!(status_section(&h, &[]).is_err());
        fs::remove_dir_all(h).unwrap();
    }

    /// A home whose one task keeps its saved name, so naming it asks no running conversation for a title.
    fn named_fixture(tag: &str) -> PathBuf {
        let home = fixture(tag);
        fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-1","name":"Game","auto_name":false,"agents":[]}]}"#).unwrap();
        home
    }

    fn master_options(checked: &str) -> Options {
        Options {
            task: Some("t-1".into()),
            commit: None,
            master: true,
            verdict: Verdict::Approved,
            checked: checked.into(),
        }
    }

    #[test]
    fn a_lone_help_or_usage_asks_for_usage_and_anything_more_is_what_was_checked() {
        let args = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        for words in [
            &["help"][..],
            &["usage"],
            &["Help"],
            &[" USAGE "],
            &["--task", "t-1", "help"],
            &["--changes", "--commit", "1234567", "usage"],
            // Before the check that a master sign-off names its task, so no caller is examined.
            &["--master", "help"],
            &["--", "help"],
        ] {
            assert!(parse(&args(words)).unwrap().is_none(), "{words:?}");
        }
        let checked = |words: &[&str]| parse(&args(words)).unwrap().unwrap().checked;
        assert_eq!(checked(&["help", "text", "reviewed"]), "help text reviewed");
        assert_eq!(checked(&["Read", "the", "usage"]), "Read the usage");
        assert_eq!(checked(&["helped"]), "helped");
        assert!(parse(&args(&[])).is_err());
        assert!(parse(&args(&["--master", "checked"])).is_err());
    }

    #[test]
    fn a_master_sign_off_is_timed_when_it_is_approved_not_when_the_dialog_opens() {
        let h = named_fixture("stamp");
        let clock = std::cell::Cell::new(1_000);
        let asked = std::cell::RefCell::new(String::new());
        let signed = super::record(
            &h,
            master_options("Played a round"),
            None,
            |reason| {
                // The master takes a minute and a half to approve.
                *asked.borrow_mut() = reason.to_owned();
                clock.set(clock.get() + 90);
                Ok(())
            },
            || clock.get(),
        )
        .unwrap();
        assert_eq!(signed.at, 1_090);
        assert_eq!(read(&h, "t-1").unwrap(), [signed]);
        assert!(asked.borrow().contains("Played a round") && asked.borrow().contains("t-1"));
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_master_sign_off_that_is_not_approved_records_nothing() {
        let h = named_fixture("declined");
        let declined = super::record(&h, master_options("Played a round"), None, |_| Err("declined".into()), || 5);
        assert_eq!(declined.unwrap_err(), "declined");
        assert!(read(&h, "t-1").unwrap().is_empty());
        assert!(!h.join("signoffs").exists());
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn latest_append_controls_status_even_at_the_same_time_and_on_clock_rollback() {
        let h = fixture("order");
        let user = record(None, Verdict::Approved);
        append(&h, &user, Some(&[])).unwrap();
        let signed = status_section(&h, &[]).unwrap();
        assert!(signed.contains(&user.description()));
        let reviewer = SignOff {
            at: 40,
            ..record(Some("a"), Verdict::Approved)
        };
        append(&h, &reviewer, None).unwrap();
        assert!(
            status_section(&h, &[])
                .unwrap()
                .contains(tr("等待师傅签字", "awaiting master sign-off"))
        );
        assert!(append(&h, &user, Some(&[user.clone()])).is_err());
        let reject = record(None, Verdict::Changes);
        append(&h, &reject, None).unwrap();
        assert!(
            status_section(&h, &[])
                .unwrap()
                .contains(tr("需要修改", "changes requested"))
        );
        assert_eq!(read(&h, "t-1").unwrap(), [user, reviewer, reject]);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn signatures_validate_membership_data_and_every_historical_record() {
        let h = fixture("membership");
        assert!(append(&h, &record(Some("b"), Verdict::Approved), None).is_err());
        assert!(
            append(
                &h,
                &SignOff {
                    checked: "line\nbreak".into(),
                    ..record(Some("a"), Verdict::Approved)
                },
                None
            )
            .is_err()
        );
        assert!(
            append(
                &h,
                &SignOff {
                    commit: Some("123456雪".into()),
                    ..record(Some("a"), Verdict::Approved)
                },
                None
            )
            .is_err()
        );
        let valid = record(Some("a"), Verdict::Approved);
        append(&h, &valid, None).unwrap();
        let p = history_path(&h, "t-1");
        fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"{broken")
            .unwrap();
        let saved = fs::read(&p).unwrap();
        assert!(read(&h, "t-1").is_err());
        assert!(status_section(&h, &[]).unwrap().contains("t-1"));
        assert!(append(&h, &valid, None).is_err());
        assert_eq!(fs::read(p).unwrap(), saved);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn concurrent_signers_publish_complete_private_history() {
        let h = Arc::new(fixture("writers"));
        let workers: Vec<_> = (0..12)
            .map(|i| {
                let h = Arc::clone(&h);
                std::thread::spawn(move || {
                    append(
                        &h,
                        &SignOff {
                            checked: format!("round {i}"),
                            ..record(Some("a"), Verdict::Approved)
                        },
                        None,
                    )
                    .unwrap()
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(read(&h, "t-1").unwrap().len(), 12);
        assert_eq!(
            fs::metadata(h.join("signoffs"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(history_path(&h, "t-1"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        fs::remove_dir_all(h.as_ref()).unwrap();
    }
}
