//! `shifu ask --you`: a closed question an agent asks the person (decision queue step 3,
//! docs/design/decision-queue.md). It is kept in `asks/` like any `shifu ask`, under an id that starts `ask-you-`, and
//! nothing waits for it: the agent ends its turn, `shifu status` shows the question on its row, and the person answers
//! with `shifu reply <id> <answer>`. The answer reaches the agent through the inbox as `Answer to <id>: <answer>`.
//!
//! A question stays until the person answers it, they write something in that conversation themselves, its asker takes
//! it back, or the same conversation asks a newer one (#563). What else begins a turn meanwhile (a background task that
//! finished, another conversation's message, a compaction) does not matter: `Ask::person` counts the person's own
//! prompts only (`hook::by_person`), and `still_open` compares it. That takes the asker's pane to say who asks
//! (`cmd_ask`); without it, any other turn ends the question, as before.
//!
//! So the answer goes in the way the conversation allows by then: bound to the wait on screen (`inbox::enqueue_reply`,
//! the guard of #448); as an ordinary queued message when there is no such wait, or it is over before the answer goes
//! in, since the answer names its question; or, when Shifu put the conversation to sleep meanwhile (#361), once it has
//! been woken. It does not go in once the person has written there since (`inbox::reply_guard`).
//!
//! First answer wins: `<id>.reply` is made once. Next to it `<id>.delivery` names the queued message that carries it;
//! when that message is cancelled (the guard found the wait gone) or was never queued, the answer counts as not given
//! and the question can be answered again.
//!
//! The conversation that asked can take the question back while it has no answer that counts (#518): `shifu ask --you
//! --withdraw <id> [reason]`, run in its own pane (verified as a conversation's sign-off is, and in a terminal
//! conversation's shell pane by the pane's record, `sign::withdrawer`), makes `<id>.withdrawn`,
//! under the lock an answer is claimed under. A withdrawn question is
//! no longer open (`open_asks`), the record shows it as withdrawn, and an answer to it is refused. A newer question of
//! the same conversation takes the older one back the same way, its pane verified too (`replace_older`).

use crate::agent::{self, Agent, Res, now_secs, shifu_home};
use crate::app_session::FileStamp;
use crate::bridge::{Ask, asks_dir_in};
use crate::inbox::{self, Input, Phase};
use crate::status::{Status, WaitKind};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The start of every id of a question to the person, so `shifu status` reads only those records.
pub const PREFIX: &str = "ask-you-";
const MAX_QUESTION: usize = 2000;
const MAX_OPTIONS: usize = 9;
const MAX_OPTION: usize = 200;
const MAX_REASON: usize = 500;

/// The question a conversation has for the person, as `shifu status` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub id: String,
    pub question: String,
    pub options: Vec<String>,
    /// When it was asked (Unix seconds): how long it has waited, whatever turns ended since (#563).
    #[serde(default)]
    pub at: u64,
}

/// Which queued message carries the answer (`<id>.delivery`).
#[derive(Serialize, Deserialize)]
struct Delivery {
    agent: String,
    input: String,
}

/// A question its asker took back (`<id>.withdrawn`): when, and why if it said.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Withdrawal {
    /// Unix seconds.
    pub(crate) at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
}

fn usage() -> &'static str {
    crate::lang::tr(
        "用法: shifu ask --you [--option 答案]... <问题>\n      shifu ask --you --withdraw <编号> [原因]",
        "usage: shifu ask --you [--option ANSWER]... <question>\n       shifu ask --you --withdraw <id> [reason]",
    )
}

