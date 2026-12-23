//! "Not now" on a wait (decision queue step 5, docs/design/decision-queue.md): the person puts one wait aside until a
//! time. A snooze is kept in the Shifu home, one file per wait id (`snoozes/<wait id>.json`), so the window, the CLI and
//! the phone all read the same one; nothing of it is kept in the window's local storage.
//!
//! A snooze names the wait it was set on, never the conversation: while that wait is the one its conversation is in
//! and its time has not come, the wait is left out of Waiting for you, the Dock badge, ⌘J and `shifu jump`, and
//! `shifu status` lists it as snoozed. A new wait on the same conversation has a new id, so it is shown at once: a new
//! wait ends the snooze. Once the wait has ended or been replaced, or its time has come, the file is stale and
//! `prune` removes it.
//!
//! The times offered ("in an hour", "this evening", "tomorrow morning") are the window's (app/src/snooze.ts), in its
//! local time; here a snooze is only an end time in Unix seconds.

use crate::agent::{Agent, Res};
use crate::status::Status;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The longest snooze accepted: "tomorrow morning" asked for just after midnight is under 34 hours away, so two days
/// leaves room for a clock change and refuses an end time that is plainly wrong.
pub const MAX_SECS: u64 = 48 * 3600;

/// How long a snooze is kept after its time has come, while its wait is still on: the window counts a returned wait's
/// idle time from its return, not from when the wait began, so an overnight snooze is not put to sleep the moment it
/// comes back (app/src/memory.ts `toSleep`; the longest sleep setting is a day).
pub const KEEP_SECS: u64 = 48 * 3600;

/// One snooze, as stored in `snoozes/<wait id>.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snooze {
    /// The conversation whose wait it is; for reading the file by hand, the wait id alone decides.
    pub agent: String,
    pub wait_id: String,
    /// When the wait comes back (Unix seconds).
    pub until: u64,
    /// When it was set (Unix seconds).
    pub at: u64,
}

fn dir(home: &Path) -> PathBuf {
    home.join("snoozes")
}

/// A wait id as `WaitRecord::begin` makes them (`w-<hex>-<n>`): safe as a file name, and nothing else is.
pub(crate) fn valid_wait_id(id: &str) -> bool {
    id.len() <= 80
        && id.strip_prefix("w-").is_some_and(|rest| {
            let mut parts = rest.splitn(2, '-');
            let (epoch, seq) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            !epoch.is_empty() && epoch.bytes().all(|b| b.is_ascii_hexdigit())
                && !seq.is_empty() && seq.bytes().all(|b| b.is_ascii_digit())
        })
}

/// The folder `name` of the home, made when missing. A link in its place is refused: it would put the file somewhere
/// else, or let pruning delete there.
pub(crate) fn own_dir(home: &Path, name: &str) -> Res<PathBuf> {
    let dir = home.join(name);
    match std::fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("create {} failed: {e}", dir.display())),
    }
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err(format!("{} is not a folder", dir.display()));
    }
    Ok(dir)
}

/// The id of the wait `agent` is in now, by its record, whether or not its pane still shows it.
pub(crate) fn current_wait(agent: &Agent) -> Option<&str> {
    agent.wait.current.as_ref().map(|w| w.id.as_str())
}

/// Every snooze in the home, by wait id, as read once.
#[derive(Clone, Debug, Default)]
pub struct Snoozes(HashMap<String, Snooze>);

