//! "Done, let it rest" (decision queue, decision 9; #542): the person ends the wait of a finished turn that asks
//! nothing, for `shifu status` as well as for the window. Kept in the Shifu home, one file per wait id
//! (`rested/<wait id>.json`), beside `snoozes/`: the conversation's own record is not changed, so an older CLI or app,
//! which does not know the folder, goes on showing the wait.
//!
//! It names the wait, never the conversation: a new wait has a new id and is shown as usual. Only a `turn_done` wait
//! can rest, and not while the conversation has an open question to the person (`shifu ask --you`); both are checked
//! when the file is written and again whenever it is read. Nothing is sent to the agent, and it is no sign-off.
//! Sleep, closing and messages go by the record, so they treat the conversation as any other finished one.

use crate::agent::{Agent, PaneInfo, Res};
use crate::ask_you::{OpenAsks, Pending};
use crate::snooze::{current_wait, own_dir, valid_wait_id};
use crate::status::{Status, WaitKind};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const DIR: &str = "rested";

/// A file younger than this is never pruned: the list it is checked against may have been read before its wait began
/// (another Shifu window on the same home). One left behind for a while hides nothing.
const PRUNE_AFTER: std::time::Duration = std::time::Duration::from_secs(3600);

/// The `format` of every file `set` writes.
const FORMAT: &str = "shifu-rest-1";

/// What `rested/<wait id>.json` holds, and nothing else: a file with another format, or with a field more, is not ours.
/// The agent and the time are for reading by hand.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rest {
    format: String,
    agent: String,
    wait_id: String,
    at: u64,
}

/// Whether `path` is a file `set` wrote for `wait_id`. Any other file of that name neither hides a wait nor is replaced
/// or removed.
fn ours(path: &Path, wait_id: &str) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file())
        && crate::app_session::read_bounded_record(path, 4096, "rest too large").ok()
            // An object: serde would also read the fields from an array, in order.
            .filter(|bytes| bytes.trim_ascii_start().starts_with(b"{"))
            .and_then(|bytes| serde_json::from_slice::<Rest>(&bytes).ok())
            .is_some_and(|rest| rest.format == FORMAT && rest.wait_id == wait_id)
}

fn file(home: &Path, wait_id: &str) -> PathBuf {
    home.join(DIR).join(format!("{wait_id}.json"))
}

/// `rested/` itself, not a link to somewhere else.
fn real_dir(home: &Path) -> bool {
    home.join(DIR).symlink_metadata().is_ok_and(|m| m.is_dir())
}

/// The wait `agent` shows at `status`, when it is a finished turn that asks nothing.
fn done_wait(agent: &Agent, status: Status) -> Option<String> {
    match agent.wait_shown(status) {
        (WaitKind::TurnDone, Some(id)) if valid_wait_id(&id) => Some(id),
        _ => None,
    }
}

/// Whether the wait `agent` shows at `status` was let rest, for a caller that already knows of no open question of
/// its to the person.
pub fn marked(home: &Path, agent: &Agent, status: Status) -> bool {
    done_wait(agent, status).is_some_and(|id| {
        real_dir(home) && ours(&file(home, &id), &id)
    })
}

/// The conversations of `home` that rest, for one pass over a list: the open questions are read once, and only when a
/// wait was let rest.
pub struct Rests<'a> {
    home: &'a Path,
    asks: std::cell::OnceCell<OpenAsks>,
}

