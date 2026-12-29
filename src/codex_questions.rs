//! Codex's question tools (`request_user_input`, `request_user_input_async`) as its transcript shows them: which are
//! still open. The app lists them and leaves such a conversation open; `shifu end` refuses to end one. Tests are in
//! the app's `search.rs`, which reads the same lines for its search.
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;
use std::path::Path;

/// A question keeps its identity when other questions in the same call are answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingQuestion {
    pub id: String,
    pub title: String,
}

#[derive(Default)]
pub struct PendingQuestions {
    calls: Vec<QuestionCall>,
}

struct QuestionCall {
    id: String,
    tool: String,
    questions: Vec<Option<String>>,
    accepted: bool,
}

/// Additional evidence for one Past Tasks scan. Keep IDs after a decline so a
/// contradictory later receipt cannot be mistaken for an unrelated tool output.
enum Receipt {
    Async,
    Sync(HashSet<String>),
    Received,
}

struct History<'a> {
    session: &'a str,
    seen_calls: HashSet<u64>,
    receipts: HashMap<String, Receipt>,
}

impl History<'_> {
    fn track(&mut self, event: &Value, items: &[Value]) -> Result<(), String> {
        let id = event["call_id"].as_str().filter(|s| !s.trim().is_empty()).ok_or("missing question call ID")?;
        if items.is_empty() || items.iter().any(|q| question_title(q).is_none()) || self.receipts.contains_key(id) {
            return Err("a question cannot be identified".into());
        }
        let receipt = if event["status"] == "failed" {
            // A failed call already reports a terminal outcome, even though it never enters the open set.
            Receipt::Received
        } else if event["name"].as_str().is_some_and(|name| name.ends_with("_async")) {
            Receipt::Async
        } else {
            let ids: HashSet<_> = items.iter().filter_map(|q| q["id"].as_str())
                .filter(|key| !key.trim().is_empty()).map(str::to_owned).collect();
            if ids.len() != items.len() { return Err("missing or duplicate question ID".into()); }
            Receipt::Sync(ids)
        };
        self.receipts.insert(id.to_string(), receipt);
        Ok(())
    }

    fn received(&mut self, id: &str, output: &Value) -> Result<(), String> {
        let receipt = self.receipts.get_mut(id).ok_or("unknown question call")?;
        if let Receipt::Sync(ids) = receipt && !request_failed(output) {
            let answers = output["answers"].as_object().ok_or("missing question answers")?;
            if answers.len() != ids.len() || !ids.iter().all(|key| {
                answers.get(key).and_then(|v| v["answers"].as_array())
                    .is_some_and(|values| !values.is_empty() && values.iter().all(|v| v.as_str().is_some_and(|s| !s.trim().is_empty())))
            }) {
                return Err("a question's result is incomplete".into());
            }
        }
        *receipt = Receipt::Received;
        Ok(())
    }
}

/// A non-empty error or an explicit failed status settles a request without an answer.
fn request_failed(output: &Value) -> bool {
    let failed = match &output["error"] {
        Value::String(s) => !s.trim().is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => false,
    };
    failed || matches!(output["status"].as_str(), Some("failed" | "error"))
}

fn question_title(q: &Value) -> Option<&str> {
    q["title"].as_str().or_else(|| q["question"].as_str()).map(str::trim).filter(|s| !s.is_empty())
}

impl PendingQuestions {
    /// Whether `line` can change this projection: a question call, its response, or the explicit user answer
    /// envelope. Outputs dominate the transcript; ordinary work does not answer an async question.
    fn relevant(&self, line: &[u8]) -> bool {
        let mentions = |needle: &[u8]| memchr::memmem::find(line, needle).is_some();
        mentions(b"request_user_input") || mentions(b"send_user_message_question_reply")
            || (mentions(b"function_call_output") && self.calls.iter().any(|c| mentions(c.id.as_bytes())))
    }

