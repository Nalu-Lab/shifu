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
        "用法: shifu sign [--task 任务] [--commit 提交] [--changes] 检查内容…\n师傅签字: shifu sign --master --task 任务 [选项] 检查内容…\nshifu signs [任务]\n师傅签字时由 macOS 进行本人认证；同一系统账户可以修改本地历史。",
        "usage: shifu sign [--task TASK] [--commit HASH] [--changes] WHAT-WAS-CHECKED…\nMaster sign-off: shifu sign --master --task TASK [options] WHAT-WAS-CHECKED…\nshifu signs [TASK]\nmacOS authenticates the owner when signing. The same OS account can edit the local history.",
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
#[cfg(target_os = "linux")]
fn pane_owner(pid: i32) -> Option<String> {
    let bytes = fs::read(format!("/proc/{pid}/environ")).ok()?;
    environment_owner(&bytes)
}

fn environment_owner(bytes: &[u8]) -> Option<String> {
    let value = bytes
        .split(|b| *b == 0)
        .find_map(|v| v.strip_prefix(b"SHIFU_ID="))?;
    let name = std::str::from_utf8(value).ok()?;
    agent::is_safe_name(name).then(|| name.to_owned())
}

#[cfg(target_os = "macos")]
fn pane_owner(pid: i32) -> Option<String> {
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
    environment_owner(args)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn pane_owner(_: i32) -> Option<String> {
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

fn signer(home: &Path) -> Res<String> {
    // The server and executable are recorded at launch. Older installations used the standard desktop socket.
    let (bin, socket): (PathBuf, PathBuf) = match read_bounded_record(
        &home.join("tmux-origin.json"),
        16 * 1024,
        "tmux origin too large",
    ) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let bytes = read_bounded_record(&home.join("tmux-bin"), 4096, "tmux path too long")
                .map_err(|e| e.to_string())?;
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
        let Some(owner) = pane_owner(pid) else {
            continue;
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
        if found.replace(owner).is_some() {
            return Err("Ambiguous conversation identity".into());
        }
    }
    found.ok_or_else(|| "No matching live pane".into())
}

/// Only verified membership in a workbench pane selects its home. Used before any text is localized.
pub fn caller_in_workbench(home: &Path) -> bool {
    signer(home).is_ok()
}

#[cfg(target_os = "macos")]
fn authenticate(reason: &str) -> Res<()> {
    unsafe extern "C" {
        fn shifu_confirm_master(reason: *const std::ffi::c_char) -> bool;
    }
    let reason = std::ffi::CString::new(reason).map_err(|e| e.to_string())?;
    // The string remains alive for the entire synchronous call; authentication returns one C bool.
    if unsafe { shifu_confirm_master(reason.as_ptr()) } {
        Ok(())
    } else {
        Err(tr(
            "未获得本人认证；没有记录签字",
            "Device-owner authentication was not confirmed. No sign-off was recorded.",
        )
        .into())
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

struct Options {
    task: Option<String>,
    commit: Option<String>,
    master: bool,
    verdict: Verdict,
    checked: String,
}
fn parse(args: &[String]) -> Res<Options> {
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
    if !visible(&opt.checked, 2048) || (opt.master && opt.task.is_none()) {
        return Err(usage().into());
    }
    Ok(opt)
}

pub fn cmd_sign(args: &[String]) -> Res<()> {
    let opt = parse(args)?;
    let home = shifu_home();
    let by = if opt.master {
        // Never prompt the user for a master signature from a verified conversation or a marked agent shell.
        if std::env::var_os("SHIFU_ID").is_some() || signer(&home).is_ok() {
            return Err(tr(
                "请从自己的终端进行师傅签字",
                "Use your own terminal for a master sign-off",
            )
            .into());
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
    let list = named_tasks(&home)?;
    let task = resolve(&list, opt.task.as_deref(), by.as_deref())?;
    let rec = SignOff {
        at: agent::now_secs(),
        by,
        task_id: task.id.clone(),
        task: task.name.clone(),
        checked: opt.checked,
        verdict: opt.verdict,
        commit: opt.commit,
    };
    rec.validate(&task.id)?;
    let expected = if opt.master {
        let history = read(&home, &task.id)?;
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
    append(&home, &rec, expected.as_deref())?;
    crate::commands::write_report(|out| writeln!(out, "{}", rec.description()))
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

pub(crate) fn status_section(home: &Path, rows: &[crate::bridge::Row]) -> Res<String> {
    if !home
        .join("signoffs")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Ok(String::new());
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
            let state = if record.by.is_some() {
                tr("等待师傅签字", "awaiting master sign-off")
            } else if record.verdict == Verdict::Approved {
                tr("已签字", "signed off")
            } else {
                tr("需要修改", "changes requested")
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
        let home = std::env::temp_dir().join(format!("shifu-sign-{tag}-{}", std::process::id()));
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

    #[test]
    fn legacy_standard_homes_use_their_own_server() {
        let workbench = PathBuf::from(std::env::var_os("HOME").unwrap()).join(".shifu");
        assert_eq!(legacy_socket(&workbench).file_name().unwrap(), "shifu");
        assert_eq!(
            legacy_socket(&workbench.join("app")).file_name().unwrap(),
            "shifu-app"
        );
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