/// One line of plain text: no line break or other control character.
fn one_line(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// A character a terminal could act on (escape sequences, bells, bidirectional overrides) rather than print. A
/// question is printed in `shifu status` and `shifu record`, in the person's own terminal: an agent must not be able to
/// write over what is shown there or set the clipboard (OSC 52) through it. Line breaks and tabs are text.
fn unsafe_char(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t'))
        || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// `text` with every character a terminal could act on shown as U+FFFD, for printing a stored question. Records
/// written by hand, or before questions were checked, are printed through this too.
pub(crate) fn printable(text: &str) -> String {
    text.chars().map(|c| if unsafe_char(c) { '\u{FFFD}' } else { c }).collect()
}

/// Whether `text` looks like the answer `shifu reply` delivers to a question asked of the person (`answer_text`):
/// only that path may send it, so no other message can pass for the person's answer.
pub fn looks_like_answer(text: &str) -> bool {
    text.trim_start().starts_with("Answer to ask-")
}

fn parse(args: &[String]) -> Res<(Vec<String>, String)> {
    let mut options = Vec::new();
    let mut words = Vec::new();
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        match a.as_str() {
            "--you" => {}
            "--option" => options.push(iter.next().ok_or_else(usage)?.trim().to_string()),
            "--wait" => return Err(crate::lang::tr("--you 不等答复，不能加 --wait", "--you does not wait for the answer; it takes no --wait").into()),
            _ => words.push(a.as_str()),
        }
    }
    Ok((options, words.join(" ").trim().to_string()))
}

fn check(options: &[String], question: &str) -> Res<()> {
    if question.is_empty() {
        return Err(usage().into());
    }
    if question.chars().any(unsafe_char) {
        return Err(crate::lang::tr("问题里有终端控制字符", "The question contains terminal control characters").into());
    }
    if question.chars().count() > MAX_QUESTION {
        return Err(crate::trf!("问题太长（最多 {MAX_QUESTION} 字）", "The question is too long (at most {MAX_QUESTION} characters)"));
    }
    if options.len() > MAX_OPTIONS {
        return Err(crate::trf!("最多 {MAX_OPTIONS} 个 --option", "At most {MAX_OPTIONS} --option"));
    }
    for (i, option) in options.iter().enumerate() {
        if option.is_empty() || option.chars().count() > MAX_OPTION || !one_line(option) {
            return Err(crate::trf!("--option 要是一行、不空、最多 {MAX_OPTION} 字：{option:?}",
                "Each --option is one line, not empty, at most {MAX_OPTION} characters: {option:?}"));
        }
        if options[..i].contains(option) {
            return Err(crate::trf!("--option 重复了：{option}", "--option given twice: {option}"));
        }
    }
    Ok(())
}

/// Records `asker`'s question to the person and returns its id. Nothing is sent anywhere. `proven`: its pane says that it
/// is `asker` who asks. Only then does the question outlive the turns the person did not begin (`Ask::person`).
pub(crate) fn record(home: &Path, asker: &Agent, asker_title: &str, options: Vec<String>, question: &str, proven: bool) -> Res<String> {
    check(&options, question)?;
    let id = crate::bridge::new_id(PREFIX.trim_end_matches('-'));
    let dir = asks_dir_in(home)?;
    let session = asker.session_id.clone().filter(|s| !s.is_empty());
    let started = inbox::turns_started(home, &asker.name, session.as_deref());
    let ask = Ask {
        id: id.clone(), asker: Some(asker.name.clone()), asker_title: asker_title.to_string(), target: None,
        target_title: crate::lang::tr("你", "you").into(), question: question.to_string(), pid: std::process::id(),
        you: true, options, turns: inbox::turns_ended(home, &asker.name, session.as_deref()), started,
        // Only where the hooks report the prompts that begin a turn: elsewhere nothing the person writes would close it.
        person: started.filter(|&n| proven && n > 0).map(|_| asker.wait.person),
        session, at: now_secs(),
    };
    crate::app_session::write_atomic(&dir.join(format!("{id}.json")), &serde_json::to_string(&ask).map_err(|e| e.to_string())?)?;
    Ok(id)
}

/// `shifu ask --you [--option TEXT]... QUESTION`, run by an agent inside a Shifu conversation.
pub(crate) fn cmd_ask(args: &[String]) -> Res<()> {
    // Only in the command's place, so `--option --withdraw` stays an option of a question.
    if args.iter().find(|a| *a != "--you").is_some_and(|a| a == "--withdraw") {
        return cmd_withdraw(args);
    }
    let (options, question) = parse(args)?;
    check(&options, &question)?;
    let rows = crate::bridge::rows();
    // As in `shifu ask`: only a conversation of this Shifu is an asker.
    let asker = std::env::var("SHIFU_ID").ok().and_then(|n| rows.iter().find(|r| r.name == n)).ok_or_else(|| {
        crate::lang::tr("shifu ask --you 是 Shifu 对话里的 Agent 问你本人用的；这里不是 Shifu 对话",
            "shifu ask --you is for an agent in a Shifu conversation to ask the person; this is not a Shifu conversation")
    })?;
    let home = shifu_home();
    // Who asks is told by the pane it runs in, as for `--withdraw`, and not by its `SHIFU_ID`: a conversation of another
    // home can have the same name, and the answer goes to the one here. Not told so, it asks all the same, as before
    // #563: any other turn ends its question, and it replaces none.
    let proven = crate::sign::withdrawer(&home).ok().filter(|(caller, _)| *caller == asker.name);
    let agent = agent::load(&asker.name)?.ok_or("conversation disappeared")?;
    let id = record(&home, &agent, &asker.title, options, &question, proven.is_some())?;
    println!("{}", crate::trf!(
        "已问本人（编号 {id}）。这一轮结束后问题就显示给本人：现在就结束，别等，也别在回复里重复它；答复会作为新消息进来：Answer to {id}: <答复>",
        "Asked the person (id {id}). The question shows to them once your turn ends: end it now, without waiting and without repeating the question in your reply; the answer comes in as a new message: Answer to {id}: <answer>"
    ));
    let replaced = proven.map_or_else(Vec::new, |(_, shell_started)| replace_older(&home, &agent, shell_started, &id));
    if !replaced.is_empty() {
        println!("{}", crate::trf!(
            "它换掉了你之前问的、还没有答复的 {}：本人不会再看到那个问题。还需要那个答复的话，把两个合成一个问题再问一次。",
            "It replaces {}, which had no answer yet: the person no longer sees that question. If you still need its answer, ask both in one question.",
            replaced.join(", ")));
    }
    Ok(())
}

/// When `ask` was asked, to tell the older of two asked in the same second: its id ends in nanoseconds
/// (`bridge::new_id`).
fn asked_order(ask: &Ask) -> (u64, u128) {
    (ask.at, ask.id.rsplit('-').next().and_then(|nanos| nanos.parse().ok()).unwrap_or(0))
}

/// Takes back the questions `asker` asked before `id` that are still open: one question per conversation is shown, the
/// newest, and an older one must not come back once that one is answered. `shell_started` as for `withdraw`. Returns their
/// ids, the oldest first.
fn replace_older(home: &Path, asker: &Agent, shell_started: Option<u64>, id: &str) -> Vec<String> {
    let open = open_asks(home);
    let Some(newer) = open.iter().find(|a| a.id == id).map(asked_order) else { return Vec::new() };
    let mut older: Vec<&Ask> = open.iter().filter(|a| asked_order(a) < newer && still_open(home, a, asker)).collect();
    older.sort_by_key(|a| asked_order(a));
    let reason = crate::trf!("换成了 {id}", "replaced by {id}");
    // One the person answers in this moment is not taken back: `withdraw` decides that under the question's lock.
    older.into_iter().filter(|a| withdraw(home, asker, shell_started, &a.id, Some(&reason)).is_ok()).map(|a| a.id.clone()).collect()
}

/// `--withdraw <id> [reason]`, with `--you` anywhere as `parse` takes it: the id, and the reason when one was given.
fn parse_withdraw(args: &[String]) -> Res<(String, Option<String>)> {
    let mut words = args.iter().filter(|a| *a != "--you");
    if words.next().map(String::as_str) != Some("--withdraw") {
        return Err(usage().into());
    }
    let id = words.next().ok_or_else(usage)?.trim().to_string();
    let reason = words.map(String::as_str).collect::<Vec<_>>().join(" ").trim().to_string();
    Ok((id, (!reason.is_empty()).then_some(reason)))
}

/// A reason is printed in `shifu reply` and `shifu record`, in the person's terminal, so it is checked as an option is.
fn check_reason(reason: &str) -> Res<()> {
    if !one_line(reason) || reason.chars().any(unsafe_char) || reason.chars().count() > MAX_REASON {
        return Err(crate::trf!("原因要是一行、最多 {MAX_REASON} 字，不能有终端控制字符",
            "The reason is one line of at most {MAX_REASON} characters, with no terminal control characters"));
    }
    Ok(())
}

/// `shifu ask --you --withdraw <id> [reason]`, run by the conversation that asked.
fn cmd_withdraw(args: &[String]) -> Res<()> {
    let (id, reason) = parse_withdraw(args)?;
    let home = shifu_home();
    // Who is asking is told by the pane it runs in, as for a conversation's sign-off (`sign::signer`), never by its
    // `SHIFU_ID`: a conversation of another home (the terminal workbench's) can have the same name. A terminal
    // conversation's pane, whose shell macOS shows no environment of, is told by its record (#537).
    let (caller, shell_started) = crate::sign::withdrawer(&home).map_err(|_| crate::lang::tr(
        "无法核实是哪个对话在撤回；只有提问的对话能在它自己的 Shifu 窗格里撤回问题",
        "Could not verify which conversation is withdrawing; only the conversation that asked can withdraw its question, from its own Shifu pane"))?;
    let caller = agent::load(&caller)?.ok_or("conversation disappeared")?;
    withdraw(&home, &caller, shell_started, &id, reason.as_deref())?;
    println!("{}", crate::trf!("已撤回问题 {id}，它不再等本人回答。", "Withdrew question {id}; it no longer waits for the person."));
    let ask = load(&home.join("asks"), &id).ok_or("the question's record disappeared")?;
    let _lock = agent::lock()?;
    match agent::load(&caller.name)?.and_then(|now| asks_nothing(&now, &ask.question)) {
        Some(settled) => agent::save(&settled),
        None => Ok(()),
    }
}

/// `agent` after it took back `question` outside a turn, when its last turn ended on that question without a word of
/// its own (`asked_this_turn`), so that its record took the question for what it waits on: a finished turn that asks
/// nothing, with no quick replies on its row. It is the same wait, so a row that was read stays read. None when its
/// record does not say the question.
pub(crate) fn asks_nothing(agent: &Agent, question: &str) -> Option<Agent> {
    let asked = crate::hook::asked_line(&printable(question)).unwrap_or_default();
    // 0.4.36 and earlier kept only the last 200 characters of that line.
    let on_question = agent.status == Status::NeedsReply
        && agent.waiting_for.as_ref().is_some_and(|said| *said == asked || said.chars().count() == 200 && asked.ends_with(said.as_str()));
    let wait = agent.wait.current.as_ref().filter(|wait| on_question && wait.event == "Stop")?;
    let mut settled = agent.clone();
    settled.waiting_for = None;
    settled.wait.current = Some(agent::Wait { kind: WaitKind::TurnDone, ..wait.clone() });
    Some(settled)
}

/// The record of question `id` in `dir`, the home's `asks/`.
fn load(dir: &Path, id: &str) -> Option<Ask> {
    serde_json::from_str(&std::fs::read_to_string(files(dir, id).0).ok()?).ok()
}

/// Withdraw question `id` of `home` for `caller`, the conversation running the command as its pane tells
/// (`cmd_withdraw`): only the conversation that asked it (its name, and made by the time it asked: a name goes to a
/// new conversation once the old one is gone), in any of its sessions, and only while the question has no answer that
/// counts. A pane told by its record alone (a terminal conversation's shell, `sign::withdrawer`) comes with when its
/// shell started, `shell_started`: only a shell that started before the question's second counts, so not one that started in it or one a
/// restarted tmux server put in a pane of the same id since (#537). Decided under the question's lock, the one
/// `answer` claims under, so an answer and a withdrawal never both win.
pub(crate) fn withdraw(home: &Path, caller: &Agent, shell_started: Option<u64>, id: &str, reason: Option<&str>) -> Res<()> {
    if !id.starts_with("ask-") || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(crate::trf!("不是提问编号：{id}", "Not a question id: {id}"));
    }
    if let Some(reason) = reason {
        check_reason(reason)?;
    }
    let dir = asks_dir_in(home)?;
    let record = files(&dir, id).0;
    // Looked for before the lock file is made, so an unknown id leaves nothing behind.
    if !record.exists() {
        return Err(crate::trf!("没有编号 {id} 的提问", "No question with id {id}"));
    }
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(format!("{id}.lock")))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let ask: Ask = serde_json::from_str(&std::fs::read_to_string(&record).map_err(|_| crate::trf!("没有编号 {id} 的提问", "No question with id {id}"))?)
        .map_err(|e| e.to_string())?;
    if !ask.you || ask.id != id {
        return Err(crate::trf!("编号 {id} 不是问你本人的问题", "Question {id} was not asked of the person"));
    }
    // A record from before `at` was kept (0) says only the name.
    if ask.asker.as_deref() != Some(caller.name.as_str()) || ask.at != 0 && caller.created_at > ask.at {
        return Err(crate::trf!("问题 {id} 是别的对话问的；只有提问的对话能撤回", "Question {id} was asked by another conversation; only the one that asked can withdraw it"));
    }
    if shell_started.is_some_and(|started| ask.at == 0 || started >= ask.at) {
        return Err(crate::trf!("这个窗格的 shell 是在问题 {id} 提问的那一秒或之后才启动的，无法核实是提问的对话；请在提问时的那个 shell 里撤回",
            "This pane's shell started in the second question {id} was asked or later, so it cannot be verified as the conversation that asked; withdraw it from the shell it was asked in"));
    }
    if withdrawn(&dir, id) {
        return Err(crate::trf!("问题 {id} 已经撤回了", "Question {id} was already withdrawn"));
    }
    if answered(home, &dir, id) {
        return Err(crate::trf!("问题 {id} 已经有答复了，不能再撤回", "Question {id} was already answered; it can no longer be withdrawn"));
    }
    let withdrawal = Withdrawal { at: now_secs(), reason: reason.map(str::to_string) };
    crate::app_session::write_atomic(&withdrawn_file(&dir, id), &serde_json::to_string(&withdrawal).map_err(|e| e.to_string())?)
}