impl Snoozes {
    /// Reads `snoozes/`. A missing folder is no snoozes; a file that cannot be read or does not parse is skipped
    /// (a snooze that cannot be read shows its wait, which is the safe side).
    pub fn load(home: &Path) -> Snoozes {
        let dir = dir(home);
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) { return Snoozes::default(); }
        let Ok(entries) = std::fs::read_dir(&dir) else { return Snoozes::default() };
        let mut found = HashMap::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")).filter(|id| valid_wait_id(id)) else { continue };
            if !entry.file_type().is_ok_and(|t| t.is_file()) { continue; }
            let Ok(bytes) = crate::app_session::read_bounded_record(&entry.path(), 4096, "snooze too large") else { continue };
            if let Ok(snooze) = serde_json::from_slice::<Snooze>(&bytes)
                && snooze.wait_id == id
            {
                found.insert(id.to_string(), snooze);
            }
        }
        Snoozes(found)
    }

    /// Until when the wait `agent` shows now is snoozed, given the status it shows (`effective_status`); `None` when
    /// it shows no wait, its wait is not snoozed, or the snooze's time has come.
    pub fn of(&self, agent: &Agent, status: Status, now: u64) -> Option<u64> {
        let id = agent.wait_shown(status).1?;
        self.0.get(&id).map(|s| s.until).filter(|&until| until > now)
    }

    /// The time of the snooze set on the wait `agent` shows now, whether or not it has come yet (`None` when it shows
    /// no wait or its wait was not snoozed). The window hides the wait while it is ahead, and counts its idle time from
    /// it once passed.
    pub fn time_of(&self, agent: &Agent, status: Status) -> Option<u64> {
        let id = agent.wait_shown(status).1?;
        self.0.get(&id).map(|s| s.until)
    }

    /// The wait ids whose snooze is stale: no conversation in `agents` is in that wait any more (it ended, or a new
    /// one replaced it), or its time came over `KEEP_SECS` ago.
    pub fn stale(&self, agents: &[Agent], now: u64) -> Vec<String> {
        let live: std::collections::HashSet<&str> = agents.iter().filter_map(current_wait).collect();
        let mut out: Vec<String> = self.0.values()
            .filter(|s| s.until.saturating_add(KEEP_SECS) <= now || !live.contains(s.wait_id.as_str()))
            .map(|s| s.wait_id.clone())
            .collect();
        out.sort();
        out
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Snoozes the wait `agent` is in, `wait_id`, until `until` (Unix seconds). Refused when that is not the wait its
/// record is in now (it ended, or a new one came: the person was looking at a wait that is gone), or when `until` is
/// not ahead of `now` by at most `MAX_SECS`. Snoozing the same wait again moves its time.
pub fn set(home: &Path, agent: &Agent, wait_id: &str, until: u64, now: u64) -> Res<Snooze> {
    if !valid_wait_id(wait_id) || current_wait(agent) != Some(wait_id) {
        return Err("stale_wait".into());
    }
    if until <= now || until - now > MAX_SECS {
        return Err("invalid_snooze".into());
    }
    let dir = own_dir(home, "snoozes")?;
    let snooze = Snooze { agent: agent.name.clone(), wait_id: wait_id.to_string(), until, at: now };
    let text = serde_json::to_string(&snooze).map_err(|e| e.to_string())?;
    crate::app_session::write_atomic(&dir.join(format!("{wait_id}.json")), &text)?;
    Ok(snooze)
}

/// Removes only the snoozes of `snoozes` whose time came over `KEEP_SECS` ago: for when the list of conversations may be incomplete
/// (a record could not be read), so a wait that is not seen may still be on.
pub fn prune_expired(home: &Path, snoozes: &Snoozes, now: u64) -> usize {
    let dir = dir(home);
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) { return 0; }
    snoozes.0.values().filter(|s| s.until.saturating_add(KEEP_SECS) <= now).map(|s| s.wait_id.clone()).collect::<Vec<_>>().into_iter()
        .filter(|id| valid_wait_id(id) && std::fs::remove_file(dir.join(format!("{id}.json"))).is_ok())
        .count()
}

