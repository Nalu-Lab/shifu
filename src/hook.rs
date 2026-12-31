//! `shifu hook <kind> <事件>`：agent 的 hook 回调。永远 exit 0，不写 stderr。
//! 默认 stdout 静默；三家新会话的首次启动可收到一次指南入口。

use crate::agent::{self, Agent, Res, now_secs};
use crate::inbox::Writer;
use crate::status::{Status, WaitKind, asks_user, ends_on_question, next_status};
use crate::tmux::{find_tmux_bin, run_command};
use serde_json::Value;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

pub(crate) const LAST_MESSAGE_CHARS: usize = 300;
/// An approval's words: a command keeps its beginning.
const WAITING_FOR_CHARS: usize = 200;
/// A closing line is kept whole: real ones stay below this. The rest of a longer one is its end.
const CLOSING_LINE_CHARS: usize = 1000;

/// hook 送来的 JSON 里用得到的字段。
#[derive(Debug, Default, PartialEq)]
pub struct HookInput {
    pub tool_name: Option<String>,
    pub session_id: Option<String>,
    /// Why a session starts: Claude says `startup`, `resume`, `clear` or `compact`. With a prompt, where the prompt
    /// comes from (`by_person`).
    pub source: Option<String>,
    pub last_message: Option<String>,
    pub prompt: Option<String>,
    /// What the tool call is about: the question it asks the user, else its command or the file it touches.
    pub tool_detail: Option<String>,
    /// The event came from a sub-agent's tool (Claude marks those with `agent_id`), not from the agent itself.
    /// Kimi Code sends `agent_id: "main"` for the agent itself.
    pub from_sub_agent: bool,
    /// That sub-agent's `agent_id`, to tell whose approval a later event answers.
    pub sub_agent: Option<String>,
    /// What the tool call touches, in full (command, path, URL or question): tells two calls of one tool apart.
    pub call: Option<String>,
    /// Antigravity can emit Stop while its background tasks are still running.
    pub background_work: bool,
    /// Claude's Stop says what will wake it again (#529): background tasks still in flight (`background_tasks`:
    /// commands, subagents, monitors) or session-scoped wakeups it has scheduled (`session_crons`: `/loop`,
    /// `ScheduleWakeup`, `CronCreate`). Each ends with the process and is not brought back by a resume.
    pub pending_work: bool,
    /// The folder the thread works in.
    pub cwd: Option<String>,
    /// The tool call's whole input, as JSON with its keys in order: tells two prompts of one tool on one file apart.
    pub tool_input: Option<String>,
    /// The tool call's own id (`tool_use_id`), when the hook gives one: two calls with the same input differ by it.
    pub call_id: Option<String>,
    /// The turn's own id (Codex's `turn_id`): two turns that end on the same words differ by it.
    pub turn_id: Option<String>,
    /// Not in the hook's JSON: the question to the person (`shifu ask --you`) this conversation asked in the turn a
    /// Stop ends, still unanswered (`ask_you::asked_this_turn`), read only when the Stop has no closing line. What the
    /// turn waits on then: Codex sends `last_assistant_message: null` when its turn ends on the question (#459).
    pub asked_you: Option<String>,
    /// Not in the hook's JSON either: who began the turn this prompt begins (`begun_by`).
    pub begun: Option<By>,
    /// Nor this: the conversation has a question of `shifu ask --you` open as this Stop ends its turn. Read only when that turn
    /// ends on a question (`earlier`).
    pub ask_open: bool,
}

/// Who began a turn, as far as its prompt tells (`begun_by`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// The person wrote it, or nothing tells who did.
    Person,
    /// The person, by answering a question of `shifu ask --you`.
    Answer,
    /// The agent's own program: a background task that finished, a wakeup, going on after a compaction.
    Program,
    /// Another conversation, with `shifu ask`: the reply is for it.
    Asker,
    /// Any other message Shifu typed in that the person did not write: another conversation's `shifu tell` or report, or a
    /// note of Shifu's own.
    Message,
}

pub fn parse_input(raw: &str) -> HookInput {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return HookInput::default();
    };
    let field = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    // Antigravity sends the call as `toolCall`, its arguments inside.
    let arguments = v.get("tool_input").unwrap_or(&v["toolCall"]["args"]);
    HookInput {
        tool_name: field("tool_name").or_else(|| v["toolCall"]["name"].as_str().map(str::to_string)),
        session_id: field("session_id").or_else(|| field("conversationId")),
        source: field("source"),
        last_message: field("last_assistant_message"),
        prompt: field("prompt"),
        tool_detail: tool_detail(arguments),
        from_sub_agent: field("agent_id").is_some_and(|id| id != "main"),
        sub_agent: field("agent_id").filter(|id| id != "main"),
        call: call_detail(arguments),
        background_work: v.get("fullyIdle").and_then(Value::as_bool) == Some(false),
        // Both arrays are there whenever Claude can read its task registry, empty when nothing is in flight or
        // scheduled; an older Claude sends neither.
        pending_work: ["background_tasks", "session_crons"].iter().any(|key| v.get(key).and_then(Value::as_array).is_some_and(|a| !a.is_empty())),
        cwd: field("cwd"),
        tool_input: v.get("tool_input").or_else(|| v.get("toolCall")).filter(|input| !input.is_null()).map(Value::to_string),
        call_id: field("tool_use_id").filter(|id| !id.is_empty()),
        turn_id: field("turn_id").filter(|id| !id.is_empty()),
        ..HookInput::default()
    }
}

/// Codex runs background threads of its own (memory consolidation in `~/.codex/memories`) in the same process, so
/// their hooks carry the conversation's SHIFU_ID. A Codex thread keeps the folder it started in, so another folder
/// means another thread; its events must not replace the conversation's session or mark it exited.
pub fn foreign_thread(kind: &str, agent_cwd: &str, input: &HookInput) -> bool {
    let Some(cwd) = input.cwd.as_deref() else { return false };
    let same = |a: &str, b: &str| a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y);
    kind == "codex" && !agent_cwd.is_empty() && !same(cwd, agent_cwd)
}

/// Kinds whose hooks only ever touch a record of their own kind.
const OWN_RECORDS_ONLY: [&str; 5] = ["antigravity", "stepfun", "qwen", "opencode", "pi"];

/// An agy, StepFun, Qwen, opencode or Pi process started by another kind's agent (from its shell tool) inherits that
/// agent's SHIFU_ID; its events must not overwrite the parent's conversation ID or status. Qwen also ignores its
/// sub-agents.
pub fn foreign_caller(kind: &str, agent: &Agent, input: &HookInput) -> bool {
    (OWN_RECORDS_ONLY.contains(&kind) && agent.kind.as_str() != kind) || (kind == "qwen" && input.from_sub_agent)
}

/// What a tool call touches, in full: its command, the file, URL or pattern, else the question it asks.
fn call_detail(input: &Value) -> Option<String> {
    let text = if let Some(words) = input["command"].as_array() {
        words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")
    } else {
        ["command", "file_path", "notebook_path", "path", "url", "pattern", "query", "question"]
            .iter()
            .find_map(|key| input[*key].as_str())
            .or_else(|| input["questions"][0]["question"].as_str())?
            .trim()
            .to_string()
    };
    (!text.is_empty()).then_some(text)
}

/// The pending approval, as `Agent::approval` keeps it: who asked (a sub-agent's id, empty for the agent itself),
/// the tool, and what the call touches.
pub fn approval_key(input: &HookInput) -> String {
    let part = |value: Option<&str>| value.unwrap_or_default().replace('\u{1f}', " ");
    [part(input.sub_agent.as_deref()), part(input.tool_name.as_deref()), part(input.call.as_deref())].join("\u{1f}")
}

/// How an event from the agent or one of its sub-agents relates to the approval it waits for (`key`).
#[derive(Debug, PartialEq)]
enum Answer {
    /// That call went ahead (or was answered): the approval is over.
    Answered,
    /// Whoever asked started another call: the approval was settled without a result, e.g. the approved command failed.
    MovedOn,
    /// Someone else's call, or a parallel one: the approval still waits.
    Unrelated,
}

fn answers(key: &str, event: &str, input: &HookInput) -> Answer {
    let mut parts = key.splitn(3, '\u{1f}');
    let (owner, tool, call) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let from = input.sub_agent.as_deref().unwrap_or_default();
    let same_call = input.tool_name.as_deref().unwrap_or_default() == tool
        && (call.is_empty() || input.call.as_deref().is_none_or(|c| c == call));
    if from != owner {
        // The agent getting a sub-agent's (Task/Agent tool) result back means that sub-agent has finished.
        let sub_agent_done = !owner.is_empty() && from.is_empty() && event == "PostToolUse"
            && matches!(input.tool_name.as_deref(), Some("Task" | "Agent"));
        return if sub_agent_done { Answer::Answered } else { Answer::Unrelated };
    }
    match event {
        // Kimi and opencode say so outright, without naming the call.
        "PermissionResult" => Answer::Answered,
        "PostToolUse" if same_call => Answer::Answered,
        "PreToolUse" if !same_call => Answer::MovedOn,
        _ => Answer::Unrelated,
    }
}

fn tool_detail(input: &Value) -> Option<String> {
    let questions = input["questions"].as_array().map_or(0, Vec::len);
    let text = if let Some(question) = input["questions"][0]["question"].as_str().or_else(|| input["question"].as_str()) {
        if questions > 1 { format!("共 {questions} 问：{}", question.trim()) } else { question.trim().to_string() }
    } else if let Some(command) = input["command"].as_str() {
        command.trim().lines().next().unwrap_or_default().trim().to_string()
    } else if let Some(words) = input["command"].as_array() {
        words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")
    } else if let Some(url) = input["url"].as_str() {
        url.trim().to_string()
    } else {
        let path = input["file_path"].as_str()?;
        std::path::Path::new(path).file_name()?.to_str()?.to_string()
    };
    (!text.is_empty()).then(|| text.chars().take(WAITING_FOR_CHARS).collect())
}

/// A line that points at something instead of saying something: a Codex directive (`::codex-file-citation{…}`), a
/// lone link, URL or path, or the label above such a list ("Sources:"). Replies often end on these; what the agent
/// wants is said before them.
fn points_elsewhere(line: &str) -> bool {
    let lone = !line.contains(char::is_whitespace);
    let directive = line.starts_with(':') && line.ends_with('}') && line.trim_start_matches(':').starts_with(|c: char| c.is_ascii_alphabetic());
    let link = line.starts_with('[') && line.ends_with(')') && line.matches("](").count() == 1;
    let address = lone && ["http://", "https://", "/", "~/"].iter().any(|start| line.starts_with(start));
    directive || link || address || line.ends_with([':', '：'])
}

/// A line without the Markdown marks it begins with. "-17%", "--dry-run", "#587" and ">=90%" begin with none: a mark has a
/// space after it, a ">" may have the words. `plainLine` in app/src/format.ts.
fn without_marks(line: &str) -> &str {
    let mut line = line.trim();
    loop {
        let quote = line.strip_prefix('>').filter(|rest| !rest.starts_with(|c: char| c == '=' || c.is_ascii_digit()));
        let rest = quote.unwrap_or_else(|| line.trim_start_matches(['#', '*', '+', '-']));
        if rest.len() == line.len() || (quote.is_none() && !rest.is_empty() && !rest.starts_with(char::is_whitespace)) {
            return line;
        }
        line = rest.trim_start();
    }
}

/// A line without the "__" around words in bold ("__Sources:__"). Around one name they are part of it ("__init__.py").
/// `plainLine` in app/src/format.ts.
fn without_bold(line: &str) -> String {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    let (mut out, mut rest) = (String::new(), line);
    while let Some(at) = rest.find("__") {
        let after = &rest[at + 2..];
        out.push_str(&rest[..at]);
        if word(out.chars().last()) || after.starts_with(char::is_whitespace) {
            out.push_str("__");
            rest = after;
            continue;
        }
        let ends = |&end: &usize| after.as_bytes()[end..].starts_with(b"__") && !word(after[end + 2..].chars().next());
        let Some(end) = (0..after.len()).find(ends) else {
            rest = &rest[at..];
            break;
        };
        out.push_str(if after[..end].chars().all(|c| word(Some(c))) { &rest[at..at + end + 4] } else { &after[..end] });
        rest = &after[end + 2..];
    }
    out + rest
}

/// The reply's last line that says something, without its Markdown marks: where an agent says what it wants next.
/// Commands and output inside code fences are not it. A long line keeps its end, since that is where the question is.
pub(crate) fn closing_line(message: &str) -> Option<String> {
    let mut fenced = false;
    let prose: Vec<&str> = message
        .lines()
        .filter(|line| {
            let fence = line.trim_start().starts_with("```");
            fenced ^= fence;
            !fence && !fenced
        })
        .collect();
    prose.into_iter().rev().find_map(|line| {
        let line = without_bold(line);
        let line = without_marks(&line);
        let numbered = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let line = match numbered.strip_prefix(['.', ')', '、']) {
            Some(rest) if numbered.len() < line.len() && (rest.starts_with(char::is_whitespace) || numbered.starts_with('、')) => rest,
            _ => line,
        };
        let plain = line.replace("**", "").replace('`', "");
        let plain = plain.trim();
        if plain.is_empty() || points_elsewhere(plain) {
            return None;
        }
        let chars: Vec<char> = plain.chars().collect();
        Some(chars[chars.len().saturating_sub(CLOSING_LINE_CHARS)..].iter().collect())
    })
}

/// What a turn that ended on a question to the person waits for: the question's closing line, else the question on
/// one line (its end, where the question is).
pub(crate) fn asked_line(question: &str) -> Option<String> {
    closing_line(question).or_else(|| {
        let flat: Vec<char> = question.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
        (!flat.is_empty()).then(|| flat[flat.len().saturating_sub(CLOSING_LINE_CHARS)..].iter().collect())
    })
}

/// The question asked in the turn this Stop ends (`ask_you::asked_this_turn`, read before the record lock), kept only
/// when the Stop is of the session the record is in and the record shows that turn at work: a late Stop of a session
/// the conversation has left, or one repeated after the turn already ended, does not get it.
fn turn_question(agent: &Agent, input: &HookInput, asked: Option<String>) -> Option<String> {
    asked.filter(|_| input.session_id.is_some() && input.session_id == agent.session_id && agent.status == Status::Running)
}

/// The events that come only from a turn the user started: a prompt, a tool call, an approval, a turn that ended
/// or was stopped. They mark the agent `prompted`.
pub const TURN_EVENTS: [&str; 9] =
    ["UserPromptSubmit", "PreInvocation", "PreToolUse", "PostToolUse", "PermissionRequest", "PermissionResult", "Stop", "StopFailure", "Interrupt"];

/// Whether `event` ends a turn of the conversation itself with words of its own: a finished turn's reply, or what went
/// wrong in one that failed (Claude's `StopFailure`, #561). Kimi's failed turn has none, as an interrupted one.
fn ends_in_words(event: &str, input: &HookInput) -> bool {
    !input.from_sub_agent && (event == "Stop" || (event == "StopFailure" && input.last_message.is_some()))
}

