//! Codex's question tools (`request_user_input`, `request_user_input_async`) as its transcript shows them: which are
//! still open. The app lists them and leaves such a conversation open; `shifu end` refuses to end one. Tests are in
//! the app's `search.rs`, which reads the same lines for its search.
use serde_json::Value;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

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

/// Whether an async question's receipt says plainly what happened, for the close path: `accepted` true (shown) or
/// false (declined), an `error` that is a non-empty string or object, or a `status` of "failed" or "error". Null,
/// false, empty or anything else ambiguous does not, and the question stays unknown.
fn async_receipt_settles(output: &Value) -> bool {
    let failed = match &output["error"] {
        Value::String(s) => !s.trim().is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => false,
    };
    output["accepted"].is_boolean() || failed || matches!(output["status"].as_str(), Some("failed" | "error"))
}

impl PendingQuestions {
    /// Whether `line` can change this projection: a question call, its response, or the explicit user answer
    /// envelope. Outputs dominate the transcript; ordinary work does not answer an async question.
    fn relevant(&self, line: &[u8]) -> bool {
        let mentions = |needle: &[u8]| memchr::memmem::find(line, needle).is_some();
        mentions(b"request_user_input") || mentions(b"send_user_message_question_reply")
            || (mentions(b"function_call_output") && self.calls.iter().any(|c| mentions(c.id.as_bytes())))
    }

    /// `observe` for the close path (#285): a line that could change the projection but cannot be read is an error,
    /// where search just skips it. That is a line that is not JSON, a question call whose arguments are not, or a
    /// result for a question call that does not parse or, for an async one, does not say plainly what happened
    /// (`async_receipt_settles`).
    fn observe_strict(&mut self, line: &[u8]) -> Result<(), String> {
        if self.relevant(line) {
            let record = serde_json::from_slice::<Value>(line).map_err(|e| format!("a question event cannot be read: {e}"))?;
            let event = &record["payload"];
            if event["type"] == "function_call" && event["name"].as_str().is_some_and(|n| n.contains("request_user_input")) {
                let arguments = event["arguments"].as_str().and_then(|a| serde_json::from_str::<Value>(a).ok());
                if !arguments.is_some_and(|a| a["questions"].is_array()) {
                    return Err("a question call's arguments cannot be read".into());
                }
            }
            if event["type"] == "function_call_output"
                && let Some(call) = event["call_id"].as_str().and_then(|id| self.calls.iter().find(|c| c.id == id))
            {
                let output = match &event["output"] {
                    Value::String(raw) => serde_json::from_str::<Value>(raw).map_err(|e| format!("a question's result cannot be read: {e}"))?,
                    value => value.clone(),
                };
                if call.tool == "request_user_input_async" && !async_receipt_settles(&output) {
                    return Err("a question's result says neither accepted, declined nor failed".into());
                }
            }
        }
        self.observe(line);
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
        if record["type"] != "response_item" { return }
        let event = &record["payload"];
        match event["type"].as_str() {
            Some("function_call") => {
                let tool = event["name"].as_str().unwrap_or_default().rsplit('.').next().unwrap_or_default();
                if !matches!(tool, "request_user_input_async" | "request_user_input") || event["status"] == "failed" { return }
                let Some(id) = event["call_id"].as_str().filter(|id| !id.is_empty()) else { return };
                let Some(arguments) = event["arguments"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()) else { return };
                let Some(items) = arguments["questions"].as_array() else { return };
                let questions: Vec<_> = items.iter().map(|q| {
                    q["title"].as_str().or_else(|| q["question"].as_str()).map(str::trim)
                        .filter(|s| !s.is_empty()).map(str::to_string)
                }).collect();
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
    strict_questions_through(path, &Ok, after_line)
}

/// The bytes read out of a file, as they are and as `strict_questions_through` is to read them.
pub type Bytes = Box<dyn std::io::Read>;

/// `strict_questions` of the transcript that `unpack` makes of the file at `path`: the app's, for one Codex has packed.
/// The rules are the same, and so is what is said of the file: it must be read to its end and stay as it was.
pub fn strict_questions_through(path: &Path, unpack: &dyn Fn(Bytes) -> std::io::Result<Bytes>, after_line: &mut dyn FnMut(usize)) -> Result<usize, String> {
    use std::io::BufRead;
    use std::os::unix::fs::MetadataExt;
    let shown = path.display();
    let f = std::fs::File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let before = f.metadata().map_err(|e| format!("{shown}: {e}"))?;
    if !before.is_file() {
        return Err(format!("{shown} is not a file"));
    }
    let taken = Rc::new(Cell::new(0));
    let file = unpack(Box::new(Counted { file: f, taken: taken.clone() })).map_err(|e| format!("{shown}: {e}"))?;
    let mut reader = std::io::BufReader::with_capacity(256 * 1024, file);
    let mut questions = PendingQuestions::default();
    let (mut line, mut n) = (Vec::new(), 0usize);
    loop {
        line.clear();
        let got = std::io::Read::take(&mut reader, MAX_LINE + 1).read_until(b'\n', &mut line).map_err(|e| format!("{shown}: {e}"))?;
        if got == 0 {
            break;
        }
        if got as u64 > MAX_LINE {
            return Err(format!("{shown} has a line over {} MiB", MAX_LINE >> 20));
        }
        if line.last() != Some(&b'\n') {
            return Err(format!("{shown} ends in an event still being written"));
        }
        let text = &line[..line.len() - 1];
        if !text.is_empty() {
            questions.observe_strict(text).map_err(|e| format!("{shown}: {e}"))?;
            after_line(n);
            n += 1;
        }
    }
    let after = std::fs::metadata(path).map_err(|e| format!("{shown}: {e}"))?;
    let id = |m: &std::fs::Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
    if id(&before) != id(&after) || taken.get() != before.len() {
        return Err(format!("{shown} changed while it was read"));
    }
    Ok(questions.blocking())
}

/// A file, and how much of it has been read.
struct Counted {
    file: std::fs::File,
    taken: Rc<Cell<u64>>,
}

impl std::io::Read for Counted {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let got = self.file.read(into)?;
        self.taken.set(self.taken.get() + got as u64);
        Ok(got)
    }
}
