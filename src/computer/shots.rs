//! Deletes old screenshots from `<computer home>/screenshots/`. They can show anything that was in a granted app, so
//! they are not kept forever. The folder is the person's: only files Shifu itself named are touched, and anything
//! unclear stays.
use std::fs;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

/// Screenshots last modified longer ago than this are deleted.
const RETENTION: Duration = Duration::from_secs(7 * 24 * 3600);
/// A relay that keeps running cleans up again after this long.
const INTERVAL: Duration = Duration::from_secs(24 * 3600);

/// When this relay last started a clean-up.
#[derive(Default)]
pub struct Cleanup { last: Option<SystemTime> }

impl Cleanup {
    /// Called on every turn of the relay's loop: starts a clean-up on the first call, then once per `INTERVAL`, on a
    /// thread of its own, so that no request waits for it or fails with it.
    pub fn tick(&mut self, home: &Path, now: SystemTime) -> Option<JoinHandle<()>> {
        // Wall clock, which goes on while the Mac sleeps. Set back to before the last clean-up, it counts as due.
        if self.last.is_some_and(|last| now.duration_since(last).is_ok_and(|since| since < INTERVAL)) { return None; }
        self.last = Some(now);
        let folder = home.join("screenshots");
        std::thread::Builder::new().name("screenshot clean-up".into()).spawn(move || delete_old(&folder, now)).ok()
    }
}

/// Deletes the screenshots directly in `folder` that are older than `RETENTION` at `now`. Links are not followed,
/// neither `folder` itself nor its entries. A file that cannot be read or deleted is left for the next time.
fn delete_old(folder: &Path, now: SystemTime) {
    if !fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir()) { return; }
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        if !entry.file_name().to_str().is_some_and(is_screenshot_name) { continue; }
        // `DirEntry::metadata` describes a link itself, not its target.
        let Ok(meta) = entry.metadata() else { continue };
        // A time in the future has no age, and stays.
        let old = meta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age > RETENTION);
        if meta.is_file() && old { let _ = fs::remove_file(entry.path()); }
    }
}

