//! Deletes old screenshots from `<computer home>/screenshots/`. They can show anything that was in a granted app, so
//! they are not kept forever. Only the folder Shifu makes for itself in the user's home is cleaned, never when an
//! override such as `SHIFU_COMPUTER_HOME` is set, and in it only files whose name and modification time together are those of a
//! screenshot Shifu saved (`written_by_shifu`). Anything unclear stays.
use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where Shifu keeps screenshots, one folder in the other, below the home folder the system has for this user.
const FOLDERS: [&CStr; 3] = [c".shifu", c"computer", c"screenshots"];
/// Variables that move the relay's folders. With one set, whatever its value, nothing is cleaned.
const OVERRIDES: [&str; 2] = ["SHIFU_COMPUTER_HOME", "SHIFU_COMPUTER_TEST_FIXED_HOME"];
/// Screenshots last modified longer ago than this are deleted.
const RETENTION: Duration = Duration::from_secs(7 * 24 * 3600);
/// A relay that keeps running cleans up again after this long.
const INTERVAL: Duration = Duration::from_secs(24 * 3600);
/// The day computer use was added to Shifu, 2026-11-11 (UTC): no screenshot is older.
const FIRST_SCREENSHOT: Duration = Duration::from_secs(1_794_355_200);
/// When Shifu began to save some screenshots as JPEG, 2026-11-22 13:01:43 UTC (commit c706ae1): PNG only before.
const FIRST_JPEG: Duration = Duration::from_secs(1_795_352_503);
/// A screenshot's name carries the time just before its file is created, and the file is written and synced at once,
/// so it is last modified milliseconds later (26 ms at most over 2,445 real ones). A file that took
/// longer than this is kept.
const WRITE_TIME: Duration = Duration::from_secs(1);
/// macOS's highest process ID (`PID_MAX`).
const MAX_PID: u64 = 99_999;

/// The clean-up of one relay: the user's home folder, `None` when this relay must not clean, and when the last one
/// started.
pub struct Cleanup { user_home: Option<PathBuf>, last: Option<SystemTime> }

impl Cleanup {
    /// `user_home` is the home folder the system has for this user (`record::system_home`), `home` where this relay's
    /// screenshots go, `fixed` where its record goes (`record::fixed_dir`), `is_set` whether an environment variable
    /// is set. Nothing is ever deleted unless both are Shifu's own place in `user_home` and no override is set.
    pub fn new(user_home: Option<PathBuf>, home: &Path, fixed: &Path, is_set: impl Fn(&str) -> bool) -> Self {
        let user_home = user_home.filter(|user| {
            let own = user.join(".shifu/computer");
            home == own && fixed == own && !OVERRIDES.iter().any(|name| is_set(name))
        });
        Self { user_home, last: None }
    }

    /// Called on every turn of the relay's loop: starts a clean-up on the first call, then once per `INTERVAL`, on a
    /// thread of its own, so that no request waits for it or fails with it.
    pub fn tick(&mut self, now: SystemTime) -> Option<JoinHandle<()>> {
        let user_home = self.user_home.as_ref()?;
        // Wall clock, which goes on while the Mac sleeps. Set back to before the last clean-up, it counts as due.
        if self.last.is_some_and(|last| now.duration_since(last).is_ok_and(|since| since < INTERVAL)) { return None; }
        let user_home = user_home.clone();
        self.last = Some(now);
        std::thread::Builder::new().name("screenshot clean-up".into()).spawn(move || delete_old(&user_home, now)).ok()
    }
}

/// Deletes the screenshots directly in Shifu's folder in `user_home` that are older than `RETENTION` at `now`. A file
/// that cannot be read or deleted is left for the next time.
fn delete_old(user_home: &Path, now: SystemTime) {
    let Some(folder) = Folder::open(user_home) else { return };
    for name in folder.names() { folder.delete_if_old(&name, now); }
}

