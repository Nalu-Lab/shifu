//! Search what was said in each live agent's conversation (the user's messages and the agent's replies; tool calls
//! and their output are left out). Keep a bounded prefix of each conversation in memory. The watcher reads only
//! appended bytes. A search that needs more text reads the recorded ranges of the original transcript.

use serde::Serialize;
use serde_json::Value;
use shifu::codex_questions::{MAX_LINE, PendingQuestions, strict_questions, strict_questions_through};
pub use shifu::codex_questions::PendingQuestion;
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct Msg {
    pub user: bool,
    pub text: String,
}

const TEXT_BUDGET: usize = 16 << 20;
const PER_TRANSCRIPT: usize = 2 << 20;
const MAX_RANGES: usize = 1024;
const RECENT_REPLIES: usize = 32;

/// Account for both strings and message slots, including spare vector capacity. A removed transcript can
/// still have a reader. Its reservation lives until the last reader lets go, even across a concurrent search.
#[derive(Default)]
struct Reservation {
    total: Arc<AtomicUsize>,
    bytes: usize,
}

impl Reservation {
    fn admit(&mut self, messages: &mut Vec<Msg>, text_bytes: usize) -> bool {
        let grow = if messages.len() == messages.capacity() { messages.len().max(4) } else { 0 };
        let cost = text_bytes + grow * size_of::<Msg>();
        if self.bytes + cost > PER_TRANSCRIPT {
            return false;
        }
        if self.total.fetch_update(Ordering::Relaxed, Ordering::Relaxed,
            |used| (used + cost <= TEXT_BUDGET).then_some(used + cost)).is_err() {
            return false;
        }
        self.bytes += cost;
        messages.reserve_exact(grow);
        true
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.total.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct FileIdx {
    /// Which file the offset is into (device, inode) and when it last changed: a transcript replaced by another
    /// file, or rewritten in place, is read again from the start.
    file: Option<(u64, u64, i64, i64)>,
    offset: u64,
    msgs: Vec<Msg>,
    reservation: Reservation,
    /// Message lines past the cached prefix. Coalesce adjacent lines and cap the number of gaps skipped.
    ranges: Vec<Range<u64>>,
    /// Resolving a link only needs the latest assistant replies, even after the text budget fills.
    replies: VecDeque<Range<u64>>,
    questions: PendingQuestions,
}

impl FileIdx {
    fn new(total: Arc<AtomicUsize>) -> Self {
        Self { reservation: Reservation { total, bytes: 0 }, ..Self::default() }
    }

    fn remember(&mut self, msg: Msg, span: Range<u64>) {
        if self.ranges.is_empty() && self.reservation.admit(&mut self.msgs, msg.text.capacity()) {
            self.msgs.push(msg);
            return;
        }
        if !msg.user {
            if self.replies.len() == RECENT_REPLIES {
                self.replies.pop_front();
            }
            self.replies.push_back(span.clone());
        }
        let full = self.ranges.len() == MAX_RANGES;
        if let Some(last) = self.ranges.last_mut()
            && (full || last.end == span.start)
        {
            last.end = span.end;
        } else {
            self.ranges.push(span);
        }
    }

    /// Newest first, with the same limit across the disk and memory portions. A failed read can hide a
    /// conflicting label, so the caller must discard the result in that case.
    fn recent(&self, file: Option<&File>, mut visit: impl FnMut(&str)) -> bool {
        let Some(file) = file else { return false };
        for span in self.replies.iter().rev() {
            let mut seen = false;
            if read_lines(file, span.clone(), None, |range, _, message| {
                if let Some(msg) = message
                    && !msg.user && range == *span
                {
                    seen = true;
                    visit(&msg.text);
                }
            }).ok() != Some(true) || !seen {
                return false;
            }
        }
        for message in self.msgs.iter().rev().filter(|m| !m.user).take(RECENT_REPLIES - self.replies.len()) {
            visit(&message.text);
        }
        true
    }
}

/// Snapshot the prefix's result and the bounded list of ranges under the file lock. Reading the rest can take
/// longer than a Codex link click can wait. A watcher or link lookup must be able to use the index meanwhile.
struct SearchSnapshot {
    cached: Option<(usize, String, bool)>,
    ranges: Vec<Range<u64>>,
    file: Option<File>,
}

#[derive(Debug)]
struct StaleRange;

impl SearchSnapshot {
    fn new(idx: &FileIdx, file: Option<File>, query: &Query) -> Self {
        Self { cached: find(&idx.msgs, query), ranges: idx.ranges.clone(), file }
    }

    fn finish(self, query: &Query) -> Result<Option<(usize, String, bool)>, StaleRange> {
        if self.ranges.is_empty() {
            return Ok(self.cached);
        }
        let Some(file) = self.file else { return Ok(None) };
        let mut count = self.cached.as_ref().map_or(0, |hit| hit.0);
        let mut latest = None;
        for span in self.ranges {
            let Ok(complete) = read_lines(&file, span, Some(query), |_, _, message| {
                if let Some(msg) = message
                    && let Some(at) = query.position(msg.text.as_bytes())
                {
                    count += 1;
                    latest = Some((msg, at));
                }
            }) else { return Ok(None) };
            if !complete { return Err(StaleRange) }
        }
        Ok(match latest {
            Some((msg, at)) => Some((count, snippet(&msg.text, at, query.text.len()), msg.user)),
            None => self.cached,
        })
    }
}

/// Messages per transcript, plus where each session's transcript was found.
///
/// Locks: `files` and `paths` guard only their maps and are held for a lookup or an insert, never while a folder
/// or a transcript is read. Each transcript has its own lock, held while it is caught up and while the caller
/// looks at its messages, so the offset and the messages always move together: two callers on the same transcript
/// take turns, and the second finds the first's indexing done (nothing counted twice or skipped), while a search of
/// one transcript no longer waits behind 100 MB of another being read. No caller holds two transcripts' locks, or
/// a map's lock together with a transcript's; `keep_only` takes `paths` then `files`, the only place two are held.
#[derive(Default)]
pub struct SearchCache {
    retained: Arc<AtomicUsize>,
    files: Mutex<HashMap<PathBuf, Arc<Mutex<FileIdx>>>>,
    /// By CLI and session id: two CLIs may use the same id for different conversations.
    paths: Mutex<HashMap<(String, String), Lookup>>,
}

/// Where a session's transcript is, or when to look for it again.
enum Lookup {
    Found(PathBuf),
    /// Not there at the last look (a CLI writes the file some time after it names the session). Looking means
    /// listing folders, for Codex every day's folder, so the next look waits: `MISS_WAIT`, doubled after each miss
    /// up to `MISS_WAIT_MAX`.
    Missing { again: std::time::Instant, wait: std::time::Duration },
}

const MISS_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
const MISS_WAIT_MAX: std::time::Duration = std::time::Duration::from_secs(16);

#[derive(Serialize, Debug, PartialEq)]
pub struct Hit {
    pub agent: String,
    /// Messages that contain the query.
    pub count: usize,
    /// Around the newest match, on one line.
    pub snippet: String,
    /// The newest match was the user's own message.
    pub user: bool,
}

pub struct Session<'a> {
    pub agent: &'a str,
    pub kind: &'a str,
    pub session_id: &'a str,
}

/// The said text in one transcript line, whichever CLI wrote it: Claude (`message` of a user/assistant line),
/// Codex (`payload` of a `response_item` message), CodeBuddy (a `message` line itself), Kimi Code
/// (`message` of `context.append_message`).
pub fn said(line: &str) -> Option<Msg> {
    let d: Value = serde_json::from_str(line).ok()?;
    if d.get("isMeta").and_then(Value::as_bool) == Some(true) || d.get("isSidechain").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let ty = d.get("type").and_then(Value::as_str).unwrap_or("");
    let m = match ty {
        "response_item" => d.get("payload").filter(|p| p.get("type").and_then(Value::as_str) == Some("message"))?,
        "message" => &d,
        _ => d.get("message").filter(|m| m.is_object())?,
    };
    let user = match m.get("role").and_then(Value::as_str)? {
        "user" => true,
        "assistant" => false,
        _ => return None,
    };
    let parts: Vec<&str> = match m.get("content")? {
        Value::String(s) => vec![s.as_str()],
        Value::Array(items) => items
            .iter()
            .filter(|i| matches!(i.get("type").and_then(Value::as_str), Some("text" | "input_text" | "output_text")))
            .filter_map(|i| i.get("text").and_then(Value::as_str))
            .collect(),
        _ => return None,
    };
    // Injected context (system reminders, environment blocks, AGENTS.md) is not something anyone said.
    let text = parts
        .into_iter()
        .map(str::trim)
        .filter(|t| !t.is_empty() && !t.starts_with('<') && !t.starts_with("# AGENTS.md"))
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then_some(Msg { user, text })
}

/// Incrementally update questions and message locations. Give the caller the very same open file so that
/// a rename cannot make a search look up offsets in a different conversation.
fn catch_up(path: &Path, idx: &mut FileIdx, rebuild: bool) -> std::io::Result<File> {
    use std::os::unix::fs::MetadataExt;
    let f = File::open(path)?;
    let meta = f.metadata()?;
    let len = meta.len();
    let (file, changed) = ((meta.dev(), meta.ino()), (meta.mtime(), meta.mtime_nsec()));
    // Shorter, another file, or modified with nothing appended: not the file the offset was into.
    let replaced = idx.file.is_some_and(|(dev, ino, sec, nsec)| (dev, ino) != file || (len == idx.offset && (sec, nsec) != changed));
    if rebuild || len < idx.offset || replaced {
        *idx = FileIdx::new(idx.reservation.total.clone());
    }
    idx.file = Some((file.0, file.1, changed.0, changed.1));
    read_lines(&f, idx.offset..len, None, |span, text, message| {
        idx.offset = span.end;
        if let Some(text) = text {
            idx.questions.observe(text);
        }
        if let Some(message) = message {
            idx.remember(message, span);
        }
    })?;
    Ok(f)
}

/// Read a fixed range one complete line at a time. An overlong line advances the offset without being
/// held. An incomplete line (Ok(false)) is retried on the next poll. A range that used to end on a
/// complete line and now does not is stale. A read error is separate and does not warrant rebuilding.
fn read_lines(mut file: &File, span: Range<u64>, query: Option<&Query>, mut visit: impl FnMut(Range<u64>, Option<&[u8]>, Option<Msg>)) -> std::io::Result<bool> {
    if span.is_empty() {
        return Ok(true);
    }
    // For a saved search range, include the preceding newline in the first buffered read.
    let start = if query.is_some() { span.start.saturating_sub(1) } else { span.start };
    file.seek(SeekFrom::Start(start))?;
    let mut offset = span.start;
    let len = span.end - start;
    // Most of a transcript is tool calls and their output; every message carries a role, so only lines with one
    // are parsed (a few hundred of Codex's 6000).
    let role = memchr::memmem::Finder::new(b"\"role\"");
    let mut reader = std::io::BufReader::with_capacity(len.min(256 * 1024) as usize, file.take(len));
    if start != offset {
        if reader.fill_buf()?.first() != Some(&b'\n') { return Ok(false) }
        reader.consume(1);
    }
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut got = (&mut reader).take(MAX_LINE + 1).read_until(b'\n', &mut line)?;
        if got == 0 {
            return Ok(offset == span.end);
        }
        let mut whole = line.last() == Some(&b'\n');
        let long = !whole && got as u64 > MAX_LINE;
        while long && !whole {
            line.clear();
            let n = (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line)?;
            if n == 0 { break }
            got += n;
            whole = line.last() == Some(&b'\n');
        }
        // A line still being written is read next time, from the same offset.
        if !whole {
            return Ok(false);
        }
        let start = offset;
        offset += got as u64;
        if long {
            visit(start..offset, None, None);
            continue;
        }
        let text = &line[..line.len() - 1];
        let message = role.find(text)
            .filter(|_| query.is_none_or(|q| q.may_match(text)))
            .and_then(|_| std::str::from_utf8(text).ok().and_then(said));
        visit(start..offset, Some(text), message);
    }
}