    /// Validate the envelope without retaining or decoding arbitrary tool output as a JSON tree.
    /// Only project a full event when it can open a question or settle one we have seen.
    fn history_event(&self, line: &[u8], history: &mut History<'_>, first: bool) -> Result<bool, String> {
        #[derive(serde::Deserialize)]
        struct Record {
            #[serde(rename = "type")]
            kind: String,
            payload: Payload,
        }
        #[derive(serde::Deserialize)]
        struct Payload {
            #[serde(rename = "type")]
            kind: Option<String>,
            id: Option<String>,
            name: Option<String>,
            call_id: Option<String>,
            role: Option<String>,
        }

        let text = std::str::from_utf8(line).map_err(|e| e.to_string())?;
        let Record { kind, payload } = serde_json::from_str(text).map_err(|e| format!("unreadable Codex event: {e}"))?;
        if first || kind == "session_meta" {
            if !first || kind != "session_meta" || payload.id.as_deref() != Some(history.session) {
                return Err("Codex session cannot be verified".into());
            }
            return Ok(false);
        }
        if kind != "response_item" { return Ok(false); }
        match payload.kind.as_deref().ok_or("missing Codex item type")? {
            "function_call" => {
                let name = payload.name.as_deref().ok_or("missing tool name")?;
                // A late output from a completed tool must never settle a new question. Keep a
                // compact duplicate check for the whole scan. A hash collision only blocks the
                // move. Actual receipts and replies always match the full question ID.
                if let Some(id) = payload.call_id && !history.seen_calls.insert(history.receipts.hasher().hash_one(id)) {
                    return Err("conflicting tool call ID".into());
                }
                Ok(matches!(name.rsplit('.').next(), Some("request_user_input" | "request_user_input_async")))
            }
            "function_call_output" => match payload.call_id.as_ref().and_then(|id| history.receipts.get(id)) {
                Some(Receipt::Received) => Err("duplicate question receipt".into()),
                Some(_) => Ok(true),
                None => {
                    // A receipt before its call also makes that ID unsafe to use for a new question.
                    if let Some(id) = payload.call_id { history.seen_calls.insert(history.receipts.hasher().hash_one(id)); }
                    Ok(false)
                }
            },
            "message" => Ok(!self.calls.is_empty() && payload.role.as_deref() == Some("user")),
            _ => Ok(false),
        }
    }

    /// Both strict paths reject unreadable arguments and ambiguous async receipts.
    /// History also needs identifiable questions and an unambiguous synchronous result.
    fn observe_strict(&mut self, record: &Value, mut history: Option<&mut History<'_>>) -> Result<(), String> {
        let event = &record["payload"];
        if event["type"] == "function_call" && event["name"].as_str().is_some_and(|n| n.contains("request_user_input")) {
            let arguments = event["arguments"].as_str().and_then(|a| serde_json::from_str::<Value>(a).ok());
            let items = arguments.as_ref().and_then(|a| a["questions"].as_array())
                .ok_or("a question call's arguments cannot be read")?;
            if let Some(h) = history.as_deref_mut() { h.track(event, items)?; }
        }
        if event["type"] == "function_call_output" && let Some(id) = event["call_id"].as_str() {
            // An early answer can remove the open question before its receipt arrives.
            // History checks track receipts independently until the end of the stream.
            let open = self.calls.iter().find(|c| c.id == id);
            let asynchronous = if let Some(h) = history.as_deref() {
                matches!(h.receipts.get(id), Some(Receipt::Async))
            } else {
                let Some(call) = open else { return Ok(()) };
                call.tool == "request_user_input_async"
            };
            let output = match &event["output"] {
                Value::String(raw) => serde_json::from_str::<Value>(raw).map_err(|e| format!("a question's result cannot be read: {e}"))?,
                value => value.clone(),
            };
            if asynchronous && !output["accepted"].is_boolean() && !request_failed(&output) {
                return Err("a question's result says neither accepted, declined nor failed".into());
            }
            if let Some(h) = history.as_deref_mut() {
                if asynchronous && output["accepted"] != true && open.is_none_or(|c| c.questions.iter().any(Option::is_none)) {
                    return Err("a question was answered before it was declined".into());
                }
                h.received(id, &output)?;
            }
        }
        self.observe_record(record, history.is_some());
        Ok(())
    }