/// Removes the stale snoozes of `snoozes` (`Snoozes::stale`), by wait id; returns how many went. Only files named
/// after a wait id in `snoozes/` are ever removed.
pub fn prune(home: &Path, snoozes: &Snoozes, agents: &[Agent], now: u64) -> usize {
    let dir = dir(home);
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) { return 0; }
    snoozes.stale(agents, now).into_iter()
        .filter(|id| valid_wait_id(id) && std::fs::remove_file(dir.join(format!("{id}.json"))).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Kind, WaitRecord};
    use crate::status::WaitKind;

    struct Home(PathBuf);
    impl Home {
        fn new(tag: &str) -> Home {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = crate::test_common::test_dir::root().join(format!("dq5-snooze-{tag}-{}-{n}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Home(path)
        }
    }
    impl Drop for Home {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn waiting(name: &str) -> Agent {
        let mut agent: Agent = serde_json::from_value(serde_json::json!({
            "name": name, "kind": "claude", "command": "claude", "cwd": "/w", "status": "needs_reply", "status_since": 10, "created_at": 1,
        })).unwrap();
        assert_eq!(agent.kind, Kind::Claude);
        agent.wait = WaitRecord::default().begin(WaitKind::TurnQuestion, "Stop", "k1".into(), None);
        agent
    }

    fn id(agent: &Agent) -> String {
        agent.wait.current.as_ref().unwrap().id.clone()
    }

    #[test]
    fn a_snoozed_wait_is_hidden_until_its_time_then_shown_again() {
        let home = Home::new("expiry");
        let agent = waiting("claude-a");
        let wait = id(&agent);
        set(&home.0, &agent, &wait, 1000 + 3600, 1000).unwrap();
        let stored: Snooze = serde_json::from_slice(&std::fs::read(home.0.join("snoozes").join(format!("{wait}.json"))).unwrap()).unwrap();
        assert_eq!(stored, Snooze { agent: "claude-a".into(), wait_id: wait.clone(), until: 4600, at: 1000 });
        let snoozes = Snoozes::load(&home.0);
        assert_eq!(snoozes.of(&agent, Status::NeedsReply, 1000), Some(4600));
        assert_eq!(snoozes.of(&agent, Status::NeedsReply, 4599), Some(4600));
        // Its time has come: shown again, and the record is stale.
        assert_eq!(snoozes.of(&agent, Status::NeedsReply, 4600), None);
        assert_eq!(snoozes.time_of(&agent, Status::NeedsReply), Some(4600), "its time stays known once passed");
        assert_eq!(snoozes.stale(std::slice::from_ref(&agent), 4600 + KEEP_SECS - 1), Vec::<String>::new());
        assert_eq!(snoozes.stale(std::slice::from_ref(&agent), 4600 + KEEP_SECS), vec![wait.clone()]);
        // A wait the pane no longer shows (it exited) is not snoozed either.
        assert_eq!(snoozes.of(&agent, Status::Exited, 1000), None);
    }

    #[test]
    fn a_new_wait_on_the_same_conversation_ends_the_snooze() {
        let home = Home::new("new-wait");
        let mut agent = waiting("claude-a");
        let first = id(&agent);
        set(&home.0, &agent, &first, 9000, 1000).unwrap();
        assert_eq!(Snoozes::load(&home.0).of(&agent, Status::NeedsReply, 1000), Some(9000));
        // The person answered in the terminal, the agent worked and asked again: a new wait, a new id.
        agent.wait = agent.wait.ended().begin(WaitKind::TurnQuestion, "Stop", "k2".into(), None);
        let snoozes = Snoozes::load(&home.0);
        assert_eq!(snoozes.of(&agent, Status::NeedsReply, 1000), None, "the new wait is shown at once");
        assert_eq!(snoozes.stale(std::slice::from_ref(&agent), 1000), vec![first.clone()]);
        // A wait that ended with none after it makes the snooze stale too.
        agent.wait = agent.wait.ended();
        assert_eq!(snoozes.stale(std::slice::from_ref(&agent), 1000), vec![first]);
    }

    #[test]
    fn only_the_wait_on_now_can_be_snoozed_and_only_for_a_while() {
        let home = Home::new("refused");
        let mut agent = waiting("claude-a");
        let old = id(&agent);
        agent.wait = agent.wait.begin(WaitKind::TurnDone, "Stop", "k2".into(), None);
        assert_eq!(set(&home.0, &agent, &old, 2000, 1000).unwrap_err(), "stale_wait");
        assert_eq!(set(&home.0, &agent, "../../etc/x", 2000, 1000).unwrap_err(), "stale_wait");
        let now_id = id(&agent);
        assert_eq!(set(&home.0, &agent, &now_id, 1000, 1000).unwrap_err(), "invalid_snooze");
        assert_eq!(set(&home.0, &agent, &now_id, 1000 + MAX_SECS + 1, 1000).unwrap_err(), "invalid_snooze");
        agent.wait = agent.wait.ended();
        assert_eq!(set(&home.0, &agent, &now_id, 2000, 1000).unwrap_err(), "stale_wait");
        assert!(!home.0.join("snoozes").exists(), "nothing written for a refused snooze");
    }

    #[test]
    fn snoozing_again_moves_the_time() {
        let home = Home::new("again");
        let agent = waiting("claude-a");
        let wait = id(&agent);
        set(&home.0, &agent, &wait, 2000, 1000).unwrap();
        set(&home.0, &agent, &wait, 5000, 1500).unwrap();
        assert_eq!(Snoozes::load(&home.0).of(&agent, Status::NeedsReply, 1500), Some(5000));
        assert_eq!(std::fs::read_dir(home.0.join("snoozes")).unwrap().count(), 1);
    }

    #[test]
    fn prune_removes_only_stale_snooze_files() {
        let home = Home::new("prune");
        let (a, mut b, gone) = (waiting("claude-a"), waiting("claude-b"), waiting("claude-gone"));
        set(&home.0, &a, &id(&a), 5000, 1000).unwrap();
        let b_old = id(&b);
        set(&home.0, &b, &b_old, 5000, 1000).unwrap();
        set(&home.0, &gone, &id(&gone), 5000, 1000).unwrap();
        let expiring = waiting("claude-c");
        set(&home.0, &expiring, &id(&expiring), 1500, 1000).unwrap();
        // Not ours: a file of another name and an unreadable snooze are left where they are.
        let folder = home.0.join("snoozes");
        std::fs::write(folder.join("notes.txt"), "keep").unwrap();
        std::fs::write(folder.join("w-ab-9.json"), "{ not json").unwrap();
        b.wait = b.wait.begin(WaitKind::TurnDone, "Stop", "k2".into(), None);
        let agents = [a.clone(), b.clone(), expiring.clone()];
        let snoozes = Snoozes::load(&home.0);
        assert_eq!(prune(&home.0, &snoozes, &agents, 2000), 2, "b's old wait and the gone conversation's");
        assert_eq!(prune(&home.0, &Snoozes::load(&home.0), &agents, 1500 + KEEP_SECS), 1, "the one whose time came long ago");
        let later = 1500 + KEEP_SECS;
        let mut left: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        let mut expected = vec![format!("{}.json", id(&a)), "notes.txt".to_string(), "w-ab-9.json".to_string()];
        expected.sort();
        assert_eq!(left, expected);
        assert_eq!(Snoozes::load(&home.0).time_of(&a, Status::NeedsReply), Some(5000));
        // With the list maybe incomplete, only a snooze whose time came long ago goes.
        set(&home.0, &b, &id(&b), later + 500, later).unwrap();
        assert_eq!(prune_expired(&home.0, &Snoozes::load(&home.0), later + 500 + KEEP_SECS - 1), 1, "a's, set at 1000 for 5000");
        assert_eq!(prune_expired(&home.0, &Snoozes::load(&home.0), later + 500 + KEEP_SECS), 1);
    }

    #[test]
    fn a_link_in_place_of_the_folder_is_not_followed() {
        let home = Home::new("link");
        let elsewhere = Home::new("link-target");
        std::os::unix::fs::symlink(&elsewhere.0, home.0.join("snoozes")).unwrap();
        let agent = waiting("claude-a");
        assert!(set(&home.0, &agent, &id(&agent), 2000, 1000).is_err());
        std::fs::write(elsewhere.0.join(format!("{}.json", id(&agent))), "x").unwrap();
        assert_eq!(prune(&home.0, &Snoozes::load(&home.0), &[], 1000), 0);
        assert!(elsewhere.0.join(format!("{}.json", id(&agent))).exists());
    }
}