/// 事件作用到 agent 上，返回新值。状态变了，或者换了一条回复或提问，才更新 `status_since`。
pub fn apply_event(agent: &Agent, event: &str, input: &HookInput, now: u64) -> Agent {
    // A sub-agent working in the background says nothing about whether the agent itself waits for you.
    // Kimi Code's /new ends the old session after the new one started: that end is not the agent's.
    let old_session_ended = event == "SessionEnd"
        && matches!((&input.session_id, &agent.session_id), (Some(ended), Some(current)) if ended != current);
    if old_session_ended {
        return agent.clone();
    }
    let tool = input.tool_name.as_deref();
    // The approval this record waits for, when the hook that asked said which call it was (older records did not).
    let pending = agent.approval.as_deref().filter(|_| agent.status == Status::NeedsApproval);
    let status = if event == "PermissionRequest" {
        // Asked by the agent or by one of its sub-agents, the prompt blocks on the user all the same. Claude's
        // question tool also goes through a permission prompt; it stays a question.
        if asks_user(tool) { Status::NeedsReply } else { Status::NeedsApproval }
    } else if let Some(key) = pending
        && matches!(event, "PreToolUse" | "PostToolUse" | "PermissionResult")
    {
        match answers(key, event, input) {
            Answer::Answered => Status::Running,
            Answer::MovedOn => next_status(Status::Running, event, tool),
            Answer::Unrelated => Status::NeedsApproval,
        }
    } else if input.from_sub_agent {
        agent.status
    } else if event == "Stop" && input.background_work {
        Status::Running
    } else {
        next_status(agent.status, event, tool)
    };
    let mut next = agent.clone();
    if status != agent.status {
        next.status = status;
        next.status_since = now;
    }
    next.approval = if status != Status::NeedsApproval {
        None
    } else if event == "PermissionRequest" {
        Some(approval_key(input))
    } else {
        agent.approval.clone()
    };
    // Only a turn sends these, a sub-agent's included: from now on it has a conversation to resume (#313). A startup
    // hook (SessionStart) or the end of the process is not one.
    // So does a native resume, compaction or fork (Pi's /fork copies the history) that names its conversation:
    // that conversation has history to reopen.
    let reopened = event == "SessionStart"
        && matches!(input.source.as_deref(), Some("resume" | "compact" | "fork"))
        && input.session_id.as_deref().is_some_and(|id| !id.trim().is_empty());
    if TURN_EVENTS.contains(&event) || (reopened && !input.from_sub_agent) {
        next.prompted = Some(true);
    }
    // A sub-agent's events never name the conversation (a Codex sub-agent runs as a thread of its own).
    if input.session_id.is_some() && !input.from_sub_agent {
        next.session_id = input.session_id.clone();
    }
    // Whose words `last_message` has now, never a sub-agent's. A turn begins without any. One told to have ended a second
    // time (stopped after its reply) keeps those it had; one woken by a background job began without an event of its own.
    let over = agent.status == Status::NeedsReply && agent.wait.current.as_ref().is_none_or(|wait| is_turn(wait.kind));
    let wordless = !input.from_sub_agent && !over && input.last_message.is_none() && matches!(event, "Stop" | "StopFailure" | "Interrupt");
    if ends_in_words(event, input) && let Some(msg) = &input.last_message {
        next.last_message = Some(msg.chars().take(LAST_MESSAGE_CHARS).collect());
        next.silent = false;
    } else if wordless || (!input.from_sub_agent && matches!(event, "UserPromptSubmit" | "PreInvocation")) {
        next.silent = true;
    }
    let ended = status == Status::Exited;
    next.waiting_for = if ended && (agent.status == Status::Exited || agent.asks_person()) {
        // An end answers nothing: one put to sleep on a question (`app_session::close_idle`) still has it, whatever is told
        // of it afterwards (its end again, a sub-agent's last tool).
        agent.waiting_for.clone()
    } else if ended && agent.turn_done {
        // Asked nothing. Said too, for a question it took back is still in its reply (`past::asks`); older versions leave
        // nothing here.
        Some(String::new())
    } else if !status.is_waiting() {
        None
    } else if asks_user(tool) && matches!(event, "PreToolUse" | "PermissionRequest") {
        // An explicit question tool can itself quote the question. Preserve its
        // request context when only this one-line detail reaches the sidebar.
        input.tool_detail.as_ref().map(|detail| {
            if detail.starts_with(['“', '「', '『', '‘', '"'])
                || (detail.starts_with("共 ") && detail.split_once('：').is_some_and(|(_, question)| question.starts_with(['“', '「', '『', '‘', '"'])))
            {
                format!("请回答{detail}")
            } else {
                detail.clone()
            }
        })
    } else if event == "PermissionRequest" {
        match (tool, &input.tool_detail) {
            (Some(tool), Some(detail)) => Some(format!("{tool}：{detail}")),
            (tool, detail) => tool.map(str::to_string).or_else(|| detail.clone()),
        }
    } else if ends_in_words(event, input) {
        input.last_message.as_deref().and_then(closing_line).or_else(|| input.asked_you.as_deref().and_then(asked_line))
    } else if status != agent.status || wordless {
        None
    } else {
        agent.waiting_for.clone()
    };
    // A finished turn of the conversation itself; any other event, a sub-agent's Stop included, clears it. Only a
    // compaction leaves it: Claude compacts a conversation that has been idle for a while, and it still waits on the
    // same reply (#556).
    let compacted = event == "SessionStart" && input.source.as_deref() == Some("compact") && next.session_id == agent.session_id;
    next.turn_done = status == Status::NeedsReply && !input.from_sub_agent && match event {
        "Stop" => !input.background_work,
        // Claude's names no background tasks or wakeups, as its Stop does, and one may still run (#561): a turn not
        // known to be done keeps the idle sleep away from it.
        "StopFailure" => !input.background_work && agent.kind != agent::Kind::Claude,
        _ => compacted && agent.turn_done,
    };
    // What the conversation's own Stop says is still coming (#529), until its next Stop or a new turn; a sub-agent's
    // events and the others leave it as it was.
    if !input.from_sub_agent && event == "Stop" {
        next.pending_work = input.pending_work;
    } else if !input.from_sub_agent && matches!(event, "UserPromptSubmit" | "PreInvocation") {
        next.pending_work = false;
    }
    next.wait = wait_after(agent, &next, event, input);
    // Since a wake from sleep nothing has begun or come (`WaitRecord::slept`) for as long as all it tells of is its own start
    // or a compaction, in the same conversation, or its end.
    let same = !input.from_sub_agent && input.session_id.is_some() && input.session_id == agent.session_id;
    let started = same && event == "SessionStart" && matches!(input.source.as_deref(), Some("resume" | "compact"));
    if !started && !ended { next.wait.slept = None; }
    // The app knows by this time which reply the person has read: one that takes the place of another, with no work seen
    // in between, is not read yet.
    if status == Status::NeedsReply && next.wait.seq != agent.wait.seq {
        next.status_since = now;
    }
    next.earlier = crate::earlier::after(agent, &next, event, input);
    next
}

/// What a tool prompt is, in full: who asked, the tool, and its whole input. Claude's question tool sends the same
/// input with PreToolUse and with PermissionRequest, so the two make one prompt.
fn call_key(input: &HookInput) -> String {
    let part = |value: Option<&str>| value.unwrap_or_default().replace('\u{1f}', " ");
    [part(input.sub_agent.as_deref()), part(input.tool_name.as_deref()), part(input.tool_input.as_deref())].join("\u{1f}")
}

/// What this event puts in front of the person (decision queue step 1).
enum Prompt {
    /// A new prompt, unless it is the one already on (same kind, same fingerprint).
    New(WaitKind, String, Option<String>),
    /// The end of a turn reported without a word (Interrupt, Kimi's StopFailure): the same wait when a turn's wait is
    /// already on, else a new finished turn.
    TurnEndAgain,
    Nothing,
}

fn prompt(next: &Agent, event: &str, input: &HookInput) -> Prompt {
    let tool = input.tool_name.as_deref();
    let own = !input.from_sub_agent;
    match next.status {
        // A sub-agent's permission prompt blocks the conversation all the same; its other tool calls say nothing.
        Status::NeedsApproval if event == "PermissionRequest" || (event == "PreToolUse" && own && tool == Some("ask_permission")) => {
            Prompt::New(WaitKind::Approval, fingerprint(&call_key(input)), input.call_id.clone())
        }
        Status::NeedsReply if asks_user(tool) && (event == "PermissionRequest" || (event == "PreToolUse" && own)) => {
            Prompt::New(WaitKind::QuestionTool, fingerprint(&call_key(input)), input.call_id.clone())
        }
        // The reply in full: the record keeps only its first 300 characters, and two replies can share those.
        Status::NeedsReply if ends_in_words(event, input) => {
            let asks = next.waiting_for.as_deref().is_some_and(ends_on_question);
            let kind = if asks { WaitKind::TurnQuestion } else { WaitKind::TurnDone };
            let turn = input.turn_id.as_deref().unwrap_or_default().replace('\u{1f}', " ");
            Prompt::New(kind, fingerprint(&format!("{turn}\u{1f}{}", input.last_message.as_deref().unwrap_or_default())), None)
        }
        Status::NeedsReply if matches!(event, "StopFailure" | "Interrupt") && own => Prompt::TurnEndAgain,
        _ => Prompt::Nothing,
    }
}

pub(crate) fn is_turn(kind: WaitKind) -> bool {
    matches!(kind, WaitKind::TurnQuestion | WaitKind::TurnDone)
}

/// Another conversation in the pane: another session id, or a start that says it is new even without one.
pub(crate) fn new_session(before: &Agent, event: &str, input: &HookInput) -> bool {
    !input.from_sub_agent
        && (matches!((&before.session_id, &input.session_id), (Some(was), Some(now)) if was != now)
            || (event == "SessionStart" && matches!(input.source.as_deref(), Some("new" | "clear" | "fork"))))
}

/// The wait `next` is in after `event` (decision queue step 1). A new prompt gets the next id: on entering a
/// waiting status, and when one prompt replaces another in place (a different approval while one is pending, a
/// question after a finished turn, another reply). The same prompt reported again keeps its id, as does an event
/// that changes nothing about the wait. Leaving the waiting statuses ends it, and so does another conversation in
/// the same pane (Kimi's and Pi's /new). A wait that began before ids were recorded stays without one until its
/// next prompt.
fn wait_after(before: &Agent, next: &Agent, event: &str, input: &HookInput) -> crate::agent::WaitRecord {
    let record = &before.wait;
    if !next.status.is_waiting() {
        return record.ended();
    }
    let new_session = new_session(before, event, input);
    let still = before.status.is_waiting() && !new_session;
    let current = record.current.as_ref().filter(|_| still);
    // Waiting since before ids were recorded: it has none, and the same prompt reported again gets none either.
    // Only a record that never had an id: one whose wait ended (a new session) gets ids as usual.
    let legacy = still && record.current.is_none() && record.seq == 0;
    match prompt(next, event, input) {
        // The same prompt: same kind and content, and the same call where both events name theirs (Claude's
        // PermissionRequest may not repeat the id its PreToolUse had).
        Prompt::New(kind, key, call) => match current {
            Some(wait) if wait.kind == kind && wait.key == key && (wait.call.is_none() || call.is_none() || wait.call == call) => {
                // The same prompt; a call id learned only now is kept, so a later call with another id is new.
                let mut same = record.clone();
                if let Some(kept) = same.current.as_mut().filter(|w| w.call.is_none()) { kept.call = call; }
                same
            }
            None if legacy && legacy_repeat(before, next, kind, input) => record.clone(),
            _ => record.begin(kind, event, key, call),
        },
        Prompt::TurnEndAgain => match current {
            Some(wait) if is_turn(wait.kind) => record.clone(),
            // Repeated on a wait from before ids, however often: still none.
            None if legacy && before.status == Status::NeedsReply => record.clone(),
            // A question menu cancelled, or a turn ended with nothing before it: a finished turn, asking nothing.
            _ => record.begin(WaitKind::TurnDone, event, fingerprint(""), None),
        },
        Prompt::Nothing if before.status == next.status => if new_session { record.ended() } else { record.clone() },
        // Into a waiting status by a way not listed in `prompt`: a wait all the same, of the kind its status says.
        Prompt::Nothing => {
            let kind = match next.status {
                Status::NeedsApproval => WaitKind::Approval,
                _ if next.waiting_for.as_deref().is_some_and(ends_on_question) => WaitKind::TurnQuestion,
                _ => WaitKind::TurnDone,
            };
            record.begin(kind, event, fingerprint(""), None)
        }
    }
}

/// A prompt reported again on a record from before ids, as far as the record can tell: the same approval it
/// keeps (`approval`), or the same reply.
fn legacy_repeat(before: &Agent, next: &Agent, kind: WaitKind, input: &HookInput) -> bool {
    match kind {
        WaitKind::Approval => before.status == Status::NeedsApproval && before.approval.as_deref() == Some(approval_key(input).as_str()),
        // The record keeps only the reply's first 300 characters: its closing line must match too.
        WaitKind::TurnQuestion | WaitKind::TurnDone => before.turn_done && before.last_message.is_some()
            && before.last_message == next.last_message && before.waiting_for == next.waiting_for,
        _ => false,
    }
}

/// A short, stable fingerprint (64-bit FNV-1a, in hex) of what a prompt is: the record keeps this, not the text.
fn fingerprint(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

pub fn run(kind: &str, event: &str) {
    // 错误只记本地日志；不能污染 CLI 的 hook 协议输出。
    std::panic::set_hook(Box::new(|_| {}));
    let outcome = std::panic::catch_unwind(|| handle(kind, event));
    let error = match outcome {
        Ok(Ok(())) => return,
        Ok(Err(e)) => e,
        Err(_) => crate::lang::tr("hook 内部 panic", "panic inside the hook").to_string(),
    };
    log_error(event, &error);
}

fn handle(kind: &str, event: &str) -> Res<()> {
    let Some(name) = std::env::var("SHIFU_ID").ok().filter(|n| !n.is_empty()) else {
        return Ok(());
    };
    if !agent::is_safe_name(&name) {
        return Err(crate::trf!("SHIFU_ID 不是合法名字: {name:?}", "SHIFU_ID is not a valid name: {name:?}"));
    }
    let mut raw = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut raw) {
        log_error(event, &crate::trf!("读 stdin 失败: {e}", "Reading stdin failed: {e}"));
    }
    let mut input = parse_input(&raw);
    // Read before the record lock: the asks and the inbox's turn count are not under it, and this hook alone counts
    // the turn it ends, after saving.
    // Only a Stop with no closing line of its own needs it: the others skip reading the asks.
    let asked = if event == "Stop" && !input.from_sub_agent && input.last_message.as_deref().and_then(closing_line).is_none() {
        crate::ask_you::asked_this_turn(&agent::shifu_home(), &name, input.session_id.as_deref())
    } else {
        None
    };
    // Before the lock too: the queue, which is not under it either, tells who began a turn, and the asks whether one is open.
    let on_question = |input: &HookInput| input.last_message.as_deref().and_then(closing_line).is_some_and(|line| ends_on_question(&line));
    if event == "UserPromptSubmit" && !input.from_sub_agent && let Some(agent) = agent::load(&name)? {
        input.begun = Some(begun_by(&agent::shifu_home(), &agent, &input));
    } else if event == "Stop" && !input.from_sub_agent && on_question(&input) && let Some(agent) = agent::load(&name)? {
        input.ask_open = crate::ask_you::unanswered(&agent::shifu_home(), &agent).is_some();
    }
    input.ask_open |= asked.is_some();
    let lock = agent::lock()?;
    let Some(agent) = agent::load(&name)? else {
        return Ok(());
    };
    if foreign_caller(kind, &agent, &input) { return Ok(()); }
    if foreign_thread(kind, &agent.cwd, &input) { return Ok(()); }
    use crate::app_session::wake;
    let signal = wake::check_hook(&agent, kind, event, &input)?;
    if matches!(signal, wake::Hook::Ignore) { return Ok(()) }
    input.asked_you = turn_question(&agent, &input, asked);
    let mut updated = apply_event(&agent, event, &input, now_secs());
    updated.wait.person += u64::from(by_person(input.begun));
    // An event that changes nothing (most tool calls of a running turn) writes nothing: the record keeps its revision,
    // so the app has no new list to send to its page (#516).
    if updated != agent {
        agent::save(&updated)?;
    }
    if matches!(signal, wake::Hook::WentOn) { wake::went_on(&name)?; }
    drop(lock);
    if matches!(signal, wake::Hook::Confirmed) && let Err(e) = wake::finish_late(&updated) {
        log_error(event, &e);
    }
    if event == "UserPromptSubmit" && !input.from_sub_agent {
        // A new turn, counted before anything else here can fail: a question an earlier turn asked is not its own.
        if let Err(e) = crate::inbox::turn_started(&agent::shifu_home(), &updated) {
            log_error(event, &e);
        }
        // Who handed the last one over is forgotten before anything here can fail (#366).
        if let Err(e) = crate::report::forget(&agent::shifu_home(), &name) {
            log_error(event, &e);
        }
        let started = match input.prompt.as_deref() {
            Some(prompt) => crate::inbox::acknowledge(&agent::shifu_home(), &updated, prompt)?,
            None => None,
        };
        // Who handed this turn over, so its end can report back to them.
        if let Err(e) = crate::report::handed(&agent::shifu_home(), &updated, started.as_ref()) {
            log_error(event, &e);
        }
    }
    // A turn just finished: work another conversation handed over goes back to it, with this Stop's own closing
    // message (#366).
    if event == "Stop" && updated.turn_done && !agent.turn_done
        && let Err(e) = crate::report::report_back(&agent::shifu_home(), &updated, input.last_message.as_deref())
    {
        log_error(event, &e);
    }
    // Where its transcript stands now: a submission before this is never taken for a later prompt.
    // Codex's Esc ends a turn with Interrupt: that turn reports nothing, but it ended all the same.
    if event == "Interrupt" && !input.from_sub_agent
        && let Err(e) = crate::report::forget(&agent::shifu_home(), &name)
    {
        log_error(event, &e);
    }
    if matches!(event, "Stop" | "StopFailure" | "Interrupt") && !input.from_sub_agent
        && let Err(e) = crate::inbox::turn_ended(&agent::shifu_home(), &updated)
    {
        log_error(event, &e);
    }
    if updated.status != agent.status {
        announce_status(updated.status)?;
    }
    if let Some(context) = guide_context(kind, event, &name, &agent, &input)? {
        writeln!(std::io::stdout().lock(), "{context}").map_err(|e| crate::trf!("写指南上下文失败: {e}", "Writing the guide context failed: {e}"))?;
    }
    Ok(())
}

/// Whether the person wrote the prompt that began a turn (`WaitRecord::person`): only that closes a question they were
/// asked (`ask_you::still_open`, #563). An answer to one closes that one alone.
fn by_person(begun: Option<By>) -> bool {
    begun == Some(By::Person)
}

