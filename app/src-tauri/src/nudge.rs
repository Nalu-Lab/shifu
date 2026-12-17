//! The daily nudge (decision queue step 6, Eddie 2026-12-16): once a day, from 09:00 local time, one notification
//! counting the waits over a day old (app/src/notify.ts `dailyNudger`). The window decides when and what; this keeps
//! the one fact that must outlive it: the last day a window took the nudge. `<home>/nudge-day` holds that day as
//! `YYYY-MM-DD`, so a restart, a second window or a second copy of the app does not send it again the same day.
//!
//! The record is replaced whole by rename (`write_atomic_private`), never written in place, and the lock is a file of
//! its own that is never written: whatever `nudge-day` or `nudge.lock` turns out to be (a hard link to another file,
//! say), its contents are left as they were.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;

const FILE: &str = "nudge-day";
const LOCK: &str = "nudge.lock";

/// A local date as the window writes it, `YYYY-MM-DD` with a month 01-12 and a day 01-31; nothing else is accepted.
fn valid_day(day: &str) -> bool {
    let b = day.as_bytes();
    let shape = b.len() == 10 && b[4] == b'-' && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    shape && matches!(day[5..7].parse::<u8>(), Ok(1..=12)) && matches!(day[8..10].parse::<u8>(), Ok(1..=31))
}

/// The day recorded, if the record holds one. A missing record, or one that is not a day (bytes that are not text,
/// an impossible date, anything longer), counts as no day: it is replaced, by rename, on the next claim.
fn recorded(home: &Path) -> Result<Option<String>, String> {
    let path = home.join(FILE);
    let file = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        // A link where the record should be is not a record; it is replaced by the rename, not followed.
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut bytes = Vec::new();
    file.take(64).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(std::str::from_utf8(&bytes).ok().map(str::trim).filter(|d| valid_day(d)).map(String::from))
}

/// Takes the nudge for `day`: true for the first caller that day, false for every later one, in this process or any
/// other (`nudge.lock` is held with `flock` while the record is read and replaced). A day at or before the one
/// recorded is never taken, so a clock set back does not send a day's nudge twice.
pub fn claim(home: &Path, day: &str) -> Result<bool, String> {
    if !valid_day(day) { return Err(format!("not a day: {day}")); }
    let lock_path = home.join(LOCK);
    // Opened to be locked, never written or truncated.
    let lock = OpenOptions::new().read(true).write(true).create(true).mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(&lock_path)
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    loop {
        // SAFETY: a valid descriptor owned by `lock`; closing it at the end of this function releases the lock.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } == 0 { break; }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted { return Err(format!("{}: {error}", lock_path.display())); }
    }
    if recorded(home)?.is_some_and(|last| last.as_str() >= day) { return Ok(false); }
    shifu::app_session::write_atomic_private(&home.join(FILE), day)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own_temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        (0..1000)
            .map(|n| crate::test_dir::root().join(format!("{tag}-{}-{nanos}-{n}", std::process::id())))
            .find(|dir| std::fs::create_dir(dir).is_ok())
            .expect("a free folder name")
    }

    #[test]
    fn a_day_is_taken_once_and_the_next_day_again() {
        let home = own_temp_dir("dq6-nudge-claim");
        assert!(claim(&home, "2026-12-16").unwrap());
        assert!(!claim(&home, "2026-12-16").unwrap());
        // A clock set back does not take an earlier day either.
        assert!(!claim(&home, "2026-12-15").unwrap());
        assert!(claim(&home, "2026-12-17").unwrap());
        assert_eq!(std::fs::read_to_string(home.join(FILE)).unwrap(), "2026-12-17");
        assert!(claim(&home, "2026-12-1").is_err() && claim(&home, "../../x/y/z").is_err() && claim(&home, "2026-12-32").is_err());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn many_takers_at_once_get_one_yes() {
        let home = own_temp_dir("dq6-nudge-race");
        let yes: usize = std::thread::scope(|s| {
            let takers: Vec<_> = (0..8).map(|_| s.spawn(|| claim(&home, "2026-12-16").unwrap())).collect();
            takers.into_iter().map(|t| t.join().unwrap() as usize).sum()
        });
        assert_eq!(yes, 1);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_record_that_is_not_a_day_is_replaced_by_rename_and_a_linked_file_is_left_as_it_was() {
        let home = own_temp_dir("dq6-nudge-junk");
        // Not text, and an impossible date: both count as no day.
        std::fs::write(home.join(FILE), [0xff, 0xfe, b'x']).unwrap();
        assert!(claim(&home, "2026-12-16").unwrap());
        std::fs::write(home.join(FILE), "2026-13-40").unwrap();
        assert!(claim(&home, "2026-12-17").unwrap());
        assert_eq!(std::fs::read_to_string(home.join(FILE)).unwrap(), "2026-12-17");
        // The record and the lock are hard links to files of someone else's: neither file is changed.
        let other = home.join("other.txt");
        let lock_other = home.join("lock-other.txt");
        std::fs::write(&other, "someone's notes").unwrap();
        std::fs::write(&lock_other, "more notes").unwrap();
        std::fs::remove_file(home.join(FILE)).unwrap();
        std::fs::remove_file(home.join(LOCK)).unwrap();
        std::fs::hard_link(&other, home.join(FILE)).unwrap();
        std::fs::hard_link(&lock_other, home.join(LOCK)).unwrap();
        assert!(claim(&home, "2026-12-18").unwrap());
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "someone's notes");
        assert_eq!(std::fs::read_to_string(&lock_other).unwrap(), "more notes");
        assert_eq!(std::fs::read_to_string(home.join(FILE)).unwrap(), "2026-12-18");
        // A symbolic link in the record's place is replaced, not followed.
        std::fs::remove_file(home.join(FILE)).unwrap();
        std::os::unix::fs::symlink(&other, home.join(FILE)).unwrap();
        assert!(claim(&home, "2026-12-19").unwrap());
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "someone's notes");
        assert!(!home.join(FILE).symlink_metadata().unwrap().file_type().is_symlink());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
