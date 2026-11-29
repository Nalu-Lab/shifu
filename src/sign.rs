//! Sign-offs: an apprentice (a conversation) or the master (you) records that a piece of a task's work was checked,
//! what was checked, the verdict, and at which commit. One JSON line per sign-off in `<home>/signoffs/<task>.jsonl`,
//! a plain file anyone can read. The master signs last: `shifu status` shows a task as signed only once the master's
//! sign-off is newer than every apprentice's.

use crate::agent::{Res, now_secs, shifu_home};
use crate::status::format_age;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "用法: shifu sign [--task 任务] [--commit 提交] [--changes] 检查了什么…
  记一次签字：这件活检查过了、检查了什么、结论，以及在哪个提交上。
  在 Shifu 的对话里运行，签字的是这个对话，任务默认是它所在的任务；在对话外运行，签字的是你（师傅），要写 --task。
  --task     任务名或任务 ID
  --commit   签的是哪个提交（7–40 位十六进制）
  --changes  结论是「要改」；不写就是「通过」
shifu signs [任务]   列出签字（不写任务就列全部）";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approved,
    Changes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignOff {
    pub at: u64,
    /// The conversation that signed; `None` for the master (signed outside any conversation).
    pub by: Option<String>,
    pub task_id: String,
    pub task: String,
    pub verdict: Verdict,
    pub checked: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

impl SignOff {
    fn signer(&self) -> &str {
        self.by.as_deref().unwrap_or("你")
    }
}

/// (id, name, conversations) of every task in `<home>/tasks.json`.
fn tasks(home: &Path) -> Vec<(String, String, Vec<String>)> {
    let Ok(text) = std::fs::read_to_string(home.join("tasks.json")) else { return Vec::new() };
    let Ok(file) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    file["tasks"].as_array().into_iter().flatten().filter_map(|t| {
        let id = t["id"].as_str()?.to_string();
        let name = t["name"].as_str().unwrap_or(&id).to_string();
        let agents = t["agents"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect();
        Some((id, name, agents))
    }).collect()
}

/// The task meant: by id, else by a name only one task has; with none given, the one `signer` belongs to.
fn resolve_task(home: &Path, wanted: Option<&str>, signer: Option<&str>) -> Res<(String, String)> {
    let all = tasks(home);
    let pick = |found: Vec<&(String, String, Vec<String>)>, what: &str| match found[..] {
        [one] => Ok((one.0.clone(), one.1.clone())),
        [] => Err(format!("没有{what}")),
        _ => Err(format!("{what}不止一个，请用 --task 写任务 ID：{}", found.iter().map(|t| format!("{}（{}）", t.1, t.0)).collect::<Vec<_>>().join("、"))),
    };
    match (wanted, signer) {
        (Some(w), _) => {
            if let Some(t) = all.iter().find(|t| t.0 == w) {
                return Ok((t.0.clone(), t.1.clone()));
            }
            pick(all.iter().filter(|t| t.1 == w).collect(), &format!("叫「{w}」的任务"))
        }
        (None, Some(me)) => pick(all.iter().filter(|t| t.2.iter().any(|a| a == me)).collect(), &format!("包含对话 {me} 的任务")),
        (None, None) => Err("在对话外签字（你是师傅）要写 --task 任务".into()),
    }
}

fn file_for(home: &Path, task_id: &str) -> Res<PathBuf> {
    if task_id.is_empty() || !task_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("任务 ID {task_id:?} 不能用作文件名"));
    }
    Ok(home.join("signoffs").join(format!("{task_id}.jsonl")))
}

/// Appends one sign-off. Each is one short line written with a single append, so concurrent signers do not interleave.
pub fn record(home: &Path, signoff: &SignOff) -> Res<()> {
    let path = file_for(home, &signoff.task_id)?;
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| format!("建 {} 失败: {e}", path.display()))?;
    let mut line = serde_json::to_string(signoff).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path)
        .map_err(|e| format!("打开 {} 失败: {e}", path.display()))?;
    file.write_all(line.as_bytes()).map_err(|e| format!("写 {} 失败: {e}", path.display()))
}