    /// For the close path: every question still open or not yet known to be shown (an async call with no result
    /// yet may be on screen any moment), not only the accepted ones search lists.
    fn blocking(&self) -> usize {
        self.calls.iter().map(|c| c.questions.iter().filter(|q| q.is_some()).count()).sum()
    }

    pub fn observe(&mut self, line: &[u8]) {
        if !self.relevant(line) {
            return;
        }
        let Ok(record) = serde_json::from_slice::<Value>(line) else { return };
        self.observe_record(&record, false);
    }

    fn observe_record(&mut self, record: &Value, require_answer: bool) {
        if record["type"] != "response_item" { return }
        let event = &record["payload"];
        match event["type"].as_str() {
            Some("function_call") => {
                let tool = event["name"].as_str().unwrap_or_default().rsplit('.').next().unwrap_or_default();
                if !matches!(tool, "request_user_input_async" | "request_user_input") || event["status"] == "failed" { return }
                let Some(id) = event["call_id"].as_str().filter(|id| !id.is_empty()) else { return };
                let Some(arguments) = event["arguments"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()) else { return };
                let Some(items) = arguments["questions"].as_array() else { return };
                let questions: Vec<_> = items.iter().map(|q| question_title(q).map(str::to_string)).collect();
                if questions.iter().all(Option::is_none) || self.calls.iter().any(|c| c.id == id) { return }
                self.calls.push(QuestionCall { id: id.to_string(), tool: tool.to_string(), questions, accepted: tool == "request_user_input" });
            }
            Some("function_call_output") => {
                let Some(id) = event["call_id"].as_str() else { return };
                let output = match &event["output"] {
                    Value::String(raw) => serde_json::from_str::<Value>(raw).unwrap_or(Value::Null),
                    value => value.clone(),
                };
                // A synchronous result completes the request. Async acceptance only says the question was shown.
                self.calls.retain(|c| c.id != id || (c.tool == "request_user_input_async" && output["accepted"] == true));
                if let Some(call) = self.calls.iter_mut().find(|c| c.id == id) {
                    call.accepted = true;
                }
            }
            Some("message") if event["role"] == "user" => {
                let Some(content) = event["content"].as_array() else { return };
                for part in content {
                    let Some(text) = part["text"].as_str() else { continue };
                    let Some(body) = text.trim().strip_prefix("<send_user_message_question_reply>")
                        .and_then(|s| s.trim().strip_suffix("</send_user_message_question_reply>")) else { continue };
                    let Some(replies) = serde_json::from_str::<Value>(body.trim()).ok().and_then(|v| v.as_array().cloned()) else { continue };
                    for reply in replies {
                        if require_answer && reply["answer"].as_str().is_none_or(|s| s.trim().is_empty()) { continue; }
                        let Some(key) = reply["questionItemId"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()) else { continue };
                        let (Some(tool), Some(id), Some(index)) = (key[0].as_str(), key[1].as_str(), key[2].as_u64()) else { continue };
                        if let Some(question) = self.calls.iter_mut().find(|c| c.id == id && c.tool == tool.rsplit('.').next().unwrap_or(tool))
                            .and_then(|c| c.questions.get_mut(index as usize))
                        {
                            *question = None;
                        }
                    }
                }
                self.calls.retain(|c| c.questions.iter().any(Option::is_some));
            }
            _ => {}
        }
    }

    pub fn items(&self) -> Vec<PendingQuestion> {
        self.calls.iter().filter(|c| c.accepted).flat_map(|call| {
            call.questions.iter().enumerate().filter_map(|(index, title)| {
                title.as_ref().map(|title| PendingQuestion {
                    id: serde_json::json!([call.tool, call.id, index]).to_string(),
                    title: title.clone(),
                })
            })
        }).collect()
    }
}

