//! `shifu end`: ends a conversation and takes it off its task, as × then End does in the app (#548), so that a lead
//! can close its own finished helpers. The ending itself is the app's (`taskfile::end_agent`,
//! `app_session::kill_agent_if`); here is who may ask, and what is left running.
use crate::agent::{self, Agent, Kind, Res, shifu_home};
use crate::agents_spec::{self, Launch};
use crate::sign::Runner;
use crate::app_session::FileStamp;
use crate::launch::sh_word;
use crate::status::{Status, WaitKind, ends_on_question};
use crate::taskfile::{self, TaskFile};
use crate::tmux::Tmux;
use std::path::{Path, PathBuf};

pub fn usage() -> &'static str {
    crate::lang::tr(
        "用法: shifu end <对话名>\n  结束 Shifu 应用里的一个对话并把它移出任务，和在应用里点「结束」一样；会话记录、文件夹和工作区都保留。\n  对话只能结束同一个任务里的其他对话；本人在自己的终端里可以结束应用里的任何对话。\n  对方在干活、在等你、有授权、后台任务、排队消息或草稿时会拒绝；输入框 Shifu 读不了的（Claude、Codex 以外），请在应用里结束。\n  它启动的进程会跟着结束，包括它没有报告的后台进程。名字用 shifu status 方括号里的。",
        "usage: shifu end <conversation>\n  ends a conversation of the Shifu app and takes it off its task, as End does there; its transcript, folder and workspace are kept.\n  A conversation can end only others in its own task; a person can end any of the app's from a terminal of their own.\n  Refused while it works, waits on the person, or holds an approval, background work, queued messages or a draft, and for a live agent whose input box Shifu cannot read (other than Claude and Codex): use End in the app.\n  Processes it started end with it, background ones it did not report included. Use the name in brackets in shifu status.",
    )
}

pub fn run(args: &[String]) -> Res<()> {
    let [name] = args else { return Err(usage().into()) };
    if name.starts_with('-') {
        return Err(usage().into());
    }
    agent::check_name(name)?;
    let home = shifu_home();
    let runner = crate::sign::runner(&home)?;
    let cfg = crate::app_session::cli_config();
    // A transcript can be long: read before any lock is taken, and again under them only if it has changed since.
    let scan = agent::load(name)?.and_then(|record| QuestionScan::of(&record));
    let (_, ended) = taskfile::end_agent(&cfg, name, false, || {
        let file = taskfile::read(&cfg)?.unwrap_or_default();
        crate::placement::require_desktop(&file)?;
        may_ask(&file, &runner, name)?;
        // The names must be the same to the letter: a file system that ignores case finds the record of another.
        if agent::load(name)?.is_none_or(|record| record.name != *name) {
            return Err(crate::trf!("没有叫 {name} 的对话。用 shifu status 方括号里的名字。", "No conversation named {name}. Use the name in brackets in shifu status."));
        }
        if !crate::sign::is_home_server(&home, &Tmux::from_env())? {
            return Err(crate::lang::tr(
                "环境里的 tmux 服务（SHIFU_SOCKET、TMUX_TMPDIR）不是这些对话所在的那个；没有动任何对话",
                "The tmux server the environment names (SHIFU_SOCKET, TMUX_TMPDIR) is not the one these conversations run on; nothing was ended",
            ).into());
        }
        crate::app_session::kill_agent_if(name, &|tmux: &Tmux, record: &Agent| at_rest(&home, tmux, record, scan.as_ref()))
    })?;
    let by = match &runner {
        Runner::Conversation(caller) => format!("by {caller} (shifu end)"),
        Runner::Person => "by the person (shifu end)".to_string(),
    };
    crate::sleep_log::record(crate::sleep_log::Event::Ended, name, &by);
    println!("{}", crate::trf!("已结束 {name}，并移出它的任务。会话记录、文件夹和工作区都还在。", "Ended {name} and took it off its task. Its transcript, folder and workspace are kept."));
    println!("{}", way_back(&ended));
    Ok(())
}