/// One line of text around byte range `at..at + len` of `text`.
pub fn snippet(text: &str, at: usize, len: usize) -> String {
    const BEFORE: usize = 16;
    const AFTER: usize = 60;
    let head: String = text[..at].chars().rev().take(BEFORE).collect::<Vec<_>>().into_iter().rev().collect();
    let tail: String = text[at + len..].chars().take(AFTER).collect();
    let mut out = String::new();
    if head.chars().count() == BEFORE && at > head.len() {
        out.push('…');
    }
    out.push_str(&head);
    out.push_str(&text[at..at + len]);
    out.push_str(&tail);
    if text.len() > at + len + tail.len() {
        out.push('…');
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// ASCII letters match either case. Keep byte offsets in the original text and avoid a lower-case copy
/// of every message when a direct byte search suffices.
struct Query {
    text: String,
    letter: Option<u8>,
}

impl Query {
    fn new(query: &str) -> Self {
        let text = query.to_ascii_lowercase();
        let letter = text.bytes().find(u8::is_ascii_alphabetic);
        Self { text, letter }
    }

    fn position(&self, bytes: &[u8]) -> Option<usize> {
        let needle = self.text.as_bytes();
        let Some(first) = self.letter else { return memchr::memmem::find(bytes, needle) };
        if needle[0] == first {
            let at = memchr::memchr2(first, first.to_ascii_uppercase(), bytes)?;
            if bytes.get(at..at + needle.len())?.eq_ignore_ascii_case(needle) {
                return Some(at);
            }
        }
        memchr::memmem::find(&bytes.to_ascii_lowercase(), needle)
    }

    // A miss in plain JSON rules out a hit. Escapes or a newline joining two text parts require decoding.
    // Even on a hit, only the parsed message can match, never a tool call, metadata or injected context.
    fn may_match(&self, line: &[u8]) -> bool {
        match self.letter {
            Some(first) => memchr::memchr3(first, first.to_ascii_uppercase(), b'\\', line).is_some(),
            None => self.text.contains('\n') || memchr::memchr(b'\\', line).is_some() || self.position(line).is_some(),
        }
    }
}

fn find(msgs: &[Msg], query: &Query) -> Option<(usize, String, bool)> {
    let mut count = 0;
    let mut newest = None;
    for m in msgs.iter().rev() {
        if let Some(at) = query.position(m.text.as_bytes()) {
            count += 1;
            if newest.is_none() {
                newest = Some((snippet(&m.text, at, query.text.len()), m.user));
            }
        }
    }
    newest.map(|(s, user)| (count, s, user))
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// `<root>/<any folder>/<file>`: Claude and CodeBuddy keep one folder per working directory.
fn in_subdir(root: &Path, file: &str) -> Option<PathBuf> {
    std::fs::read_dir(root).ok()?.flatten().map(|e| e.path().join(file)).find(|p| p.is_file())
}

/// How far below Codex's sessions folder a transcript is looked for (Codex writes `<year>/<month>/<day>/<file>`),
/// and how many files and folders one lookup looks at before it gives up.
const CODEX_DEPTH: usize = 8;
const CODEX_ENTRIES: usize = 200_000;

/// The Codex transcript whose name ends in `suffix`, somewhere under `dir`.
fn find_codex(dir: &Path, suffix: &str) -> Option<PathBuf> {
    find_codex_within(dir, suffix, CODEX_DEPTH, &mut { CODEX_ENTRIES })
}

/// `find_codex` within `depth` levels of folders and `left` entries. A link to a folder is not entered, so folders
/// that link back to each other cannot make the walk run forever; a link to a file is still a transcript. Newest
/// names first: the folders are dates, a live session is almost always in the latest, and if the entry limit is
/// ever reached it is the oldest days that go unsearched.
fn find_codex_within(dir: &Path, suffix: &str, depth: usize, left: &mut usize) -> Option<PathBuf> {
    let mut folders = Vec::new();
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        if *left == 0 {
            break;
        }
        *left -= 1;
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            folders.push(e.file_name());
        } else if e.file_name().to_str().is_some_and(|n| n.ends_with(suffix)) && (kind.is_file() || e.path().is_file()) {
            return Some(e.path());
        }
    }
    if depth == 0 {
        return None;
    }
    folders.sort_unstable_by(|a, b| b.cmp(a));
    folders.into_iter().find_map(|name| find_codex_within(&dir.join(name), suffix, depth - 1, left))
}

/// Where each CLI keeps its transcripts.
struct Roots {
    claude: PathBuf,
    codebuddy: PathBuf,
    codex: PathBuf,
    kimi: PathBuf,
}

impl Roots {
    fn from_env() -> Self {
        Roots {
            claude: home().join(".claude/projects"),
            codebuddy: home().join(".codebuddy/projects"),
            codex: crate::limits::codex_sessions_dir(),
            kimi: kimi_sessions_dir(std::env::var_os("KIMI_CODE_HOME"), &home()),
        }
    }
}

/// `$KIMI_CODE_HOME/sessions`, else `~/.kimi-code/sessions`; a variable set to nothing counts as unset, as in
/// `limits::kimi_home`.
fn kimi_sessions_dir(set: Option<std::ffi::OsString>, home: &Path) -> PathBuf {
    set.filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".kimi-code")).join("sessions")
}

fn transcript(kind: &str, sid: &str) -> Option<PathBuf> {
    transcript_in(&Roots::from_env(), kind, sid)
}

/// Whether a session id can be one file or folder name. The id comes from the CLI's hook input and is joined onto
/// a transcript folder, so one holding a separator, `..` or an absolute path would name a file outside it. Ids are
/// UUIDs (Claude, Codex) or short names such as `session_1377-abc` (Kimi Code); the rule is what a path needs, not
/// one CLI's alphabet: not empty, not `.` or `..`, no `/`, `\`, NUL or other control character, no space, and at
/// most 200 bytes (a file name holds 255, and `.jsonl` or `rollout-<time>-` is added to it).
fn session_id_is_a_file_name(sid: &str) -> bool {
    !sid.is_empty()
        && sid.len() <= 200
        && sid != "."
        && sid != ".."
        && !sid.chars().any(|c| matches!(c, '/' | '\\') || c.is_control() || c.is_whitespace())
}

fn transcript_in(roots: &Roots, kind: &str, sid: &str) -> Option<PathBuf> {
    if !session_id_is_a_file_name(sid) {
        return None;
    }
    match kind {
        "claude" => in_subdir(&roots.claude, &format!("{sid}.jsonl")),
        "codebuddy" => in_subdir(&roots.codebuddy, &format!("{sid}.jsonl")),
        "codex" => find_codex(&roots.codex, &format!("-{sid}.jsonl")),
        // Kimi Code keeps a folder per session, inside one per working directory.
        "kimi" => in_subdir(&roots.kimi, &format!("{sid}/agents/main/wire.jsonl")),
        _ => None,
    }
}

/// `SearchCache::open_questions_packed_too` under `roots`. A plain transcript goes first: Codex writes on in that one. A
/// packed one is read by the same rules as it is unpacked in memory, all of it, and nothing is written.
fn open_questions_in(roots: &Roots, sid: &str) -> Result<usize, String> {
    if let Some(path) = transcript_in(roots, "codex", sid) { return strict_questions(&path); }
    let packed = Some(format!("-{sid}.jsonl.zst")).filter(|_| session_id_is_a_file_name(sid));
    let path = packed.and_then(|suffix| find_codex(&roots.codex, &suffix)).ok_or_else(|| format!("no transcript for {sid}"))?;
    let mut events = 0;
    let open = strict_questions_through(&path, &|file| Ok(Box::new(zstd::stream::read::Decoder::new(file)?)), &mut |_| events += 1)?;
    // Cut off to nothing, it would read as a conversation that asked nothing.
    if events == 0 { return Err(format!("{} is empty", path.display())); }
    Ok(open)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodexFileLink {
    pub label: String,
    pub target: String,
}

/// A title of a link in a recent Codex reply, as the app matches it to underlined text: a local file's
/// (`codex_file_link_labels`), or, with `other`, any other link's (a web page, a bookmark), which Codex opens itself.
/// The other ones tell the app that the transcript already has the reply a title is in: Codex writes a reply there
/// only once it has finished it, and a title it is still writing may be a file's (#494). An `other` with no target
/// is a title used for a file and for something else (`reject_conflicting_file_labels`): which one a click meant
/// cannot be told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodexLinkLabel {
    #[serde(flatten)]
    pub link: CodexFileLink,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub other: bool,
}

/// `main.rs` of `main.rs:42` or `main.rs:42:7`: what is left when a line number (and column) is taken off the end
/// of a bare file name with an extension, as `parseLinkTarget` in `app/src/links.ts` reads it. `None` for anything
/// else, so `localhost:3000` and `mailto:42` stay what they are.
fn before_line_number(target: &str) -> Option<&str> {
    fn digits_off(s: &str) -> Option<&str> {
        let rest = s.trim_end_matches(|c: char| c.is_ascii_digit());
        (rest.len() < s.len()).then(|| rest.strip_suffix(':')).flatten()
    }
    let name = digits_off(target).map(|rest| digits_off(rest).unwrap_or(rest))?;
    let (stem, extension) = name.rsplit_once('.')?;
    let named = !stem.is_empty() && !name.contains([':', '/']);
    let lettered = extension.starts_with(|c: char| c.is_ascii_alphabetic()) && extension.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (named && lettered).then_some(name)
}