/// Open question tools in the transcript at `path`, read on its own (no offsets kept) one line at a time, so a large
/// transcript costs one line of memory, not the whole file. Or why that is not known: it could not be opened or read,
/// a question event cannot be read (`observe_strict`), its last event is still being written (no final newline), or
/// the file at `path` was replaced or changed by the time the scan ended (device, inode, length or modification time
/// differ from when it was opened, or more was read than it held then).
pub fn strict_questions(path: &Path) -> Result<usize, String> {
    strict_questions_with(path, &mut |_| {})
}

/// The longest line held in memory. For `strict_questions` a longer one makes the answer unknown; search passes
/// over it (`catch_up`).
pub const MAX_LINE: u64 = 16 << 20;

/// `strict_questions`, calling `after_line` with each line's number once it is parsed (tests change the file there).
pub fn strict_questions_with(path: &Path, after_line: &mut dyn FnMut(usize)) -> Result<usize, String> {
    use std::os::unix::fs::MetadataExt;
    let shown = path.display();
    let f = std::fs::File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let before = f.metadata().map_err(|e| format!("{shown}: {e}"))?;
    if !before.is_file() {
        return Err(format!("{shown} is not a file"));
    }
    let (count, read) = scan(f, &shown, None, after_line)?;
    let after = std::fs::metadata(path).map_err(|e| format!("{shown}: {e}"))?;
    let id = |m: &std::fs::Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
    if id(&before) != id(&after) || read != before.len() {
        return Err(format!("{shown} changed while it was read"));
    }
    Ok(count)
}

/// Past Tasks must establish which session it read, including when the on-disk name is compressed.
/// The caller owns the file identity checks and the limit on the decoded stream.
pub fn strict_session_questions(reader: impl std::io::Read, session_id: &str) -> Result<usize, String> {
    scan(reader, "Codex history", Some(session_id), &mut |_| {}).map(|(count, _)| count)
}