/// Whether `runner` may end `name`, by the task list `file`: a person any; a conversation only another one in the one
/// task it is in. Shifu keeps no record of who started a conversation, so that is not asked.
fn may_ask(file: &TaskFile, runner: &Runner, name: &str) -> Res<()> {
    let Runner::Conversation(caller) = runner else { return Ok(()) };
    if caller == name {
        return Err(crate::lang::tr("对话不能结束自己；没有结束", "A conversation cannot end itself; nothing was ended").into());
    }
    let task_of = |who: &str| {
        let mut tasks = file.tasks.iter().filter(|t| t.agents.iter().any(|a| a == who)).map(|t| &t.id);
        tasks.next().filter(|_| tasks.next().is_none())
    };
    match (task_of(caller), task_of(name)) {
        (Some(own), Some(its)) if own == its => Ok(()),
        _ => Err(crate::trf!(
            "{name} 不在 {caller} 的任务里；对话只能结束同一个任务里的其他对话，没有结束",
            "{name} is not in {caller}'s task; a conversation can end only others in its own task, so it was left open"
        )),
    }
}

/// Why `record` may not be ended now, or `Ok` when nothing would be cut off or lost: asked under the record lock,
/// right before it is ended (`app_session::kill_agent_if`).
fn at_rest(home: &Path, tmux: &Tmux, record: &Agent, scan: Option<&QuestionScan>) -> Res<()> {
    let name = &record.name;
    let left = |zh: &str, en: &str| Err(crate::trf!("「{name}」{zh}，没有结束", "{name} {en}; it was left open"));
    let mut status = record.effective_status(&tmux.known_panes()?);
    let pane = record.pane_id.as_deref();
    // Left by a launch that failed (`agent::abandoned`). One still under way would hold the launch lock, which
    // `kill_agent_if` holds now, so `abandoned` itself takes this command for that launch.
    if status == Status::Starting && pane.is_none() {
        status = Status::Exited;
    }
    // A Codex nobody has typed in yet reports nothing: its empty welcome screen says it is ready (`bridge::rows`).
    if status == Status::Starting && record.kind == Kind::Codex && record.session_id.is_none()
        && pane.is_some_and(|pane| crate::bridge::codex_welcome(tmux, pane))
    {
        status = Status::Idle;
    }
    // A record from before waits had ids has only the line its turn ended on.
    let question = || match &record.wait.current {
        Some(wait) => matches!(wait.kind, WaitKind::QuestionTool | WaitKind::TurnQuestion),
        None => record.waiting_for.as_deref().is_some_and(ends_on_question),
    };
    match status {
        Status::Running => return left("还在干活", "is still working"),
        Status::Starting => return left("还在启动", "is still starting"),
        Status::NeedsApproval => return left("在等批准", "is waiting on an approval"),
        Status::NeedsReply if !record.turn_done => {
            return left("上一轮没确认答完（可能在等回答提问）", "has no finished turn on record (it may be waiting on an answer to a question)");
        }
        Status::NeedsReply if question() => return left("最后一句在提问，等人回答", "ended its last turn on a question and waits on the answer"),
        Status::Exited if record.asleep && question() => return left("睡着前在提问，等人回答", "asked a question before it went to sleep and waits on the answer"),
        Status::NeedsReply | Status::Idle | Status::Exited => {}
    }
    // One that ended by itself waits on nobody; one asleep still does, and comes back when answered.
    let live = status != Status::Exited;
    if live || record.asleep {
        if let Some(id) = crate::ask_you::unanswered(home, record) {
            return left(&format!("在等本人回答 {id}"), &format!("waits on the person's answer to {id}"));
        }
        if asks_in_transcript(record) {
            let fresh = scan.is_some_and(|scan| scan.still_holds(record));
            let again = if fresh { None } else { QuestionScan::of(record) };
            match scan.filter(|_| fresh).or(again.as_ref()).and_then(|scan| scan.open) {
                Some(0) => {}
                Some(_) => return left("在等人回答它的提问", "waits on an answer to its question"),
                None => return left("没能确认它没有未答的提问", "could not be confirmed to have no open question"),
            }
        }
    }
    // Both live in its process and end with it (#529).
    if live && record.pending_work {
        return left("还有后台任务在跑或排了定时唤醒", "still has background tasks running or wakeups scheduled");
    }
    if crate::computer::holds_live_grant(name) {
        return left("有本人批准、还没到期的电脑操作授权", "holds a computer-use approval that is still live");
    }
    if asks_for_grant(home, name) {
        return left("在等本人批准电脑操作", "waits on the person's approval for computer use");
    }
    match crate::inbox::undelivered(home, record) {
        Ok(0) => {}
        Ok(_) => return left("有消息还没送到", "has messages that have not reached it yet"),
        Err(_) => return left("的排队消息读不了", "has queued messages that could not be read"),
    }
    // A reply typed in the app and not sent goes with the conversation's row, whether its process runs or not.
    match crate::app_drafts::holds(home, name) {
        Ok(false) => {}
        Ok(true) => return left("在应用里有没发出的回复", "has a reply typed in the app that was not sent"),
        Err(_) => return left("在应用里有没有没发出的回复，没能确认", "could not be confirmed to have no unsent reply in the app"),
    }
    // Shifu reads the input box of these two only: any other kind may hold unsent text it cannot see.
    if live && !matches!(record.kind, Kind::Claude | Kind::Codex) {
        return left(
            "的输入框 Shifu 读不了，可能有没发出的字；请在应用里用「结束」",
            "is of a kind whose input box Shifu cannot read, so it may hold unsent text; use End in the app",
        );
    }
    if live && !pane.is_some_and(|pane| crate::app_session::composer_blank(tmux, pane, record.kind))
    {
        return left("的输入框里有没发出的字（或认不出输入框）", "has unsent text in its input box (or the box could not be read)");
    }
    Ok(())
}