fn withdrawn_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.withdrawn"))
}

/// Whether the conversation that asked question `id` (in `dir`, the home's `asks/`) withdrew it. The file counts even
/// when it cannot be read.
pub(crate) fn withdrawn(dir: &Path, id: &str) -> bool {
    withdrawn_file(dir, id).symlink_metadata().is_ok()
}

/// The withdrawal of question `id`, as its file says; none when it was not withdrawn or the file cannot be read.
pub(crate) fn withdrawal(dir: &Path, id: &str) -> Option<Withdrawal> {
    serde_json::from_str(&std::fs::read_to_string(withdrawn_file(dir, id)).ok()?).ok()
}

/// Refuses an answer to question `id` (in `dir`) once it was withdrawn, saying why if its asker said.
fn refuse_withdrawn(dir: &Path, id: &str) -> Res<()> {
    if !withdrawn(dir, id) {
        return Ok(());
    }
    Err(match withdrawal(dir, id).and_then(|w| w.reason).map(|reason| printable(&reason)) {
        Some(reason) => crate::trf!("问题 {id} 已被提问的对话撤回（{reason}），不用再答；答复没有送出",
            "Question {id} was withdrawn by the conversation that asked it ({reason}); no answer is needed, and none was sent"),
        None => crate::trf!("问题 {id} 已被提问的对话撤回，不用再答；答复没有送出",
            "Question {id} was withdrawn by the conversation that asked it; no answer is needed, and none was sent"),
    })
}