/// The names Shifu gives screenshots (`unique_file` in runtime.rs): `<time>-<pid>-<counter>.png` or `.jpg`, and
/// `<time>.png` or `.jpg` from versions before the counter. The time is in nanoseconds, 19 digits until the year 2286.
/// Numbers only as `unique_file` prints them: no leading zeros, none too large for a process ID or the counter.
fn is_screenshot_name(name: &str) -> bool {
    fn printed<T: std::str::FromStr + ToString>(text: &str) -> bool {
        text.parse::<T>().is_ok_and(|number| number.to_string() == text)
    }
    let Some(stem) = name.strip_suffix(".png").or_else(|| name.strip_suffix(".jpg")) else { return false };
    let time = |text: &str| text.len() == 19 && printed::<u64>(text);
    match stem.split('-').collect::<Vec<_>>()[..] {
        [stamp] => time(stamp),
        [stamp, pid, counter] => time(stamp) && printed::<u32>(pid) && printed::<u64>(counter),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    const DAY: Duration = Duration::from_secs(24 * 3600);
    const NAME: &str = "1766400000123456789-4242-0.png";

    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let home = crate::test_common::test_dir::root().join(format!("shifu-shot-cleanup-{}-{name}", std::process::id()));
            fs::create_dir_all(home.join("screenshots")).unwrap();
            Self(home)
        }
        fn shots(&self) -> PathBuf { self.0.join("screenshots") }
    }

    impl Drop for Home {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn now() -> SystemTime { SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000) }

    fn write(path: &Path, modified: SystemTime) {
        fs::write(path, b"pixels").unwrap();
        File::options().write(true).open(path).unwrap().set_modified(modified).unwrap();
    }

    #[test]
    fn only_screenshots_older_than_seven_days_are_deleted() {
        let home = Home::new("age");
        let shots = home.shots();
        let old = now() - 7 * DAY - Duration::from_secs(1);
        let gone = [NAME, "1766400000123456789.png", "1766400000123456789.jpg", "1766400000123456789-1-12.jpg"];
        for name in gone { write(&shots.join(name), old); }
        let kept = [("1766400000123456781-1-1.png", now() - 7 * DAY), ("1766400000123456782-1-1.png", now() - DAY),
            ("1766400000123456783-1-1.png", now() + 30 * DAY)];
        for (name, time) in kept { write(&shots.join(name), time); }
        delete_old(&shots, now());
        for name in gone { assert!(!shots.join(name).exists(), "{name} is old"); }
        for (name, _) in kept { assert!(shots.join(name).exists(), "{name} is exactly seven days old, newer, or in the future"); }
    }

    #[test]
    fn old_files_shifu_did_not_name_are_kept() {
        let home = Home::new("names");
        let shots = home.shots();
        let names = ["1766400000123456789-4242-0-crop.png", "1766400000123456789-4242.png", "1766400000123456789-4242-.png",
            "1766400000123456789-4242-0.PNG", "1766400000123456789-4242-0.jpeg", "1766400000123456789-4242-0.png.txt",
            "1766400000123456789-4242-0", "-1766400000123456789-0.png", "176640000012345678.png", "2026.png", "receipt.png",
            "abcdef0123456789abc.png", "1766400000123456789-4242-01.png", "1766400000123456789-4294967296-1.jpg",
            "1766400000123456789-+42-1.png", "0000000000000000001.jpg", ".png", "notes.txt"];
        for name in names { write(&shots.join(name), now() - 100 * DAY); }
        delete_old(&shots, now());
        for name in names { assert!(shots.join(name).exists(), "{name}"); }
    }

    #[test]
    fn links_and_folders_are_kept_and_not_followed() {
        let home = Home::new("links");
        let shots = home.shots();
        let later = now() + 3650 * DAY; // The link and the folder are created now, so look from far in the future.
        let target = home.0.join("1766400000123456789.png");
        write(&target, now() - 100 * DAY);
        symlink(&target, shots.join(NAME)).unwrap();
        let folder = shots.join("1766400000123456789.png");
        fs::create_dir(&folder).unwrap();
        write(&folder.join(NAME), now() - 100 * DAY);
        delete_old(&shots, later);
        assert!(fs::symlink_metadata(shots.join(NAME)).unwrap().is_symlink());
        assert!(target.exists());
        assert!(folder.join(NAME).exists());
    }

    #[test]
    fn a_screenshots_folder_that_is_a_link_is_left_alone() {
        let home = Home::new("linked-folder");
        let elsewhere = home.0.join("elsewhere");
        fs::rename(home.shots(), &elsewhere).unwrap();
        write(&elsewhere.join(NAME), now() - 100 * DAY);
        symlink(&elsewhere, home.shots()).unwrap();
        delete_old(&home.shots(), now());
        assert!(elsewhere.join(NAME).exists());
    }

    #[test]
    fn the_relay_cleans_up_when_it_starts_and_then_once_a_day() {
        let home = Home::new("schedule");
        let shot = home.shots().join(NAME);
        let mut cleanup = Cleanup::default();
        let mut ran = |now: SystemTime| {
            write(&shot, now - 8 * DAY);
            if let Some(thread) = cleanup.tick(&home.0, now) { thread.join().unwrap(); }
            !shot.exists()
        };
        assert!(ran(now()), "at the start");
        assert!(!ran(now()));
        assert!(!ran(now() + DAY - Duration::from_secs(1)), "not again within a day");
        assert!(ran(now() + DAY), "a relay that keeps running cleans up a day later");
        assert!(!ran(now() + DAY + Duration::from_secs(60)));
        assert!(ran(now() + 10 * DAY), "after a long sleep");
        assert!(ran(now()), "a clock set back does not stop the clean-up");
        assert!(!ran(now()));
    }

    #[test]
    fn a_home_without_screenshots_is_fine() {
        let home = Home::new("missing");
        fs::remove_dir(home.shots()).unwrap();
        Cleanup::default().tick(&home.0, now()).unwrap().join().unwrap();
        assert!(!home.shots().exists(), "nothing is created");
    }
}