/// A task's sign-offs, oldest first; unreadable lines are skipped.
pub fn read(home: &Path, task_id: &str) -> Vec<SignOff> {
    let Ok(path) = file_for(home, task_id) else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut all: Vec<SignOff> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    all.sort_by_key(|s| s.at);
    all
}

fn verdict_word(v: &Verdict) -> &'static str {
    match v {
        Verdict::Approved => "通过",
        Verdict::Changes => "要改",
    }
}

fn describe(s: &SignOff, now: u64) -> String {
    let commit = s.commit.as_deref().map(|c| format!(" @{}", &c[..c.len().min(7)])).unwrap_or_default();
    let age = now.saturating_sub(s.at);
    let when = if age < 60 { format_age(age) } else { format!("{}前", format_age(age)) };
    format!("{} {}：{}{commit}（{when}）", s.signer(), verdict_word(&s.verdict), s.checked)
}

/// One line for `shifu status`: the newest apprentice sign-off and whether the master has signed after it.
pub fn summary(signoffs: &[SignOff], now: u64) -> Option<String> {
    let last_apprentice = signoffs.iter().rev().find(|s| s.by.is_some());
    let last_master = signoffs.iter().rev().find(|s| s.by.is_none());
    match (last_apprentice, last_master) {
        (None, None) => None,
        (Some(a), None) => Some(format!("{}；你还没签", describe(a, now))),
        (Some(a), Some(m)) if a.at > m.at => Some(format!("{}；你上次签在它之前（{}）", describe(a, now), verdict_word(&m.verdict))),
        (_, Some(m)) => Some(format!("已签：{}", describe(m, now))),
    }
}

/// The sign-off section of `shifu status`, one line per task that has any.
pub fn status_section(home: &Path, now: u64) -> Option<String> {
    let lines: Vec<String> = tasks(home).into_iter()
        .filter_map(|(id, name, _)| summary(&read(home, &id), now).map(|s| format!("  任务「{name}」  {s}")))
        .collect();
    (!lines.is_empty()).then(|| format!("签字（{}）\n{}", lines.len(), lines.join("\n")))
}

fn parse(args: &[String]) -> Res<(Option<String>, Option<String>, Verdict, String)> {
    let (mut task, mut commit, mut verdict, mut words) = (None, None, Verdict::Approved, Vec::new());
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        match a.as_str() {
            "--task" => task = Some(iter.next().ok_or("--task 缺少任务")?.clone()),
            "--commit" => {
                let c = iter.next().ok_or("--commit 缺少提交")?.to_ascii_lowercase();
                if !(7..=40).contains(&c.len()) || !c.chars().all(|ch| ch.is_ascii_hexdigit()) {
                    return Err(format!("{c:?} 不像提交号：写 7–40 位十六进制"));
                }
                commit = Some(c);
            }
            "--changes" => verdict = Verdict::Changes,
            "--" => words.extend(iter.by_ref().cloned()),
            flag if flag.starts_with("--") => return Err(format!("shifu sign 不认识 {flag:?}\n{USAGE}")),
            word => words.push(word.to_string()),
        }
    }
    let checked = words.join(" ").trim().to_string();
    if checked.is_empty() {
        return Err(format!("要写检查了什么\n{USAGE}"));
    }
    Ok((task, commit, verdict, checked))
}

pub fn cmd_sign(args: &[String]) -> Res<()> {
    if matches!(args.first().map(String::as_str), Some("-h" | "--help")) {
        println!("{USAGE}");
        return Ok(());
    }
    let (task, commit, verdict, checked) = parse(args)?;
    let home = shifu_home();
    let by = std::env::var("SHIFU_ID").ok().filter(|s| !s.is_empty());
    let (task_id, task_name) = resolve_task(&home, task.as_deref(), by.as_deref())?;
    let signoff = SignOff { at: now_secs(), by, task_id, task: task_name, verdict, checked, commit };
    record(&home, &signoff)?;
    println!("已签：任务「{}」 {}", signoff.task, describe(&signoff, signoff.at));
    Ok(())
}