fn files(dir: &Path, id: &str) -> (PathBuf, PathBuf, PathBuf) {
    (dir.join(format!("{id}.json")), dir.join(format!("{id}.reply")), dir.join(format!("{id}.delivery")))
}

/// The answer to question `id` no longer counts: the message that carried it was cancelled, or was never queued.
/// An answer with no `.delivery` beside it counts.
fn released(home: &Path, dir: &Path, id: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(files(dir, id).2) else { return false };
    let Ok(d) = serde_json::from_str::<Delivery>(&text) else { return false };
    match inbox::receipt(home, &d.agent, &d.input) {
        Ok(input) => input.phase == Phase::Cancelled,
        Err(_) => !inbox::has_receipt(home, &d.agent, &d.input),
    }
}

/// Whether question `id` (in `dir`, the home's `asks/`) has an answer that counts.
pub(crate) fn answered(home: &Path, dir: &Path, id: &str) -> bool {
    files(dir, id).1.exists() && !released(home, dir, id)
}

/// Every question to the person in `home` that has no answer yet and was not withdrawn.
pub(crate) fn open_asks(home: &Path) -> Vec<Ask> {
    let dir = home.join("asks");
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    entries.flatten().filter_map(|e| {
        let name = e.file_name();
        let id = name.to_str()?.strip_suffix(".json")?;
        if !id.starts_with(PREFIX) || withdrawn(&dir, id) || answered(home, &dir, id) { return None; }
        serde_json::from_str::<Ask>(&std::fs::read_to_string(e.path()).ok()?).ok().filter(|a| a.you && a.id == id)
    }).collect()
}