/// Who wrote the prompt `input` begins a turn of `agent` with: the agent's own program, or whoever wrote the message that
/// Shifu queued (`inbox::writer`). What cannot be told is the person's.
fn begun_by(home: &std::path::Path, agent: &Agent, input: &HookInput) -> By {
    let claude = agent.kind == agent::Kind::Claude;
    // Claude Code says where a prompt comes from: `system` is the notice of a background task that finished, or going on
    // by itself after a compaction; the others are wakeups the agent set up.
    if claude && matches!(input.source.as_deref(), Some("system" | "loop_wakeup" | "schedule_wakeup" | "poll_event")) {
        return By::Program;
    }
    let Some(prompt) = input.prompt.as_deref() else { return By::Person };
    // A build of it that does not say it: such a notice is a prompt of its own that begins with this tag.
    if claude && input.source.is_none() && prompt.trim_start().starts_with("<task-notification>") {
        return By::Program;
    }
    match crate::inbox::writer(home, agent, prompt) {
        Writer::Person => By::Person,
        Writer::Answer => By::Answer,
        Writer::Asker => By::Asker,
        Writer::Other => By::Message,
    }
}

fn guide_context(kind: &str, event: &str, name: &str, registered: &Agent, input: &HookInput) -> Res<Option<String>> {
    if !matches!(kind, "claude" | "codex" | "kimi")
        || kind != registered.kind.as_str()
        || input.from_sub_agent
    {
        return Ok(None);
    }
    let Some(session) = input.session_id.as_deref().filter(|s| !s.trim().is_empty()) else {
        return Ok(None);
    };
    let home = agent::shifu_home();
    // A brand-new conversation gets the computer guide and its task. A started one gets only its task again after
    // /clear, compaction or resume, which drop what it was told; any other start under its name (a CLI run inside
    // the conversation) gets nothing.
    let fresh = registered.session_id.is_none();
    let restarted = matches!(input.source.as_deref(), Some("clear" | "compact" | "resume"));
    if event == "SessionStart" && !fresh && !(restarted && kind != "kimi") {
        return Ok(None);
    }
    if event != "SessionStart" && registered.session_id.as_deref() != Some(session) {
        return Ok(None);
    }
    let pending = home.join("computer-guide-pending").join(name);
    if kind == "kimi" {
        // Kimi ignores SessionStart output; its first prompt hook accepts plain context.
        if event == "SessionStart" {
            std::fs::create_dir_all(pending.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(&pending, session).map_err(|e| e.to_string())?;
            return Ok(None);
        }
        if event != "UserPromptSubmit" { return Ok(None); }
        match std::fs::read_to_string(&pending) {
            Ok(expected) if expected == session => std::fs::remove_file(&pending).map_err(|e| e.to_string())?,
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        }
    } else if event != "SessionStart" {
        return Ok(None);
    }
    let task = task_note(&home, name).unwrap_or_else(|e| {
        log_error(event, &e);
        None
    }).map(|note| format!("cwd={:?}\n{note}", registered.cwd));
    if fresh && event == "SessionStart" && let Err(e) = tell_lead_joined(&home, name) {
        log_error(event, &e);
    }
    let guide = if fresh || kind == "kimi" { Some(computer_note()?) } else { None };
    let context = match (guide, task) {
        (Some(g), Some(t)) => format!("{g}\n\n{t}"),
        (Some(only), None) | (None, Some(only)) => only,
        (None, None) => return Ok(None),
    };
    let context = format!("{}\n\n{context}", talk_note()?);
    if kind == "kimi" { return Ok(Some(context)); }
    Ok(Some(serde_json::json!({"hookSpecificOutput": {
        "hookEventName":"SessionStart", "additionalContext":context
    }}).to_string()))
}

pub(crate) fn computer_note() -> Res<String> {
    // `shifu` is spelled out once, at the start of the context (`talk_note`).
    let (command, browser, find) = ("shifu computer guide", "shifu browser guide", "shifu find");
    Ok(crate::trf!(
        "优先用已有 API/CLI；网页先读 {browser}，本机窗口先读 {command}；用户提到“我发的、之前那份、微信里的”文件时先用 {find} 查候选。Shifu 自带后台截图、点击、输入和滚动，不依赖 Orca；前台操作遇 user_active 改走后台，不绕过。--background-only 仅允许读取和文本框赋值，不得去掉限制重试。截图路径须打开查看；不扩大前台接管、发送或交易授权。",
        "Prefer existing APIs and CLIs; for web pages read {browser} first, for windows on this Mac {command}; when the user mentions a file they sent, an earlier one or one from WeChat, look for candidates with {find} first. Shifu has its own background screenshots, clicks, typing and scrolling, without Orca; when a foreground action meets user_active, switch to the background, do not work around it. --background-only allows only reading and setting text fields; do not retry without the limit. Open every screenshot path to look at it; do not widen foreground takeover, sending or transaction permission.",
    ))
}

/// How to reach the other conversations. Without it agents opened them by clicking through the window.
fn talk_note() -> Res<String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = executable.to_str().ok_or_else(|| crate::lang::tr("Shifu 程序路径不是 UTF-8", "the Shifu program path is not UTF-8"))?;
    Ok(talk_note_for(path))
}

pub(crate) fn talk_note_for(path: &str) -> String {
    let shifu = crate::launch::sh_quote(path);
    crate::trf!(
        "下面的 shifu 指 {shifu}。用命令联系其他对话，别截图点开：shifu status 看有谁；shifu read <对话> 看它最近输出；shifu ask <对话> <问题> 等回复；shifu tell <对话> <话> 只通知。用户要求移动本对话时，用 shifu tree 查分组，再用 shifu move --task <ID>。收到「编号 ask-…」用 shifu reply <编号> <答复>。问本人封闭问题用 shifu ask --you --option 选项... <问题>，问完结束这一轮；不需要了就 --withdraw <编号>。",
        "Below, shifu means {shifu}. Reach the other conversations with commands, not screenshots or clicks. shifu status lists them. shifu read <chat> shows recent output. shifu ask <chat> <question> waits for a reply. shifu tell <chat> <message> only notifies. For id ask-…, use shifu reply <id> <answer>. For closed questions use shifu ask --you --option X... <question> and end your turn. Answer no longer needed: --withdraw <id>. On request, find the task in shifu tree and move this chat with shifu move --task <ID>.",
    )
}

#[derive(serde::Deserialize)]
struct TaskList {
    #[serde(default)]
    tasks: Vec<TaskEntry>,
    /// Each task's dragged conversation order, by task id: its first names the lead (#355).
    #[serde(default)]
    agent_order: std::collections::BTreeMap<String, Vec<String>>,
}

#[derive(serde::Deserialize)]
struct TaskEntry {
    id: String,
    name: String,
    #[serde(default)]
    project: String,
    #[serde(default)]
    agents: Vec<String>,
    /// Simple unless `"team"` (taskmode.rs): only a Team task has a lead to tell about.
    #[serde(default, deserialize_with = "crate::taskmode::loose")]
    mode: Option<String>,
}

/// The task this conversation belongs to (the app's `tasks.json`) and what to do with the task's goal file
/// (`goals/<id>.md`, the app's `taskgoals.rs`). Told at every start, so a conversation never works without it.
fn task_note(home: &std::path::Path, name: &str) -> Res<Option<String>> {
    let Some(text) = crate::app_session::read_optional_text(&home.join("tasks.json"))
        .map_err(|e| crate::trf!("读 tasks.json 失败: {e}", "Reading tasks.json failed: {e}"))? else { return Ok(None) };
    let list: TaskList = serde_json::from_str(&text).map_err(|e| crate::trf!("tasks.json 解析失败: {e}", "Parsing tasks.json failed: {e}"))?;
    let Some(task) = list.tasks.into_iter().find(|t| t.agents.iter().any(|a| a == name)) else {
        return Ok(None);
    };
    let lead = if crate::taskmode::is_team_task(home, task.mode.as_deref(), &task.project) {
        lead_note(home, name, &task.agents, list.agent_order.get(&task.id).map(Vec::as_slice).unwrap_or_default())
    } else {
        String::new()
    };
    // Resident roles take their purpose from the instructions in their own folder.
    let project = std::path::Path::new(&task.project);
    if project == home.join("pm") || project == home.join("daily") || project.parent() == Some(home.join("bots").as_path()) {
        return Ok(None);
    }
    let location = crate::trf!("侧栏目录 {:?}，任务 ID {}。", "Sidebar folder {:?}, task ID {}.", task.project, task.id);
    let tools = crate::lang::tr(
        "用 shifu where 核对位置，shifu tree 查分组，shifu new <agent> [目录] --task <ID> 指定分组。建组和移动见 shifu task --help。",
        "Use shifu where, shifu tree and shifu new <agent> [cwd] --task <ID>. See shifu task --help for create/move.",
    );
    let lead = [location, tools.into(), lead].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    let file = home.join("goals").join(format!("{}.md", task.id));
    let (task_name, path) = (task.name, file.display());
    let goal = match crate::app_session::read_optional_text(&file) {
        Ok(text) => text.unwrap_or_default(),
        Err(e) => {
            let note = crate::trf!(
                "你在 Shifu 里属于任务「{task_name}」，你的名字是 `{name}`。任务文件 {path} 暂时无法读取（{e}）。保留原文件，继续处理用户当前交代的工作。",
                "In Shifu you belong to the task \"{task_name}\", and your name is `{name}`. The task file {path} cannot be read right now ({e}). Leave the file as it is and carry on with what the user asked.",
            );
            return Ok(Some(joined(note, lead)));
        }
    };
    let note = if written(&goal) {
        crate::trf!(
            "你在 Shifu 里属于任务「{task_name}」，你的名字是 `{name}`。这个任务的终点、重点和清单在 {path}，动手前先读。做完清单里的一步，把那一行的 `- [ ]` 改成 `- [x]`；行末标了别的 `@名字` 的不要做，没标的等我交给你再做。别的对话需要知道的发现和决定，在「# 记录」下面追加一行 `- 日期 内容`。要改终点或重点，先跟我说。用户交代的工作和这个终点对不上时，照用户说的做，不按文件推进也不改它，并告诉我一声。",
            "In Shifu you belong to the task \"{task_name}\", and your name is `{name}`. The task's end point, focus and checklist are in {path}; read it before you start. When you finish a checklist step, change that line's `- [ ]` to `- [x]`; leave steps marked with another `@name` at the end, and wait for me to hand you the unmarked ones. Findings and decisions other conversations need go under \"# 记录\" as one line `- date content`. Ask me before changing the end point or focus. When what the user asks does not match this end point, do as the user says, do not follow or change the file, and tell me.",
        )
    } else {
        crate::trf!(
            "你在 Shifu 里属于任务「{task_name}」，你的名字是 `{name}`。这个任务的终点、重点和清单还没写，文件是 {path}（可能还不存在）。等你从对话里弄清这个任务要做成什么样，就起草它：「# 终点」一两句写做完是什么样子，「# 重点」写现在最该推的一件事，「# 清单」每步一行 `- [ ] `，「# 记录」先留空。起草前再读一次这个文件，别的对话已经写了就照它做，不要覆盖。写完告诉我，我来确认；不要为了起草打断我交代的事。如果别的对话已经写了，而你手上的工作和它对不上，照用户说的做，不改它，告诉我一声。",
            "In Shifu you belong to the task \"{task_name}\", and your name is `{name}`. The task's end point, focus and checklist are not written yet; the file is {path} (it may not exist yet). Once the conversation makes clear what this task should achieve, draft it: \"# 终点\" says in a sentence or two what done looks like, \"# 重点\" the one thing to push now, \"# 清单\" one step per line `- [ ] `, and \"# 记录\" stays empty. Read the file again just before drafting; if another conversation has written it, follow that and do not overwrite it. Tell me when it is written and I will confirm; do not interrupt what I asked you to do for the draft. If another conversation wrote it and your work does not match it, do as the user says, leave it unchanged and tell me.",
        )
    };
    Ok(Some(joined(note, lead)))
}