pub fn cmd_signs(args: &[String]) -> Res<()> {
    let home = shifu_home();
    let now = now_secs();
    let chosen = match args.first() {
        Some(w) => vec![resolve_task(&home, Some(w), None)?],
        None => tasks(&home).into_iter().map(|(id, name, _)| (id, name)).collect(),
    };
    let mut out = Vec::new();
    for (id, name) in chosen {
        let all = read(&home, &id);
        if all.is_empty() {
            continue;
        }
        out.push(format!("任务「{name}」（{id}）"));
        out.extend(all.iter().map(|s| format!("  {}", describe(s, now))));
    }
    println!("{}", if out.is_empty() { "还没有签字。".to_string() } else { out.join("\n") });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("shifu-sign-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tasks.json"), r#"{"tasks":[
            {"id":"t-1","name":"Nalu Lab","agents":["claude-a","codex-b"]},
            {"id":"t-2","name":"Dev","agents":["claude-c"]},
            {"id":"t-3","name":"Dev","agents":[]}]}"#).unwrap();
        dir
    }

    fn signed(by: Option<&str>, at: u64, verdict: Verdict) -> SignOff {
        SignOff { at, by: by.map(Into::into), task_id: "t-1".into(), task: "Nalu Lab".into(), verdict, checked: "PR #195".into(), commit: Some("49d3757abc".into()) }
    }

    #[test]
    fn a_task_is_found_by_id_by_unique_name_or_by_the_signing_conversation() {
        let h = home("resolve");
        assert_eq!(resolve_task(&h, Some("t-2"), None).unwrap().0, "t-2");
        assert_eq!(resolve_task(&h, Some("Nalu Lab"), None).unwrap().0, "t-1");
        assert!(resolve_task(&h, Some("Dev"), None).unwrap_err().contains("不止一个"));
        assert_eq!(resolve_task(&h, None, Some("codex-b")).unwrap().0, "t-1");
        assert!(resolve_task(&h, None, Some("nobody")).is_err());
        assert!(resolve_task(&h, None, None).unwrap_err().contains("--task"));
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn sign_offs_are_appended_and_read_back_in_order() {
        let h = home("record");
        record(&h, &signed(Some("codex-b"), 200, Verdict::Changes)).unwrap();
        record(&h, &signed(Some("codex-b"), 300, Verdict::Approved)).unwrap();
        record(&h, &signed(None, 250, Verdict::Approved)).unwrap();
        let all = read(&h, "t-1");
        assert_eq!(all.iter().map(|s| s.at).collect::<Vec<_>>(), [200, 250, 300]);
        assert_eq!(std::fs::read_to_string(h.join("signoffs/t-1.jsonl")).unwrap().lines().count(), 3);
        assert!(file_for(&h, "../x").is_err());
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn the_task_counts_as_signed_only_once_the_master_signs_after_the_apprentices() {
        let now = 1000;
        assert_eq!(summary(&[], now), None);
        let apprentice = signed(Some("codex-b"), 900, Verdict::Approved);
        assert!(summary(std::slice::from_ref(&apprentice), now).unwrap().ends_with("你还没签"));
        let early_master = signed(None, 800, Verdict::Approved);
        assert!(summary(&[early_master, apprentice.clone()], now).unwrap().contains("你上次签在它之前"));
        let master = signed(None, 950, Verdict::Approved);
        let line = summary(&[apprentice, master], now).unwrap();
        assert!(line.starts_with("已签：你 通过：PR #195 @49d3757"), "{line}");
    }

    #[test]
    fn arguments_need_what_was_checked_and_a_real_commit() {
        let args = |a: &[&str]| parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let (task, commit, verdict, checked) = args(&["--task", "t-1", "--commit", "49D3757", "reran", "the", "races"]).unwrap();
        assert_eq!((task.as_deref(), commit.as_deref(), verdict, checked.as_str()), (Some("t-1"), Some("49d3757"), Verdict::Approved, "reran the races"));
        assert_eq!(args(&["--changes", "x"]).unwrap().2, Verdict::Changes);
        assert!(args(&["--commit", "main", "x"]).is_err());
        assert!(args(&["--task", "t-1"]).unwrap_err().contains("检查了什么"));
        assert!(args(&["--bogus", "x"]).is_err());
        assert_eq!(args(&["--", "--changes", "is", "text"]).unwrap().3, "--changes is text");
    }
}