/// Whether a file with this name and modification time is a screenshot Shifu saved (`unique_file` in runtime.rs):
/// `<time>-<pid>-<counter>.png` or `.jpg`, or `<time>.png` or `.jpg` from versions before the counter, with the time in
/// nanoseconds and one at which Shifu wrote that format, numbers exactly as Rust prints them, and the file modified
/// within `WRITE_TIME` after that time.
fn written_by_shifu(name: &str, modified: Duration) -> bool {
    fn number(text: &str) -> Option<u64> { text.parse().ok().filter(|n: &u64| n.to_string() == text) }
    let Some(stem) = name.strip_suffix(".png").or_else(|| name.strip_suffix(".jpg")) else { return false };
    let first = if name.ends_with(".jpg") { FIRST_JPEG } else { FIRST_SCREENSHOT };
    let time = match stem.split('-').collect::<Vec<_>>()[..] {
        [time] => time,
        [time, pid, counter] if number(pid).is_some_and(|pid| (1..=MAX_PID).contains(&pid)) && number(counter).is_some() => time,
        _ => return false,
    };
    let Some(time) = number(time).map(Duration::from_nanos) else { return false };
    time >= first && modified.checked_sub(time).is_some_and(|after| after <= WRITE_TIME)
}

/// A folder held open. Its files are listed, examined and deleted through this one descriptor, so that whatever takes
/// the folder's place at its path meanwhile is never touched.
struct Folder(*mut libc::DIR);

impl Folder {
    /// Opens `FOLDERS` below `user_home`, each through the one before. `None` when one is missing, is a link or is on
    /// another volume (a disk mounted there), or when the last is not this user's or its mode gives others access.
    fn open(user_home: &Path) -> Option<Self> {
        // The home folder itself is where the system says, links in its path included.
        let mut folder = OwnedFd::from(std::fs::File::open(user_home).ok()?);
        let volume = stat(&folder)?.st_dev;
        for name in FOLDERS {
            // SAFETY: `name` is a C string and `folder` an open descriptor; the new descriptor is owned from here on.
            folder = unsafe {
                let fd = libc::openat(folder.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
                if fd < 0 { return None; }
                OwnedFd::from_raw_fd(fd)
            };
            if stat(&folder)?.st_dev != volume { return None; }
        }
        let last = stat(&folder)?;
        // SAFETY: geteuid only reads this process's user ID.
        if last.st_uid != unsafe { libc::geteuid() } || last.st_mode & 0o077 != 0 { return None; }
        let fd = folder.into_raw_fd();
        // SAFETY: `fd` is an open folder nothing else owns; the stream owns it from here on, or it is closed here.
        unsafe {
            let dir = libc::fdopendir(fd);
            if dir.is_null() { libc::close(fd); return None; }
            Some(Self(dir))
        }
    }

    /// All names, read before anything is deleted: deleting while reading a folder can make it skip entries.
    fn names(&self) -> Vec<CString> {
        let mut names = Vec::new();
        // SAFETY: the stream is open until drop and used by this thread only; each entry is copied before the next read.
        unsafe {
            loop {
                let entry = libc::readdir(self.0);
                if entry.is_null() { return names; }
                // By raw pointer: the record can be shorter than the array `d_name` is declared as.
                names.push(CStr::from_ptr((&raw const (*entry).d_name).cast()).to_owned());
            }
        }
    }

    fn delete_if_old(&self, name: &CStr, now: SystemTime) {
        // SAFETY: the stream, and so its descriptor, is open until drop; `name` is a C string and `stat` a plain struct
        // that is read only after `fstatat` filled it.
        unsafe {
            let fd = libc::dirfd(self.0);
            let mut stat: libc::stat = std::mem::zeroed();
            if libc::fstatat(fd, name.as_ptr(), &mut stat, libc::AT_SYMLINK_NOFOLLOW) != 0 { return; }
            if stat.st_mode & libc::S_IFMT != libc::S_IFREG { return; }
            let (Ok(seconds), Ok(nanos)) = (u64::try_from(stat.st_mtime), u32::try_from(stat.st_mtime_nsec)) else { return };
            let modified = Duration::new(seconds, nanos);
            // The time in the name is no later than `modified`, so it is past the limit too. A time in the future has
            // no age, and stays.
            let old = now.duration_since(UNIX_EPOCH).ok().and_then(|now| now.checked_sub(modified)).is_some_and(|age| age > RETENTION);
            if old && name.to_str().is_ok_and(|name| written_by_shifu(name, modified)) {
                libc::unlinkat(fd, name.as_ptr(), 0);
            }
        }
    }
}

fn stat(file: &OwnedFd) -> Option<libc::stat> {
    // SAFETY: `file` is an open descriptor; `stat` is a plain struct, returned only after `fstat` filled it.
    unsafe {
        let mut stat: libc::stat = std::mem::zeroed();
        (libc::fstat(file.as_raw_fd(), &mut stat) == 0).then_some(stat)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed only here.
        unsafe { libc::closedir(self.0); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{PermissionsExt, symlink};

    const DAY: Duration = Duration::from_secs(24 * 3600);
    const MS: Duration = Duration::from_millis(1);

    /// A user's home folder with Shifu's folders in it.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let home = crate::test_common::test_dir::root().join(format!("shifu-shot-cleanup-{}-{name}", std::process::id()));
            let home = Self(home);
            fs::create_dir_all(home.shots()).unwrap();
            set_mode(&home.shots(), 0o700);
            home
        }
        fn computer(&self) -> PathBuf { self.0.join(".shifu/computer") }
        fn shots(&self) -> PathBuf { self.computer().join("screenshots") }
        fn cleanup(&self) -> Cleanup { Cleanup::new(Some(self.0.clone()), &self.computer(), &self.computer(), |_| false) }
    }

    impl Drop for Home {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn set_mode(path: &Path, mode: u32) { fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap(); }

    fn now() -> SystemTime { UNIX_EPOCH + Duration::from_secs(1_800_000_000) }

    fn nanos(time: SystemTime) -> u128 { time.duration_since(UNIX_EPOCH).unwrap().as_nanos() }

    /// Sets the modification time of a file, a folder or a link itself.
    fn set_modified(path: &Path, time: SystemTime) {
        let time = time.duration_since(UNIX_EPOCH).unwrap();
        let spec = libc::timespec { tv_sec: time.as_secs() as _, tv_nsec: time.subsec_nanos() as _ };
        let path = CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::utimensat(libc::AT_FDCWD, path.as_ptr(), [spec, spec].as_ptr(), libc::AT_SYMLINK_NOFOLLOW) }, 0);
    }