/// The question `name` asked the person in the turn of `session` that is ending now (no turn of that session has
/// started or ended since it asked), still unanswered; the newest when there are several. Read by the Stop hook before it counts
/// the turn: when the turn ends on the question with no closing message, as Codex's often do (its Stop then sends
/// `last_assistant_message: null`), this is what the turn waits on, so the wait has what the reply path checks
/// (`inbox::active_reply`) (#459). A later turn, another session, an answered question, or a question recorded
/// before turn starts were counted gives nothing.
pub(crate) fn asked_this_turn(home: &Path, name: &str, session: Option<&str>) -> Option<String> {
    let session = session.filter(|s| !s.is_empty())?;
    let ended = inbox::turns_ended(home, name, Some(session))?;
    let started = inbox::turns_started(home, name, Some(session))?;
    open_asks(home).into_iter()
        .filter(|a| a.asker.as_deref() == Some(name) && a.session.as_deref() == Some(session)
            && a.turns == Some(ended) && a.started == Some(started))
        .max_by_key(|a| (a.at, a.id.clone()))
        // Shown as `shifu status` shows the question (`status_lines`): a record from before questions were checked
        // may hold characters a terminal acts on.
        .map(|a| printable(&a.question))
}

/// Whether `ask` is still a question `agent` has for the person: same session, and the person wrote nothing in it since
/// it asked (they answered some other way, or moved on). What the agent did meanwhile does not matter (#563).
///
/// A record without that count (`Ask::person`) is read as it always was: no turn but the one that asked has ended since,
/// and none has started. Without turn counts either, a question asked before its current wait began. So is one asked
/// under a record that is gone (its conversation was removed, then resumed from its history): that count started over.
fn still_open(home: &Path, ask: &Ask, agent: &Agent) -> bool {
    let session = agent.session_id.clone().filter(|s| !s.is_empty());
    if ask.asker.as_deref() != Some(agent.name.as_str()) || ask.session != session {
        return false;
    }
    if let Some(asked) = ask.person.filter(|_| agent.created_at <= ask.at) {
        return agent.wait.person == asked;
    }
    if started_since(home, ask) {
        return false;
    }
    match (ask.turns, inbox::turns_ended(home, &agent.name, session.as_deref())) {
        (Some(asked), Some(now)) => now == asked + 1,
        _ => ask.at <= agent.status_since,
    }
}

/// Whether the turn that asked `ask` has ended: until then its conversation is at work on it.
fn asking_turn_over(home: &Path, ask: &Ask, agent: &Agent) -> bool {
    match (ask.turns, inbox::turns_ended(home, &agent.name, ask.session.as_deref())) {
        (Some(asked), Some(now)) => now > asked,
        _ => ask.at <= agent.status_since,
    }
}

/// Whether question `id`, which `agent` was given an answer to, still stands: its answer then goes in whatever became of
/// the wait it was queued for, and not once the person has written there since (`inbox::goes_in_alone`). None for a
/// record without `Ask::person`, whose answer goes by its wait alone.
pub(crate) fn stands(home: &Path, id: &str, agent: &Agent) -> Option<bool> {
    load(&home.join("asks"), id).filter(|ask| ask.person.is_some()).map(|ask| still_open(home, &ask, agent))
}