fn local_file_target(target: &str) -> bool {
    let local = target.strip_prefix("file://").unwrap_or(target);
    // A file name is all letters, digits and dots, like a URI scheme: `main.rs:42` is the file, not scheme `main.rs`.
    let local = before_line_number(local).unwrap_or(local);
    let scheme = local.find(':').is_some_and(|at| {
        local[..at].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    !target.is_empty() && !target.starts_with('#') && !scheme
}

/// Parse only the bounded title, leaving the original destination and its encoding alone.
/// Keep it in link context so e.g. a leading star cannot start a list.
fn displayed_link_label(label: &str) -> std::borrow::Cow<'_, str> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};

    if !label.contains(['*', '_', '`', '\\', '&', '\n']) { return label.into() }
    let link = format!("[{label}](file)");
    let mut out = String::with_capacity(label.len());
    for event in Parser::new(&link) {
        match event {
            Event::Start(Tag::Paragraph | Tag::Link { .. } | Tag::Emphasis | Tag::Strong)
            | Event::End(TagEnd::Paragraph | TagEnd::Emphasis | TagEnd::Strong) => {}
            Event::Text(text) | Event::Code(text) => out.push_str(&text),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            Event::End(TagEnd::Link) => return out.into(),
            _ => break,
        }
    }
    label.into()
}

fn markdown_links(text: &str, mut visit: impl FnMut(&str, &str)) {
    // Many short links can share a long line. Find its end only once.
    let mut line_end = 0;
    for (at, _) in text.match_indices("](") {
        // A title may span lines. Bound the lookback even for malformed transcripts.
        let start = text.ceil_char_boundary(at.saturating_sub(256 * 4 + 1));
        let Some(offset) = text[start..at].rfind('[') else { continue };
        let open = start + offset;
        if open > 0 && text.as_bytes()[open - 1] == b'!' { continue }
        let label = &text[open + 1..at];
        if label.trim().is_empty() || label.chars().count() > 256 || label.contains(']') {
            continue;
        }
        let dest_start = at + 2;
        if dest_start > line_end {
            line_end = text[dest_start..].find('\n').map_or(text.len(), |offset| dest_start + offset);
        }
        let destination = &text[dest_start..line_end];
        let target = if let Some(angle) = destination.strip_prefix('<') {
            let Some(end) = angle.find('>') else { continue };
            if !angle[end + 1..].starts_with(')') { continue }
            &angle[..end]
        } else {
            let mut depth = 0;
            let Some(end) = destination.char_indices().find_map(|(i, c)| {
                if c == '(' { depth += 1; }
                if c == ')' {
                    if depth == 0 { return Some(i) }
                    depth -= 1;
                }
                None
            }) else { continue };
            &destination[..end]
        };
        let displayed = displayed_link_label(label);
        if !displayed.contains('\n') { visit(&displayed, target); }
    }
}

/// Web citations and bookmarks do not consume the bounded local file label slots. One label may name several
/// files (a reply with "PDF" under each of two résumés): each distinct file is kept, and the click offers them all.
fn file_link_labels(text: &str, labels: &mut Vec<CodexFileLink>) {
    markdown_links(text, |label, target| {
        if !local_file_target(target) || labels.iter().any(|link| link.label == label && link.target == target) { return }
        if labels.len() < 128 {
            labels.push(CodexFileLink { label: label.to_string(), target: target.to_string() });
        }
    });
}

/// The titles of the links that are not to local files, at most 256 different ones (web citations can be many), each
/// with its destination as Markdown reads it (`link_destination`).
fn other_link_labels(text: &str, labels: &mut Vec<CodexFileLink>) {
    markdown_links(text, |label, target| {
        if local_file_target(target) { return }
        let target = link_destination(target);
        if labels.len() >= 256 || labels.iter().any(|link| link.label == label && link.target == target) { return }
        labels.push(CodexFileLink { label: label.to_string(), target });
    });
}

/// A link's destination as written between the parentheses (`markdown_links`), as Markdown reads it: without a title
/// after it (`"News"`), with escapes and character references undone. As written when Markdown reads no link there.
/// `markdown_links` gives one written between angle brackets without them; read bare, such a one may end early (at a
/// `)` in it), so a reading counts only when the link takes in all that was written.
fn link_destination(written: &str) -> String {
    use pulldown_cmark::{Event, Parser, Tag};

    for link in [format!("[x]({written})"), format!("[x](<{written}>)")] {
        // A paragraph, then the link.
        if let Some((Event::Start(Tag::Link { dest_url, .. }), range)) = Parser::new(&link).into_offset_iter().nth(1) {
            if range == (0..link.len()) { return dest_url.into_string(); }
        }
    }
    written.to_string()
}

/// Scan all recent links after collection: a label also used for a web page or bookmark could be either, so the
/// click stays with Codex.
fn reject_conflicting_file_labels(text: &str, labels: &mut [CodexFileLink]) {
    markdown_links(text, |label, target| {
        if local_file_target(target) { return }
        for existing in labels.iter_mut().filter(|link| link.label == label) { existing.target.clear(); }
    });
}

impl SearchCache {
    #[cfg(test)]
    pub fn indexed_files(&self) -> usize {
        self.files.lock().unwrap().len()
    }

    /// Index the existing transcripts once at startup.
    pub fn warm(&self, sessions: &[Session]) {
        self.each(sessions, |_, _, _| {});
    }

    pub fn search(&self, sessions: &[Session], query: &str) -> Vec<Hit> {
        self.search_in(&Roots::from_env(), sessions, query)
    }

    fn search_in(&self, roots: &Roots, sessions: &[Session], query: &str) -> Vec<Hit> {
        let query = query.trim();
        let mut hits = Vec::new();
        if query.is_empty() {
            return hits;
        }
        let query = Query::new(query);
        for s in sessions {
            // A longer in-place rewrite can look like an append. If a formerly complete range is now
            // broken, discard this snapshot, rebuild the index and try once with a fresh descriptor.
            for rebuild in [false, true] {
                let Some(snapshot) = self.with_index(roots, s, rebuild, |idx, file| SearchSnapshot::new(idx, file, &query))
                    else { break };
                let Ok(hit) = snapshot.finish(&query) else { continue };
                if let Some((count, snippet, user)) = hit {
                    hits.push(Hit { agent: s.agent.to_string(), count, snippet, user });
                }
                break;
            }
        }
        hits
    }

    /// File labels from this Codex session's recent complete replies, including labels beyond the sidebar excerpt.
    pub fn codex_file_link_labels(&self, session: &Session<'_>) -> Vec<CodexFileLink> {
        self.codex_link_labels(session).into_iter().filter(|l| !l.other).map(|l| l.link).collect()
    }

    /// `codex_file_link_labels`, then the titles of the other links in the same replies (`CodexLinkLabel`).
    pub fn codex_link_labels(&self, session: &Session<'_>) -> Vec<CodexLinkLabel> {
        if session.kind != "codex" {
            return Vec::new();
        }
        let mut labels = Vec::new();
        let mut others = Vec::new();
        self.each(std::slice::from_ref(session), |_, idx, file| {
            if !idx.recent(file, |text| {
                file_link_labels(text, &mut labels);
                other_link_labels(text, &mut others);
            }) || !idx.recent(file, |text| reject_conflicting_file_labels(text, &mut labels)) {
                labels.clear();
                others.clear();
            }
        });
        // A title also used for something else has lost its file (`reject_conflicting_file_labels`): it comes once,
        // as an other link with no target.
        let (files, both): (Vec<_>, Vec<_>) = labels.into_iter().partition(|link| local_file_target(&link.target));
        let mut seen = std::collections::HashSet::new();
        let both = both.into_iter().filter(|link| seen.insert(link.label.clone()))
            .map(|link| CodexFileLink { label: link.label, target: String::new() });
        let files = files.into_iter().map(|link| CodexLinkLabel { link, other: false });
        files.chain(both.chain(others).map(|link| CodexLinkLabel { link, other: true })).collect()
    }

    /// Questions in these Codex sessions still waiting for an explicit answer, even while work continues.
    pub fn pending_questions(&self, sessions: &[Session<'_>]) -> HashMap<String, Vec<PendingQuestion>> {
        let mut pending = HashMap::new();
        self.each(sessions, |session, idx, _| {
            if session.kind == "codex" {
                let questions = idx.questions.items();
                if !questions.is_empty() { pending.insert(session.session_id.to_string(), questions); }
            }
        });
        pending
    }

    /// For a close (#285): unanswered question tools in this Codex session, from its whole transcript read now
    /// (`strict_questions`), not the search cache or the watcher's two-second copy. `Err` when that cannot be known
    /// for sure (no transcript, a failed read, an event still being written, the file changing while read), and an
    /// unknown answer stops the close.
    pub fn open_questions_now(session_id: &str) -> Result<usize, String> {
        let path = transcript("codex", session_id).ok_or_else(|| format!("no transcript for {session_id}"))?;
        strict_questions(&path)
    }

    /// `open_questions_now` for Past Tasks, which only looks: also when Codex has packed the transcript away
    /// (`<name>.jsonl.zst`), which it does to one that has not been used for a while.
    pub fn open_questions_packed_too(session_id: &str) -> Result<usize, String> {
        open_questions_in(&Roots::from_env(), session_id)
    }

    /// The inbox rechecks this exact file before it pastes and again before it submits.
    pub fn reply_log(session_id: &str) -> Option<(PathBuf, shifu::app_session::FileStamp)> {
        let path = transcript("codex", session_id)?;
        let stamp = shifu::app_session::FileStamp::read(&path).ok()?;
        (strict_questions(&path) == Ok(0)).then_some((path, stamp))
    }

    #[cfg(test)]
    fn questions_at(&self, path: &Path) -> usize {
        let slot = self.slot(path);
        let mut idx = slot.lock().unwrap_or_else(|e| e.into_inner());
        catch_up(path, &mut idx, false).unwrap();
        idx.questions.items().len()
    }

    /// Forget every session not in `sessions` (closed and removed, or its conversation replaced by a new one) and
    /// the messages kept for its transcript, which otherwise stay in memory until the app quits.
    pub fn keep_only(&self, sessions: &[Session]) {
        let mut paths = self.paths.lock().unwrap_or_else(|e| e.into_inner());
        paths.retain(|(kind, id), _| sessions.iter().any(|s| s.kind == kind && s.session_id == id));
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        files.retain(|path, _| paths.values().any(|found| matches!(found, Lookup::Found(p) if p == path)));
    }

    /// The messages kept for the transcript at `path`, behind that transcript's own lock.
    fn slot(&self, path: &Path) -> Arc<Mutex<FileIdx>> {
        self.files.lock().unwrap_or_else(|e| e.into_inner()).entry(path.to_path_buf())
            .or_insert_with(|| Arc::new(Mutex::new(FileIdx::new(self.retained.clone())))).clone()
    }

    /// The transcript at `path` is gone: forget where this session's was and what it said, so the next call looks
    /// for it again (a CLI may have moved it) instead of answering from a file that no longer exists.
    fn forget(&self, s: &Session, path: &Path, slot: &Arc<Mutex<FileIdx>>) {
        let key = (s.kind.to_string(), s.session_id.to_string());
        {
            let mut paths = self.paths.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(paths.get(&key), Some(Lookup::Found(p)) if p == path) {
                paths.remove(&key);
            }
        }
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        if files.get(path).is_some_and(|kept| Arc::ptr_eq(kept, slot)) {
            files.remove(path);
        }
    }

    /// Each session's messages, caught up with its transcript.
    fn each(&self, sessions: &[Session], mut f: impl FnMut(&Session, &FileIdx, Option<&File>)) {
        let roots = Roots::from_env();
        for s in sessions {
            self.with_index(&roots, s, false, |idx, file| f(s, idx, file.as_ref()));
        }
    }

    /// Where this session's transcript is: remembered once found, and after a miss not looked for again until the
    /// wait is over (`Lookup::Missing`). The folders are read with no lock held.
    fn path_of(&self, roots: &Roots, s: &Session, now: std::time::Instant) -> Option<PathBuf> {
        self.path_with(s, now, || transcript_in(roots, s.kind, s.session_id))
    }

    /// `path_of` with the look at the folders handed in, so a test can place another caller's look inside this one.
    fn path_with(&self, s: &Session, now: std::time::Instant, look: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
        let key = (s.kind.to_string(), s.session_id.to_string());
        let wait = match self.paths.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            Some(Lookup::Found(path)) => return Some(path.clone()),
            Some(Lookup::Missing { again, .. }) if now < *again => return None,
            Some(Lookup::Missing { wait, .. }) => (*wait * 2).min(MISS_WAIT_MAX),
            None => MISS_WAIT,
        };
        let found = look();
        let mut paths = self.paths.lock().unwrap_or_else(|e| e.into_inner());
        let Some(path) = found else {
            // Another caller may have looked later than this one and found the file: its hit stays, and answers
            // this caller too. (A transcript that has gone is dropped by `forget`, never by a miss here.)
            if let Some(Lookup::Found(path)) = paths.get(&key) {
                return Some(path.clone());
            }
            paths.insert(key, Lookup::Missing { again: now + wait, wait });
            return None;
        };
        paths.insert(key, Lookup::Found(path.clone()));
        Some(path)
    }

    fn with_index<T>(&self, roots: &Roots, s: &Session, rebuild: bool, f: impl FnOnce(&FileIdx, Option<File>) -> T) -> Option<T> {
        let path = self.path_of(roots, s, std::time::Instant::now())?;
        let slot = self.slot(&path);
        let mut idx = slot.lock().unwrap_or_else(|e| e.into_inner());
        let file = catch_up(&path, &mut idx, rebuild);
        if file.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            drop(idx);
            self.forget(s, &path, &slot);
            return None;
        }
        Some(f(&idx, file.ok()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shifu::codex_questions::strict_questions_with;

    fn question_call(tool: &str, id: &str, questions: Value) -> String {
        serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":tool,"call_id":id,"arguments":serde_json::json!({"questions":questions}).to_string()}}).to_string()
    }

    fn question_output(id: &str, output: Value) -> String {
        serde_json::json!({"type":"response_item","payload":{"type":"function_call_output","call_id":id,"output":output.to_string()}}).to_string()
    }

    fn question_answer(tool: &str, id: &str, indices: &[usize]) -> String {
        let replies: Vec<_> = indices.iter().map(|index| serde_json::json!({"answer":"chosen", "questionItemId":serde_json::json!([tool,id,index]).to_string()})).collect();
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("<send_user_message_question_reply>\n{}\n</send_user_message_question_reply>",serde_json::to_string(&replies).unwrap())}]}}).to_string()
    }

    fn question_titles(questions: &[PendingQuestion]) -> Vec<&str> {
        questions.iter().map(|question| question.title.as_str()).collect()
    }

    fn asked(id: &str) -> String {
        format!("{}\n{}\n", question_call("request_user_input_async", id, serde_json::json!([{"title":"Ship?"}])), question_output(id, serde_json::json!({"accepted":true})))
    }

    fn quiet(id: &str) -> String {
        // The same length as `asked(id)`, with no question in it.
        let filler = question_output(id, serde_json::json!({"output":"x"}));
        let pad = asked(id).len() - filler.len() - 1;
        format!("{}\n", question_output(id, serde_json::json!({"output":"x".repeat(1 + pad)})))
    }

    /// A folder to build transcripts in, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = crate::test_dir::root().join(format!("shifu-search-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir.canonicalize().unwrap())
        }

        fn roots(&self) -> Roots {
            Roots {
                claude: self.0.join(".claude/projects"),
                codebuddy: self.0.join(".codebuddy/projects"),
                codex: self.0.join(".codex/sessions"),
                kimi: self.0.join(".kimi-code/sessions"),
            }
        }

        fn write(&self, relative: &str, text: &str) -> PathBuf {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_kimi_conversation_is_found_and_searched() {
        let scratch = Scratch::new("kimi");
        // Kimi Code: sessions/<working directory>/<session>/agents/main/wire.jsonl, next to the session's own files.
        let said = r#"{"type":"context.append_message","message":{"role":"user","content":[{"type":"text","text":"Kimi 新版怎么分屏"}],"toolCalls":[]}}"#;
        let wire = scratch.write(".kimi-code/sessions/3f2a9c1d/session_1377-abc/agents/main/wire.jsonl", &format!("{said}\n"));
        scratch.write(".kimi-code/sessions/3f2a9c1d/session_1377-abc/state.json", "{}");
        scratch.write(".kimi-code/sessions/77aa/session_0001-zzz/agents/main/wire.jsonl", "");
        let roots = scratch.roots();
        assert_eq!(transcript_in(&roots, "kimi", "session_1377-abc"), Some(wire));
        assert_eq!(transcript_in(&roots, "kimi", "session_9999-none"), None);
        // A session folder with no conversation written yet is not a transcript.
        std::fs::create_dir_all(scratch.0.join(".kimi-code/sessions/77aa/session_0002-new")).unwrap();
        assert_eq!(transcript_in(&roots, "kimi", "session_0002-new"), None);
        let cache = SearchCache::default();
        let hits = cache.search_in(&roots, &[Session { agent: "kimi-a", kind: "kimi", session_id: "session_1377-abc" }], "分屏");
        assert_eq!(hits, vec![Hit { agent: "kimi-a".into(), count: 1, snippet: "Kimi 新版怎么分屏".into(), user: true }]);
    }

    #[test]
    fn an_empty_kimi_code_home_means_the_default_folder() {
        let home = Path::new("/Users/someone");
        assert_eq!(kimi_sessions_dir(None, home), home.join(".kimi-code/sessions"));
        assert_eq!(kimi_sessions_dir(Some("".into()), home), home.join(".kimi-code/sessions"));
        assert_eq!(kimi_sessions_dir(Some("/elsewhere/kimi".into()), home), Path::new("/elsewhere/kimi/sessions"));
    }

    #[test]
    fn a_session_id_that_is_not_one_file_name_finds_no_transcript() {
        let scratch = Scratch::new("session-id");
        let roots = scratch.roots();
        let uuid = "0199a2b4-7c1e-7d30-9f6a-2b1c3d4e5f60";
        let claude = scratch.write(&format!(".claude/projects/-Users-x-work/{uuid}.jsonl"), "");
        let codex = scratch.write(&format!(".codex/sessions/2026/12/03/rollout-2026-12-03T10-00-00-{uuid}.jsonl"), "");
        let kimi = scratch.write(".kimi-code/sessions/3f2a/session_1377-abc/agents/main/wire.jsonl", "");
        assert_eq!(transcript_in(&roots, "claude", uuid), Some(claude));
        assert_eq!(transcript_in(&roots, "codex", uuid), Some(codex));
        assert_eq!(transcript_in(&roots, "kimi", "session_1377-abc"), Some(kimi));
        // Files a crafted id could reach: next to the transcript folders, and anywhere by absolute path.
        let outside = scratch.write(".claude/secret.jsonl", "");
        scratch.write(".kimi-code/other/agents/main/wire.jsonl", "");
        scratch.write(".claude/projects/-Users-x-work/sub/nested.jsonl", "");
        let absolute = outside.to_str().unwrap().trim_end_matches(".jsonl").to_string();
        let kimi_absolute = scratch.0.join(".kimi-code/other").to_str().unwrap().to_string();
        for (kind, id) in [
            ("claude", "../../secret"),
            ("claude", "sub/nested"),
            ("claude", absolute.as_str()),
            ("codebuddy", absolute.as_str()),
            ("kimi", "../../other"),
            ("kimi", kimi_absolute.as_str()),
            ("kimi", ".."),
            ("kimi", "."),
            ("codex", ""),
            ("claude", ""),
        ] {
            assert_eq!(transcript_in(&roots, kind, id), None, "{kind} {id:?}");
        }
        for id in ["", " ", ".", "..", "a/b", "/a", "a\\b", "a\0b", "a\nb", "../a", &"a".repeat(201)] {
            assert!(!session_id_is_a_file_name(id), "{id:?}");
        }
        for id in [uuid, "session_1377-abc", "ses_1", "a.b", &"a".repeat(200)] {
            assert!(session_id_is_a_file_name(id), "{id:?}");
        }
    }

    #[test]
    fn the_codex_lookup_ends_when_folders_link_back_to_each_other() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::new("codex-cycle");
        let uuid = "0199a2b4-7c1e-7d30-9f6a-2b1c3d4e5f60";
        let rollout = scratch.write(&format!(".codex/sessions/2026/12/03/rollout-2026-12-03T10-00-00-{uuid}.jsonl"), "");
        scratch.write(".codex/sessions/2026/12/02/rollout-2026-12-02T09-00-00-0199a2b4-0000-7000-8000-000000000001.jsonl", "");
        let sessions = scratch.0.join(".codex/sessions");
        // Links back up the tree: followed, each one multiplies the walk by itself at every level.
        for (link, to) in [("2026/again", ".."), ("2026/12/up", "../.."), ("2026/12/03/here", "."), ("2026/12/03/top", "../../..")] {
            symlink(to, sessions.join(link)).unwrap();
        }
        let (done, result) = std::sync::mpsc::channel();
        let root = sessions.clone();
        std::thread::spawn(move || {
            let found = find_codex(&root, &format!("-{uuid}.jsonl"));
            let missing = find_codex(&root, "-0199a2b4-ffff-7000-8000-00000000ffff.jsonl");
            let _ = done.send((found, missing));
        });
        let (found, missing) = result.recv_timeout(std::time::Duration::from_secs(20)).expect("the lookup did not end");
        assert_eq!(found, Some(rollout.clone()));
        assert_eq!(missing, None);
        // A transcript that is itself a link to a file is still a transcript.
        let linked = sessions.join("2026/12/03/rollout-2026-12-03T11-00-00-0199a2b4-1111-7000-8000-000000000002.jsonl");
        symlink(&rollout, &linked).unwrap();
        assert_eq!(find_codex(&sessions, "-0199a2b4-1111-7000-8000-000000000002.jsonl"), Some(linked));
    }

    #[test]
    fn the_codex_lookup_stops_at_its_depth_and_entry_limits() {
        let scratch = Scratch::new("codex-bounds");
        let sessions = scratch.0.join(".codex/sessions");
        let deep = scratch.write(".codex/sessions/a/b/c/d/rollout-x-deep.jsonl", "");
        assert_eq!(find_codex_within(&sessions, "-deep.jsonl", 4, &mut { 100 }), Some(deep.clone()));
        assert_eq!(find_codex_within(&sessions, "-deep.jsonl", 3, &mut { 100 }), None);
        assert_eq!(find_codex(&sessions, "-deep.jsonl"), Some(deep));
        // The newest day is read first, so a limit on entries leaves out old days, not today.
        for day in 1..=9 {
            for n in 0..10 {
                scratch.write(&format!(".codex/sessions/2026/11/0{day}/rollout-{n}-day{day}file{n}.jsonl"), "");
            }
        }
        // 1 (2026) + 1 (11) + 9 days + the 10 files of day 09 = 21 entries reach every file of the newest day.
        let mut left = 22;
        assert!(find_codex_within(&sessions.join("2026"), "-day9file7.jsonl", 4, &mut left).is_some());
        assert_eq!(find_codex_within(&sessions.join("2026"), "-day1file7.jsonl", 4, &mut { 22 }), None);
        assert!(find_codex_within(&sessions.join("2026"), "-day1file7.jsonl", 4, &mut { 1000 }).is_some());
    }

    #[test]
    fn a_transcript_not_written_yet_is_looked_for_again_only_after_a_wait() {
        let scratch = Scratch::new("miss-wait");
        let roots = scratch.roots();
        std::fs::create_dir_all(&roots.codex).unwrap();
        let uuid = "0199a2b4-7c1e-7d30-9f6a-2b1c3d4e5f60";
        let session = Session { agent: "codex-a", kind: "codex", session_id: uuid };
        let cache = SearchCache::default();
        let start = std::time::Instant::now();
        let at = |secs: u64| start + std::time::Duration::from_secs(secs);
        assert_eq!(cache.path_of(&roots, &session, at(0)), None);
        let rollout = scratch.write(&format!(".codex/sessions/2026/12/03/rollout-2026-12-03T10-00-00-{uuid}.jsonl"), "");
        // Within the wait the folders are not walked again, so the new file is not seen yet.
        assert_eq!(cache.path_of(&roots, &session, at(1)), None);
        assert_eq!(cache.path_of(&roots, &session, at(2)), Some(rollout.clone()));
        // Found: remembered, with no further look.
        std::fs::rename(&rollout, scratch.0.join("moved.jsonl")).unwrap();
        assert_eq!(cache.path_of(&roots, &session, at(3)), Some(rollout));
        // The wait doubles after each miss and stops growing at MISS_WAIT_MAX.
        let never = Session { agent: "codex-b", kind: "codex", session_id: "0199a2b4-0000-7000-8000-00000000dead" };
        let mut now = 0;
        let mut waits = Vec::new();
        for _ in 0..6 {
            assert_eq!(cache.path_of(&roots, &never, at(now)), None);
            let paths = cache.paths.lock().unwrap();
            let Some(Lookup::Missing { again, wait }) = paths.get(&("codex".to_string(), never.session_id.to_string())) else { panic!("no miss kept") };
            assert_eq!(*again, at(now) + *wait);
            waits.push(wait.as_secs());
            now += wait.as_secs();
        }
        assert_eq!(waits, [2, 4, 8, 16, 16, 16]);
    }

    #[test]
    fn a_transcript_one_caller_found_is_kept_when_another_callers_earlier_miss_arrives_after_it() {
        let scratch = Scratch::new("miss-after-hit");
        let roots = scratch.roots();
        std::fs::create_dir_all(&roots.codex).unwrap();
        let uuid = "0199a2b4-7c1e-7d30-9f6a-2b1c3d4e5f61";
        let session = Session { agent: "codex-a", kind: "codex", session_id: uuid };
        let key = ("codex".to_string(), uuid.to_string());
        let cache = SearchCache::default();
        let now = std::time::Instant::now();
        let mut rollout = None;
        // The first caller looks before the file is written. Before it records its miss, the file appears and a
        // second caller looks, finds it and records it: all of that happens inside the first caller's look.
        let late = cache.path_with(&session, now, || {
            let missed = transcript_in(&roots, session.kind, session.session_id);
            assert_eq!(missed, None);
            let written = scratch.write(&format!(".codex/sessions/2026/12/03/rollout-2026-12-03T10-00-00-{uuid}.jsonl"), "");
            assert_eq!(cache.path_of(&roots, &session, now), Some(written.clone()));
            rollout = Some(written);
            missed
        });
        let rollout = rollout.unwrap();
        // The hit stays, the late caller answers with it, and no wait was started.
        assert!(matches!(cache.paths.lock().unwrap().get(&key), Some(Lookup::Found(path)) if *path == rollout));
        assert_eq!(late, Some(rollout.clone()));
        assert_eq!(cache.path_of(&roots, &session, now), Some(rollout));
    }

    #[test]
    fn the_same_id_under_two_clis_is_two_conversations() {
        let scratch = Scratch::new("same-id");
        let roots = scratch.roots();
        let id = "0199a2b4-7c1e-7d30-9f6a-2b1c3d4e5f60";
        scratch.write(&format!(".claude/projects/-Users-x-work/{id}.jsonl"), "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"said to Claude\"}}\n");
        scratch.write(&format!(".codex/sessions/2026/12/03/rollout-2026-12-03T10-00-00-{id}.jsonl"), "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"said to Codex\"}]}}\n");
        let cache = SearchCache::default();
        let sessions = [Session { agent: "claude-a", kind: "claude", session_id: id }, Session { agent: "codex-a", kind: "codex", session_id: id }];
        let hits = cache.search_in(&roots, &sessions, "said to");
        assert_eq!(hits.iter().map(|h| (h.agent.as_str(), h.snippet.as_str())).collect::<Vec<_>>(), [("claude-a", "said to Claude"), ("codex-a", "said to Codex")]);
    }

    fn user_line(text: &str) -> String {
        format!("{}\n", serde_json::json!({"type":"user","message":{"role":"user","content":text}}))
    }

    fn message_bytes(msgs: &Vec<Msg>) -> usize {
        msgs.capacity() * size_of::<Msg>() + msgs.iter().map(|m| m.text.capacity()).sum::<usize>()
    }

    fn retained_messages(cache: &SearchCache) -> usize {
        let slots: Vec<_> = cache.files.lock().unwrap().values().cloned().collect();
        slots.iter().map(|slot| message_bytes(&slot.lock().unwrap().msgs)).sum()
    }

    #[test]
    #[ignore = "measurement for docs/design/performance.md, row 16. Writes 144 MiB of temporary transcripts"]
    fn measure_search_retention() {
        let scratch = Scratch::new("measure-search");
        let cache = SearchCache::default();
        let names: Vec<_> = (0..24).map(|n| format!("chat{n}")).collect();
        let sessions: Vec<_> = names.iter().map(|n| Session { agent: n, kind: "codex", session_id: n }).collect();
        let tool = format!("{}\n", serde_json::json!({"type":"function_call_output","output":"x".repeat(32768)}));
        let last = format!("{} 最后 Needle", "z".repeat(32768));
        let text = (tool.clone() + &user_line(&format!("{} Needle", "y".repeat(32768)))).repeat(95)
            + &tool + &format!("{}\n", serde_json::json!({"type":"assistant","message":{"role":"assistant","content":last}}));
        // Baseline policy: push every parsed message. The 24 transcripts have identical content.
        let mut all = Vec::new();
        for msg in text.lines().filter_map(said) { all.push(msg); }
        for n in &names {
            let path = scratch.write(&format!("{n}.jsonl"), &text);
            cache.paths.lock().unwrap().insert(("codex".into(), n.clone()), Lookup::Found(path));
        }
        cache.warm(&sessions);
        let retained = retained_messages(&cache);
        eprintln!("{} bytes of logs, {} bytes of messages with no cap, {retained} retained", text.len() * names.len(), message_bytes(&all) * names.len());
        assert!(retained <= TEXT_BUDGET);
        let hits = cache.search(&sessions, "needle");
        assert_eq!(hits.len(), names.len());
        assert!(hits.iter().all(|h| h.count == 96 && !h.user && h.snippet.ends_with("最后 Needle")));
    }

    #[test]
    fn long_conversations_share_one_text_budget_and_stay_searchable() {
        let scratch = Scratch::new("search-budget");
        let roots = scratch.roots();
        let cache = SearchCache::default();
        let names: Vec<_> = (0..12).map(|n| format!("tab{n}")).collect();
        let sessions: Vec<_> = names.iter().map(|name| Session { agent: name, kind: "claude", session_id: name }).collect();
        let line = user_line(&format!("early needle {}", "a".repeat(256 * 1024)));
        let text = line.repeat(8) + &user_line("最后 NEEDLE");
        for name in &names {
            scratch.write(&format!(".claude/projects/-w/{name}.jsonl"), &text);
        }
        // Simultaneous first reads compete for the same allowance without holding the map lock during I/O.
        std::thread::scope(|scope| {
            for session in &sessions {
                let (cache, roots) = (&cache, &roots);
                scope.spawn(move || {
                    let hits = cache.search_in(roots, std::slice::from_ref(session), "needle");
                    assert_eq!(hits[0].count, 9);
                });
            }
        });
        for _ in 0..2 {
            let hits = cache.search_in(&roots, &sessions, "needle");
            assert_eq!(hits.len(), sessions.len());
            assert!(hits.iter().all(|h| h.count == 9 && h.user && h.snippet == "最后 NEEDLE"));
            let retained = retained_messages(&cache);
            assert_eq!(retained, cache.retained.load(Ordering::Relaxed));
            assert!(retained <= 16 * 1024 * 1024, "cached {retained} bytes of messages");
        }
        let reader = cache.files.lock().unwrap().values().find(|s| !s.lock().unwrap().msgs.is_empty()).unwrap().clone();
        cache.keep_only(&[]);
        assert_eq!(retained_messages(&cache), 0);
        assert!(cache.retained.load(Ordering::Relaxed) > 0, "the outstanding reader still holds its messages");
        drop(reader);
        assert_eq!(cache.retained.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn one_busy_transcript_cannot_fill_the_shared_message_budget() {
        let scratch = Scratch::new("busy-transcript");
        let cache = SearchCache::default();
        let session = Session { agent: "busy", kind: "codex", session_id: "a" };
        let link = |text: &str| format!("{}\n", serde_json::json!({"type":"assistant","message":{"role":"assistant","content":text}}));
        let text = link("[Old](old.md)") + &user_line(&format!("large {}", "x".repeat(1536 * 1024))).repeat(2) + &asked("waiting")
            + &link("[New](new.md) NEEDLE");
        let path = scratch.write("test.jsonl", &text);
        cache.paths.lock().unwrap().insert(("codex".into(), "a".into()), Lookup::Found(path.clone()));
        let sessions = std::slice::from_ref(&session);
        cache.warm(sessions);
        assert_eq!(cache.pending_questions(sessions)["a"].len(), 1);
        assert_eq!(cache.search(sessions, "large")[0].count, 2);
        assert_eq!(cache.search(sessions, "needle")[0].snippet, "[New](new.md) NEEDLE");
        assert_eq!(cache.codex_file_link_labels(&session).iter().map(|l| l.label.clone()).collect::<Vec<_>>(), ["New", "Old"]);
        assert!(retained_messages(&cache) <= 2 * 1024 * 1024);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut file, question_answer("request_user_input_async", "waiting", &[0]).as_bytes()).unwrap();
        assert_eq!(cache.pending_questions(sessions)["a"].len(), 1, "partial answer");
        std::io::Write::write_all(&mut file, format!("\n{}{}", link("[Old](https://example.org)"), user_line("newer needle")).as_bytes()).unwrap();
        assert!(cache.pending_questions(sessions).is_empty());
        let hit = cache.search(sessions, "needle").pop().unwrap();
        assert_eq!((hit.count, hit.snippet.as_str(), hit.user), (2, "newer needle", true));
        assert_eq!(cache.codex_file_link_labels(&session).iter().map(|l| l.label.clone()).collect::<Vec<_>>(), ["New"]);
        assert!(retained_messages(&cache) <= 2 * 1024 * 1024);
        // Roll even the link window off disk, then replace the file. Neither old text nor its budget survives.
        std::io::Write::write_all(&mut file, link("plain").repeat(32).as_bytes()).unwrap();
        assert!(cache.codex_file_link_labels(&session).is_empty());
        let replacement = scratch.write("replacement", &link("[replacement](replacement.md)"));
        std::fs::rename(&replacement, &path).unwrap();
        assert!(cache.search(sessions, "needle").is_empty());
        assert_eq!(cache.search(sessions, "replacement")[0].count, 1);
        assert!(!cache.slot(&path).lock().unwrap().recent(None, |_| panic!("cannot trust a label without a current transcript")));
        assert_eq!(retained_messages(&cache), cache.retained.load(Ordering::Relaxed));
    }

    #[test]
    fn skipped_tool_output_does_not_make_an_unbounded_list_of_ranges() {
        let scratch = Scratch::new("range-limit");
        let roots = scratch.roots();
        let cache = SearchCache::default();
        let session = Session { agent: "log", kind: "claude", session_id: "sparse" };
        let line = user_line("needle") + "{\"type\":\"tool_output\",\"data\":\"needle\"}\n";
        let text = user_line(&"x".repeat(PER_TRANSCRIPT + 1)) + &line.repeat(MAX_RANGES * 2) + &user_line("newest Needle");
        let path = scratch.write(".claude/projects/-w/sparse.jsonl", &text);
        for _ in 0..2 {
            let hit = cache.search_in(&roots, std::slice::from_ref(&session), "needle").pop().unwrap();
            assert_eq!((hit.count, hit.snippet.as_str()), (MAX_RANGES * 2 + 1, "newest Needle"));
            let slot = cache.slot(&path);
            let idx = slot.lock().unwrap();
            assert!(idx.ranges.len() <= MAX_RANGES);
            assert_eq!(idx.offset, text.len() as u64);
        }
    }

    #[test]
    fn a_cold_search_releases_the_index_and_keeps_its_own_open_file() {
        let scratch = Scratch::new("search-snapshot");
        let cache = SearchCache::default();
        let session = Session { agent: "chat", kind: "codex", session_id: "chat" };
        let path = scratch.write("test.jsonl", &(user_line(&"x".repeat(PER_TRANSCRIPT + 1)) + &user_line("old needle")));
        cache.paths.lock().unwrap().insert(("codex".into(), "chat".into()), Lookup::Found(path.clone()));
        let query = Query::new("needle");
        let snapshot = cache.with_index(&scratch.roots(), &session, false, |idx, file| SearchSnapshot::new(idx, file, &query)).unwrap();
        assert!(!snapshot.ranges.is_empty());
        assert!(cache.slot(&path).try_lock().is_ok());
        // The watcher can process a new file at this path while the old search is still to read its ranges.
        let replacement = scratch.write("new", &(asked("next") + &user_line("new needle")));
        std::fs::rename(replacement, &path).unwrap();
        let sessions = std::slice::from_ref(&session);
        assert_eq!(cache.pending_questions(sessions)["chat"].len(), 1);
        assert_eq!(snapshot.finish(&query).unwrap(), Some((1, "old needle".into(), true)));
        assert_eq!(cache.search(sessions, "needle")[0].snippet, "new needle");
    }

    #[test]
    fn a_longer_in_place_rewrite_rebuilds_a_broken_message_range() {
        let scratch = Scratch::new("longer-rewrite");
        let cache = SearchCache::default();
        let session = Session { agent: "chat", kind: "codex", session_id: "chat" };
        let prefix = user_line("first needle") + &user_line(&"x".repeat(PER_TRANSCRIPT + 1));
        let path = scratch.write("test.jsonl", &(prefix.clone() + "{} \n" + &user_line("old needle")));
        cache.paths.lock().unwrap().insert(("codex".into(), "chat".into()), Lookup::Found(path.clone()));
        let sessions = std::slice::from_ref(&session);
        cache.warm(sessions);
        // Same inode, more bytes, but the old end of the last message is now inside the new one.
        std::fs::write(&path, prefix.clone() + "{} \n" + &user_line("new longer needle") + &asked("new")).unwrap();
        for _ in 0..2 {
            let hits = cache.search(sessions, "needle");
            assert_eq!(hits.len(), 1);
            assert_eq!((hits[0].count, hits[0].snippet.as_str()), (2, "new longer needle"));
            assert_eq!(cache.pending_questions(sessions)["chat"].len(), 1);
        }
        // Move just the start of the second range back one byte. Its final newline stays in place.
        std::fs::write(&path, prefix + "{}\n" + &user_line("new! longer needle") + &asked("new") + "{}\n").unwrap();
        let hits = cache.search(sessions, "needle");
        assert_eq!((hits[0].count, hits[0].snippet.as_str()), (2, "new! longer needle"));
    }

    #[test]
    fn cold_search_matches_decoded_messages_even_with_escapes_and_joined_text() {
        let scratch = Scratch::new("decoded-search");
        let transcript = [
            r#"{"type":"message","role":"assistant","content":[{"type":"text","text":"  One "},{"type":"text","text":" Two  "}]}"#,
            r#"{"type":"message","role":"user","content":"\u4f60\u597d \u0043oDeX \\ \" \t \nNEXT"}"#,
            r#"{"type":"message","role":"user","content":"查找 codex in 中文"}"#,
            r#"{"type":"message","role":"assistant","content":"<system> not a hit"}"#,
            r#"{"type":"message","role":"user","content":"a visible message","hidden":"not a hit"}"#,
            r#"{"type":"message","role":"assistant","content":"nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn needle"}"#,
        ];
        let path = scratch.write("test.jsonl", &(transcript.join("\n") + "\n"));
        let mut idx = FileIdx::new(Arc::new(AtomicUsize::new(TEXT_BUDGET)));
        let file = catch_up(&path, &mut idx, false).unwrap();
        assert!(idx.msgs.is_empty());
        let msgs: Vec<_> = transcript.iter().filter_map(|line| said(line)).collect();
        for term in ["one\ntWo", "你好", "CODEX", "\\", "\"", "\t", "NEXT", "中文", "查找 Codex", "not a hit",
            "nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn NEEdle", "neeDLE", "a visible message", "message", "role"]
        {
            let hits: Vec<_> = msgs.iter().filter_map(|msg| {
                let at = msg.text.to_ascii_lowercase().find(&term.to_ascii_lowercase())?;
                Some((snippet(&msg.text, at, term.len()), msg.user))
            }).collect();
            let expected = hits.last().map(|(text, user)| (hits.len(), text.clone(), *user));
            let query = Query::new(term);
            let snapshot = SearchSnapshot::new(&idx, Some(file.try_clone().unwrap()), &query);
            assert_eq!(snapshot.finish(&query).unwrap(), expected, "{term:?}");
        }
    }

    #[test]
    fn a_search_of_one_transcript_does_not_wait_for_another_being_read() {
        let scratch = Scratch::new("per-file-lock");
        let roots = scratch.roots();
        scratch.write(".claude/projects/-w/slow.jsonl", &user_line("slow one"));
        scratch.write(".claude/projects/-w/quick.jsonl", &user_line("quick one"));
        let cache = SearchCache::default();
        let (entered, is_inside) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (answered, answer) = std::sync::mpsc::channel();
        let (cache, roots) = (&cache, &roots);
        std::thread::scope(|scope| {
            // One caller is in the middle of the slow transcript, holding whatever lock that takes.
            scope.spawn(move || {
                cache.with_index(roots, &Session { agent: "slow", kind: "claude", session_id: "slow" }, false, |_, _| {
                    entered.send(()).unwrap();
                    let _ = released.recv_timeout(std::time::Duration::from_secs(20));
                });
            });
            is_inside.recv().unwrap();
            scope.spawn(move || {
                let hits = cache.search_in(roots, &[Session { agent: "quick", kind: "claude", session_id: "quick" }], "quick");
                let _ = answered.send(hits.len());
            });
            let got = answer.recv_timeout(std::time::Duration::from_secs(5));
            release.send(()).unwrap();
            assert_eq!(got, Ok(1), "the other transcript's search waited for the slow one");
        });
    }

    #[test]
    fn two_callers_on_one_transcript_read_each_message_once() {
        let scratch = Scratch::new("same-file");
        let roots = scratch.roots();
        let path = scratch.write(".claude/projects/-w/shared.jsonl", "");
        let cache = SearchCache::default();
        let session = Session { agent: "a", kind: "claude", session_id: "shared" };
        let mut text = String::new();
        for round in 0..20 {
            for n in 0..50 {
                text.push_str(&user_line(&format!("needle {round}-{n}")));
            }
            std::fs::write(&path, &text).unwrap();
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        let hits = cache.search_in(&roots, std::slice::from_ref(&session), "needle");
                        assert_eq!(hits[0].count, (round + 1) * 50);
                    });
                }
            });
        }
    }

    #[test]
    fn a_line_too_long_to_hold_is_passed_over_and_the_rest_is_read_once() {
        let scratch = Scratch::new("long-message");
        let path = scratch.write("t.jsonl", "");
        let long = user_line(&format!("oversized {}", "x".repeat(MAX_LINE as usize)));
        std::fs::write(&path, format!("{}{long}{}{}", user_line("before"), user_line("after"), "{\"type\":\"user\",\"mess")).unwrap();
        let mut idx = FileIdx::default();
        catch_up(&path, &mut idx, false).unwrap();
        assert_eq!(idx.msgs.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["before", "after"]);
        let unfinished = "{\"type\":\"user\",\"mess".len() as u64;
        assert_eq!(idx.offset, std::fs::metadata(&path).unwrap().len() - unfinished);
        // A long line still being written is not counted until its end is there.
        let mut growing = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        let rest = user_line(&"y".repeat(MAX_LINE as usize + 10));
        let (first, second) = rest.split_at(rest.len() - 5);
        std::io::Write::write_all(&mut growing, format!("age\":{{\"role\":\"user\",\"content\":\"third\"}}}}\n{first}").as_bytes()).unwrap();
        catch_up(&path, &mut idx, false).unwrap();
        let held = idx.offset;
        assert_eq!(idx.msgs.last().unwrap().text, "third");
        catch_up(&path, &mut idx, false).unwrap();
        assert_eq!(idx.offset, held);
        std::io::Write::write_all(&mut growing, format!("{second}{}", user_line("last")).as_bytes()).unwrap();
        catch_up(&path, &mut idx, false).unwrap();
        assert_eq!(idx.msgs.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["before", "after", "third", "last"]);
        assert_eq!(idx.offset, std::fs::metadata(&path).unwrap().len());
    }

    #[test]
    fn a_deleted_transcript_is_forgotten_and_found_again_where_it_moved() {
        let scratch = Scratch::new("deleted");
        let roots = scratch.roots();
        let path = scratch.write(".claude/projects/-w-old/moved.jsonl", &user_line("needle in the old place"));
        let cache = SearchCache::default();
        let session = Session { agent: "a", kind: "claude", session_id: "moved" };
        assert_eq!(cache.search_in(&roots, std::slice::from_ref(&session), "needle").len(), 1);
        std::fs::remove_file(&path).unwrap();
        // Nothing is answered from a file that is gone, and nothing is kept for it.
        assert!(cache.search_in(&roots, std::slice::from_ref(&session), "needle").is_empty());
        assert!(cache.files.lock().unwrap().is_empty() && cache.paths.lock().unwrap().is_empty());
        scratch.write(".claude/projects/-w-new/moved.jsonl", &user_line("needle in the new place"));
        let hits = cache.search_in(&roots, std::slice::from_ref(&session), "needle");
        assert_eq!(hits.iter().map(|h| h.snippet.as_str()).collect::<Vec<_>>(), ["needle in the new place"]);
    }

    #[test]
    fn a_session_that_is_gone_no_longer_takes_memory() {
        let scratch = Scratch::new("keep-only");
        let roots = scratch.roots();
        scratch.write(".claude/projects/-w/open.jsonl", &user_line("needle open"));
        scratch.write(".claude/projects/-w/closed.jsonl", &user_line("needle closed"));
        let cache = SearchCache::default();
        let open = Session { agent: "a", kind: "claude", session_id: "open" };
        let closed = Session { agent: "b", kind: "claude", session_id: "closed" };
        let unwritten = Session { agent: "c", kind: "claude", session_id: "unwritten" };
        assert_eq!(cache.search_in(&roots, &[Session { ..open }, Session { ..closed }, Session { ..unwritten }], "needle").len(), 2);
        assert_eq!((cache.files.lock().unwrap().len(), cache.paths.lock().unwrap().len()), (2, 3));
        cache.keep_only(std::slice::from_ref(&open));
        assert_eq!((cache.files.lock().unwrap().len(), cache.paths.lock().unwrap().len()), (1, 1));
        // What is kept is still caught up from where it was, not read again.
        assert_eq!(cache.search_in(&roots, std::slice::from_ref(&open), "needle")[0].count, 1);
        cache.keep_only(&[]);
        assert!(cache.files.lock().unwrap().is_empty() && cache.paths.lock().unwrap().is_empty());
    }

    #[test]
    fn a_file_name_with_a_line_number_is_a_file_not_a_web_address() {
        for file in ["main.rs:42", "main.rs:42:7", "file://main.rs:42", "src/main.rs:42", "/w/main.rs:42:7", "notes.md", "a.b.rs:3", "读我.md:12"] {
            assert!(local_file_target(file), "{file}");
        }
        // Still a scheme or a host, whatever follows the colon; `app/src/links.ts` reads these the same way.
        for other in ["mailto:42", "tel:5551234", "localhost:3000", "localhost:3000:1", "https://example.com:8080", "vscode:42", "main.rs:", "main.rs:x", "x.1:2", "", "#L42"] {
            assert!(!local_file_target(other), "{other}");
        }
        let reply = "[handler](main.rs:42) [设置](settings.json:7:3) [端口](localhost:3000)";
        let mut labels = Vec::new();
        file_link_labels(reply, &mut labels);
        reject_conflicting_file_labels(reply, &mut labels);
        labels.retain(|link| local_file_target(&link.target));
        assert_eq!(labels, vec![
            CodexFileLink { label: "handler".into(), target: "main.rs:42".into() },
            CodexFileLink { label: "设置".into(), target: "settings.json:7:3".into() },
        ]);
        // The same title on a file with a line number and on another file is two files, not a conflict.
        let both = "[入口](main.rs:42) [入口](src/lib.rs)";
        let mut labels = Vec::new();
        file_link_labels(both, &mut labels);
        reject_conflicting_file_labels(both, &mut labels);
        assert_eq!(labels.iter().map(|l| l.target.as_str()).collect::<Vec<_>>(), ["main.rs:42", "src/lib.rs"]);
    }

    #[test]
    fn the_close_path_reads_open_questions_strictly() {
        let dir = crate::test_dir::root().join(format!("shifu-strict-questions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-x.jsonl");
        std::fs::write(&path, quiet("q")).unwrap();
        assert_eq!(strict_questions(&path), Ok(0));
        // A question tool accepted a moment later is seen on the next look, with no wait for any watcher.
        std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&path).unwrap(), asked("r").as_bytes()).unwrap();
        assert_eq!(strict_questions(&path), Ok(1));
        // An event still being written: unknown, not "none".
        std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&path).unwrap(), b"{\"type\":\"resp").unwrap();
        assert!(strict_questions(&path).is_err());
        // Unreadable: unknown.
        assert!(strict_questions(&dir.join("missing.jsonl")).is_err());
        assert!(strict_questions(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_question_appended_while_the_close_path_reads_is_unknown_not_none() {
        let dir = crate::test_dir::root().join(format!("shifu-growing-transcript-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-g.jsonl");
        std::fs::write(&path, format!("{}{}{}", quiet("a"), quiet("b"), quiet("c"))).unwrap();
        let mut appended = false;
        let outcome = strict_questions_with(&path, &mut |n| {
            if n == 0 && !appended {
                appended = true;
                std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&path).unwrap(), asked("late").as_bytes()).unwrap();
            }
        });
        assert!(outcome.is_err(), "missed a question appended during the scan: {outcome:?}");
        assert_eq!(strict_questions(&path), Ok(1));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_question_event_is_unknown_in_the_close_path() {
        let dir = crate::test_dir::root().join(format!("shifu-damaged-question-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-d.jsonl");
        let whole = question_call("request_user_input", "s", serde_json::json!([{"question":"Ship?"}]));
        std::fs::write(&path, format!("{whole}\n")).unwrap();
        assert_eq!(strict_questions(&path), Ok(1));
        // Its closing delimiters lost, its newline still there.
        std::fs::write(&path, format!("{}\n", whole.trim_end_matches('}'))).unwrap();
        assert!(strict_questions(&path).is_err(), "a damaged question read as none");
        // A question call whose arguments cannot be read is unknown too.
        let bad_args = serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":"request_user_input","call_id":"t","arguments":"{\"questions\": ["}}).to_string();
        std::fs::write(&path, format!("{bad_args}\n")).unwrap();
        assert!(strict_questions(&path).is_err());
        // Search stays lenient: the same damaged line is skipped there.
        let mut lenient = PendingQuestions::default();
        lenient.observe(whole.trim_end_matches('}').as_bytes());
        assert!(lenient.items().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_async_question_blocks_a_close_until_its_outcome_is_known() {
        let dir = crate::test_dir::root().join(format!("shifu-ack-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-a.jsonl");
        let call = question_call("request_user_input_async", "q", serde_json::json!([{"title":"Ship?"}]));
        let with = |ack: Option<String>| {
            std::fs::write(&path, format!("{call}\n{}", ack.map(|a| format!("{a}\n")).unwrap_or_default())).unwrap();
            strict_questions(&path)
        };
        assert_eq!(with(Some(question_output("q", serde_json::json!({"accepted":true})))), Ok(1), "accepted: open");
        assert_eq!(with(Some(question_output("q", serde_json::json!({"accepted":false})))), Ok(0), "declined");
        assert_eq!(with(Some(question_output("q", serde_json::json!({"error":"unavailable"})))), Ok(0), "tool failure");
        // Not acknowledged yet: the question may be on screen any moment, so it blocks.
        assert!(with(None).is_ok_and(|n| n > 0), "no acknowledgement counted as no question");
        // An acknowledgement whose own JSON is cut short, inside an otherwise valid line: unknown.
        let cut = serde_json::json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"q","output":"{\"accepted\": tr"}}).to_string();
        assert!(with(Some(cut)).is_err(), "a malformed acknowledgement read as none");
        // One that says nothing recognisable: unknown as well.
        assert!(with(Some(question_output("q", serde_json::json!({"shown":"maybe"})))).is_err());
        // A failure only counts when it says so: a non-empty error, or a failed status.
        assert_eq!(with(Some(question_output("q", serde_json::json!({"error":{"code":"unavailable"}})))), Ok(0));
        assert_eq!(with(Some(question_output("q", serde_json::json!({"status":"failed"})))), Ok(0));
        for ambiguous in [
            serde_json::json!({"status":"pending","error":null}),
            serde_json::json!({"error":false}),
            serde_json::json!({"error":""}),
            serde_json::json!({"error":{}}),
            serde_json::json!({"error":[]}),
            serde_json::json!({"error":0}),
            serde_json::json!({"accepted":null}),
            serde_json::json!({"status":"pending"}),
        ] {
            assert!(with(Some(question_output("q", ambiguous.clone()))).is_err(), "{ambiguous} cleared the question");
        }
        // Search keeps counting only questions known to be shown.
        let mut lenient = PendingQuestions::default();
        lenient.observe(call.as_bytes());
        assert!(lenient.items().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_line_too_long_to_hold_is_unknown() {
        let dir = crate::test_dir::root().join(format!("shifu-long-line-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-l.jsonl");
        let long = question_output("work", serde_json::json!({"output":"x".repeat(MAX_LINE as usize)}));
        std::fs::write(&path, format!("{}{long}\n", quiet("q"))).unwrap();
        assert!(strict_questions(&path).unwrap_err().contains("MiB"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn pack(text: &str) -> Vec<u8> {
        zstd::stream::encode_all(text.as_bytes(), 3).unwrap()
    }

    #[test]
    fn a_packed_transcript_is_judged_as_the_plain_one_is() {
        let scratch = Scratch::new("packed");
        let (roots, day) = (scratch.roots(), scratch.0.join(".codex/sessions/2026/12/20"));
        std::fs::create_dir_all(&day).unwrap();
        let (plain, packed) = (day.join("rollout-2026-12-20T10-00-00-s1.jsonl"), day.join("rollout-2026-12-20T10-00-00-s1.jsonl.zst"));
        let meta = |id: &str| format!("{}\n", serde_json::json!({"type":"session_meta","payload":{"id":id}}));
        let call = |tool: &str| format!("{}\n", question_call(tool, "q", serde_json::json!([{"id":"a","title":"Ship?"}])));
        let output = |value: Value| format!("{}\n", question_output("q", value));
        let answered = |ids: &[usize]| format!("{}\n", question_answer("request_user_input_async", "q", ids));
        for (what, text, open) in [
            ("nothing asked", quiet("w"), Some(0)),
            ("asked", asked("q"), Some(1)),
            ("answered", asked("q") + &answered(&[0]), Some(0)),
            ("asked after much else", quiet("w").repeat(20_000) + &asked("q"), Some(1)),
            // Codex writes the parent's header into a fork as well.
            ("a fork", meta("s1") + &meta("parent") + &quiet("w"), Some(0)),
            ("a fork that asked", meta("s1") + &meta("parent") + &asked("q"), Some(1)),
            ("a menu on screen", call("request_user_input"), Some(1)),
            ("a menu answered", call("request_user_input") + &output(serde_json::json!({"answers":{"a":{"answers":["yes"]}}})), Some(0)),
            // What Codex writes for one that timed out, and for one that was passed over.
            ("a menu nobody answered", call("request_user_input") + &output(serde_json::json!({"answers":{}})), Some(0)),
            ("a menu passed over", call("request_user_input") + &output(serde_json::json!({"answers":{"a":{"answers":[]}}})), Some(0)),
            ("an unclear receipt", call("request_user_input_async") + &output(serde_json::json!({"shown":"maybe"})), None),
            ("an event being written", quiet("w") + "{\"type\":\"resp", None),
        ] {
            std::fs::write(&plain, &text).unwrap();
            assert_eq!(open_questions_in(&roots, "s1").ok(), open, "{what}, plain");
            std::fs::remove_file(&plain).unwrap();
            std::fs::write(&packed, pack(&text)).unwrap();
            assert_eq!(open_questions_in(&roots, "s1").ok(), open, "{what}, packed");
            assert_eq!(std::fs::read(&packed).unwrap(), pack(&text), "{what}: only read");
            assert_eq!(std::fs::read_dir(&day).unwrap().count(), 1, "{what}: nothing was unpacked beside it");
            std::fs::remove_file(&packed).unwrap();
        }
        // Codex has unpacked it again to go on: the plain one is the conversation now.
        std::fs::write(&packed, pack(&quiet("w"))).unwrap();
        std::fs::write(&plain, asked("q")).unwrap();
        assert_eq!(open_questions_in(&roots, "s1"), Ok(1));
        // Another session's file is not this one's, and closing and replying still go by the plain one alone.
        assert!(open_questions_in(&roots, "s2").is_err() && open_questions_in(&roots, "../s1").is_err());
        std::fs::remove_file(&plain).unwrap();
        assert_eq!(transcript_in(&roots, "codex", "s1"), None);
    }

    #[test]
    fn a_damaged_packed_transcript_is_unknown_never_clear() {
        let scratch = Scratch::new("packed-damage");
        let path = scratch.write(".codex/sessions/2026/12/20/rollout-x-s1.jsonl.zst", "");
        let read = |bytes: &[u8]| { std::fs::write(&path, bytes).unwrap(); open_questions_in(&scratch.roots(), "s1") };
        let whole = pack(&quiet("w"));
        assert_eq!(read(&whole), Ok(0));
        assert!(read(b"").is_err() && read(&pack("")).is_err(), "nothing in it");
        for cut in [1, 5, whole.len() / 2, whole.len() - 1] { assert!(read(&whole[..cut]).is_err(), "cut off at {cut}"); }
        assert!(read(&[&whole[..], b"junk"].concat()).is_err(), "something else behind it");
        assert!(read(quiet("w").as_bytes()).is_err(), "not packed at all");
        // Packed in several pieces, it is read to the last one.
        assert_eq!(read(&[whole.clone(), pack(&asked("q"))].concat()), Ok(1));
        // One that Codex packs anew, or goes on writing, while it is read.
        for next in [pack(&asked("q")), [whole.clone(), pack(&asked("q"))].concat()] {
            std::fs::write(&path, &whole).unwrap();
            let mut swapped = false;
            let read = strict_questions_through(&path, &|file| Ok(Box::new(zstd::stream::read::Decoder::new(file)?)), &mut |_| if !swapped {
                swapped = true;
                let other = path.with_extension("new");
                std::fs::write(&other, &next).unwrap();
                std::fs::rename(&other, &path).unwrap();
            });
            assert!(swapped && read.is_err(), "{read:?}");
        }
    }

    #[test]
    fn a_replaced_transcript_is_read_again_from_the_start() {
        let dir = crate::test_dir::root().join(format!("shifu-replaced-transcript-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-y.jsonl");
        std::fs::write(&path, quiet("q")).unwrap();
        let cache = SearchCache::default();
        assert_eq!(cache.questions_at(&path), 0);
        // Replaced by a file of exactly the same length that does hold a question.
        let next = dir.join("next.jsonl");
        std::fs::write(&next, asked("q")).unwrap();
        assert_eq!(std::fs::metadata(&next).unwrap().len(), std::fs::metadata(&path).unwrap().len());
        std::fs::rename(&next, &path).unwrap();
        assert_eq!(cache.questions_at(&path), 1, "the cache kept the old file's offset");
        assert_eq!(strict_questions(&path), Ok(1));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn question_ids_follow_call_and_original_index_even_for_identical_titles() {
        let mut pending = PendingQuestions::default();
        pending.observe(question_call("request_user_input_async", "call-a", serde_json::json!([{"title":"Continue?"},{"title":"Continue?"}])).as_bytes());
        pending.observe(question_output("call-a", serde_json::json!({"accepted":true})).as_bytes());
        let original = pending.items();
        assert_ne!(original[0].id, original[1].id);
        pending.observe(question_answer("request_user_input_async", "call-a", &[0]).as_bytes());
        assert_eq!(pending.items(), [original[1].clone()]);
        pending.observe(question_call("request_user_input_async", "call-b", serde_json::json!([{"title":"Continue?"}])).as_bytes());
        pending.observe(question_output("call-b", serde_json::json!({"accepted":true})).as_bytes());
        let current = pending.items();
        assert_eq!(current[0], original[1]);
        assert_eq!(current[1].title, original[0].title);
        assert_ne!(current[1].id, original[0].id);
        assert_ne!(current[1].id, original[1].id);
    }

    #[test]
    fn async_questions_survive_acceptance_and_work_until_each_exact_answer() {
        let mut pending = PendingQuestions::default();
        pending.observe(question_call("request_user_input_async", "call-a", serde_json::json!([{"title":"Choose a format"},{"title":"Choose a language"}])).as_bytes());
        assert!(pending.items().is_empty());
        pending.observe(question_output("work", serde_json::json!({"output":"done"})).as_bytes());
        assert!(pending.items().is_empty());
        pending.observe(question_output("call-a", serde_json::json!({"accepted":true})).as_bytes());
        pending.observe(br#"{"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"work","arguments":"{}"}}"#);
        pending.observe(question_output("work", serde_json::json!({"output":"done"})).as_bytes());
        assert_eq!(question_titles(&pending.items()), ["Choose a format", "Choose a language"]);
        pending.observe(question_answer("request_user_input_async", "other-call", &[0]).as_bytes());
        pending.observe(question_answer("request_user_input", "call-a", &[0]).as_bytes());
        assert_eq!(pending.items().len(), 2);
        pending.observe(question_answer("request_user_input_async", "call-a", &[1]).as_bytes());
        assert_eq!(question_titles(&pending.items()), ["Choose a format"]);
        pending.observe(question_answer("request_user_input_async", "call-a", &[0, 1]).as_bytes());
        assert!(pending.items().is_empty());
    }

    #[test]
    fn failed_async_requests_and_completed_sync_requests_do_not_stay_pending() {
        let mut pending = PendingQuestions::default();
        for output in [serde_json::json!({"accepted":false}),serde_json::json!({"error":"unavailable"})] {
            pending.observe(question_call("functions.request_user_input_async", "failure", serde_json::json!([{"title":"Pick one"}])).as_bytes());
            pending.observe(question_output("failure", output).as_bytes());
            assert!(pending.items().is_empty());
        }
        pending.observe(question_call("request_user_input", "sync", serde_json::json!([{"id":"format","question":"Which format?"}])).as_bytes());
        assert_eq!(question_titles(&pending.items()), ["Which format?"]);
        pending.observe(question_output("sync", serde_json::json!({"answers":{"format":{"answers":["PDF"]}}})).as_bytes());
        assert!(pending.items().is_empty());
    }

    #[test]
    fn question_projection_is_incremental_session_scoped_and_rebuilds_after_truncation() {
        let dir = crate::test_dir::root().join(format!("shifu-pending-questions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.jsonl");
        let b = dir.join("b.jsonl");
        let call = question_call("request_user_input_async", "call-a", serde_json::json!([{"title":"Confirm export"}]));
        let mut bytes = format!("{call}\n{}\n", question_output("call-a", serde_json::json!({"accepted":true})));
        let answer = question_answer("request_user_input_async", "call-a", &[0]);
        let split = answer.len() / 2;
        bytes.push_str(&answer[..split]);
        std::fs::write(&a, &bytes).unwrap();
        std::fs::write(&b, format!("{}\n{}\n",
            question_call("request_user_input_async", "call-b", serde_json::json!([{"title":"Different session"}])),
            question_output("call-b", serde_json::json!({"accepted":true}))
        )).unwrap();
        let cache = SearchCache::default();
        cache.paths.lock().unwrap().extend([(("codex".into(),"a".into()),Lookup::Found(a.clone())),(("codex".into(),"b".into()),Lookup::Found(b.clone()))]);
        let sessions = [Session { agent:"one",kind:"codex",session_id:"a" },Session { agent:"two",kind:"codex",session_id:"b" }];
        let pending = cache.pending_questions(&sessions[..1]);
        let original_id = pending["a"][0].id.clone();
        assert_eq!(pending.len(),1);
        assert_eq!(question_titles(&pending["a"]),["Confirm export"]);
        assert_eq!(cache.pending_questions(&sessions[..1]),pending);
        assert_eq!(question_titles(&cache.pending_questions(&sessions)["b"]),["Different session"]);
        bytes.push_str(&answer[split..]);
        bytes.push('\n');
        std::fs::write(&a,&bytes).unwrap();
        assert!(!cache.pending_questions(&sessions).contains_key("a"));
        assert!(cache.pending_questions(&sessions[..1]).is_empty());
        // A shorter replacement resets both the message index and pending questions.
        std::fs::write(&a,format!("{call}\n{}\n",question_output("call-a",serde_json::json!({"accepted":true})))).unwrap();
        assert_eq!(question_titles(&cache.pending_questions(&sessions[..1])["a"]),["Confirm export"]);
        let restarted = SearchCache::default();
        restarted.paths.lock().unwrap().insert(("codex".into(),"a".into()),Lookup::Found(a.clone()));
        let rebuilt = restarted.pending_questions(&sessions[..1]);
        assert_eq!(question_titles(&rebuilt["a"]),["Confirm export"]);
        assert_eq!(rebuilt["a"][0].id, original_id);
        cache.paths.lock().unwrap().insert(("claude".into(),"a".into()),Lookup::Found(a.clone()));
        assert!(cache.pending_questions(&[Session { agent:"one",kind:"claude",session_id:"a" }]).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_each_clis_messages_and_skips_tools_and_context() {
        let claude_user = r#"{"type":"user","message":{"role":"user","content":"上下分屏怎么做"}}"#;
        let claude_reply = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"用 dockview"},{"type":"tool_use","name":"Bash"}]}}"#;
        let claude_tool = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"secret output"}]}}"#;
        let claude_meta = r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"meta"}}"#;
        let codex = r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]}}"#;
        let codex_ctx = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>x</environment_context>"}]}}"#;
        let codebuddy = r#"{"type":"message","role":"user","content":[{"type":"input_text","text":"混元"}]}"#;
        let kimi = r#"{"type":"context.append_message","message":{"role":"user","content":[{"type":"text","text":"Kimi 新版"}],"toolCalls":[]}}"#;
        let got = |l: &str| said(l).map(|m| (m.user, m.text));
        assert_eq!(got(claude_user), Some((true, "上下分屏怎么做".into())));
        assert_eq!(got(claude_reply), Some((false, "用 dockview".into())));
        assert_eq!(got(claude_tool), None);
        assert_eq!(got(claude_meta), None);
        assert_eq!(got(codex), Some((false, "done".into())));
        assert_eq!(got(codex_ctx), None);
        assert_eq!(got(codebuddy), Some((true, "混元".into())));
        assert_eq!(got(kimi), Some((true, "Kimi 新版".into())));
        assert_eq!(got("not json"), None);
    }

    #[test]
    fn file_labels_include_late_reply_links_and_exclude_web_images_and_duplicates() {
        let reply = format!("{} [研究结果](</reports/a file.docx>) [研究结果](/reports/again.docx) [网站](https://example.com/a) ![图片](/reports/a.png) [邮件](mailto:a@example.com)", "长".repeat(400));
        let mut labels = Vec::new();
        file_link_labels(&reply, &mut labels);
        assert_eq!(labels, vec![
            CodexFileLink { label: "研究结果".into(), target: "/reports/a file.docx".into() },
            CodexFileLink { label: "研究结果".into(), target: "/reports/again.docx".into() },
        ]);
        file_link_labels("[普通标题](reports/a(1).md) [另一个](plain.docx)", &mut labels);
        labels.retain(|link| local_file_target(&link.target));
        assert_eq!(labels[2..], [
            CodexFileLink { label: "普通标题".into(), target: "reports/a(1).md".into() },
            CodexFileLink { label: "另一个".into(), target: "plain.docx".into() },
        ]);
    }

    #[test]
    fn styled_titles_keep_paths_across_preview_formats() {
        for ext in ["png", "mp4", "mov", "webm", "pdf", "html", "md", "docx"] {
            let path = format!("/tmp/中文 目录/演示.{ext}");
            for title in ["**查看 文件**", "*查看 文件*", "`查看 文件`", "**查看\n文件**", "查看 _文件_"] {
                let mut labels = Vec::new();
                file_link_labels(&format!("[{title}](<{path}>)"), &mut labels);
                assert_eq!(labels, [CodexFileLink { label: "查看 文件".into(), target: path.clone() }]);
            }
        }
    }

    #[test]
    fn styled_file_titles_match_terminal_text_and_share_conflict_checks() {
        let mut labels = Vec::new();
        file_link_labels("[**Video recording**](</tmp/a%20b.mp4>) [Video recording](/tmp/c.mp4) [**查看 `x`**](a.png)", &mut labels);
        assert_eq!(labels.iter().map(|l| (l.label.as_str(), l.target.as_str())).collect::<Vec<_>>(), [
            ("Video recording", "/tmp/a%20b.mp4"),
            ("Video recording", "/tmp/c.mp4"),
            ("查看 x", "a.png"),
        ]);
        reject_conflicting_file_labels("[Video recording](https://example.org) [**查看 x**](#here)", &mut labels);
        assert!(labels.iter().all(|l| l.target.is_empty()));
        for literal in ["**unfinished", "** spaced **", "****", "a**b", "my_file_name"] {
            assert_eq!(displayed_link_label(literal), literal);
        }
        assert_eq!(displayed_link_label("**a** and *b*"), "a and b");
        assert_eq!(displayed_link_label("__查看__ _文件_"), "查看 文件");
        assert_eq!(displayed_link_label(r"\*literal\*"), "*literal*");
        assert_eq!(displayed_link_label("`**literal**`"), "**literal**");
    }

    #[test]
    fn inline_code_uses_the_displayed_file_label_and_preserves_target_spelling() {
        let reply = "[试玩 `abc123`](</tmp/%E5%B0%8F%E6%B8%B8%E6%88%8F.html>) [其他](</tmp/b/%E5%B0%8F%E6%B8%B8%E6%88%8F.html>) [Open `` a`b ``](file.htm) [literal `mark](notes.md)";
        let mut labels = Vec::new();
        file_link_labels(reply, &mut labels);
        assert_eq!(labels.iter().map(|l| (l.label.as_str(), l.target.as_str())).collect::<Vec<_>>(), [
            ("试玩 abc123", "/tmp/%E5%B0%8F%E6%B8%B8%E6%88%8F.html"),
            ("其他", "/tmp/b/%E5%B0%8F%E6%B8%B8%E6%88%8F.html"),
            ("Open a`b", "file.htm"),
            ("literal `mark", "notes.md"),
        ]);
        assert_eq!(displayed_link_label(r"show \`literal\` and `code`"), "show `literal` and code");
        reject_conflicting_file_labels("[试玩 abc123](#elsewhere) [`其他`](https://example.org)", &mut labels);
        assert!(labels[0].target.is_empty() && labels[1].target.is_empty());
    }

    #[test]
    fn session_file_labels_use_only_recent_assistant_replies_and_incremental_updates() {
        let dir = crate::test_dir::root().join(format!("shifu-file-labels-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.jsonl");
        let b = dir.join("b.jsonl");
        let message = |role: &str, text: &str| format!("{}\n", serde_json::json!({"type":"response_item","payload":{"type":"message","role":role,"content":[{"type":"output_text","text":text}]}}));
        let mut text = message("assistant", "[太旧](old.md)");
        for _ in 0..32 { text.push_str(&message("assistant", "done")); }
        text.push_str(&message("user", "[用户输入](user.md)"));
        text.push_str(&message("assistant", &format!("{} [本会话成果](reports/a.docx)", "长".repeat(400))));
        std::fs::write(&a, &text).unwrap();
        std::fs::write(&b, message("assistant", "[别的会话](reports/b.docx)")).unwrap();
        let cache = SearchCache::default();
        cache.paths.lock().unwrap().extend([(("codex".into(), "a".into()), Lookup::Found(a.clone())), (("codex".into(), "b".into()), Lookup::Found(b.clone()))]);
        let session = Session { agent: "one", kind: "codex", session_id: "a" };
        assert_eq!(cache.codex_file_link_labels(&session), vec![CodexFileLink { label: "本会话成果".into(), target: "reports/a.docx".into() }]);
        text.push_str(&message("assistant", "[新成果](reports/new.docx)"));
        std::fs::write(&a, &text).unwrap();
        assert_eq!(cache.codex_file_link_labels(&session), vec![CodexFileLink { label: "新成果".into(), target: "reports/new.docx".into() }, CodexFileLink { label: "本会话成果".into(), target: "reports/a.docx".into() }]);
        text.push_str(&message("assistant", "[本会话成果](https://example.com/different)"));
        std::fs::write(&a, text).unwrap();
        assert_eq!(cache.codex_file_link_labels(&session), vec![CodexFileLink { label: "新成果".into(), target: "reports/new.docx".into() }]);
        assert!(cache.codex_file_link_labels(&Session { kind: "claude", ..session }).is_empty());
        assert_eq!(cache.codex_file_link_labels(&Session { agent: "two", kind: "codex", session_id: "b" }), vec![CodexFileLink { label: "别的会话".into(), target: "reports/b.docx".into() }]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn file_labels_reject_web_conflicts_after_the_bound_but_keep_every_file() {
        let mut labels = Vec::new();
        file_link_labels("[相同](file:///reports/a.docx) [相同](file:///reports/a.docx) [冲突](/reports/b.docx)", &mut labels);
        for i in 0..126 { file_link_labels(&format!("[file{i}](a.md)"), &mut labels); }
        assert_eq!(labels.len(), 128);
        reject_conflicting_file_labels("[冲突](https://example.com/b) [相同](/reports/other.docx)", &mut labels);
        labels.retain(|link| local_file_target(&link.target));
        assert!(!labels.iter().any(|link| link.label == "冲突"));
        assert_eq!(labels.iter().filter(|link| link.label == "相同").count(), 1);
    }

    #[test]
    fn web_citations_leave_local_slots_available_and_conflicts_work_in_either_order() {
        let citations = (0..140).map(|i| format!("[ref{i}](https://example.com/{i}) [bookmark{i}](#section{i})")).collect::<Vec<_>>().join(" ");
        let document = "[Word](</reports/report.docx>)";
        for texts in [[citations.as_str(), document], [document, citations.as_str()]] {
            let mut labels = Vec::new();
            for text in texts { file_link_labels(text, &mut labels); }
            for text in texts { reject_conflicting_file_labels(text, &mut labels); }
            labels.retain(|link| local_file_target(&link.target));
            assert_eq!(labels, vec![CodexFileLink { label: "Word".into(), target: "/reports/report.docx".into() }]);
        }
        for conflict in ["[Word](https://example.com/report)", "[Word](#section)"] {
            for texts in [[conflict, document], [document, conflict]] {
                let mut labels = Vec::new();
                for text in texts { file_link_labels(text, &mut labels); }
                for text in texts { reject_conflicting_file_labels(text, &mut labels); }
                labels.retain(|link| local_file_target(&link.target));
                assert!(labels.is_empty());
            }
        }
        // The same title under two files (two résumés, each with "PDF") keeps both, in reply order.
        let mut labels = Vec::new();
        let both = "- 应用开发 [PDF 审阅](</cv/agent.pdf>)\n- 数据分析 [PDF 审阅](</cv/data.pdf>)";
        file_link_labels(both, &mut labels);
        reject_conflicting_file_labels(both, &mut labels);
        assert_eq!(labels, vec![
            CodexFileLink { label: "PDF 审阅".into(), target: "/cv/agent.pdf".into() },
            CodexFileLink { label: "PDF 审阅".into(), target: "/cv/data.pdf".into() },
        ]);
    }

    #[test]
    fn other_link_titles_come_after_the_file_titles_flagged_and_bounded() {
        let dir = crate::test_dir::TestDir::new("shifu-other-labels");
        let a = dir.path().join("a.jsonl");
        let message = |text: &str| format!("{}\n", serde_json::json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}}));
        // A web page, a bookmark, a file, the same web page again, a title used for a file and a web page, and web
        // pages written with a title, with escapes and with a character reference.
        let reply = "[文档](https://example.com/doc) [上面](#top) [报告](/r/a.docx) [文档](https://example.com/doc) [两用](/r/b.md) [两用](https://example.com/b) \
            [带标题](https://example.com/file \"News\") [转义](https://example.com/a\\(b\\)) [实体](https://example.com/?a=1&amp;b=2) [空格](<https://example.com/a b>) \
            [括号](<https://example.com/foo)bar>)";
        std::fs::write(&a, message(reply)).unwrap();
        let cache = SearchCache::default();
        cache.paths.lock().unwrap().insert(("codex".into(), "a".into()), Lookup::Found(a.clone()));
        let session = Session { agent: "one", kind: "codex", session_id: "a" };
        let link = |label: &str, target: &str, other| CodexLinkLabel { link: CodexFileLink { label: label.into(), target: target.into() }, other };
        let labels = cache.codex_link_labels(&session);
        assert_eq!(labels, vec![
            link("报告", "/r/a.docx", false),
            // Which of the two a click on it meant cannot be told.
            link("两用", "", true),
            link("文档", "https://example.com/doc", true),
            link("上面", "#top", true),
            link("两用", "https://example.com/b", true),
            link("带标题", "https://example.com/file", true),
            link("转义", "https://example.com/a(b)", true),
            link("实体", "https://example.com/?a=1&b=2", true),
            link("空格", "https://example.com/a b", true),
            link("括号", "https://example.com/foo)bar", true),
        ]);
        // What the app reads: `other` only on the other links.
        assert_eq!(serde_json::to_value(&labels[..3]).unwrap(), serde_json::json!([
            {"label": "报告", "target": "/r/a.docx"},
            {"label": "两用", "target": "", "other": true},
            {"label": "文档", "target": "https://example.com/doc", "other": true},
        ]));
        assert_eq!(cache.codex_file_link_labels(&session), vec![CodexFileLink { label: "报告".into(), target: "/r/a.docx".into() }]);
        assert!(cache.codex_link_labels(&Session { kind: "claude", ..session }).is_empty());

        let mut others = Vec::new();
        for i in 0..300 { other_link_labels(&format!("[ref{i}](https://example.com/{i}) [file{i}](a{i}.md)"), &mut others); }
        assert_eq!(others.len(), 256);
        assert!(others.iter().all(|l| l.target.starts_with("https://")));
    }

    #[test]
    fn file_labels_are_bounded_and_ignore_oversized_labels() {
        let mut labels = Vec::new();
        file_link_labels(&format!("[{}](a.md)", "长".repeat(257)), &mut labels);
        assert!(labels.is_empty());
        for i in 0..140 { file_link_labels(&format!("[file{i}](a.md)"), &mut labels); }
        assert_eq!(labels.len(), 128);
    }

    #[test]
    fn counts_matches_and_shows_the_newest_ignoring_ascii_case() {
        let msgs = vec![
            Msg { user: true, text: "first Shifu note".into() },
            Msg { user: false, text: "nothing here".into() },
            Msg { user: false, text: "later the SHIFU sidebar".into() },
        ];
        assert_eq!(find(&msgs, &Query::new("shifu")), Some((2, "later the SHIFU sidebar".into(), false)));
        assert_eq!(find(&msgs, &Query::new("absent")), None);
    }

    #[test]
    fn snippet_is_one_line_around_the_match() {
        let text = "开头说了很多很多很多很多很多很多很多的话\n然后讲到分屏\n之后";
        let at = text.find("分屏").unwrap();
        let s = snippet(text, at, "分屏".len());
        assert!(s.starts_with('…') && s.contains("然后讲到分屏 之后") && !s.contains('\n'), "{s}");
    }

    #[test]
    fn reads_only_what_was_appended() {
        let dir = crate::test_dir::root().join(format!("shifu-search-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.jsonl");
        std::fs::write(&f, "{\"type\":\"message\",\"role\":\"user\",\"content\":\"one\"}\n{\"type\":\"message\",\"role\"").unwrap();
        let mut idx = FileIdx::default();
        catch_up(&f, &mut idx, false).unwrap();
        assert_eq!(idx.msgs.len(), 1);
        // The half-written line is finished later and read then, once.
        let mut all = std::fs::read_to_string(&f).unwrap();
        all.push_str(":\"assistant\",\"content\":\"two\"}\n");
        std::fs::write(&f, all).unwrap();
        catch_up(&f, &mut idx, false).unwrap();
        catch_up(&f, &mut idx, false).unwrap();
        assert_eq!(idx.msgs.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["one", "two"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