fn scan(input: impl std::io::Read, shown: impl std::fmt::Display, session: Option<&str>,
        after_line: &mut dyn FnMut(usize)) -> Result<(usize, u64), String> {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::with_capacity(256 * 1024, input);
    let mut questions = PendingQuestions::default();
    let mut history = session.map(|session| History { session, seen_calls: HashSet::new(), receipts: HashMap::new() });
    let (mut line, mut read, mut n) = (Vec::new(), 0u64, 0usize);
    loop {
        line.clear();
        let got = std::io::Read::take(&mut reader, MAX_LINE + 1).read_until(b'\n', &mut line).map_err(|e| format!("{shown}: {e}"))?;
        if got == 0 {
            break;
        }
        if got as u64 > MAX_LINE {
            return Err(format!("{shown} has a line over {} MiB", MAX_LINE >> 20));
        }
        read += got as u64;
        if line.last() != Some(&b'\n') {
            return Err(format!("{shown} ends in an event still being written"));
        }
        let text = &line[..line.len() - 1];
        if !text.is_empty() {
            let relevant = match &mut history {
                Some(h) => questions.history_event(text, h, n == 0)?,
                None => questions.relevant(text),
            };
            if relevant {
                let record: Value = serde_json::from_slice(text).map_err(|e| format!("{shown}: a question event cannot be read: {e}"))?;
                questions.observe_strict(&record, history.as_mut()).map_err(|e| format!("{shown}: {e}"))?;
            }
            after_line(n);
            n += 1;
        }
    }
    if session.is_some() && n == 0 { return Err("Empty Codex history".into()); }
    Ok((questions.blocking(), read))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(events: &[Value]) -> Result<usize, String> {
        let mut text = String::from("{\"type\":\"session_meta\",\"payload\":{\"id\":\"original\"}}\n");
        for payload in events {
            text.push_str(&format!("{}\n", json!({"type":"response_item","payload":payload})));
        }
        strict_session_questions(text.as_bytes(), "original")
    }

    #[test]
    fn a_partial_reply_leaves_the_other_question_open() {
        let tool = "request_user_input_async";
        let call = json!({"type":"function_call","name":format!("functions.{tool}"),"call_id":"q",
            "arguments":json!({"questions":[{"title":"First?"},{"title":"Second?"}]}).to_string()});
        let shown = json!({"type":"function_call_output","call_id":"q","output":{"accepted":true}});
        let answer = |n| {
            let body = json!([{"questionItemId":json!([tool,"q",n]).to_string(),"answer":"Yes"}]);
            json!({"type":"message","role":"user","content":[{"type":"input_text",
                "text":format!("<send_user_message_question_reply>{body}</send_user_message_question_reply>")}]})
        };
        assert_eq!(read(&[call.clone(), shown.clone(), answer(1)]), Ok(1));
        assert_eq!(read(&[call, shown, answer(1), answer(0)]), Ok(0));
    }

    fn question(tool: &str) -> Value {
        json!({"type":"function_call","name":tool,"call_id":"q",
            "arguments":json!({"questions":[{"id":"date","question":"Which day?"}]}).to_string()})
    }

    fn output(value: Value) -> Value {
        json!({"type":"function_call_output","call_id":"q","output":value})
    }

    #[test]
    fn a_synchronous_result_must_answer_the_requested_question() {
        let call = question("request_user_input");
        assert_eq!(read(std::slice::from_ref(&call)), Ok(1));
        assert_eq!(read(&[call.clone(), output(json!({"answers":{"date":{"answers":["Monday"]}}}))]), Ok(0));
        assert!(read(&[call.clone(), output(Value::Null)]).is_err());
        assert!(read(&[call, output(json!({"answers":{"city":{"answers":["London"]}}}))]).is_err());
    }

    #[test]
    fn conflicting_receipts_in_either_order_do_not_settle_history() {
        let call = question("request_user_input_async");
        let shown = output(json!({"accepted":true}));
        let declined = output(json!({"accepted":false}));
        assert_eq!(read(&[call.clone(), declined.clone()]), Ok(0));
        assert!(read(&[call.clone(), shown.clone(), declined.clone()]).is_err());
        assert!(read(&[shown.clone(), call.clone(), declined.clone()]).is_err());
        assert!(read(&[declined.clone(), call.clone(), shown.clone()]).is_err());
        assert!(read(&[call, declined, shown]).is_err());
    }

    #[test]
    fn a_failed_call_cannot_later_report_a_question_on_screen() {
        let mut call = question("request_user_input_async");
        call["status"] = json!("failed");
        assert_eq!(read(std::slice::from_ref(&call)), Ok(0));
        assert!(read(&[call, output(json!({"accepted":true}))]).is_err());
    }

    fn reply_with(fields: Value) -> Value {
        let mut fields = fields;
        fields["questionItemId"] = json!(["request_user_input_async", "q", 0]).to_string().into();
        let body = json!([fields]);
        json!({"type":"message","role":"user","content":[{
            "type":"input_text","text":format!("<send_user_message_question_reply>{body}</send_user_message_question_reply>")}]})
    }

    #[test]
    fn an_early_answer_does_not_bypass_later_receipt_checks() {
        let call = question("request_user_input_async");
        let reply = reply_with(json!({"answer":"Friday"}));
        let accepted = output(json!({"accepted":true}));
        assert_eq!(read(&[call.clone(), reply.clone(), accepted.clone()]), Ok(0));
        assert!(read(&[call.clone(), reply.clone(), output(Value::Null)]).is_err());
        assert!(read(&[call.clone(), reply.clone(), output(json!({"accepted":false}))]).is_err());
        assert!(read(&[call, reply, accepted, output(json!({"accepted":false}))]).is_err());
    }

    #[test]
    fn an_envelope_without_an_answer_cannot_clear_a_question() {
        let reply = reply_with(json!({}));
        assert_ne!(read(&[question("request_user_input_async"), output(json!({"accepted":true})), reply]), Ok(0));
    }
}