/// A task note, then who leads (when anyone does), then the sign-off line.
fn joined(note: String, lead: String) -> String {
    let sign = crate::lang::tr("用 shifu sign 记录你检查过的工作。", "Record work you checked with shifu sign.");
    [note, lead, sign.to_string()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The lead of `name`'s task when that is another conversation, read from `tasks.json` with the same rule as
/// `lead_note`.
fn other_lead(home: &std::path::Path, name: &str) -> Option<String> {
    let text = crate::app_session::read_optional_text(&home.join("tasks.json")).ok()??;
    let list: TaskList = serde_json::from_str(&text).ok()?;
    let task = list.tasks.iter().find(|t| t.agents.iter().any(|a| a == name))?;
    if !crate::taskmode::is_team_task(home, task.mode.as_deref(), &task.project) {
        return None;
    }
    let exists = |member: &str| member == name || home.join("agents").join(format!("{member}.json")).is_file();
    let agents: Vec<&str> = task.agents.iter().map(String::as_str).filter(|m| exists(m)).collect();
    let order: Vec<&str> = list.agent_order.get(&task.id).into_iter().flatten().map(String::as_str).collect();
    let lead = crate::bridge::task_lead(&order, &agents, exists)?;
    (agents.len() > 1 && lead != name).then(|| lead.to_string())
}

/// A brand-new conversation joined a task someone else leads (#355): the lead is told who now reports to it, so
/// reports from it do not arrive out of nowhere. Only a Claude or Codex lead takes a queued note, and only while the
/// task's reports back are on: the note is typed into the lead as a prompt and starts a turn, and with reports off
/// that turn handed the newcomer work nobody asked for (#393). The team bar shows who joined either way.
fn tell_lead_joined(home: &std::path::Path, name: &str) -> Res<()> {
    if crate::report::quiet(home, name) != Some(false) { return Ok(()) }
    let Some(lead) = other_lead(home, name) else { return Ok(()) };
    let Some(record) = agent::load(&lead)? else { return Ok(()) };
    queue_joined(home, name, &record)
}

/// Queues the "`name` just joined" note for the lead `record`, when it can take one now.
fn queue_joined(home: &std::path::Path, name: &str, record: &Agent) -> Res<()> {
    // As `taskgoals::can_queue`: a busy or starting lead would refuse the note, so it is not offered one.
    let free = matches!(record.status, Status::Running | Status::Idle | Status::NeedsReply);
    if !matches!(record.kind, agent::Kind::Claude | agent::Kind::Codex) || !free || record.session_id.is_none() {
        return Ok(());
    }
    let note = crate::trf!(
        "`{name}` 刚加入你带的这个任务，会向你汇报：用 shifu read {name} 看它的进展，用 shifu tell 交代事。",
        "`{name}` just joined the task you lead and will report to you: check on it with shifu read {name}, and hand it work with shifu tell.",
    );
    // A message id takes only letters, digits, `_` and `-`; a conversation's name may have a dot or be long.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let id = format!("lead-{stamp}");
    crate::inbox::enqueue(home, record, &id, &note, None, None).map(|_| ())
}

/// Who leads the task, for a task of several conversations (#355): the lead is told it leads; the others are told
/// whom to report to, so results go to the lead and not through the person. Empty for a task of one.
fn lead_note(home: &std::path::Path, name: &str, agents: &[String], order: &[String]) -> String {
    // The conversations whose record is still there; this one is starting, so it counts.
    let exists = |member: &str| member == name || home.join("agents").join(format!("{member}.json")).is_file();
    let agents: Vec<&str> = agents.iter().map(String::as_str).filter(|m| exists(m)).collect();
    if agents.len() < 2 {
        return String::new();
    }
    let order: Vec<&str> = order.iter().map(String::as_str).collect();
    let Some(lead) = crate::bridge::task_lead(&order, &agents, exists) else { return String::new() };
    // What comes back by itself depends on the task's Reports back switch (#393): off unless the person turned it on.
    let reports = crate::report::quiet(home, name) == Some(false);
    if lead == name {
        let others = agents.iter().filter(|m| **m != name).map(|m| format!("`{m}`")).collect::<Vec<_>>().join(", ");
        if !reports {
            return crate::trf!(
                "你是这个任务的组长，同任务的有 {others}：要交代事用 shifu tell；这个任务没开自动汇报，它们做完不会自动发回给你，用 shifu read 看进展；只把需要我决定的事带给我。",
                "You lead this task, with {others} in it. Hand work out with shifu tell; this task's Reports back is off, so results do not come back by themselves: check on them with shifu read, and bring me only what needs my decision.",
            );
        }
        crate::trf!(
            "你是这个任务的组长，同任务的 {others} 向你汇报：用 shifu tell 交代事，它们做完会自动把结果发回给你；用 shifu read 看进展；只把需要我决定的事带给我。",
            "You lead this task; {others} in it report to you. Hand work out with shifu tell, and each one's result comes back to you by itself when it finishes; check on them with shifu read, and bring me only what needs my decision.",
        )
    } else if !reports {
        crate::trf!(
            "这个任务的组长是 `{lead}`：它用 shifu tell 交给你的事，做完后用 shifu tell 把结果告诉它（这个任务没开自动汇报）；拿不准的先 shifu ask 它；我直接跟你说的事照我说的做。",
            "This task's lead is `{lead}`: when you finish work it handed you with shifu tell, tell it the result with shifu tell (this task's Reports back is off); ask it with shifu ask when unsure; what I tell you directly still comes first.",
        )
    } else {
        crate::trf!(
            "这个任务的组长是 `{lead}`：它用 shifu tell 交给你的事，你做完时最后一段话会自动发回给它，所以把结果写在最后；别的进展用 shifu tell 告诉它，拿不准的先 shifu ask 它；我直接跟你说的事照我说的做。",
            "This task's lead is `{lead}`: when you finish work it handed you with shifu tell, your closing message goes back to it by itself, so end with the result; tell it other news with shifu tell, and ask it with shifu ask when unsure; what I tell you directly still comes first.",
        )
    }
}

/// Same rule as the app's `taskgoals::written`: a goal file counts once it says more than its headings.
fn written(text: &str) -> bool {
    text.lines().map(str::trim).any(|l| !l.is_empty() && !l.starts_with('#'))
}

/// 状态真的变了才写窗格选项 `@shifu_status`，标签栏靠它画圆点。
/// 用环境里 `TMUX` 指的那个服务（`-S <socket 路径>`）；没有 TMUX 或 TMUX_PANE 就跳过。
/// 这是 hook 唯一会调的 tmux 命令。
fn announce_status(status: Status) -> Res<()> {
    let var = |key: &str| std::env::var(key).ok().filter(|v| !v.is_empty());
    let (Some(tmux_var), Some(pane)) = (var("TMUX"), var("TMUX_PANE")) else {
        return Ok(());
    };
    let socket = tmux_var.split(',').next().unwrap_or_default();
    let mut cmd = Command::new(find_tmux_bin());
    cmd.args(["-S", socket, "set-option", "-p", "-t", &pane, "@shifu_status", status.name()]).stdin(Stdio::null());
    run_command(cmd).map(|_| ())
}

fn log_error(event: &str, message: &str) {
    let path = agent::shifu_home().join("hook-errors.log");
    let _ = std::fs::create_dir_all(agent::shifu_home());
    // 写日志本身失败时没有别的地方可报，只能放弃
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {event}: {}", now_secs(), message.replace('\n', " "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Kind;
    use crate::status::Status;

    fn agent(status: Status) -> Agent {
        Agent {
            name: "claude-p".to_string(),
            kind: Kind::Claude,
            command: "claude".to_string(),
            cwd: "/tmp".to_string(),
            created_at: 100,
            status,
            status_since: 100,
            window_id: Some("@1".to_string()),
            pane_id: Some("%1".to_string()),
            session_id: None,
            last_message: None,
            waiting_for: None, approval: None,
            model: None,
            effort: None,
            label: None, turn_done: false, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
        }
    }

    #[test]
    fn a_conversation_is_told_who_leads_its_task() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-lead-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("agents")).unwrap();
        std::fs::create_dir_all(home.join("goals")).unwrap();
        for member in ["claude-a", "codex-b", "kimi-c"] {
            std::fs::write(home.join("agents").join(format!("{member}.json")), "{}").unwrap();
        }
        let tasks = |order: &str| format!(r#"{{"tasks":[{{"id":"t-1","name":"大任务","project":"/w","mode":"team","agents":["gone","claude-a","codex-b","kimi-c"]}},
            {{"id":"t-2","name":"小任务","project":"/w","agents":["solo"]}}]{order}}}"#);
        std::fs::write(home.join("tasks.json"), tasks("")).unwrap();
        // Without a dragged order the first that still exists leads; "gone" has no record.
        let led = task_note(&home, "codex-b").unwrap().unwrap();
        assert!(led.contains("这个任务的组长是 `claude-a`"), "{led}");
        let lead = task_note(&home, "claude-a").unwrap().unwrap();
        assert!(lead.contains("你是这个任务的组长，同任务的 `codex-b`, `kimi-c` 向你汇报"), "{lead}");
        // The dragged order wins, and the note still ends with the sign-off line.
        std::fs::write(home.join("tasks.json"), tasks(r#","agent_order":{"t-1":["kimi-c"]}"#)).unwrap();
        let moved = task_note(&home, "claude-a").unwrap().unwrap();
        assert!(moved.contains("组长是 `kimi-c`") && moved.ends_with("用 shifu sign 记录你检查过的工作。"), "{moved}");
        // A task of one conversation says nothing about a lead.
        let solo = task_note(&home, "solo").unwrap().unwrap();
        assert!(!solo.contains("组长"), "{solo}");
        // Whom a newly started conversation's lead is: told that it joined (`tell_lead_joined`); none for the lead.
        assert_eq!(other_lead(&home, "codex-b").as_deref(), Some("kimi-c"));
        assert_eq!((other_lead(&home, "kimi-c"), other_lead(&home, "solo")), (None, None));
        // The Project Manager's task is Simple even if the file says team: no lead note, no lead told.
        let pm = tasks("").replace(r#""project":"/w","mode":"team""#, &format!(r#""project":"{}","mode":"team""#, home.join("pm").display()));
        std::fs::write(home.join("tasks.json"), &pm).unwrap();
        let in_pm = task_note(&home, "codex-b").unwrap().unwrap_or_default();
        assert!(!in_pm.contains("组长"), "{in_pm}");
        assert_eq!(other_lead(&home, "codex-b"), None);
        std::fs::write(home.join("tasks.json"), tasks(r#","agent_order":{"t-1":["kimi-c"]}"#)).unwrap();
        // The lead's note is queued under an id the inbox takes, whatever the joining conversation is called;
        // a lead that is busy is not offered one.
        let mut lead = agent(Status::Idle);
        lead.name = "claude-a".into();
        lead.session_id = Some("s-1".into());
        queue_joined(&home, "claude-nalu-lab.com-with-a-rather-long-project-folder-name-0123456789-0123456789", &lead).unwrap();
        let queued = std::fs::read_dir(home.join("inbox").join("claude-a")).unwrap().filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "json")).count();
        assert_eq!(queued, 1);
        lead.status = Status::NeedsApproval;
        queue_joined(&home, "codex-b", &lead).unwrap();
        assert_eq!(std::fs::read_dir(home.join("inbox").join("claude-a")).unwrap().filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "json")).count(), 1);
        // A goal file that cannot be read still leaves the lead and the sign-off line in the note.
        std::fs::create_dir_all(home.join("goals").join("t-1.md")).unwrap();
        let unreadable = task_note(&home, "codex-b").unwrap().unwrap();
        assert!(unreadable.contains("暂时无法读取") && unreadable.contains("组长是 `kimi-c`") && unreadable.ends_with("检查过的工作。"), "{unreadable}");
        // A Simple task (no mode recorded, as every task before Team mode existed) has no lead: none is named at
        // start, and no lead is told when a conversation joins.
        std::fs::write(home.join("tasks.json"), tasks("").replace(r#""mode":"team","#, "")).unwrap();
        let simple = task_note(&home, "codex-b").unwrap().unwrap();
        assert!(!simple.contains("组长") && simple.ends_with("检查过的工作。"), "{simple}");
        assert_eq!(other_lead(&home, "codex-b"), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Reports back off (#393, the default for a new task): the start notes do not promise results that come back by
    /// themselves, and a conversation that joins is not announced to the lead, whose turn that note would start.
    #[test]
    fn with_reports_off_the_lead_is_not_told_who_joined_and_no_note_promises_reports() {
        let home = crate::test_common::test_dir::root().join(format!("shifu-quiet-join-{}-{}", std::process::id(), now_secs()));
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(home.join("agents")).unwrap();
        for member in ["claude-a", "codex-b"] {
            std::fs::write(home.join("agents").join(format!("{member}.json")), "{}").unwrap();
        }
        let tasks = |quiet: &str| format!(r#"{{"tasks":[{{"id":"t-1","name":"t","project":"/w","mode":"team","agents":["claude-a","codex-b"]{quiet}}}]}}"#);
        // A task made before #393 has no switch stored and keeps reporting back: the notes say so.
        std::fs::write(home.join("tasks.json"), tasks("")).unwrap();
        assert!(task_note(&home, "claude-a").unwrap().unwrap().contains("它们做完会自动把结果发回给你"));
        assert!(task_note(&home, "codex-b").unwrap().unwrap().contains("最后一段话会自动发回给它"));
        // A new task, quiet: neither note promises it.
        std::fs::write(home.join("tasks.json"), tasks(r#","quiet_reports":true"#)).unwrap();
        let lead = task_note(&home, "claude-a").unwrap().unwrap();
        assert!(lead.contains("你是这个任务的组长") && lead.contains("没开自动汇报") && !lead.contains("自动把结果发回给你"), "{lead}");
        let helper = task_note(&home, "codex-b").unwrap().unwrap();
        assert!(helper.contains("组长是 `claude-a`") && helper.contains("没开自动汇报") && !helper.contains("自动发回给它"), "{helper}");
        // The join: nothing is queued for the lead, whatever its state. `tell_lead_joined` returns before it would
        // load the lead's record, which in a test is not under this home.
        tell_lead_joined(&home, "codex-b").unwrap();
        assert!(!home.join("inbox").join("claude-a").exists());
        // An unreadable switch counts as off too, as for the reports themselves.
        std::fs::write(home.join("tasks.json"), tasks(r#","quiet_reports":"yes""#)).unwrap();
        tell_lead_joined(&home, "codex-b").unwrap();
        assert!(!home.join("inbox").join("claude-a").exists());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn only_a_turn_marks_the_agent_prompted_and_nothing_takes_it_back() {
        let fresh = Agent { prompted: Some(false), ..agent(Status::Starting) };
        // opencode's startup hook names no session and makes it idle: still no turn.
        let started = apply_event(&fresh, "SessionStart", &HookInput::default(), 2);
        assert_eq!((started.status, started.prompted), (Status::Idle, Some(false)));
        let ended = apply_event(&started, "SessionEnd", &HookInput::default(), 3);
        assert_eq!(ended.prompted, Some(false));
        for event in TURN_EVENTS {
            assert_eq!(apply_event(&fresh, event, &HookInput::default(), 2).prompted, Some(true), "{event}");
        }
        // An ID-less prompt, then a startup and an end: it keeps its turn.
        let mut later = apply_event(&fresh, "UserPromptSubmit", &HookInput::default(), 2);
        for event in ["SessionStart", "SessionEnd", "Notification"] {
            later = apply_event(&later, event, &HookInput::default(), 3);
            assert_eq!(later.prompted, Some(true), "{event}");
        }
        // A native resume of a named conversation has history even before a new prompt; a plain startup does not.
        let input = |source: &str, id: Option<&str>| HookInput { source: Some(source.into()), session_id: id.map(Into::into), ..Default::default() };
        let picked = apply_event(&fresh, "SessionStart", &input("resume", Some("old-conversation")), 2);
        assert_eq!((picked.prompted, picked.session_id.as_deref()), (Some(true), Some("old-conversation")));
        assert_eq!(apply_event(&fresh, "SessionStart", &input("compact", Some("c")), 2).prompted, Some(true));
        // Pi's /fork starts a session that carries the history over.
        assert_eq!(apply_event(&fresh, "SessionStart", &input("fork", Some("/s/forked.jsonl")), 2).prompted, Some(true));
        assert_eq!(apply_event(&fresh, "SessionStart", &input("new", Some("/s/new.jsonl")), 2).prompted, Some(false));
        assert_eq!(apply_event(&fresh, "SessionStart", &input("resume", None), 2).prompted, Some(false));
        assert_eq!(apply_event(&fresh, "SessionStart", &input("startup", Some("new")), 2).prompted, Some(false));
        // A record from before the field gains it from its next turn only.
        assert_eq!(apply_event(&agent(Status::Idle), "SessionStart", &HookInput::default(), 2).prompted, None);
    }

    #[test]
    fn only_a_finished_turn_is_marked_done() {
        let step = |a: &Agent, event: &str, raw: &str| apply_event(a, event, &parse_input(raw), 200);
        let ask = r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Which?"}]}}"#;
        let asked = step(&agent(Status::Running), "PreToolUse", ask);
        assert_eq!((asked.status, asked.turn_done), (Status::NeedsReply, false), "an open question is no finished turn");
        let prompted = step(&agent(Status::Running), "PermissionRequest", ask);
        assert_eq!((prompted.status, prompted.turn_done), (Status::NeedsReply, false));
        let done = step(&step(&asked, "PostToolUse", ask), "Stop", r#"{"session_id":"s","last_assistant_message":"Done."}"#);
        assert_eq!((done.status, done.turn_done), (Status::NeedsReply, true));
        // Kimi's failed turn is over; Claude's says nothing of what may still run in the background.
        for (kind, done) in [(Kind::Kimi, true), (Kind::Claude, false)] {
            assert_eq!(step(&Agent { kind, ..agent(Status::Running) }, "StopFailure", r#"{"session_id":"s"}"#).turn_done, done, "{kind:?}");
        }
        // A sub-agent's Stop is not the conversation's; anything after a finished turn clears the mark until the next.
        assert!(!step(&agent(Status::Running), "Stop", r#"{"session_id":"s","agent_id":"sub-1"}"#).turn_done);
        assert!(!step(&done, "PostToolUse", r#"{"session_id":"s","tool_name":"Bash","agent_id":"sub-1"}"#).turn_done);
        assert!(!step(&done, "Notification", "{}").turn_done);
        assert!(!step(&done, "UserPromptSubmit", "{}").turn_done);
        assert!(!step(&agent(Status::Running), "Interrupt", "{}").turn_done, "an interrupted turn did not finish");
        // Antigravity's Stop while its background tasks still run is no finished turn either.
        assert!(!step(&agent(Status::Running), "Stop", r#"{"session_id":"s","fullyIdle":false}"#).turn_done);
    }

    /// The person has answered nothing when a conversation ends: its question stays until a turn begins (#636).
    #[test]
    fn an_end_keeps_the_question_it_ended_on_and_nothing_else() {
        let step = |a: &Agent, event: &str, raw: &str| apply_event(a, event, &parse_input(raw), 200);
        let end = r#"{"session_id":"s"}"#;
        let running = Agent { session_id: Some("s".into()), ..agent(Status::Running) };
        let asked = step(&running, "Stop", r#"{"session_id":"s","last_assistant_message":"All green.\n\nMerge?"}"#);
        let ended = step(&asked, "SessionEnd", end);
        assert_eq!((ended.status, ended.waiting_for.as_deref(), ended.turn_done, ended.asks_person()), (Status::Exited, Some("Merge?"), false, true));
        // Also when the end is reported after the sleep was recorded, and in a record from before waits had ids.
        assert!(step(&Agent { asleep: true, ..ended.clone() }, "SessionEnd", end).asks_person());
        assert!(step(&Agent { wait: Default::default(), ..asked }, "SessionEnd", end).asks_person());
        assert_eq!(step(&ended, "SessionStart", r#"{"session_id":"s","source":"resume"}"#).waiting_for, None);
        assert_eq!(step(&ended, "UserPromptSubmit", end).waiting_for, None);
        // A turn that finished and asked nothing says so; one cut off says nothing.
        let waits = step(&running, "Stop", r#"{"session_id":"s","last_assistant_message":"Done."}"#);
        let done = step(&waits, "SessionEnd", end);
        assert_eq!((done.waiting_for.as_deref(), done.asks_person()), (Some(""), false));
        assert_eq!(step(&done, "SessionStart", r#"{"session_id":"s","source":"resume"}"#).waiting_for, None);
        // Neither line goes with what is told of it afterwards. A sub-agent's end is not the conversation's.
        for (event, raw) in [("SessionEnd", end), ("PostToolUse", r#"{"session_id":"s","tool_name":"Bash","agent_id":"sub-1"}"#)] {
            assert_eq!((step(&done, event, raw).waiting_for.as_deref(), step(&ended, event, raw).waiting_for.as_deref()), (Some(""), Some("Merge?")), "{event}");
        }
        assert_eq!(step(&waits, "SessionEnd", r#"{"agent_id":"sub-1"}"#).waiting_for.as_deref(), Some("Done."));
        assert_eq!(step(&running, "SessionEnd", end).waiting_for, None);
        assert_eq!(step(&step(&running, "PermissionRequest", r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"ls"}}"#), "SessionEnd", end).waiting_for, None);
    }

    /// What Claude Code 2.1.357 sent when the API answered 429, with a background shell of that turn still running
    /// (2026-12-23, ids shortened): the error in place of a reply, and no `background_tasks`.
    const STOP_FAILURE: &str = r#"{"session_id":"s","transcript_path":"/t/s.jsonl","cwd":"/w","effort":{"level":"medium"},"model":"claude-opus-5-6","context_window":{"context_window_size":1000000},"hook_event_name":"StopFailure","error":"rate_limit","last_assistant_message":"API Error: Request rejected (429) · This request would exceed your account's rate limit. Please try again later."}"#;

    #[test]
    fn a_claude_turn_that_failed_waits_and_says_why() {
        let step = |a: &Agent, event: &str, raw: &str| apply_event(a, event, &parse_input(raw), 200);
        let earlier = step(&agent(Status::Running), "Stop", r#"{"session_id":"s","last_assistant_message":"Merged."}"#);
        let working = step(&step(&earlier, "UserPromptSubmit", r#"{"session_id":"s"}"#), "PostToolUse", r#"{"session_id":"s","tool_name":"Bash"}"#);
        assert_eq!((working.status, working.last_message.as_deref()), (Status::Running, Some("Merged.")));
        assert_eq!((earlier.silent, working.silent), (false, true), "a new turn has said nothing yet");
        let failed = step(&working, "StopFailure", STOP_FAILURE);
        let why = "API Error: Request rejected (429) · This request would exceed your account's rate limit. Please try again later.";
        assert_eq!((failed.status, failed.waiting_for.as_deref(), failed.last_message.as_deref()), (Status::NeedsReply, Some(why), Some(why)));
        assert!(!failed.turn_done, "the idle sleep would end its background shell");
        assert!(!failed.silent, "what went wrong is its word");
        // It goes on when it is told to, or when it does by itself.
        assert_eq!(step(&failed, "UserPromptSubmit", r#"{"session_id":"s"}"#).status, Status::Running);
        assert_eq!(step(&failed, "PreToolUse", r#"{"session_id":"s","tool_name":"Bash"}"#).status, Status::Running);
        // Woken by a background job, with no prompt event, it can fail at once: that is news, not the wait the person
        // may have read or let rest. The same failure told again is not.
        let woken = step(&earlier, "StopFailure", STOP_FAILURE);
        let id = |a: &Agent| a.wait.current.as_ref().unwrap().id.clone();
        assert_eq!((woken.status, woken.waiting_for.as_deref()), (Status::NeedsReply, Some(why)));
        assert_ne!(id(&woken), id(&earlier));
        assert_eq!(id(&step(&woken, "StopFailure", STOP_FAILURE)), id(&woken));
        // A sub-agent's failure is not the conversation's.
        let sub = step(&working, "StopFailure", &STOP_FAILURE.replacen('{', r#"{"agent_id":"sub-1","#, 1));
        assert_eq!((sub.status, sub.last_message.as_deref(), sub.silent), (Status::Running, Some("Merged."), true));
        // One without the text (Kimi's) keeps what was there.
        let kimis = r#"{"session_id":"s","error_type":"rate_limit"}"#;
        let silent = step(&Agent { kind: Kind::Kimi, ..working.clone() }, "StopFailure", kimis);
        assert_eq!((silent.status, silent.waiting_for.as_deref(), silent.last_message.as_deref()), (Status::NeedsReply, None, Some("Merged.")));
        // And says that these are not the words of the turn that failed, also when no prompt began it.
        let at_work = step(&Agent { kind: Kind::Kimi, ..earlier.clone() }, "PreToolUse", r#"{"session_id":"s","tool_name":"Bash"}"#);
        assert_eq!([silent.silent, at_work.silent, step(&at_work, "StopFailure", kimis).silent, step(&at_work, "Interrupt", kimis).silent], [true, false, true, true]);
        // A stop told after the reply takes nothing back, also in a record from before waits had ids.
        let legacy = Agent { wait: Default::default(), ..earlier.clone() };
        assert_eq!([step(&earlier, "Interrupt", kimis).silent, step(&legacy, "Interrupt", kimis).silent], [false, false]);
        // One that ends a question tool's turn: that turn said nothing.
        let menu = step(&working, "PreToolUse", r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Which?"}]}}"#);
        assert_eq!((menu.status, step(&Agent { silent: false, ..menu.clone() }, "Interrupt", kimis).silent), (Status::NeedsReply, true));
    }

    /// Claude's Stop with work still coming, as Claude's hooks docs give it (Stop input, 2026-12-22): one shell task in
    /// flight and one recurring cron.
    const STOP_WITH_PENDING_WORK: &str = r#"{"session_id":"abc123","transcript_path":"~/.claude/projects/.../00893aaf-19fa-41d2-8238-13269b9b3ca0.jsonl","cwd":"/Users/...","permission_mode":"default","hook_event_name":"Stop","stop_hook_active":true,"last_assistant_message":"I've completed the refactoring. Here's a summary...","background_tasks":[{"id":"task-001","type":"shell","status":"running","description":"tail logs","command":"tail -f /var/log/syslog"}],"session_crons":[{"id":"cron-001","schedule":"0 9 * * 1-5","recurring":true,"prompt":"check the build"}]}"#;

    /// `STOP_WITH_PENDING_WORK` with its arrays as given (`null` leaves one out).
    fn stop_with(tasks: &str, crons: &str) -> String {
        let mut v: Value = serde_json::from_str(STOP_WITH_PENDING_WORK).unwrap();
        for (key, value) in [("background_tasks", tasks), ("session_crons", crons)] {
            match serde_json::from_str::<Value>(value).unwrap() {
                Value::Null => { v.as_object_mut().unwrap().remove(key); }
                value => v[key] = value,
            }
        }
        v.to_string()
    }

    /// Background tasks in flight or wakeups scheduled at a Stop (#529) are recorded as pending work, which idle sleep
    /// reads; the Stop is still a finished turn for everything else (status, wait, reply, report back, answer buttons).
    #[test]
    fn a_stop_with_work_still_coming_records_it_and_still_finishes_the_turn() {
        let step = |a: &Agent, event: &str, raw: &str| apply_event(a, event, &parse_input(raw), 200);
        let running = Agent { session_id: Some("abc123".into()), ..agent(Status::Running) };
        let tasks = r#"[{"id":"task-001","type":"shell","status":"running","description":"tail logs","command":"tail -f /var/log/syslog"}]"#;
        let crons = r#"[{"id":"cron-001","schedule":"0 9 * * 1-5","recurring":true,"prompt":"check the build"}]"#;
        for (tasks, crons, pending) in [
            (tasks, crons, true),
            (tasks, "[]", true),
            (r#"[{"id":"a1","type":"subagent","status":"running","description":"review","agent_type":"Explore"}]"#, "[]", true),
            ("[]", crons, true),
            ("[]", r#"[{"id":"w1","schedule":"30 14 22 12 *","recurring":false,"prompt":"look again"}]"#, true),
            ("[]", "[]", false),
            // An older Claude sends neither; anything that is not an array says nothing either.
            ("null", "null", false),
            (r#""running""#, "{}", false),
        ] {
            let raw = stop_with(tasks, crons);
            assert_eq!(parse_input(&raw).pending_work, pending, "{tasks} {crons}");
            let done = step(&running, "Stop", &raw);
            assert_eq!((done.status, done.turn_done, done.pending_work), (Status::NeedsReply, true, pending), "{tasks} {crons}");
            assert_eq!(done.wait.current.as_ref().map(|w| w.kind), Some(WaitKind::TurnDone), "{tasks} {crons}");
            assert_eq!(done.last_message.as_deref(), Some("I've completed the refactoring. Here's a summary..."));
        }
        // Antigravity's `fullyIdle` is read as before, and says nothing about pending work.
        let busy = parse_input(r#"{"conversationId":"c","fullyIdle":false}"#);
        assert_eq!((busy.background_work, busy.pending_work), (true, false));

        let waiting = step(&running, "Stop", STOP_WITH_PENDING_WORK);
        assert!(waiting.pending_work);
        // A sub-agent's events, its own Stop included, and a turn ending on an error leave it as it was.
        assert!(step(&waiting, "PostToolUse", r#"{"session_id":"abc123","tool_name":"Bash","agent_id":"sub-1"}"#).pending_work);
        assert!(step(&waiting, "Stop", &format!(r#"{{"agent_id":"sub-1",{}"#, &stop_with("[]", "[]")[1..])).pending_work);
        assert!(step(&waiting, "StopFailure", r#"{"session_id":"abc123","error":"rate_limit"}"#).pending_work);
        assert!(!step(&step(&running, "Stop", &stop_with("[]", "[]")), "StopFailure", r#"{"session_id":"abc123"}"#).pending_work);
        // Its next Stop that reports nothing pending clears it, and so does the start of a new turn: the background
        // task's own notification turn, or the person's next prompt.
        assert!(!step(&waiting, "Stop", &stop_with("[]", "[]")).pending_work);
        assert!(!step(&waiting, "Stop", &stop_with("null", "null")).pending_work);
        for event in ["UserPromptSubmit", "PreInvocation"] {
            assert!(!step(&waiting, event, r#"{"session_id":"abc123","prompt":"go on"}"#).pending_work, "{event}");
        }
        // Never written for a record with nothing pending: records stay as they were.
        let plain = step(&running, "Stop", &stop_with("[]", "[]"));
        assert!(!serde_json::to_string(&plain).unwrap().contains("pending_work"));
        assert!(serde_json::to_string(&waiting).unwrap().contains(r#""pending_work":true"#));
    }

    #[test]
    fn opencode_and_pi_hooks_touch_only_their_own_records() {
        let none = HookInput::default();
        let mut a = agent(Status::Running);
        for kind in ["opencode", "pi", "antigravity", "stepfun", "qwen"] {
            assert!(foreign_caller(kind, &a, &none), "{kind} must not touch a Claude record");
        }
        assert!(!foreign_caller("claude", &a, &none));
        a.kind = Kind::OpenCode;
        assert!(!foreign_caller("opencode", &a, &none));
        assert!(foreign_caller("pi", &a, &none));
        a.kind = Kind::Pi;
        assert!(!foreign_caller("pi", &a, &none));
        assert!(foreign_caller("opencode", &a, &none));
        a.kind = Kind::Qwen;
        assert!(!foreign_caller("qwen", &a, &none));
        assert!(foreign_caller("qwen", &a, &HookInput { from_sub_agent: true, ..HookInput::default() }));
    }

    /// What Shifu's opencode plugin and Pi extension send (integrations/*/shifu-status.*), through the usual rules.
    #[test]
    fn opencode_plugin_events_walk_start_run_done_ask_and_approval() {
        let mut a = agent(Status::Starting);
        a.kind = Kind::OpenCode;
        let step = |a: &Agent, event: &str, raw: &str| apply_event(a, event, &parse_input(raw), 200);
        let a1 = step(&a, "SessionStart", "{}");
        assert_eq!(a1.status, Status::Idle);
        let a2 = step(&a1, "SessionStart", r#"{"session_id":"ses_1","source":"startup"}"#);
        assert_eq!((a2.status, a2.session_id.as_deref()), (Status::Idle, Some("ses_1")));
        let a3 = step(&a2, "UserPromptSubmit", r#"{"session_id":"ses_1"}"#);
        assert_eq!(a3.status, Status::Running);
        let a4 = step(&a3, "PermissionRequest", r#"{"session_id":"ses_1","tool_name":"bash","tool_input":{"command":"echo shifu-mock"}}"#);
        assert_eq!((a4.status, a4.waiting_for.as_deref()), (Status::NeedsApproval, Some("bash：echo shifu-mock")));
        let a5 = step(&a4, "PermissionResult", r#"{"session_id":"ses_1","tool_name":"permission"}"#);
        assert_eq!(a5.status, Status::Running);
        let a6 = step(&a5, "Stop", r#"{"session_id":"ses_1","last_assistant_message":"I can do either.\n\nWhich option do you prefer?"}"#);
        assert_eq!(a6.status, Status::NeedsReply);
        assert_eq!(a6.waiting_for.as_deref(), Some("Which option do you prefer?"));
        let q = step(&a3, "PreToolUse", r#"{"session_id":"ses_1","tool_name":"ask_question","tool_input":{"questions":[{"question":"Which file?"}]}}"#);
        assert_eq!((q.status, q.waiting_for.as_deref()), (Status::NeedsReply, Some("Which file?")));
        assert_eq!(step(&q, "PostToolUse", r#"{"tool_name":"ask_question"}"#).status, Status::Running);
        assert_eq!(step(&a3, "Interrupt", r#"{"session_id":"ses_1"}"#).status, Status::NeedsReply);
    }

    #[test]
    fn pi_extension_reports_the_session_file_as_the_id() {
        let mut a = agent(Status::Starting);
        a.kind = Kind::Pi;
        let file = "/Users/x/.pi/agent/sessions/--w--/2026-11-23T10-00-00_abc.jsonl";
        let started = apply_event(&a, "SessionStart", &parse_input(&format!(r#"{{"session_id":"{file}"}}"#)), 1);
        assert_eq!((started.status, started.session_id.as_deref()), (Status::Idle, Some(file)));
        let done = apply_event(&started, "Stop", &parse_input(&format!(r#"{{"session_id":"{file}","last_assistant_message":"Done."}}"#)), 2);
        assert_eq!((done.status, done.last_message.as_deref()), (Status::NeedsReply, Some("Done.")));
    }

    #[test]
    fn parse_input_reads_fields() {
        let i = parse_input(r#"{"tool_name":"Bash","session_id":"abc","last_assistant_message":"好了","x":1}"#);
        assert_eq!(i.tool_name.as_deref(), Some("Bash"));
        assert_eq!(i.session_id.as_deref(), Some("abc"));
        assert_eq!(i.last_message.as_deref(), Some("好了"));
        assert_eq!(parse_input(""), HookInput::default());
        assert_eq!(parse_input("not json"), HookInput::default());
        assert_eq!(parse_input(r#"{"tool_name":5}"#), HookInput::default());
    }

    #[test]
    fn since_changes_only_with_status() {
        let a = agent(Status::Running);
        let same = apply_event(&a, "PreToolUse", &HookInput::default(), 500);
        assert_eq!(same.status_since, 100);
        let changed = apply_event(&a, "Stop", &HookInput::default(), 500);
        assert_eq!(changed.status, Status::NeedsReply);
        assert_eq!(changed.status_since, 500);
        assert_eq!(a.status_since, 100, "原值不被改");
    }

    #[test]
    fn stop_records_last_message_truncated_to_300_chars() {
        let long: String = "字".repeat(400);
        let input = HookInput { last_message: Some(long), ..Default::default() };
        let out = apply_event(&agent(Status::Running), "Stop", &input, 5);
        assert_eq!(out.last_message.as_ref().unwrap().chars().count(), 300);
        let other = apply_event(&agent(Status::Running), "UserPromptSubmit", &input, 5);
        assert_eq!(other.last_message, None);
    }

    #[test]
    fn a_waiting_agent_records_what_it_waits_for() {
        let asks = parse_input(r#"{"tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"用哪个数据库？"},{"question":"要不要迁移？"}]}}"#);
        let asked = apply_event(&agent(Status::Running), "PreToolUse", &asks, 5);
        assert_eq!(asked.waiting_for.as_deref(), Some("共 2 问：用哪个数据库？"));
        let answered = apply_event(&asked, "PostToolUse", &asks, 6);
        assert_eq!((answered.status, answered.waiting_for), (Status::Running, None));

        let shell = parse_input(r#"{"tool_name":"Bash","tool_input":{"command":"npm publish \\\n  --tag next"}}"#);
        let approval = apply_event(&agent(Status::Running), "PermissionRequest", &shell, 5);
        assert_eq!(approval.waiting_for.as_deref(), Some("Bash：npm publish \\"));
        let edit = parse_input(r#"{"tool_name":"Edit","tool_input":{"file_path":"/repo/app/config.toml"}}"#);
        assert_eq!(apply_event(&agent(Status::Running), "PermissionRequest", &edit, 5).waiting_for.as_deref(), Some("Edit：config.toml"));
        let codex = parse_input(r#"{"tool_name":"shell","tool_input":{"command":["bash","-lc","git push"]}}"#);
        assert_eq!(apply_event(&agent(Status::Running), "PermissionRequest", &codex, 5).waiting_for.as_deref(), Some("shell：bash -lc git push"));
        let bare = parse_input(r#"{"tool_name":"Bash"}"#);
        assert_eq!(apply_event(&agent(Status::Running), "PermissionRequest", &bare, 5).waiting_for.as_deref(), Some("Bash"));
        // A long command is cut at its end.
        let long = parse_input(&format!(r#"{{"tool_name":"Bash","tool_input":{{"command":"echo {}"}}}}"#, "x".repeat(300)));
        assert_eq!(apply_event(&agent(Status::Running), "PermissionRequest", &long, 5).waiting_for, Some(format!("Bash：echo {}", "x".repeat(195))));
        assert_eq!(apply_event(&approval, "PostToolUse", &shell, 6).waiting_for, None);
    }

    #[test]
    fn quoted_examples_and_explicit_question_tools_keep_their_context() {
        let reply = format!("{}\n可以这样问管理员：\n“设备 A 的使用编号是多少？”", "说明。".repeat(200));
        let input = HookInput { last_message: Some(reply), ..HookInput::default() };
        let stopped = apply_event(&agent(Status::Running), "Stop", &input, 5);
        assert_eq!(stopped.status, Status::NeedsReply);
        assert_eq!(stopped.waiting_for.as_deref(), Some("“设备 A 的使用编号是多少？”"));
        let input = HookInput { tool_name: Some("AskUserQuestion".into()), tool_detail: Some("“设备 A 的编号是多少？”".into()), ..HookInput::default() };
        let asked = apply_event(&agent(Status::Running), "PreToolUse", &input, 5);
        assert_eq!(asked.status, Status::NeedsReply);
        assert_eq!(asked.waiting_for.as_deref(), Some("请回答“设备 A 的编号是多少？”"));
        let input = HookInput { tool_detail: Some("共 2 问：“编号是多少？”".into()), ..input };
        let asked = apply_event(&agent(Status::Running), "PreToolUse", &input, 5);
        assert_eq!(asked.waiting_for.as_deref(), Some("请回答共 2 问：“编号是多少？”"));
    }

    #[test]
    fn a_finished_turn_keeps_its_closing_line_even_when_the_reply_is_long() {
        let reply = format!("{}\n\n- 改好了三处\n\n**要我现在合并吗？**\n", "前文。".repeat(200));
        let input = HookInput { last_message: Some(reply), ..Default::default() };
        let stopped = apply_event(&agent(Status::Running), "Stop", &input, 5);
        assert_eq!(stopped.waiting_for.as_deref(), Some("要我现在合并吗？"));
        let list = HookInput { last_message: Some("做完了：\n1. 第一步\n> - `cargo test` 通过".into()), ..Default::default() };
        assert_eq!(apply_event(&agent(Status::Running), "Stop", &list, 5).waiting_for.as_deref(), Some("cargo test 通过"));
        // Only a mark with a space after it is Markdown: a sign, a flag, an issue number, a name keep their characters.
        for (line, kept) in [("-17% vs. yesterday", "-17% vs. yesterday"), ("--dry-run is on", "--dry-run is on"), ("#587 is ready", "#587 is ready"),
            (">=90% coverage", ">=90% coverage"), ("`__init__.py` is gone", "__init__.py is gone"), ("- -17%", "-17%"), ("> 90% done", "90% done"),
            (">Ready", "Ready"), ("### Ready", "Ready"), (">- **Ready**", "Ready"), ("Ready\n\n* * *\n---", "Ready"),
            // "__" as in app/src/tasks.test.ts.
            ("Proceed?\n\n__Sources:__\n[one](https://example.com)", "Proceed?"), ("- __Next step:__ proceed?", "Next step: proceed?"),
            ("__init__.py and `__main__` are gone", "__init__.py and __main__ are gone"), ("See __one__, (__two words__) and __**three**__.", "See __one__, (two words) and three."),
            ("请看__来源：__第 2 条", "请看来源：第 2 条"), ("a__b c__d", "a__b c__d"), ("__ spaced __", "__ spaced __"), ("one __open and __two", "one __open and __two"),
            ("___x y___", "_x y_"), ("____", "____")] {
            assert_eq!(closing_line(line).as_deref(), Some(kept), "{line}");
        }
        // A long line is kept whole, its beginning and its end; one longer than any real one keeps its end.
        let kept = |line: String| apply_event(&agent(Status::Running), "Stop", &HookInput { last_message: Some(line), ..Default::default() }, 5).waiting_for.unwrap();
        for line in [format!("开头{}结尾？", "长".repeat(400)), format!("Built {}", "x ".repeat(490) + "it.")] {
            assert_eq!(kept(line.clone()), line);
        }
        let over = kept(format!("{}结尾？", "长".repeat(1200)));
        assert!(over.chars().count() == 1000 && over.ends_with("长结尾？"), "{over}");
        // So is a question that is only a link, which is no closing line.
        let link = format!("https://example.com/{}", "a".repeat(300));
        assert_eq!((closing_line(&link), asked_line(&link)), (None, Some(link.clone())));
        let fenced = HookInput { last_message: Some("装好了，重启后生效。\n\n要看的话跑这条：\n```sh\nopen -a Preview '/tmp/a.pdf'\n```\n---\n".into()), ..Default::default() };
        assert_eq!(apply_event(&agent(Status::Running), "Stop", &fenced, 5).waiting_for.as_deref(), Some("装好了，重启后生效。"));
        // Replies often end on citations, sources or file paths; the closing line is the sentence before them.
        let closing = |reply: &str| {
            let input = HookInput { last_message: Some(reply.into()), ..Default::default() };
            apply_event(&agent(Status::Running), "Stop", &input, 5).waiting_for
        };
        assert_eq!(
            closing("表格已更新，当前 4/5 位。\n\n::codex-file-citation{path=\"/Users/example/out/进度.xlsx\" artifact_kind=\"workbook\"}").as_deref(),
            Some("表格已更新，当前 4/5 位。")
        );
        assert_eq!(
            closing("数据都核过了，要继续写第二节吗？\n\nSources:\n- [月活（某站）](https://example.com/a)\n- https://example.com/b").as_deref(),
            Some("数据都核过了，要继续写第二节吗？")
        );
        assert_eq!(closing("对照写好了，先看结论一节。\n\n文件在这里：\n/Users/example/项目/对照与借鉴.md\n~/notes/b.md").as_deref(), Some("对照写好了，先看结论一节。"));
        assert_eq!(closing("见 [设计稿](https://example.com/d) 和 /tmp/a.png 两处").as_deref(), Some("见 [设计稿](https://example.com/d) 和 /tmp/a.png 两处"));
        assert_eq!(closing("来源：\n- https://example.com/a"), None);
        let version = HookInput { last_message: Some("3.2 版已发布".into()), ..Default::default() };
        assert_eq!(apply_event(&agent(Status::Running), "Stop", &version, 5).waiting_for.as_deref(), Some("3.2 版已发布"));
        // The next prompt, a sub-agent's events and background work leave nothing stale behind.
        assert_eq!(apply_event(&stopped, "UserPromptSubmit", &HookInput::default(), 6).waiting_for, None);
        let sub = parse_input(r#"{"tool_name":"Bash","agent_id":"a80d08fb6413ebdaf"}"#);
        assert_eq!(apply_event(&stopped, "PostToolUse", &sub, 6).waiting_for.as_deref(), Some("要我现在合并吗？"));
        let busy = HookInput { last_message: Some("还在跑".into()), background_work: true, ..Default::default() };
        assert_eq!(apply_event(&agent(Status::Running), "Stop", &busy, 5).waiting_for, None);
        assert_eq!(apply_event(&agent(Status::Running), "Stop", &HookInput::default(), 5).waiting_for, None);
    }

    #[test]
    fn a_turn_that_ends_on_its_question_to_the_person_waits_on_that_question() {
        // #459: Codex's Stop sends `last_assistant_message: null` when the turn ends on `shifu ask --you` itself.
        let mut before = agent(Status::Running);
        before.session_id = Some("s".into());
        before.last_message = Some("The previous turn's reply.".into());
        let silent = r#"{"session_id":"s","turn_id":"t1","last_assistant_message":null}"#;
        let asked = HookInput { asked_you: Some("Smoke test:\nwhich color?".into()), ..parse_input(silent) };
        let stopped = apply_event(&before, "Stop", &asked, 5);
        assert_eq!((stopped.waiting_for.as_deref(), stopped.last_message.as_deref(), stopped.silent), (Some("which color?"), Some("The previous turn's reply."), true));
        assert_eq!(wait_of(&stopped).0, WaitKind::TurnQuestion);
        // Without a question asked this turn, a silent Stop still waits on nothing it can name.
        let plain = apply_event(&before, "Stop", &parse_input(silent), 5);
        assert_eq!((plain.waiting_for, plain.last_message.as_deref(), plain.silent), (None, Some("The previous turn's reply."), true));
        // A closing message of its own is still what the turn waits on.
        let said = HookInput { last_message: Some("Asked you which color.".into()), asked_you: Some("which color?".into()), ..parse_input(silent) };
        assert_eq!(apply_event(&before, "Stop", &said, 5).waiting_for.as_deref(), Some("Asked you which color."));
        // A question with no line that says something is shown on one line.
        let odd = HookInput { asked_you: Some("Pick one:".into()), ..parse_input(silent) };
        assert_eq!(apply_event(&before, "Stop", &odd, 5).waiting_for.as_deref(), Some("Pick one:"));
        // Only for a Stop of the session the record is in, while that turn works.
        let question = || Some("Which color?".to_string());
        let stop = parse_input(silent);
        assert_eq!(turn_question(&before, &stop, question()).as_deref(), Some("Which color?"));
        let mut moved_on = agent(Status::Running);
        moved_on.session_id = Some("s-new".into());
        assert_eq!(turn_question(&moved_on, &stop, question()), None, "a late Stop of a session it has left");
        let ended = Agent { status: Status::NeedsReply, ..before.clone() };
        assert_eq!(turn_question(&ended, &stop, question()), None, "the turn already ended");
        assert_eq!(turn_question(&before, &parse_input(r#"{"last_assistant_message":null}"#), question()), None);
        // A sub-agent's Stop is not the conversation's turn.
        let sub = HookInput { from_sub_agent: true, sub_agent: Some("sub-1".into()), ..asked };
        assert_eq!(apply_event(&before, "Stop", &sub, 5).waiting_for, None);
    }

    #[test]
    fn only_a_prompt_the_person_wrote_counts_as_theirs() {
        use crate::inbox::{self, SentAs};
        use serde_json::json;
        let home = crate::test_common::test_dir::root().join(format!("by-person-{}", std::process::id()));
        std::fs::create_dir_all(home.join("agents")).unwrap();
        let a = Agent { session_id: Some("s".into()), ..agent(Status::Running) };
        std::fs::write(home.join("agents/claude-p.json"), serde_json::to_vec(&a).unwrap()).unwrap();
        let begun = |agent: &Agent, hook: &Value| begun_by(&home, agent, &parse_input(&hook.to_string()));
        let theirs = |hook: Value| by_person(Some(begun(&a, &hook)));
        // Claude Code's own prompts, by the source its hook names, and a finished background task's notice from a build
        // that names none.
        for source in ["system", "loop_wakeup", "schedule_wakeup", "poll_event"] {
            assert_eq!(begun(&a, &json!({"prompt": "go on", "source": source})), By::Program, "{source}");
        }
        assert!(!theirs(json!({"prompt": "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>"})));
        // Typed, and whatever cannot be told: no source, one not known here, no text (StepFun, Pi, opencode).
        for hook in [json!({"prompt": "yes"}), json!({"prompt": "yes", "source": "user"}), json!({"prompt": "yes", "source": "sdk"}),
            json!({"prompt": "yes", "source": "another"}), json!({}), json!({"prompt": "what is <task-notification>?"}),
            json!({"prompt": "<task-notification> is what I pasted", "source": "user"})] {
            assert!(theirs(hook.clone()), "{hook}");
        }
        // Both are Claude Code's own signs: anywhere else, somebody wrote them.
        let codex = Agent { kind: Kind::Codex, ..a.clone() };
        for hook in [json!({"prompt": "<task-notification>\nwhat is this?"}), json!({"prompt": "go on", "source": "system"})] {
            assert_eq!(begun(&codex, &hook), By::Person, "{hook}");
        }

        // Messages Shifu typed in: by what their queue record says.
        let row = |id: &str, phase: &str, change: &dyn Fn(&mut Value)| {
            let path = home.join(format!("inbox/claude-p/{id}.json"));
            let mut row: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            row["phase"] = phase.into();
            change(&mut row);
            std::fs::write(&path, row.to_string()).unwrap();
        };
        let sent = |id: &str, from: Option<&str>, kind: SentAs| inbox::enqueue_sent(&home, &a, id, id, from, kind, None, None).unwrap();
        let plain = |id: &str| inbox::enqueue(&home, &a, id, id, None, None).unwrap();
        sent("told", Some("codex-b"), SentAs::Tell);
        sent("asked", Some("codex-b"), SentAs::Ask);
        sent("reported", Some("codex-b"), SentAs::Report);
        // A late answer of another conversation, and Shifu's notes about a task, name no sender and no kind.
        for id in ["tell-1-2", "goal-t-1-2", "lead-1-2"] { plain(id); }
        // The person's answer to a question closes that one only: a newer one, asked before it went in, stays.
        plain("answer-ask-you-1-2-3");
        for id in ["told", "asked", "reported", "tell-1-2", "goal-t-1-2", "lead-1-2", "answer-ask-you-1-2-3"] {
            assert!(theirs(json!({"prompt": id})), "{id}: not typed in yet, so this one is not it");
            // As the hook can find it: Enter not pressed yet on record, written, seen in the transcript, or left in the box.
            for phase in ["delivering", "written", "received", "unknown"] {
                row(id, phase, &|_| ());
                // The answer is the person's all the same, but not a prompt they wrote.
                let by = if id.starts_with("answer-") { By::Answer } else if id == "asked" { By::Asker } else { By::Message };
                assert_eq!(begun(&a, &json!({"prompt": format!("{id}\n"), "source": "user"})), by, "{id} {phase}");
            }
            row(id, "received", &|row| row["hook_claimed"] = true.into());
            assert!(theirs(json!({"prompt": id})), "{id}: it began an earlier turn; the same words again are typed");
        }
        // The person's own messages: from a terminal outside Shifu, and a reply from their row.
        sent("from-outside", None, SentAs::Tell);
        plain("reply-1");
        for (id, wait) in [("from-outside", None), ("reply-1", Some("w-ab-1"))] {
            row(id, "written", &|row| row["wait_id"] = wait.into());
            assert!(theirs(json!({"prompt": id})), "{id}");
        }
        // The same words from both: cannot be told, so the person's.
        inbox::enqueue_sent(&home, &a, "both", "from-outside", Some("codex-b"), SentAs::Tell, None, None).unwrap();
        row("both", "written", &|_| ());
        assert!(theirs(json!({"prompt": "from-outside"})));
        // Told and asked in the same words: one of the two waits for the reply.
        inbox::enqueue_sent(&home, &a, "both-asked", "told", Some("codex-b"), SentAs::Ask, None, None).unwrap();
        row("both-asked", "written", &|_| ());
        row("told", "written", &|row| row["hook_claimed"] = false.into());
        assert_eq!(begun(&a, &json!({"prompt": "told"})), By::Asker);
        // Anything is the person's while the queue cannot be read.
        assert!(!theirs(json!({"prompt": "told"})));
        std::fs::write(home.join("inbox/claude-p/broken.json"), "{").unwrap();
        assert!(theirs(json!({"prompt": "told"})));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_sub_agents_tools_do_not_wake_a_session_that_waits() {
        let sub = parse_input(r#"{"tool_name":"Bash","agent_id":"a80d08fb6413ebdaf","agent_type":"general-purpose"}"#);
        assert_eq!(apply_event(&agent(Status::NeedsReply), "PostToolUse", &sub, 5).status, Status::NeedsReply);
        let own = parse_input(r#"{"tool_name":"Bash"}"#);
        assert_eq!(apply_event(&agent(Status::NeedsReply), "PostToolUse", &own, 5).status, Status::Running);
        // Kimi Code names its own agent "main" when it stops to ask (11-09: Shifu kept showing running).
        let kimi_asks = parse_input(r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","agent_id":"main"}"#);
        assert_eq!(apply_event(&agent(Status::Running), "PermissionRequest", &kimi_asks, 5).status, Status::NeedsApproval);
    }

    #[test]
    fn an_old_session_ending_after_a_new_one_started_is_ignored() {
        // Kimi Code's /new: SessionStart for the new session, then SessionEnd for the old one (11-09).
        let started = apply_event(&agent(Status::Idle), "SessionStart", &HookInput { session_id: Some("new".into()), ..Default::default() }, 5);
        let old_end = HookInput { session_id: Some("old".into()), ..Default::default() };
        let after = apply_event(&started, "SessionEnd", &old_end, 6);
        assert_eq!((after.status, after.session_id.as_deref()), (Status::Idle, Some("new")));
        let own_end = HookInput { session_id: Some("new".into()), ..Default::default() };
        assert_eq!(apply_event(&started, "SessionEnd", &own_end, 7).status, Status::Exited);
        assert_eq!(apply_event(&agent(Status::Idle), "SessionEnd", &old_end, 7).status, Status::Exited);
    }

    #[test]
    fn activity_recovers_a_false_exit_but_a_dead_pane_still_shows_exited() {
        use crate::agent::PaneInfo;
        use std::collections::HashMap;
        let mut original = agent(Status::Running);
        original.session_id = Some("same-conversation".into());
        original.label = Some("双人 IM".into());
        let ended = apply_event(&original, "SessionEnd", &HookInput::default(), 200);
        let own = parse_input(r#"{"tool_name":"exec_command","session_id":"same-conversation"}"#);
        let active = apply_event(&ended, "PostToolUse", &own, 300);
        assert_eq!(active.status, Status::Running);
        assert_eq!(active.status_since, 300);
        assert_eq!(active.session_id, original.session_id);
        assert_eq!(active.label, original.label);
        let live = HashMap::from([("%1".into(), PaneInfo { dead: false, window_id: "@1".into(), index: 0 })]);
        assert_eq!(active.effective_status(&live), Status::Running);
        let dead = HashMap::from([("%1".into(), PaneInfo { dead: true, window_id: "@1".into(), index: 0 })]);
        assert_eq!(active.effective_status(&dead), Status::Exited);
        assert_eq!(active.effective_status(&HashMap::new()), Status::Exited);
        let sub = parse_input(r#"{"tool_name":"Bash","agent_id":"child"}"#);
        assert_eq!(apply_event(&ended, "PostToolUse", &sub, 300).status, Status::Exited);
        assert_eq!(apply_event(&active, "Stop", &HookInput::default(), 400).status, Status::NeedsReply);
    }

    #[test]
    fn codex_background_thread_in_another_folder_leaves_the_conversation_alone() {
        // 11-22: Codex's memory consolidation ran in ~/.codex/memories under the conversation's SHIFU_ID; its events
        // replaced the session ID and its end marked the live conversation exited.
        let memories = parse_input(r#"{"session_id":"memory","cwd":"/Users/x/.codex/memories","hook_event_name":"SessionEnd"}"#);
        assert_eq!(memories.cwd.as_deref(), Some("/Users/x/.codex/memories"));
        assert!(foreign_thread("codex", "/tmp", &memories));
        // The conversation itself, also when macOS names the same folder through its symlink. Skipped elsewhere:
        // only macOS has /tmp as a symlink to /private/tmp, so on Linux the two are different folders.
        let own = parse_input(r#"{"session_id":"chat","cwd":"/private/tmp"}"#);
        if cfg!(target_os = "macos") {
            assert!(!foreign_thread("codex", "/tmp", &own));
        }
        assert!(!foreign_thread("codex", "/tmp", &parse_input(r#"{"session_id":"chat"}"#)));
        // Claude's hook cwd follows `cd` inside the conversation, so it says nothing about which thread it is.
        assert!(!foreign_thread("claude", "/tmp", &memories));
    }

    /// Walk one conversation through hook payloads, as `shifu hook` would apply them one after another.
    fn walk(start: &Agent, steps: &[(&str, &str)]) -> Agent {
        steps.iter().enumerate().fold(start.clone(), |a, (i, (event, raw))| apply_event(&a, event, &parse_input(raw), 200 + i as u64))
    }

    #[test]
    fn a_sub_agents_approval_request_puts_the_conversation_in_the_waiting_list() {
        // Claude Code and Codex mark a sub-agent's hooks with agent_id, PermissionRequest included (Claude's common
        // hook fields carry `agent_id`; Codex's permission-request schema lists it). The prompt still blocks on the
        // user: before, Shifu dropped the event and kept showing 运行中.
        for (kind, raw) in [
            (Kind::Claude, r#"{"session_id":"s","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"git push"},"agent_id":"a7f","agent_type":"general-purpose"}"#),
            (Kind::Codex, r#"{"session_id":"s","turn_id":"t","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"git push"},"agent_id":"a7f","agent_type":"worker"}"#),
        ] {
            let mut a = agent(Status::Running);
            a.kind = kind;
            a.session_id = Some("s".into());
            let asked = apply_event(&a, "PermissionRequest", &parse_input(raw), 5);
            assert_eq!((asked.status, asked.waiting_for.as_deref()), (Status::NeedsApproval, Some("Bash：git push")), "{kind:?}");
            // Another sub-agent's or the agent's own other tools finishing do not answer it.
            let other_sub = apply_event(&asked, "PostToolUse", &parse_input(r#"{"tool_name":"Read","tool_input":{"file_path":"/r/a"},"agent_id":"b22"}"#), 6);
            assert_eq!(other_sub.status, Status::NeedsApproval, "{kind:?}");
            // The approved command finishing in that sub-agent does.
            let done = apply_event(&other_sub, "PostToolUse", &parse_input(r#"{"tool_name":"Bash","tool_input":{"command":"git push"},"agent_id":"a7f"}"#), 7);
            assert_eq!((done.status, done.waiting_for.as_deref()), (Status::Running, None), "{kind:?}");
        }
    }

    #[test]
    fn claudes_question_tool_also_asks_for_permission_and_stays_a_question() {
        // Claude Code's AskUserQuestion answers checkPermissions with `ask`, so PermissionRequest follows its
        // PreToolUse. It was shown as 等你批准「AskUserQuestion：…」, sorted with approvals.
        let question = r#"{"tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"用哪个数据库？","options":[]}]}}"#;
        let asked = walk(&agent(Status::Running), &[("PreToolUse", question), ("PermissionRequest", question)]);
        assert_eq!((asked.status, asked.waiting_for.as_deref()), (Status::NeedsReply, Some("用哪个数据库？")));
        assert_eq!(walk(&asked, &[("PostToolUse", question)]).status, Status::Running);
    }

    #[test]
    fn a_parallel_tool_finishing_does_not_clear_another_calls_approval() {
        // Claude runs read-only tools side by side; a Read outside the project asks while another one finishes.
        let a = walk(&agent(Status::Running), &[
            ("PreToolUse", r#"{"tool_name":"Read","tool_input":{"file_path":"/repo/a.rs"}}"#),
            ("PreToolUse", r#"{"tool_name":"Read","tool_input":{"file_path":"/etc/hosts"}}"#),
            ("PermissionRequest", r#"{"tool_name":"Read","tool_input":{"file_path":"/etc/hosts"}}"#),
            ("PostToolUse", r#"{"tool_name":"Read","tool_input":{"file_path":"/repo/a.rs"}}"#),
        ]);
        assert_eq!((a.status, a.waiting_for.as_deref()), (Status::NeedsApproval, Some("Read：hosts")));
        let approved = walk(&a, &[("PostToolUse", r#"{"tool_name":"Read","tool_input":{"file_path":"/etc/hosts"}}"#)]);
        assert_eq!(approved.status, Status::Running);
        // Codex reports no PreToolUse; a parallel command finishing after the request is the same story.
        let codex = walk(&agent(Status::Running), &[
            ("PermissionRequest", r#"{"tool_name":"shell","tool_input":{"command":["bash","-lc","git push"]}}"#),
            ("PostToolUse", r#"{"tool_name":"shell","tool_input":{"command":["bash","-lc","ls"]}}"#),
        ]);
        assert_eq!(codex.status, Status::NeedsApproval);
        assert_eq!(walk(&codex, &[("PostToolUse", r#"{"tool_name":"shell","tool_input":{"command":["bash","-lc","git push"]}}"#)]).status, Status::Running);
    }

    #[test]
    fn an_approval_ends_when_its_owner_moves_on_even_without_a_result() {
        // Claude reports a failed call with PostToolUseFailure, which Shifu does not hook: the approved command
        // failed and the agent started its next tool. That next start ends the approval.
        let asked = walk(&agent(Status::Running), &[("PermissionRequest", r#"{"tool_name":"Bash","tool_input":{"command":"npm test"}}"#)]);
        let next = walk(&asked, &[("PreToolUse", r#"{"tool_name":"Edit","tool_input":{"file_path":"/r/a.rs"}}"#)]);
        assert_eq!((next.status, next.approval.as_deref(), next.waiting_for.as_deref()), (Status::Running, None, None));
        // The same call starting again (a duplicate report) changes nothing; a sub-agent starting one neither.
        assert_eq!(walk(&asked, &[("PreToolUse", r#"{"tool_name":"Bash","tool_input":{"command":"npm test"}}"#)]).status, Status::NeedsApproval);
        assert_eq!(walk(&asked, &[("PreToolUse", r#"{"tool_name":"Bash","tool_input":{"command":"ls"},"agent_id":"s1"}"#)]).status, Status::NeedsApproval);
        // Moving on to a question is a question.
        let ask = walk(&asked, &[("PreToolUse", r#"{"tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"继续吗？"}]}}"#)]);
        assert_eq!((ask.status, ask.waiting_for.as_deref()), (Status::NeedsReply, Some("继续吗？")));
    }

    #[test]
    fn a_sub_agents_approval_ends_with_that_sub_agent_or_the_turn() {
        let sub = r#"{"tool_name":"WebFetch","tool_input":{"url":"https://example.com"},"agent_id":"a7f"}"#;
        let asked = walk(&agent(Status::Running), &[("PermissionRequest", sub)]);
        assert_eq!((asked.status, asked.waiting_for.as_deref()), (Status::NeedsApproval, Some("WebFetch：https://example.com")));
        // Denied: the sub-agent carries on with something else.
        assert_eq!(walk(&asked, &[("PreToolUse", r#"{"tool_name":"Grep","tool_input":{"pattern":"x"},"agent_id":"a7f"}"#)]).status, Status::Running);
        // The agent's own tools do not answer a sub-agent's prompt, but the sub-agent's result coming back does.
        assert_eq!(walk(&asked, &[("PostToolUse", r#"{"tool_name":"Bash","tool_input":{"command":"ls"}}"#)]).status, Status::NeedsApproval);
        assert_eq!(walk(&asked, &[("PostToolUse", r#"{"tool_name":"Task","tool_input":{"prompt":"look"}}"#)]).status, Status::Running);
        // The turn ending or the user typing ends it too.
        assert_eq!(walk(&asked, &[("Stop", "{}")]).status, Status::NeedsReply);
        assert_eq!(walk(&asked, &[("UserPromptSubmit", "{}")]).status, Status::Running);
        // A sub-agent's own session (a Codex sub-agent thread) never replaces the conversation's.
        let mut named = agent(Status::Running);
        named.session_id = Some("main-session".into());
        let after = walk(&named, &[("PermissionRequest", r#"{"session_id":"sub-thread","tool_name":"Bash","agent_id":"a7f"}"#)]);
        assert_eq!(after.session_id.as_deref(), Some("main-session"));
    }

    #[test]
    fn a_record_from_an_older_shifu_keeps_the_plain_rules() {
        // Written before `approval` existed: any tool result ends the approval, as it used to.
        let mut old = agent(Status::NeedsApproval);
        old.waiting_for = Some("Bash：git push".into());
        assert_eq!(walk(&old, &[("PostToolUse", r#"{"tool_name":"Read"}"#)]).status, Status::Running);
        assert_eq!(walk(&old, &[("PreToolUse", r#"{"tool_name":"Read"}"#)]).status, Status::NeedsApproval);
        let raw = serde_json::to_string(&walk(&agent(Status::Running), &[("PermissionRequest", r#"{"tool_name":"Bash","tool_input":{"command":"git push"}}"#)])).unwrap();
        assert!(raw.contains(r#""approval":"\u001fBash\u001fgit push""#), "{raw}");
        assert!(!serde_json::to_string(&walk(&agent(Status::Running), &[("Stop", "{}")])).unwrap().contains("approval"));
    }

    #[test]
    fn session_id_recorded() {
        let input = HookInput { session_id: Some("s1".to_string()), ..Default::default() };
        assert_eq!(apply_event(&agent(Status::Starting), "SessionStart", &input, 5).session_id.as_deref(), Some("s1"));
    }

    /// The wait a record is in: its kind and id (decision queue step 1).
    fn wait_of(agent: &Agent) -> (WaitKind, Option<String>) {
        agent.wait_shown(agent.status)
    }

    #[test]
    fn each_waiting_event_records_its_kind_for_every_agent() {
        let ask = r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Which one?"}]}}"#;
        let bash = r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"git push"}}"#;
        let stop = |message: &str| format!(r#"{{"session_id":"s","last_assistant_message":"{message}"}}"#);
        for kind in [Kind::Claude, Kind::Codex, Kind::Kimi, Kind::CodeBuddy, Kind::Antigravity, Kind::OpenCode] {
            let running = Agent { kind, ..agent(Status::Running) };
            let cases: [(&str, String, WaitKind); 6] = [
                ("PermissionRequest", bash.to_string(), WaitKind::Approval),
                ("PreToolUse", r#"{"session_id":"s","tool_name":"ask_permission","tool_input":{"command":"rm x"}}"#.to_string(), WaitKind::Approval),
                ("PreToolUse", ask.to_string(), WaitKind::QuestionTool),
                ("Stop", stop("Shall I merge it?"), WaitKind::TurnQuestion),
                ("Stop", stop("Merged."), WaitKind::TurnDone),
                ("Interrupt", r#"{"session_id":"s"}"#.to_string(), WaitKind::TurnDone),
            ];
            for (event, raw, want) in cases {
                let next = apply_event(&running, event, &parse_input(&raw), 300);
                let (got, id) = wait_of(&next);
                assert_eq!(got, want, "{kind:?} {event} {raw}");
                assert!(id.is_some_and(|id| id.starts_with("w-") && id.ends_with("-1")), "{kind:?} {event}");
                assert_eq!(next.wait.current.as_ref().unwrap().event, event, "the record says which event set it");
            }
            // StopFailure too: the turn ended on an error, and it waits all the same.
            assert_eq!(wait_of(&apply_event(&running, "StopFailure", &parse_input("{}"), 300)).0, WaitKind::TurnDone);
            // Working is waiting on nobody: no kind, no id, the count kept.
            let waiting = apply_event(&running, "Stop", &parse_input(&stop("Done.")), 300);
            let working = apply_event(&waiting, "UserPromptSubmit", &parse_input("{}"), 301);
            assert_eq!((wait_of(&working), working.wait.current.is_none(), working.wait.seq), ((WaitKind::None, None), true, 1));
        }
    }

    #[test]
    fn claude_s_question_tool_is_one_wait_through_its_permission_prompt() {
        let ask = r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Which one?"}]}}"#;
        let asked = apply_event(&agent(Status::Running), "PreToolUse", &parse_input(ask), 300);
        let prompted = apply_event(&asked, "PermissionRequest", &parse_input(ask), 301);
        assert_eq!(prompted.status, Status::NeedsReply);
        assert_eq!(wait_of(&prompted), wait_of(&asked));
        assert_eq!(wait_of(&asked).0, WaitKind::QuestionTool);
    }

    #[test]
    fn two_waits_within_one_second_get_different_ids() {
        let stop = parse_input(r#"{"session_id":"s","last_assistant_message":"Done."}"#);
        let first = apply_event(&agent(Status::Running), "Stop", &stop, 500);
        let answered = apply_event(&first, "UserPromptSubmit", &parse_input("{}"), 500);
        let second = apply_event(&answered, "Stop", &stop, 500);
        // Same status, same `status_since`, same closing line: only the id tells them apart.
        assert_eq!((first.status, first.status_since, &first.waiting_for), (second.status, second.status_since, &second.waiting_for));
        let (a, b) = (wait_of(&first).1.unwrap(), wait_of(&second).1.unwrap());
        assert_ne!(a, b);
        assert_eq!((first.wait.epoch.clone(), second.wait.seq), (second.wait.epoch.clone(), 2), "one record, one epoch, counting up");
    }

    #[test]
    fn a_different_prompt_in_place_gets_a_new_id_and_the_same_one_repeated_does_not() {
        let push = parse_input(r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"git push"}}"#);
        let publish = parse_input(r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"npm publish"}}"#);
        let first = apply_event(&agent(Status::Running), "PermissionRequest", &push, 300);
        let repeated = apply_event(&first, "PermissionRequest", &push, 301);
        assert_eq!(wait_of(&repeated), wait_of(&first), "the same approval reported again");
        // Another approval replaces it without leaving needs_approval.
        let replaced = apply_event(&repeated, "PermissionRequest", &publish, 302);
        assert_eq!((replaced.status, replaced.status_since), (Status::NeedsApproval, 300));
        assert_ne!(wait_of(&replaced).1, wait_of(&first).1);
        // An unrelated event (a parallel call) leaves the wait as it is.
        let parallel = apply_event(&replaced, "PreToolUse", &parse_input(r#"{"session_id":"s","tool_name":"Read","tool_input":{"file_path":"/a"},"agent_id":"sub"}"#), 303);
        assert_eq!(wait_of(&parallel), wait_of(&replaced));
        // A finished turn, then a question tool, then another reply: three prompts, three ids, while it stays needs_reply.
        let done = apply_event(&agent(Status::Running), "Stop", &parse_input(r#"{"session_id":"s","last_assistant_message":"Done."}"#), 300);
        let asked = apply_event(&done, "PreToolUse", &parse_input(r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"question":"Go?"}}"#), 301);
        let again = apply_event(&asked, "Stop", &parse_input(r#"{"session_id":"s","last_assistant_message":"Anything else?"}"#), 302);
        let ids: Vec<_> = [&done, &asked, &again].iter().map(|a| wait_of(a).1.unwrap()).collect();
        assert_eq!([done.status, asked.status, again.status], [Status::NeedsReply; 3]);
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2], "{ids:?}");
        assert_eq!([wait_of(&asked).0, wait_of(&again).0], [WaitKind::QuestionTool, WaitKind::TurnQuestion]);
        // Each has a time of its own, by which the app knows that it was not read with the one before.
        assert_eq!([done.status_since, asked.status_since, again.status_since], [300, 301, 302]);
        let prompted = apply_event(&asked, "PermissionRequest", &parse_input(r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"question":"Go?"}}"#), 309);
        assert_eq!((prompted.status_since, wait_of(&prompted)), (301, wait_of(&asked)), "the same question reported again");
        // Codex's Esc after a finished turn reports the same turn again: same wait.
        let esc = apply_event(&again, "Interrupt", &parse_input(r#"{"session_id":"s"}"#), 303);
        assert_eq!((esc.status_since, wait_of(&esc)), (302, wait_of(&again)));
    }

    #[test]
    fn a_wait_from_before_the_upgrade_has_no_id_until_its_next_prompt() {
        // As an older Shifu wrote it: waiting, with no wait recorded.
        let old: Agent = serde_json::from_value(serde_json::json!({
            "name": "claude-p", "kind": "claude", "command": "claude", "cwd": "/tmp", "created_at": 100,
            "status": "needs_reply", "status_since": 100, "window_id": "@1", "pane_id": "%1",
            "session_id": "s", "last_message": "Done.", "waiting_for": "Done."
        })).unwrap();
        assert_eq!(wait_of(&old), (WaitKind::None, None));
        assert!(!serde_json::to_string(&old).unwrap().contains("\"wait\""), "nothing written for a record that never waited since");
        let noticed = apply_event(&old, "Notification", &parse_input(r#"{"session_id":"s"}"#), 200);
        assert_eq!(wait_of(&noticed), (WaitKind::None, None), "no buttons for it: its wait is not known");
        let next = apply_event(&noticed, "PreToolUse", &parse_input(r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"question":"Go?"}}"#), 201);
        assert_eq!(wait_of(&next).0, WaitKind::QuestionTool);
    }

    #[test]
    fn a_conversation_that_reuses_a_name_never_repeats_the_old_one_s_wait_ids() {
        // `make_name` hands a name out again once its record is gone: the new record's waits count from 1 again, so
        // the id carries an epoch drawn for each record, and an answer meant for the old conversation matches nothing.
        let stop = parse_input(r#"{"session_id":"s","last_assistant_message":"Done."}"#);
        let old = apply_event(&agent(Status::Running), "Stop", &stop, 300);
        let replacement = apply_event(&agent(Status::Running), "Stop", &stop, 300);
        assert_eq!((old.name.as_str(), old.wait.seq), (replacement.name.as_str(), replacement.wait.seq));
        assert_ne!(old.wait.epoch, replacement.wait.epoch);
        assert_ne!(wait_of(&old).1, wait_of(&replacement).1);
        // A resume keeps the record, its epoch and its count, and ends the wait.
        let resumed = old.restarting(Status::Starting);
        assert_eq!((resumed.wait.current.clone(), resumed.wait.epoch.clone(), resumed.wait.seq), (None, old.wait.epoch.clone(), 1));
        let after = apply_event(&apply_event(&resumed, "UserPromptSubmit", &parse_input("{}"), 400), "Stop", &stop, 401);
        assert!(wait_of(&after).1.unwrap().ends_with("-2"));
    }

    /// One test per finding of the Codex review of the first head (57de819).
    #[test]
    fn prompts_that_share_a_short_description_still_get_their_own_ids() {
        let edit = |text: &str| parse_input(&format!(r#"{{"session_id":"s","tool_name":"Edit","tool_input":{{"file_path":"/a.rs","new_string":"{text}"}}}}"#));
        let first = apply_event(&agent(Status::Running), "PermissionRequest", &edit("one"), 300);
        let second = apply_event(&first, "PermissionRequest", &edit("two"), 301);
        assert_ne!(wait_of(&first).1, wait_of(&second).1, "two edits of one file");
        let menu = |extra: &str| parse_input(&format!(r#"{{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{{"questions":[{{"question":"Which?"}}{extra}]}}}}"#));
        let one = apply_event(&agent(Status::Running), "PreToolUse", &menu(""), 300);
        let two = apply_event(&one, "PreToolUse", &menu(r#",{"question":"And?"}"#), 301);
        assert_ne!(wait_of(&one).1, wait_of(&two).1, "menus with the same first question");
        // A reply longer than the record keeps: same first 300 characters, another closing question.
        let long = |end: &str| parse_input(&format!(r#"{{"session_id":"s","last_assistant_message":"{}{end}"}}"#, "x".repeat(400)));
        let a = apply_event(&agent(Status::Running), "Stop", &long("Merge?"), 300);
        let b = apply_event(&a, "Stop", &long("Deploy?"), 301);
        assert_eq!(a.last_message, b.last_message);
        assert_ne!(wait_of(&a).1, wait_of(&b).1);
    }

    #[test]
    fn a_new_conversation_in_the_same_pane_ends_the_old_wait() {
        // Pi's and Kimi's /new: the status stays needs_reply, but the wait on screen is not the old one.
        let done = apply_event(&agent(Status::Running), "Stop", &parse_input(r#"{"session_id":"s1","last_assistant_message":"Merge?"}"#), 300);
        let fresh = apply_event(&done, "SessionStart", &parse_input(r#"{"session_id":"s2","source":"new"}"#), 301);
        assert_eq!((fresh.status, wait_of(&fresh)), (Status::NeedsReply, (WaitKind::None, None)));
        let reply = apply_event(&fresh, "Stop", &parse_input(r#"{"session_id":"s2","last_assistant_message":"Merge?"}"#), 302);
        assert!(wait_of(&reply).1.is_some_and(|id| Some(&id) != wait_of(&done).1.as_ref()));
    }

    #[test]
    fn a_compaction_leaves_a_finished_turn_finished_and_finishes_none() {
        // Claude compacts a conversation that has been idle for a while, and says so with this event alone (#556).
        let compact = parse_input(r#"{"session_id":"s","source":"compact"}"#);
        let done = apply_event(&agent(Status::Running), "Stop", &parse_input(r#"{"session_id":"s","last_assistant_message":"Merge?"}"#), 300);
        let after = apply_event(&done, "SessionStart", &compact, 4000);
        assert!(done.turn_done && after.turn_done && !after.silent);
        assert_eq!((after.status, after.status_since, wait_of(&after)), (Status::NeedsReply, 300, wait_of(&done)));
        // In the middle of a turn, or after one that was interrupted, there is no finished turn to keep.
        assert!(!apply_event(&agent(Status::Running), "SessionStart", &compact, 301).turn_done);
        let stopped = apply_event(&done, "Interrupt", &parse_input(r#"{"session_id":"s"}"#), 301);
        assert!(!apply_event(&stopped, "SessionStart", &compact, 302).turn_done);
        // Any other start, another conversation's compaction and a sub-agent's own still clear it.
        for other in [r#"{"session_id":"s","source":"clear"}"#, r#"{"session_id":"s","source":"resume"}"#, r#"{"session_id":"s2","source":"compact"}"#] {
            assert!(!apply_event(&done, "SessionStart", &parse_input(other), 301).turn_done, "{other}");
        }
        let sub = HookInput { from_sub_agent: true, ..parse_input(r#"{"session_id":"s","source":"compact"}"#) };
        assert!(!apply_event(&done, "SessionStart", &sub, 301).turn_done);
    }

    #[test]
    fn a_pre_upgrade_finished_turn_interrupted_again_still_has_no_id() {
        let old = Agent { turn_done: true, last_message: Some("Done.".into()), waiting_for: Some("Done.".into()), session_id: Some("s".into()), ..agent(Status::NeedsReply) };
        let esc = apply_event(&old, "Interrupt", &parse_input(r#"{"session_id":"s"}"#), 300);
        assert_eq!(wait_of(&esc), (WaitKind::None, None));
        let pending = Agent { approval: Some(approval_key(&parse_input(r#"{"tool_name":"Bash","tool_input":{"command":"git push"}}"#))), ..agent(Status::NeedsApproval) };
        let again = apply_event(&pending, "PermissionRequest", &parse_input(r#"{"tool_name":"Bash","tool_input":{"command":"git push"}}"#), 300);
        assert_eq!(wait_of(&again), (WaitKind::None, None));
    }

    #[test]
    fn a_cancelled_question_menu_is_a_turn_that_asks_nothing() {
        let asked = apply_event(&agent(Status::Running), "PreToolUse", &parse_input(r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"question":"Which one?"}}"#), 300);
        let cancelled = apply_event(&asked, "Interrupt", &parse_input(r#"{"session_id":"s"}"#), 301);
        assert_eq!((wait_of(&cancelled).0, cancelled.waiting_for.as_deref(), cancelled.silent), (WaitKind::TurnDone, None, true));
        assert_ne!(wait_of(&cancelled).1, wait_of(&asked).1);
    }

    #[test]
    fn a_sub_agent_s_words_are_not_the_conversation_s() {
        let done = apply_event(&agent(Status::Running), "Stop", &parse_input(r#"{"session_id":"s","last_assistant_message":"Done."}"#), 300);
        let child = apply_event(&done, "Stop", &parse_input(r#"{"session_id":"s","last_assistant_message":"Read 4 files.","agent_id":"sub"}"#), 301);
        assert_eq!((child.last_message.as_deref(), child.waiting_for.as_deref(), child.silent, wait_of(&child)), (Some("Done."), Some("Done."), false, wait_of(&done)));
        // Nor does its end take away what the conversation asks.
        let asked = apply_event(&agent(Status::Running), "PreToolUse", &parse_input(r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"question":"Which one?"}}"#), 300);
        let child = apply_event(&asked, "Stop", &parse_input(r#"{"session_id":"s","agent_id":"sub"}"#), 301);
        assert_eq!((child.waiting_for.as_deref(), wait_of(&child)), (Some("Which one?"), wait_of(&asked)));
    }

    #[test]
    fn a_sub_agent_s_tool_start_does_not_replace_the_conversation_s_wait() {
        let done = apply_event(&agent(Status::Running), "Stop", &parse_input(r#"{"session_id":"s","last_assistant_message":"Done."}"#), 300);
        let child = apply_event(&done, "PreToolUse", &parse_input(r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"question":"Go?"},"agent_id":"sub"}"#), 301);
        assert_eq!(wait_of(&child), wait_of(&done));
        // Its permission prompt still blocks the conversation: that is a new wait.
        let blocked = apply_event(&done, "PermissionRequest", &parse_input(r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"rm x"},"agent_id":"sub"}"#), 301);
        assert_eq!(wait_of(&blocked).0, WaitKind::Approval);
    }

    /// One test per finding of the Codex review of the second head (f05d8f9).
    #[test]
    fn two_calls_with_the_same_input_differ_by_their_call_ids() {
        let push = |id: &str| parse_input(&format!(r#"{{"session_id":"s","tool_name":"Bash","tool_input":{{"command":"git push"}},"tool_use_id":"{id}"}}"#));
        let first = apply_event(&agent(Status::Running), "PermissionRequest", &push("call_1"), 300);
        assert_eq!(wait_of(&apply_event(&first, "PermissionRequest", &push("call_1"), 301)), wait_of(&first));
        assert_ne!(wait_of(&apply_event(&first, "PermissionRequest", &push("call_2"), 301)).1, wait_of(&first).1);
        // An event without a call id is the same prompt as one with it, when the content matches.
        let bare = parse_input(r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"git push"}}"#);
        assert_eq!(wait_of(&apply_event(&first, "PermissionRequest", &bare, 301)), wait_of(&first));
    }

    #[test]
    fn antigravity_s_questions_differ_by_their_nested_arguments() {
        let ask = |q: &str| parse_input(&format!(r#"{{"conversationId":"c","toolCall":{{"name":"ask_question","args":{{"question":"{q}"}}}}}}"#));
        let ag = Agent { kind: Kind::Antigravity, ..agent(Status::Running) };
        let first = apply_event(&ag, "PreToolUse", &ask("Which?"), 300);
        let second = apply_event(&first, "PreToolUse", &ask("Where?"), 301);
        assert_eq!(wait_of(&first).0, WaitKind::QuestionTool);
        assert_ne!(wait_of(&first).1, wait_of(&second).1);
    }

    #[test]
    fn a_start_that_says_it_is_new_ends_the_wait_even_without_session_ids() {
        let done = apply_event(&agent(Status::Running), "Stop", &parse_input(r#"{"last_assistant_message":"Merge?"}"#), 300);
        let fresh = apply_event(&done, "SessionStart", &parse_input(r#"{"source":"new"}"#), 301);
        assert_eq!(wait_of(&fresh), (WaitKind::None, None));
        // A resume is the same conversation: its wait stays.
        let resumed = apply_event(&done, "SessionStart", &parse_input(r#"{"source":"resume"}"#), 301);
        assert_eq!(wait_of(&resumed), wait_of(&done));
    }

    #[test]
    fn a_wait_ended_by_a_new_session_is_not_taken_for_a_pre_upgrade_one() {
        let push = parse_input(r#"{"session_id":"s1","tool_name":"Bash","tool_input":{"command":"git push"}}"#);
        let asked = apply_event(&agent(Status::Running), "PermissionRequest", &push, 300);
        let moved = apply_event(&asked, "SessionStart", &parse_input(r#"{"session_id":"s2","source":"new"}"#), 301);
        assert_eq!(wait_of(&moved), (WaitKind::None, None));
        let again = apply_event(&moved, "PermissionRequest", &parse_input(r#"{"session_id":"s2","tool_name":"Bash","tool_input":{"command":"git push"}}"#), 302);
        assert!(wait_of(&again).1.is_some_and(|id| id.ends_with("-2")), "{:?}", wait_of(&again));
    }

    /// Antigravity's call has its arguments one level further in than the others'.
    #[test]
    fn a_question_antigravity_asks_is_what_its_conversation_waits_for() {
        let input = parse_input(r#"{"conversationId":"c","toolCall":{"name":"ask_question","args":{"question":"Which region?"}}}"#);
        let asked = apply_event(&Agent { kind: Kind::Antigravity, ..agent(Status::Running) }, "PreToolUse", &input, 300);
        assert_eq!((asked.status, asked.waiting_for.as_deref(), wait_of(&asked).0), (Status::NeedsReply, Some("Which region?"), WaitKind::QuestionTool));
    }

    #[test]
    fn repeated_interrupts_on_a_pre_upgrade_turn_never_give_it_an_id() {
        let mut old = Agent { turn_done: true, last_message: Some("Done.".into()), session_id: Some("s".into()), ..agent(Status::NeedsReply) };
        for _ in 0..3 {
            old = apply_event(&old, "Interrupt", &parse_input(r#"{"session_id":"s"}"#), 300);
            assert_eq!(wait_of(&old), (WaitKind::None, None));
        }
    }

    /// One test per finding of the Codex review of the third head (3dce979) that this pull request fixes.
    #[test]
    fn identities_learned_later_still_tell_prompts_apart() {
        let push = |id: Option<&str>| parse_input(&format!(r#"{{"session_id":"s","tool_name":"Bash","tool_input":{{"command":"git push"}}{}}}"#,
            id.map(|id| format!(r#","tool_use_id":"{id}""#)).unwrap_or_default()));
        let bare = apply_event(&agent(Status::Running), "PermissionRequest", &push(None), 300);
        let named = apply_event(&bare, "PermissionRequest", &push(Some("a")), 301);
        assert_eq!(wait_of(&named), wait_of(&bare));
        assert_ne!(wait_of(&apply_event(&named, "PermissionRequest", &push(Some("b")), 302)).1, wait_of(&bare).1);
        // Codex turns that end on the same words.
        let stop = |turn: &str| parse_input(&format!(r#"{{"session_id":"s","turn_id":"{turn}","last_assistant_message":"Done."}}"#));
        let first = apply_event(&agent(Status::Running), "Stop", &stop("t1"), 300);
        assert_eq!(wait_of(&apply_event(&first, "Stop", &stop("t1"), 301)), wait_of(&first));
        assert_ne!(wait_of(&apply_event(&first, "Stop", &stop("t2"), 301)).1, wait_of(&first).1);
        // Pi's /fork is another conversation.
        let done = apply_event(&agent(Status::Running), "Stop", &parse_input(r#"{"last_assistant_message":"Merge?"}"#), 300);
        assert_eq!(wait_of(&apply_event(&done, "SessionStart", &parse_input(r#"{"source":"fork"}"#), 301)), (WaitKind::None, None));
        // A pre-upgrade reply and a new one that share their first 300 characters but not their closing line.
        let long = |end: &str| parse_input(&format!(r#"{{"session_id":"s","last_assistant_message":"{}{end}"}}"#, "x".repeat(400)));
        let seen = apply_event(&agent(Status::Running), "Stop", &long("Merge?"), 300);
        let old = Agent { wait: Default::default(), ..seen };
        assert!(wait_of(&apply_event(&old, "Stop", &long("Deploy?"), 301)).1.is_some());
        assert_eq!(wait_of(&apply_event(&old, "Stop", &long("Merge?"), 301)), (WaitKind::None, None));
    }
}
