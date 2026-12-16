//! The daily nudge (decision queue step 6, Eddie 2026-12-16): once a day, from 09:00 local time, one notification
//! counting the waits over a day old (app/src/notify.ts `dailyNudger`). The window decides when and what; this keeps
//! the one fact that must outlive it: the last day a window took the nudge. `<home>/nudge-day` holds that day as
//! `YYYY-MM-DD`, so a restart, a second window or a second copy of the app does not send it again the same day.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;

const FILE: &str = "nudge-day";

/// A local date as the window writes it, `YYYY-MM-DD`; nothing else is accepted.
fn valid_day(day: &str) -> bool {
    let b = day.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// Takes the nudge for `day`: true for the first caller that day, false for every later one, in this process or any
/// other (the file is held with `flock` while it is read and written). A day at or before the one recorded is never
/// taken, so a clock set back does not send a day's nudge twice.
pub fn claim(home: &Path, day: &str) -> Result<bool, String> {
    if !valid_day(day) { return Err(format!("not a day: {day}")); }
    let path = home.join(FILE);
    let mut file = OpenOptions::new().read(true).write(true).create(true).mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    loop {
        // SAFETY: a valid descriptor owned by `file`; closing it at the end of this function releases the lock.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 { break; }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted { return Err(format!("{}: {error}", path.display())); }
    }
    let mut text = String::new();
    // Read at most a little more than a day: anything longer is not ours and is overwritten.
    (&mut file).take(64).read_to_string(&mut text).map_err(|e| format!("{}: {e}", path.display()))?;
    let last = text.trim();
    if valid_day(last) && last >= day { return Ok(false); }
    let write = |file: &mut std::fs::File| -> std::io::Result<()> {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(day.as_bytes())?;
        file.sync_data()
    };
    write(&mut file).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own_temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        (0..1000)
            .map(|n| std::env::temp_dir().join(format!("{tag}-{}-{nanos}-{n}", std::process::id())))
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
        assert!(claim(&home, "2026-12-1").is_err() && claim(&home, "../../x/y/z").is_err());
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
    fn an_unreadable_record_is_replaced() {
        let home = own_temp_dir("dq6-nudge-junk");
        std::fs::write(home.join(FILE), "not a day at all, and rather long: ".repeat(4)).unwrap();
        assert!(claim(&home, "2026-12-16").unwrap());
        assert_eq!(std::fs::read_to_string(home.join(FILE)).unwrap(), "2026-12-16");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