impl<'a> Rests<'a> {
    pub fn of(home: &'a Path) -> Rests<'a> {
        Rests { home, asks: std::cell::OnceCell::new() }
    }

    /// Whether `agent`, showing `status`, rests: its finished turn was let rest and it asks the person nothing.
    pub fn has(&self, agent: &Agent, status: Status) -> bool {
        marked(self.home, agent, status) && self.ask(agent, status).is_none()
    }

    /// The question `agent` waits on the person for, from the same one reading of the open questions.
    pub(crate) fn ask(&self, agent: &Agent, status: Status) -> Option<Pending> {
        self.asks.get_or_init(|| OpenAsks::load(self.home)).of(agent, status)
    }
}

/// Lets `agent`'s wait `wait_id` rest. Refused as `stale_wait`, with nothing written, unless that is the wait it shows
/// at `status`, a finished turn that asks nothing. `agent` must be the record as it is now (`let_rest`).
fn set(home: &Path, agent: &Agent, status: Status, wait_id: &str, now: u64) -> Res<()> {
    if done_wait(agent, status).as_deref() != Some(wait_id) || OpenAsks::load(home).of(agent, status).is_some() {
        return Err("stale_wait".into());
    }
    own_dir(home, DIR)?;
    let dest = file(home, wait_id);
    if ours(&dest, wait_id) { return Ok(()); }
    let rest = Rest { format: FORMAT.into(), agent: agent.name.clone(), wait_id: wait_id.to_string(), at: now };
    let text = serde_json::to_string(&rest).map_err(|e| e.to_string())?;
    publish(&dest, &text)
}

/// Writes `dest` whole, and only when nothing has that name: written aside, then hard-linked into place, which fails if
/// the name is taken (`agent::save_new` does the same). Whatever is there is left as it is.
fn publish(dest: &Path, text: &str) -> Res<()> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let failed = |e: std::io::Error| crate::trf!("写 {} 失败: {e}", "Writing {} failed: {e}", dest.display());
    let tmp = dest.with_extension(format!("{}.{}.{seq}.tmp", std::process::id(), crate::agent::now_secs()));
    let mut aside = std::fs::File::options().write(true).create_new(true).open(&tmp).map_err(failed)?;
    let linked = std::io::Write::write_all(&mut aside, text.as_bytes()).and_then(|()| std::fs::hard_link(&tmp, dest));
    let _ = std::fs::remove_file(&tmp);
    linked.map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => crate::trf!("{} 已有别的文件，没有改动它", "{} is another file. It was left as it is.", dest.display()),
        _ => failed(e),
    })
}

/// "Done, let it rest" on wait `wait_id` of conversation `name`. The record is read and the file written under the
/// record lock, which every hook takes to change it: a wait replaced meanwhile is refused, not hidden. `panes` is read
/// by the caller, so no hook waits for tmux.
pub fn let_rest(name: &str, wait_id: &str, panes: &HashMap<String, PaneInfo>) -> Res<()> {
    let _lock = crate::agent::lock()?;
    let agent = crate::agent::load(name)?.filter(|a| a.name == name).ok_or("stale_wait")?;
    let status = agent.effective_status(panes);
    set(&crate::agent::shifu_home(), &agent, status, wait_id, crate::agent::now_secs())
}