/// The question that the queued message `input_id` carries the answer to (`answer`). Only an answer has such an id
/// and says no kind of message.
pub(crate) fn question_of(input_id: &str, sent_as: Option<inbox::SentAs>) -> Option<&str> {
    let (question, _) = input_id.strip_prefix("answer-").filter(|_| sent_as.is_none())?.rsplit_once('-')?;
    question.starts_with(PREFIX).then_some(question)
}

/// Whether a turn of the asking session has started since `ask` was asked: then the turn that asked is over, even if
/// it never reported its end. False for a record from before turn starts were counted.
fn started_since(home: &Path, ask: &Ask) -> bool {
    let Some(name) = ask.asker.as_deref() else { return false };
    matches!((ask.started, inbox::turns_started(home, name, ask.session.as_deref())), (Some(asked), Some(now)) if now != asked)
}

/// The question `agent` has for the person, from the end of the turn that asked it: the newest of `open` that is still
/// open, whatever the agent does since (#563). None once it has ended, unless Shifu put it to sleep. A record without
/// `Ask::person` is shown only while the agent waits, as it always was.
pub(crate) fn current(home: &Path, open: &[Ask], agent: &Agent, status: Status) -> Option<Pending> {
    let asleep = agent.asleep && status == Status::Exited;
    if status == Status::Exited && !asleep {
        return None;
    }
    let waits = status == Status::NeedsReply || asleep;
    open.iter()
        .filter(|a| (waits || a.person.is_some()) && still_open(home, a, agent) && asking_turn_over(home, a, agent))
        .max_by_key(|a| (a.at, a.id.clone()))
        .map(|a| Pending { id: a.id.clone(), question: a.question.clone(), options: a.options.clone(), at: a.at })
}

/// The question `agent` asked the person that is still open (`still_open`), whatever status it shows: what
/// `shifu end` would leave without anyone to answer to. Also one whose turn is not counted as ended yet: the Stop hook
/// writes the record first and counts the turn after.
pub(crate) fn unanswered(home: &Path, agent: &Agent) -> Option<String> {
    let session = agent.session_id.as_deref().filter(|s| !s.is_empty());
    let ending = |a: &Ask| a.asker.as_deref() == Some(agent.name.as_str()) && a.session.as_deref() == session
        && a.turns.is_some() && a.turns == inbox::turns_ended(home, &agent.name, session) && !started_since(home, a);
    open_asks(home).into_iter().filter(|a| still_open(home, a, agent) || ending(a)).max_by_key(|a| (a.at, a.id.clone())).map(|a| a.id)
}

/// The open questions to the person, read once for a whole list, for readers outside this crate (the app's sidebar
/// list, which must not offer a plain one-tap answer to a conversation waiting on one).
pub struct OpenAsks {
    home: PathBuf,
    open: Vec<Ask>,
}

impl OpenAsks {
    pub fn load(home: &Path) -> Self {
        Self { home: home.to_path_buf(), open: open_asks(home) }
    }

    /// The question `agent` has for the person, as `shifu status` shows it (`current`).
    pub fn of(&self, agent: &Agent, status: Status) -> Option<Pending> {
        current(&self.home, &self.open, agent, status)
    }
}

/// The lines `shifu status` shows under a conversation that has a question for the person.
pub(crate) fn status_lines(ask: &Pending) -> String {
    let question = printable(&ask.question).split_whitespace().collect::<Vec<_>>().join(" ");
    let question = if question.chars().count() > 140 { format!("{}…", question.chars().take(140).collect::<String>()) } else { question };
    let mut out = crate::trf!("    问你（{}）：{question}\n", "    Asks you ({}): {question}\n", ask.id);
    if !ask.options.is_empty() {
        out.push_str(&crate::trf!("      选项：{}\n", "      Options: {}\n", printable(&ask.options.join(" / "))));
    }
    out.push_str(&crate::trf!("      回答：shifu reply {} <答复>\n", "      Answer: shifu reply {} <answer>\n", ask.id));
    out
}

/// What the asking conversation is sent.
pub fn answer_text(id: &str, answer: &str) -> String {
    format!("Answer to {id}: {answer}")
}