    fn write(path: &Path, modified: SystemTime) {
        fs::write(path, b"pixels").unwrap();
        set_modified(path, modified);
    }

    /// A screenshot as Shifu saves it at `time`: named after it, modified 3 ms later.
    fn shot(folder: &Path, time: SystemTime, rest: &str) -> PathBuf {
        let path = folder.join(format!("{}{rest}", nanos(time)));
        write(&path, time + 3 * MS);
        path
    }

    #[test]
    fn only_screenshots_older_than_seven_days_are_deleted() {
        let home = Home::new("age");
        let shots = home.shots();
        let old = now() - 7 * DAY - 4 * MS;
        let gone = ["-4242-0.png", ".png", ".jpg", "-1-12.jpg", "-99999-3.png"].map(|rest| shot(&shots, old, rest));
        let kept = [now() - 7 * DAY - 3 * MS, now() - DAY, now() + 30 * DAY].map(|time| shot(&shots, time, "-1-1.png"));
        delete_old(&home.0, now());
        for path in gone { assert!(!path.exists(), "{path:?} is old"); }
        for path in kept { assert!(path.exists(), "{path:?} is exactly seven days old, newer, or in the future"); }
    }

    #[test]
    fn old_files_with_other_names_are_kept() {
        let home = Home::new("names");
        let time = now() - 10 * DAY;
        let mut kept: Vec<PathBuf> = ["-4242-0-crop.png", "-4242.png", "-4242-.png", "-4242-0.PNG", "-4242-0.jpeg", "-4242-0.png.txt",
            "-4242-0", "-4242-01.png", "-04242-1.png", "-0-1.png", "-100000-1.png", "-4294967296-1.jpg", "-+42-1.png",
            "-4242-18446744073709551616.png", "0.png"].map(|rest| shot(&home.shots(), time, rest)).into();
        for name in ["2026.png", "receipt.png", "abcdef0123456789abc.png", ".png", "notes.txt"] {
            kept.push(home.shots().join(name));
            write(kept.last().unwrap(), time);
        }
        delete_old(&home.0, now());
        for path in kept { assert!(path.exists(), "{path:?}"); }
    }

