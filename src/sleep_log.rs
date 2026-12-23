//! A short record of what idle sleep did (#361, #513): each sleep, close by hand, wake, refusal and `shifu end` is one line of
//! `<SHIFU_HOME>/sleep.log`, so why a conversation was left awake, or when it slept and woke, can be told afterwards
//! (`shifu status` shows the reason under a conversation it kept awake). A line holds the time, what happened, the
//! conversation's name and the reason Shifu gave, never message text. Only the last `KEEP` lines are kept.
//!
//! Lines are tab-separated: `<unix seconds>\t<event>\t<name>\t<reason>`, the reason empty when there is none.

use crate::agent::{now_secs, shifu_home};
use std::collections::HashMap;
use std::path::Path;

/// The log's file name in the Shifu home.
pub const FILE: &str = "sleep.log";
/// How many lines are kept: the newest, once there are more.
pub const KEEP: usize = 500;
/// A reason is cut to this many characters, so the whole log stays small.
const REASON_CHARS: usize = 300;
/// A log larger than this was not written by Shifu as it is now: it is started again rather than read.
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Shifu's idle sleep closed it.
    Slept,
    /// Shifu's idle sleep was refused: the reason says why it was left running.
    KeptAwake,
    /// The person closed it from the process monitor.
    Closed,
    /// The person's close was refused: the reason says why it was left open.
    LeftOpen,
    /// An asleep conversation was relaunched into the same conversation (a click, a waiting message, `shifu tell`).
    Woke,
    /// Waking it failed: the reason says why; it stays asleep.
    WakeFailed,
    /// `shifu end` ended it for good and took it off its task (#548): the reason says who asked.
    Ended,
}

const EVENTS: [(Event, &str); 7] = [
    (Event::Slept, "slept"),
    (Event::KeptAwake, "kept-awake"),
    (Event::Closed, "closed"),
    (Event::LeftOpen, "left-open"),
    (Event::Woke, "woke"),
    (Event::WakeFailed, "wake-failed"),
    (Event::Ended, "ended"),
];

impl Event {
    pub fn as_str(self) -> &'static str {
        EVENTS.iter().find(|(e, _)| *e == self).map_or("", |(_, word)| word)
    }

    fn parse(word: &str) -> Option<Event> {
        EVENTS.iter().find(|(_, w)| *w == word).map(|(e, _)| *e)
    }
}

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub at: u64,
    pub event: Event,
    pub name: String,
    pub reason: String,
}

/// Why idle sleep last left a conversation awake, as `shifu status` shows it (`Row::kept_awake`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeptAwake {
    /// When it was refused (Unix seconds).
    pub at: u64,
    pub reason: String,
}

/// Adds one line to this home's log. A log that cannot be written never stops a sleep or a wake: the failure is only
/// printed.
pub fn record(event: Event, name: &str, reason: &str) {
    if let Err(e) = record_in(&shifu_home(), now_secs(), event, name, reason) {
        eprintln!("shifu: {FILE}: {e}");
    }
}

/// `record` in `home` at `at`: under the log's own lock (the app and a `shifu tell` may write at once), the lines
/// kept so far and this one, the last `KEEP` of them, are written back whole, readable by the owner only.
pub(crate) fn record_in(home: &Path, at: u64, event: Event, name: &str, reason: &str) -> Result<(), String> {
    std::fs::create_dir_all(home).map_err(|e| format!("create {}: {e}", home.display()))?;
    // Hidden, so that it never counts as an earlier version's use of the home (`launch::used_before`).
    let lock_path = home.join(".sleep.log.lock");
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path)
        .map_err(|e| format!("open {}: {e}", lock_path.display()))?;
    lock.lock().map_err(|e| format!("lock {}: {e}", lock_path.display()))?;
    let path = home.join(FILE);
    let old = read(&path);
    let line = format!("{at}\t{}\t{}\t{}", event.as_str(), clean(name, usize::MAX), clean(reason, REASON_CHARS));
    let lines: Vec<&str> = old.lines().filter(|l| !l.is_empty()).chain([line.as_str()]).collect();
    let kept = &lines[lines.len().saturating_sub(KEEP)..];
    crate::app_session::write_atomic_private(&path, &format!("{}\n", kept.join("\n")))
}