/// Answer question `id` of `home` with `answer`, for `asker`, the conversation that asked, read just now with its
/// status as shown (`asleep` when Shifu put it to sleep). The answer is claimed first (first answer wins), then
/// queued: to the wait now on screen, through the inbox's guard; without one, when there is no such wait, as an ordinary
/// message, which is held until the conversation takes one; or, asleep, once `wake` has woken it. If it cannot
/// be queued, the claim is given up, so the question can be answered again. `codex_log` is a Codex asker's transcript
/// as it stands (`inbox::codex_reply_log`).
pub(crate) fn answer(home: &Path, id: &str, answer: &str, asker: &Agent, asleep: bool, codex_log: Option<(PathBuf, FileStamp)>,
                     wake: impl FnOnce() -> Res<Agent>) -> Res<Input> {
    if answer.trim().is_empty() {
        return Err(crate::lang::tr("答复是空的", "the answer is empty").into());
    }
    let dir = asks_dir_in(home)?;
    let (record, reply, delivery) = files(&dir, id);
    // One answer at a time: a second waits here, then finds the first's claim, or finds it given up.
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(format!("{id}.lock")))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let ask: Ask = serde_json::from_str(&std::fs::read_to_string(&record).map_err(|_| crate::trf!("没有编号 {id} 的提问", "No question with id {id}"))?)
        .map_err(|e| e.to_string())?;
    if !ask.you || ask.id != id {
        return Err(crate::trf!("编号 {id} 不是问你本人的问题", "Question {id} was not asked of the person"));
    }
    refuse_withdrawn(&dir, id)?;
    if reply.exists() {
        if !released(home, &dir, id) {
            return Err(crate::trf!("编号 {id} 已经回复过了", "Question {id} was already answered"));
        }
        // Its answer never reached the asker: given up, so this one can be.
        std::fs::remove_file(&reply).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&delivery);
    }
    let who = &ask.asker_title;
    if ask.asker.as_deref() != Some(asker.name.as_str()) {
        return Err(crate::trf!("提问的对话已经不在了", "The conversation that asked is gone"));
    }
    if asker.session_id.clone().filter(|s| !s.is_empty()) != ask.session {
        return Err(crate::trf!("「{who}」已经换了新会话，这个问题作废了", "\"{who}\" has started a new session; the question no longer stands"));
    }
    if !crate::bridge::queue_takes(asker.kind.as_str()) {
        return Err(crate::trf!("Shifu 只能把答复安全送进 Claude、Codex 对话；请到「{who}」自己的终端里回答",
            "Shifu delivers answers safely only to Claude and Codex conversations; answer \"{who}\" in its own terminal"));
    }
    if ask.person.is_some() && !still_open(home, &ask, asker) {
        return Err(crate::trf!("它问完之后，你自己已经在「{who}」里说过话了，这个问题不再等你回答；答复没有送出",
            "You have written in \"{who}\" yourself since it asked; the question no longer waits for you, and no answer was sent"));
    }
    if let (Some(asked), Some(now)) = (ask.turns, inbox::turns_ended(home, &asker.name, ask.session.as_deref())) {
        if now <= asked {
            return Err(crate::trf!("「{who}」还没结束提问的那一轮；等它停下来再回答", "\"{who}\" has not ended the turn it asked in; answer once it has stopped"));
        }
        if ask.person.is_none() && (now > asked + 1 || started_since(home, &ask)) {
            return Err(crate::trf!("「{who}」问完之后已经又做了别的，这个问题不再等你回答", "\"{who}\" has moved on since it asked; the question no longer waits for you"));
        }
    }
    // The answer's message id: new for each claim, so a cancelled one is never taken for a later one.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let input_id = format!("answer-{id}-{}", stamp % 1_000_000_000_000);
    let claim = Delivery { agent: asker.name.clone(), input: input_id.clone() };
    crate::app_session::write_atomic(&delivery, &serde_json::to_string(&claim).map_err(|e| e.to_string())?)?;
    if let Err(e) = crate::bridge::write_reply(id, &reply, answer) {
        let _ = std::fs::remove_file(&delivery);
        return Err(e);
    }
    let text = answer_text(id, answer);
    let queued = if asleep {
        wake().and_then(|woke| inbox::enqueue_from(home, &woke, &input_id, &text, None, None, None))
    } else {
        let guarded = match asker.wait.current.as_ref().filter(|wait| inbox::active_reply(asker, &wait.id)) {
            Some(wait) => match (asker.session_id.as_deref(), asker.pane_id.as_deref()) {
                (Some(session_id), Some(pane)) => inbox::enqueue_reply(home, asker, &input_id, &text,
                    inbox::ReplyTarget { session_id, pane, wait_id: &wait.id, codex_log }),
                _ => Err("stale_wait".into()),
            },
            None => Err("stale_wait".into()),
        };
        match guarded {
            // At work, at an approval, or its last turn ended without a word: the question stands all the same. Not when
            // it does wait, and only its transcript could not be checked (Codex).
            Err(e) if e == "stale_wait" && ask.person.is_some() && asker.status != Status::Exited
                && !asker.wait.current.as_ref().is_some_and(|wait| inbox::waits_on(home, &asker.name, &wait.id)) =>
                inbox::enqueue_from(home, asker, &input_id, &text, None, None, None),
            queued => queued,
        }
    };
    match queued {
        Ok(input) if input.phase != Phase::Cancelled => Ok(input),
        other => {
            let _ = std::fs::remove_file(&reply);
            let _ = std::fs::remove_file(&delivery);
            Err(match other {
                Err(e) if e == "stale_wait" || e == "already_answered" => crate::trf!(
                    "「{who}」现在没在等这个问题（{e}），答复没有记下；它再等你时再回答", "\"{who}\" is not waiting on this question now ({e}); the answer was not recorded. Answer once it waits on it"),
                Err(e) => crate::trf!("答复没送出去，没有记下：{e}", "The answer could not be queued and was not recorded: {e}"),
                Ok(input) => crate::trf!("答复没送出去，没有记下：{}", "The answer could not be queued and was not recorded: {}", input.reason.unwrap_or_default()),
            })
        }
    }
}