/// Whether `record`'s own questions are told by its transcript (`codex_questions`).
fn asks_in_transcript(record: &Agent) -> bool {
    record.kind == Kind::Codex && record.prompted != Some(false) && record.named_session().is_some()
}

/// The open questions in a Codex transcript, and the state of the file they were read from.
struct QuestionScan {
    session: String,
    log: PathBuf,
    stamp: FileStamp,
    /// `None` when it could not be read for certain.
    open: Option<usize>,
}

impl QuestionScan {
    /// `None` when `record` has no such transcript, or it was not found.
    fn of(record: &Agent) -> Option<QuestionScan> {
        let session = record.named_session().filter(|_| asks_in_transcript(record))?;
        let (log, stamp) = crate::inbox::codex_reply_log(session)?;
        let open = crate::codex_questions::strict_questions(&log).ok();
        Some(QuestionScan { session: session.to_string(), log, stamp, open })
    }

    fn still_holds(&self, record: &Agent) -> bool {
        record.named_session() == Some(self.session.as_str()) && FileStamp::read(&self.log).is_ok_and(|now| now == self.stamp)
    }
}

/// Whether conversation `name` of `home` has a computer-use request the person has not answered.
#[cfg(target_os = "macos")]
fn asks_for_grant(home: &Path, name: &str) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let absolute = std::path::absolute(home).unwrap_or_else(|_| home.to_path_buf());
    crate::computer::launch_registry(&absolute).is_some_and(|dir| {
        crate::computer::grants::list_requests(&dir, std::time::SystemTime::now()).iter().any(|r| {
            r["conversation"] == name && r["home"].as_str().is_some_and(|h| real(Path::new(h)) == real(home))
        })
    })
}

#[cfg(not(target_os = "macos"))]
fn asks_for_grant(_: &Path, _: &str) -> bool {
    false
}