/// The log's text; none when it is missing, unreadable or too large to be one Shifu wrote.
fn read(path: &Path) -> String {
    crate::app_session::read_bounded_record(path, MAX_BYTES, "sleep log too large")
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// One line's field: control characters (a tab, a line break) become spaces, and it is cut to `max` characters.
fn clean(text: &str, max: usize) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let flat = flat.trim();
    if flat.chars().count() <= max { flat.to_string() } else { format!("{}…", flat.chars().take(max).collect::<String>()) }
}

/// Every line of `home`'s log that can be read, oldest first; a line in any other shape is skipped.
pub fn entries(home: &Path) -> Vec<Entry> {
    read(&home.join(FILE)).lines().filter_map(|line| {
        let mut fields = line.splitn(4, '\t');
        let at = fields.next()?.parse().ok()?;
        let event = Event::parse(fields.next()?)?;
        let name = fields.next()?.to_string();
        let reason = fields.next().unwrap_or("").to_string();
        Some(Entry { at, event, name, reason })
    }).collect()
}

/// Each conversation's latest entry in `home`'s log.
pub fn latest(home: &Path) -> HashMap<String, Entry> {
    entries(home).into_iter().map(|e| (e.name.clone(), e)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_common::test_dir::TestDir;

    #[test]
    fn each_event_is_one_line_with_its_reason_and_no_line_breaks() {
        let home = TestDir::new("sleep-log-lines");
        record_in(home.path(), 100, Event::Slept, "claude-a", "").unwrap();
        record_in(home.path(), 101, Event::KeptAwake, "claude-b", "claude-b holds a computer-use approval\nthat is\tstill live").unwrap();
        record_in(home.path(), 102, Event::Woke, "claude-a", "").unwrap();
        let text = std::fs::read_to_string(home.path().join(FILE)).unwrap();
        assert_eq!(text, "100\tslept\tclaude-a\t\n101\tkept-awake\tclaude-b\tclaude-b holds a computer-use approval that is still live\n102\twoke\tclaude-a\t\n");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(home.path().join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        let last = latest(home.path());
        assert_eq!(last["claude-a"].event, Event::Woke);
        assert_eq!((last["claude-b"].at, last["claude-b"].event), (101, Event::KeptAwake));
        assert_eq!(last["claude-b"].reason, "claude-b holds a computer-use approval that is still live");
        // A long reason is cut.
        record_in(home.path(), 103, Event::WakeFailed, "claude-c", &"x".repeat(1000)).unwrap();
        assert_eq!(latest(home.path())["claude-c"].reason.chars().count(), REASON_CHARS + 1);
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        let home = TestDir::new("sleep-log-cap");
        for i in 0..(KEEP as u64 + 20) {
            record_in(home.path(), i, Event::KeptAwake, &format!("claude-{i}"), "a program it ran is still going").unwrap();
        }
        let all = entries(home.path());
        assert_eq!(all.len(), KEEP);
        assert_eq!((all[0].at, all[KEEP - 1].at), (20, KEEP as u64 + 19), "the oldest went first");
    }

    #[test]
    fn a_line_in_another_shape_is_skipped_and_an_oversized_log_is_started_again() {
        let home = TestDir::new("sleep-log-odd");
        std::fs::write(home.path().join(FILE), "garbage\n5\tnot-an-event\tclaude-x\t\n6\tslept\tclaude-y\n").unwrap();
        assert_eq!(entries(home.path()), vec![Entry { at: 6, event: Event::Slept, name: "claude-y".into(), reason: String::new() }]);
        std::fs::write(home.path().join(FILE), "1\tslept\tclaude-z\t\n".repeat(MAX_BYTES / 10)).unwrap();
        assert!(entries(home.path()).is_empty());
        record_in(home.path(), 7, Event::Closed, "claude-w", "").unwrap();
        assert_eq!(std::fs::read_to_string(home.path().join(FILE)).unwrap(), "7\tclosed\tclaude-w\t\n");
    }
}