    #[test]
    fn a_name_whose_time_is_not_when_the_file_was_written_is_kept() {
        let home = Home::new("times");
        let old = now() - 10 * DAY;
        let first = UNIX_EPOCH + FIRST_SCREENSHOT;
        let first_jpeg = UNIX_EPOCH + FIRST_JPEG;
        let second = Duration::from_secs(1);
        let file = |name: String, modified| { let path = home.shots().join(name); write(&path, modified); path };
        let kept = [
            file("1234567890123456789.jpg".into(), old),
            file("9999999999999999999-0-0.png".into(), old),
            file("0000000000000000001.jpg".into(), old),
            // Written as named, but before Shifu took screenshots.
            shot(&home.shots(), first - MS, "-1-1.png"),
            // The reviewer's example: a JPEG from when Shifu saved only PNG.
            file("1794700800000000000.jpg".into(), UNIX_EPOCH + Duration::from_secs(1_794_700_800) + 3 * MS),
            shot(&home.shots(), first_jpeg - MS, "-1-1.jpg"),
            file(format!("{}-2-1.png", nanos(old)), old - MS),
            file(format!("{}-3-1.png", nanos(old)), old + second + MS),
            file(format!("{}-4-1.png", nanos(old - DAY)), old),
            file(format!("{}-5-1.png", nanos(now() + DAY)), old),
            // Old by its name, changed since.
            file(format!("{}-6-1.png", nanos(old)), now() - DAY),
        ];
        let gone = [shot(&home.shots(), first, "-1-1.png"), file(format!("{}-7-1.png", nanos(old)), old),
            file(format!("{}-8-1.png", nanos(old)), old + second),
            shot(&home.shots(), first_jpeg - MS, "-1-1.png"), shot(&home.shots(), first_jpeg, "-1-1.jpg")];
        delete_old(&home.0, now());
        for path in kept { assert!(path.exists(), "{path:?}"); }
        for path in gone { assert!(!path.exists(), "{path:?}"); }
    }

    #[test]
    fn links_and_folders_are_kept_and_not_followed() {
        let home = Home::new("links");
        let shots = home.shots();
        let old = now() - 10 * DAY;
        // Each has a screenshot's name and time, so only what it is keeps it.
        let target = shot(&home.0, old, "-1-1.png");
        let link = shots.join(target.file_name().unwrap());
        symlink(&target, &link).unwrap();
        set_modified(&link, old);
        let folder = shots.join(format!("{}-2-1.png", nanos(old)));
        fs::create_dir(&folder).unwrap();
        let inside = shot(&folder, old, "-1-1.png");
        set_modified(&folder, old);
        delete_old(&home.0, now());
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(target.exists());
        assert!(inside.exists());
    }

    #[test]
    fn a_link_anywhere_on_the_way_to_the_folder_keeps_everything() {
        for linked in [".shifu", ".shifu/computer", ".shifu/computer/screenshots"] {
            let home = Home::new(&format!("linked-{}", linked.replace('/', "-")));
            let kept = shot(&home.shots(), now() - 10 * DAY, "-1-1.png");
            let (folder, elsewhere) = (home.0.join(linked), home.0.join("elsewhere"));
            fs::rename(&folder, &elsewhere).unwrap();
            symlink(&elsewhere, &folder).unwrap();
            assert!(kept.exists(), "reached through the link");
            delete_old(&home.0, now());
            assert!(kept.exists(), "{linked} is a link");
            fs::remove_file(&folder).unwrap();
            fs::rename(&elsewhere, &folder).unwrap();
            delete_old(&home.0, now());
            assert!(!kept.exists(), "the same file goes once {linked} is a folder again");
        }
    }