/// How to have the ended conversation back: its agent's own resume command, in its folder.
fn way_back(record: &Agent) -> String {
    let id = record.named_session().filter(|_| !record.never_began() && crate::app_session::resumable_later(record));
    let (Some(id), Some(spec)) = (id, agents_spec::of_kind(record.kind)) else {
        return crate::lang::tr("它没有存下会话编号，Shifu 说不出怎样接回来。", "It has no saved session id, so Shifu cannot say how to resume it.").into();
    };
    if spec.resume_by_id.is_empty() {
        return crate::trf!("它的会话编号是 {id}。", "Its session id is {id}.");
    }
    // As Shifu starts them (`launch.rs`): Codex through a subcommand, some through Shifu's own launcher.
    let program: &[&str] = match &spec.launch {
        Launch::Shifu => &["shifu", spec.id],
        _ if record.kind == Kind::Codex => &["codex", "resume"],
        _ => &spec.commands[..1],
    };
    let resume = agents_spec::fill(spec.resume_by_id, "id", id);
    let line = program.iter().copied().chain(resume.iter().map(String::as_str)).map(sh_word).collect::<Vec<_>>().join(" ");
    crate::trf!("要接回来：cd {} && {line}", "To resume it: cd {} && {line}", sh_word(&record.cwd))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tasks(groups: &[&[&str]]) -> TaskFile {
        let tasks = groups.iter().enumerate().map(|(i, agents)| serde_json::json!({
            "id": format!("t-{i}"), "project": "/w", "name": "Same name", "created_at": 1, "agents": agents,
        })).collect::<Vec<_>>();
        serde_json::from_value(serde_json::json!({ "tasks": tasks })).unwrap()
    }

    #[test]
    fn a_conversation_ends_only_others_in_its_one_task_and_a_person_any() {
        let lead = Runner::Conversation("claude-lead".into());
        let file = tasks(&[&["claude-lead", "codex-helper"], &["claude-other"]]);
        assert_eq!(may_ask(&file, &lead, "codex-helper"), Ok(()));
        for name in ["claude-lead", "claude-other", "claude-unplaced"] {
            assert!(may_ask(&file, &lead, name).is_err(), "{name}");
            assert_eq!(may_ask(&file, &Runner::Person, name), Ok(()), "{name}");
        }
        // Not in a task itself, or listed in two: whose helper it is cannot be told.
        assert!(may_ask(&file, &Runner::Conversation("claude-unplaced".into()), "codex-helper").is_err());
        assert!(may_ask(&tasks(&[&["claude-lead", "a"], &["claude-lead"]]), &lead, "a").is_err());
        assert!(may_ask(&tasks(&[&["claude-lead", "a"], &["a"]]), &lead, "a").is_err());
    }

    #[test]
    fn the_way_back_is_the_agents_own_resume_command() {
        let record = |kind: &str, cwd: &str, session: Option<&str>| -> Agent {
            serde_json::from_value(serde_json::json!({
                "name": "x", "kind": kind, "command": kind, "cwd": cwd, "created_at": 1, "status": "idle", "status_since": 1,
                "session_id": session, "prompted": true,
            })).unwrap()
        };
        assert!(way_back(&record("claude", "/w/a b", Some("s-1"))).ends_with("cd '/w/a b' && claude --resume s-1"));
        assert!(way_back(&record("codex", "/w", Some("s-2"))).ends_with("cd /w && codex resume s-2"));
        assert!(way_back(&record("antigravity", "/w", Some("s-4"))).ends_with("agy --conversation s-4"));
        assert!(way_back(&record("qwen", "/w", Some("s-5"))).ends_with("shifu qwen --resume s-5"));
        assert!(!way_back(&record("claude", "/w", None)).contains("cd "));
        let blank = Agent { prompted: Some(false), ..record("claude", "/w", Some("s-3")) };
        assert!(!way_back(&blank).contains("s-3"), "nothing was said in it");
    }
}