/// Removes the files, over `PRUNE_AFTER` old, whose wait no conversation of `agents` is in any more; returns how many
/// went. `agents` must be every record there is. Only files `set` wrote (`ours`) are ever removed.
pub fn prune(home: &Path, agents: &[Agent]) -> usize {
    if !real_dir(home) { return 0; }
    let Ok(entries) = std::fs::read_dir(home.join(DIR)) else { return 0 };
    let live: HashSet<&str> = agents.iter().filter_map(current_wait).collect();
    entries.flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let id = name.to_str().and_then(|n| n.strip_suffix(".json"));
            id.is_some_and(|id| valid_wait_id(id) && !live.contains(id))
                && entry.metadata().is_ok_and(|m| m.is_file()
                    && m.modified().ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > PRUNE_AFTER))
                && id.is_some_and(|id| ours(&entry.path(), id))
                && std::fs::remove_file(entry.path()).is_ok()
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::WaitRecord;

    struct Home(PathBuf);
    impl Home {
        fn new(tag: &str) -> Home {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = crate::test_common::test_dir::root().join(format!("rest-{tag}-{}-{n}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Home(path)
        }
        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.0.join(DIR)).into_iter().flatten()
                .map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }
    impl Drop for Home {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn rested(home: &Path, agent: &Agent, status: Status) -> bool {
        Rests::of(home).has(agent, status)
    }

    /// As if `agent`'s wait had been let rest two hours ago.
    fn age(home: &Path, wait_id: &str) {
        let file = std::fs::File::options().write(true).open(file(home, wait_id)).unwrap();
        file.set_modified(std::time::SystemTime::now() - 2 * PRUNE_AFTER).unwrap();
    }

    const WAITS: Status = Status::NeedsReply;

    fn waiting(name: &str, kind: WaitKind) -> Agent {
        let mut agent: Agent = serde_json::from_value(serde_json::json!({
            "name": name, "kind": "claude", "command": "claude", "cwd": "/w", "status": "needs_reply",
            "status_since": 10, "created_at": 1, "session_id": "s",
        })).unwrap();
        agent.wait = WaitRecord::default().begin(kind, "Stop", "k1".into(), None);
        agent
    }

    fn id(agent: &Agent) -> String {
        current_wait(agent).unwrap().to_string()
    }

    #[test]
    fn a_finished_turn_rests_until_its_next_wait() {
        let home = Home::new("flow");
        let mut agent = waiting("claude-a", WaitKind::TurnDone);
        assert!(!rested(&home.0, &agent, WAITS));
        set(&home.0, &agent, WAITS, &id(&agent), 1000).unwrap();
        assert!(rested(&home.0, &agent, WAITS));
        assert!(!rested(&home.0, &agent, Status::Exited), "a gone pane shows no wait at all");
        agent.wait = agent.wait.ended().begin(WaitKind::TurnDone, "Stop", "k2".into(), None);
        assert!(!rested(&home.0, &agent, WAITS), "the new wait shows");
    }

    #[test]
    fn only_a_finished_turn_still_on_can_rest() {
        let home = Home::new("refused");
        for kind in [WaitKind::Approval, WaitKind::QuestionTool, WaitKind::TurnQuestion] {
            let mut agent = waiting("claude-a", kind);
            if kind == WaitKind::Approval { agent.status = Status::NeedsApproval; }
            assert_eq!(set(&home.0, &agent, agent.status, &id(&agent), 1000).unwrap_err(), "stale_wait", "{kind:?}");
        }
        let mut agent = waiting("claude-a", WaitKind::TurnDone);
        let old = id(&agent);
        assert_eq!(set(&home.0, &agent, Status::Exited, &old, 1000).unwrap_err(), "stale_wait");
        assert_eq!(set(&home.0, &agent, WAITS, "../../x", 1000).unwrap_err(), "stale_wait");
        // Replaced by another finished turn since the row was drawn, then answered.
        agent.wait = agent.wait.begin(WaitKind::TurnDone, "Stop", "k2".into(), None);
        assert_eq!(set(&home.0, &agent, WAITS, &old, 1000).unwrap_err(), "stale_wait");
        agent.wait = agent.wait.ended();
        assert_eq!(set(&home.0, &agent, WAITS, &old, 1000).unwrap_err(), "stale_wait");
        assert!(!home.0.join(DIR).exists(), "nothing written for a refused press");
    }

    #[test]
    fn a_mark_never_hides_a_wait_of_another_kind() {
        let home = Home::new("kind");
        let mut agent = waiting("claude-a", WaitKind::TurnDone);
        set(&home.0, &agent, WAITS, &id(&agent), 1000).unwrap();
        for kind in [WaitKind::Approval, WaitKind::QuestionTool, WaitKind::TurnQuestion] {
            agent.wait.current.as_mut().unwrap().kind = kind;
            assert!(!rested(&home.0, &agent, WAITS), "{kind:?}");
        }
    }

    #[test]
    fn an_open_question_to_the_person_refuses_the_press_and_ends_the_rest() {
        let home = Home::new("ask");
        let agent = waiting("claude-a", WaitKind::TurnDone);
        let asked = crate::ask_you::record(&home.0, &agent, "Demo", vec!["Yes".into()], "Merge it", true).unwrap();
        crate::inbox::turn_ended(&home.0, &agent).unwrap();
        assert_eq!(set(&home.0, &agent, WAITS, &id(&agent), 1000).unwrap_err(), "stale_wait");
        assert!(!home.0.join(DIR).exists());
        // Let rest before the question was asked: it shows all the same.
        std::fs::rename(home.0.join("asks"), home.0.join("aside")).unwrap();
        set(&home.0, &agent, WAITS, &id(&agent), 1000).unwrap();
        assert!(rested(&home.0, &agent, WAITS));
        std::fs::rename(home.0.join("aside"), home.0.join("asks")).unwrap();
        assert!(home.0.join("asks").join(format!("{asked}.json")).exists());
        assert!(!rested(&home.0, &agent, WAITS));
    }

    #[test]
    fn a_file_that_is_not_ours_hides_nothing_and_survives_a_rest_and_a_clean_up() {
        let home = Home::new("foreign");
        let agent = waiting("claude-a", WaitKind::TurnDone);
        let wait = id(&agent);
        let path = file(&home.0, &wait);
        std::fs::create_dir(home.0.join(DIR)).unwrap();
        let with = |extra: &str| format!(r#"{{"agent":"claude-a","wait_id":"{wait}","at":1{extra}}}"#);
        for text in ["unrelated".to_string(), String::new(), with(""), with(r#","format":"other""#),
            with(r#","notes":"keep this""#), with(r#","format":"shifu-rest-1","notes":"keep this""#),
            format!(r#"["shifu-rest-1","notes","{wait}",1]"#)] {
            std::fs::write(&path, &text).unwrap();
            assert!(!rested(&home.0, &agent, WAITS), "{text}");
            let refused = set(&home.0, &agent, WAITS, &wait, 1000).unwrap_err();
            assert!(refused.contains(&wait), "{refused}");
            age(&home.0, &wait);
            assert_eq!(prune(&home.0, &[]), 0, "{text}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            assert_eq!(home.files(), [format!("{wait}.json")], "nothing else left behind");
        }
        // Ours: a second press on the same wait changes nothing and is no error.
        std::fs::remove_file(&path).unwrap();
        set(&home.0, &agent, WAITS, &wait, 1000).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        set(&home.0, &agent, WAITS, &wait, 2000).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
        assert!(rested(&home.0, &agent, WAITS));
    }

    #[test]
    fn prune_removes_only_the_files_of_waits_that_are_over() {
        let home = Home::new("prune");
        let (a, mut b) = (waiting("claude-a", WaitKind::TurnDone), waiting("claude-b", WaitKind::TurnDone));
        for x in [&a, &b] { set(&home.0, x, WAITS, &id(x), 1000).unwrap(); }
        std::fs::write(home.0.join(DIR).join("notes.txt"), "keep").unwrap();
        // Named like one of ours, old, for no wait there is: not JSON, someone else's JSON, or another wait's.
        let other = serde_json::to_string(&Rest { format: FORMAT.into(), agent: "x".into(), wait_id: "w-ab-1".into(), at: 1 }).unwrap();
        for (wait, text) in [("w-ab-7", "unrelated"), ("w-ab-8", "{}"), ("w-ab-9", &other)] {
            std::fs::write(file(&home.0, wait), text).unwrap();
            age(&home.0, wait);
        }
        let b_wait = id(&b);
        b.wait = b.wait.ended();
        let agents = [a.clone(), b];
        // Just let rest: the list may be older than the wait.
        assert_eq!(prune(&home.0, &agents), 0);
        for wait in [&id(&a), &b_wait] { age(&home.0, wait); }
        assert_eq!(prune(&home.0, &agents), 1);
        let mut left = vec!["notes.txt".to_string(), "w-ab-7.json".into(), "w-ab-8.json".into(), "w-ab-9.json".into(), format!("{}.json", id(&a))];
        left.sort();
        assert_eq!(home.files(), left);
        assert!(rested(&home.0, &a, WAITS));
    }

    #[test]
    fn a_link_in_place_of_the_folder_is_not_followed() {
        let (home, elsewhere) = (Home::new("link"), Home::new("link-target"));
        std::os::unix::fs::symlink(&elsewhere.0, home.0.join(DIR)).unwrap();
        let agent = waiting("claude-a", WaitKind::TurnDone);
        assert!(set(&home.0, &agent, WAITS, &id(&agent), 1000).is_err());
        let there = elsewhere.0.join(format!("{}.json", id(&agent)));
        std::fs::write(&there, serde_json::to_string(&Rest { format: FORMAT.into(), agent: "claude-a".into(), wait_id: id(&agent), at: 1 }).unwrap()).unwrap();
        age(&home.0, &id(&agent));
        assert!(!rested(&home.0, &agent, WAITS));
        assert_eq!(prune(&home.0, &[]), 0);
        assert!(there.exists());
    }
}