/// What a button in the app was pressed on (decision queue step 4): the asking conversation's session, pane and
/// wait id as the row showed them when the press began. The pane and the wait decide only for a record without
/// `Ask::person`; a conversation at work shows none.
pub struct ShownWait<'a> {
    pub session_id: &'a str,
    pub pane: &'a str,
    pub wait_id: &'a str,
}

/// Answer question `id` from a button or the free-text field in the app, for the row `shown` when the press began. The
/// same path as `shifu reply` (`answer`), with the press bound first: `already_answered` when the question has an
/// answer that counts, `stale_wait` when it is no longer the question `asker` (read just now) has for the person in
/// that session. Either way nothing is claimed or sent. The wait on the row may have changed since: the answer names
/// its question. An asleep conversation is not answered from a button: its row offers Open, which wakes it.
/// `codex_log` as for `answer`.
pub fn answer_shown(home: &Path, id: &str, text: &str, asker: &Agent, shown: ShownWait<'_>,
                    codex_log: Option<(PathBuf, FileStamp)>) -> Res<Input> {
    let dir = asks_dir_in(home)?;
    if answered(home, &dir, id) {
        return Err("already_answered".into());
    }
    let open = open_asks(home);
    let outlives_wait = open.iter().any(|ask| ask.id == id && ask.person.is_some());
    let same_wait = || asker.pane_id.as_deref() == Some(shown.pane) && inbox::active_reply(asker, shown.wait_id);
    let takes = asker.status != Status::Exited && crate::bridge::queue_takes(asker.kind.as_str())
        && asker.session_id.as_deref() == Some(shown.session_id) && (outlives_wait || same_wait());
    if !takes || current(home, &open, asker, asker.status).is_none_or(|ask| ask.id != id) {
        return Err("stale_wait".into());
    }
    answer(home, id, text, asker, false, codex_log, || Err("stale_wait".into())).map_err(|e| {
        // Another answer took it meanwhile (the drawer and the row, or the CLI): said as such.
        if answered(home, &dir, id) { "already_answered".to_string() } else { e }
    })
}

/// `shifu reply <id> <answer>` to a question asked of the person.
pub(crate) fn cmd_reply(ask: &Ask, text: &str) -> Res<()> {
    // Only the person answers: never an agent in a Shifu conversation, judged as a master sign-off is.
    crate::sign::refuse_conversation()?;
    let home = shifu_home();
    // Said before the asker is looked for: a withdrawn question needs no answer, even once its asker is gone.
    // `answer` checks again under the lock.
    refuse_withdrawn(&home.join("asks"), &ask.id)?;
    let name = ask.asker.clone().ok_or("the question has no asker")?;
    let rows = crate::bridge::rows();
    let row = rows.iter().find(|r| r.name == name)
        .ok_or_else(|| crate::trf!("提问的对话 {name} 已经不在了", "The conversation that asked, {name}, is gone"))?;
    let mut asker = agent::load(&name)?.ok_or_else(|| crate::trf!("提问的对话 {name} 已经不在了", "The conversation that asked, {name}, is gone"))?;
    asker.status = row.status;
    let codex_log = (asker.kind == agent::Kind::Codex).then(|| asker.session_id.as_deref().and_then(inbox::codex_reply_log)).flatten();
    let wake = || {
        let rows = crate::bridge::woken(crate::bridge::rows(), &name)?;
        let row = rows.iter().find(|r| r.name == name).ok_or("conversation disappeared")?;
        let mut woke = agent::load(&name)?.ok_or("conversation disappeared")?;
        woke.status = row.status;
        Ok(woke)
    };
    let input = answer(&home, &ask.id, text, &asker, row.asleep, codex_log, wake)?;
    let rows = crate::bridge::rows();
    let row = rows.iter().find(|r| r.name == name).unwrap_or(row);
    let sent = crate::bridge::awaited(row, &input, 20);
    println!("{}", crate::bridge::delivery_report(row, &sent));
    if sent.phase == Phase::Cancelled {
        println!("{}", crate::trf!("答复没送进去，问题可以再答一次：shifu reply {} <答复>", "The answer did not go in; the question can be answered again: shifu reply {} <answer>", ask.id));
    }
    Ok(())
}

#[cfg(test)]
#[path = "ask_you_tests.rs"]
mod tests;