    #[test]
    fn nothing_is_cleaned_with_an_override_or_another_home() {
        let (own, other) = (Home::new("own"), Home::new("other"));
        let kept = [&own, &other].map(|home| shot(&home.shots(), now() - 10 * DAY, "-1-1.png"));
        let user = Some(own.0.clone());
        for mut cleanup in [
            // Set to the default path or elsewhere: that it is set is enough.
            Cleanup::new(user.clone(), &own.computer(), &own.computer(), |name| name == "SHIFU_COMPUTER_HOME"),
            Cleanup::new(user.clone(), &other.computer(), &own.computer(), |name| name == "SHIFU_COMPUTER_HOME"),
            Cleanup::new(user.clone(), &own.computer(), &own.computer(), |name| name == "SHIFU_COMPUTER_TEST_FIXED_HOME"),
            Cleanup::new(user.clone(), &own.computer(), &other.computer(), |name| name == "SHIFU_COMPUTER_TEST_FIXED_HOME"),
            // Both at one fixture folder, the reviewer's example.
            Cleanup::new(user.clone(), &other.computer(), &other.computer(), |_| true),
            // Moved without either: `$HOME`, or a debug build's temporary `SHIFU_HOME`.
            Cleanup::new(user.clone(), &other.computer(), &own.computer(), |_| false),
            Cleanup::new(user, &own.computer(), &other.computer(), |_| false),
            Cleanup::new(None, &own.computer(), &own.computer(), |_| false),
        ] {
            assert!(cleanup.tick(now()).is_none());
        }
        for path in &kept { assert!(path.exists(), "{path:?}"); }
        own.cleanup().tick(now()).unwrap().join().unwrap();
        assert!(!kept[0].exists(), "without an override the same file goes");
        assert!(kept[1].exists());
    }

    #[test]
    fn a_folder_others_can_use_is_left_alone() {
        let home = Home::new("modes");
        let kept = shot(&home.shots(), now() - 10 * DAY, "-1-1.png");
        for mode in [0o755, 0o750, 0o710, 0o701, 0o704, 0o702] {
            set_mode(&home.shots(), mode);
            delete_old(&home.0, now());
            assert!(kept.exists(), "{mode:o}");
        }
        set_mode(&home.shots(), 0o700);
        delete_old(&home.0, now());
        assert!(!kept.exists());
    }

    #[test]
    fn a_folder_that_replaces_the_scanned_one_midway_is_not_touched() {
        for linked in [false, true] {
            let home = Home::new(if linked { "swapped-link" } else { "swapped-folder" });
            let old = now() - 10 * DAY;
            let rests = ["-1-1.png", "-1-2.png", "-1-3.png"];
            for rest in rests { shot(&home.shots(), old, rest); }
            // The steps of `delete_old`, with the folder replaced after the first file.
            let folder = Folder::open(&home.0).unwrap();
            let names = folder.names();
            let ours = |name: &&CString| name.to_bytes().ends_with(b".png");
            assert_eq!(names.iter().filter(ours).count(), 3);
            folder.delete_if_old(names.iter().find(ours).unwrap(), now());
            let moved = home.0.join("moved");
            fs::rename(home.shots(), &moved).unwrap();
            assert_eq!(fs::read_dir(&moved).unwrap().count(), 2, "the first is gone before the swap");
            let replacement = if linked { home.0.join("elsewhere") } else { home.shots() };
            fs::create_dir(&replacement).unwrap();
            if linked { symlink(&replacement, home.shots()).unwrap(); }
            // The same names and times: nothing but the folder tells them apart.
            let theirs = rests.map(|rest| shot(&replacement, old, rest));
            for name in &names { folder.delete_if_old(name, now()); }
            for path in theirs { assert!(path.exists(), "{path:?} is in the replacement"); }
            assert_eq!(fs::read_dir(&moved).unwrap().count(), 0, "the scan went on in the folder it opened");
        }
    }

    #[test]
    fn the_relay_cleans_up_when_it_starts_and_then_once_a_day() {
        let home = Home::new("schedule");
        let mut cleanup = home.cleanup();
        let mut ran = |now: SystemTime| {
            let shot = shot(&home.shots(), now - 8 * DAY, "-1-1.png");
            if let Some(thread) = cleanup.tick(now) { thread.join().unwrap(); }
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
        home.cleanup().tick(now()).unwrap().join().unwrap();
        assert!(!home.shots().exists(), "nothing is created");
    }
}
