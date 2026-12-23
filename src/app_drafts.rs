//! Which conversations have a reply in the app's window that was not sent, for commands that would end one (`shifu
//! end`, #548): the text itself exists only there. A running app keeps the names, never the text, in a list of its own
//! in its home (`app-drafts-1.json`, or the next number while another app has that one) and holds it locked until it
//! quits. So the list of an app that is gone, whose replies went with it, is told from that of one that runs.
use crate::agent::Res;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Seek, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

fn list(home: &Path, n: u32) -> PathBuf {
    home.join(format!("app-drafts-{n}.json"))
}

/// Opens list `n` with `how`, only when it is a file with no other name: whatever a link in its place leads to would be
/// emptied for it. A pipe is refused as well, not waited on (`O_NONBLOCK`).
fn open(home: &Path, n: u32, how: &mut OpenOptions) -> std::io::Result<File> {
    let file = how.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(list(home, n))?;
    let found = file.metadata()?;
    if !found.is_file() || found.nlink() != 1 {
        return Err(std::io::Error::other("it is not a regular file, or the file has another name as well"));
    }
    Ok(file)
}

/// The app's side, kept until it quits.
pub struct Publisher {
    home: PathBuf,
    /// This app's list, from the first `publish` on.
    own: Mutex<Option<File>>,
}

impl Publisher {
    pub fn new(home: &Path) -> Publisher {
        Publisher { home: home.to_path_buf(), own: Mutex::new(None) }
    }

    /// Replaces this app's list. It is emptied first: a command that looks in between, or after a write that failed,
    /// finds one it cannot read, never an older one.
    pub fn publish(&self, conversations: &[String]) -> Res<()> {
        let text = serde_json::to_string(conversations).map_err(|e| e.to_string())?;
        let mut own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        let file = match &mut *own {
            Some(file) => file,
            none => none.insert(self.claim()?),
        };
        file.set_len(0).and_then(|()| file.rewind()).and_then(|()| file.write_all(text.as_bytes())).map_err(|e| e.to_string())
    }

    /// The first list no other app holds, locked for this one.
    fn claim(&self) -> Res<File> {
        let mut n = 1;
        loop {
            let path = list(&self.home, n);
            let failed = |e: std::io::Error| format!("{}: {e}", path.display());
            let file = open(&self.home, n, OpenOptions::new().create(true).truncate(false).write(true).mode(0o600)).map_err(failed)?;
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) => n += 1,
                Err(TryLockError::Error(e)) => return Err(failed(e)),
            }
        }
    }
}

impl Drop for Publisher {
    /// Unlocked, not only closed: a program that is just being started still has a copy of every open file.
    fn drop(&mut self) {
        if let Some(file) = self.own.get_mut().unwrap_or_else(PoisonError::into_inner) {
            let _ = file.unlock();
        }
    }
}

/// Whether a running app holds an unsent reply to conversation `name`; false when none runs. An error when one runs
/// and its list cannot be read, or something no app writes to is in a list's place (`open`).
pub fn holds(home: &Path, name: &str) -> Res<bool> {
    let mut n = 1;
    loop {
        let path = list(home, n);
        let failed = |e: std::io::Error| format!("{}: {e}", path.display());
        let file = match open(home, n, OpenOptions::new().read(true)) {
            Ok(file) => file,
            // They are numbered without a gap, and none is ever removed.
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(failed(e)),
        };
        // Shared, so that two commands looking at once do not take each other for an app.
        match file.try_lock_shared() {
            Ok(()) => file.unlock().map_err(failed)?,
            Err(TryLockError::WouldBlock) => {
                let conversations: Vec<String> = serde_json::from_reader(&file).map_err(|e| failed(e.into()))?;
                if conversations.iter().any(|c| c == name) {
                    return Ok(true);
                }
            }
            Err(TryLockError::Error(e)) => return Err(failed(e)),
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_common::test_dir::TestDir;

    #[test]
    fn a_list_counts_only_while_the_app_that_wrote_it_runs() {
        let home = TestDir::new("app-drafts");
        let holds = |name| holds(home.path(), name);
        assert_eq!(holds("a"), Ok(false), "no app ever ran");
        let app = Publisher::new(home.path());
        app.publish(&["a".into(), "b".into()]).unwrap();
        assert_eq!((holds("a"), holds("b"), holds("c")), (Ok(true), Ok(true), Ok(false)));
        app.publish(&["b".into()]).unwrap();
        assert_eq!((holds("a"), holds("b")), (Ok(false), Ok(true)), "the shorter list replaces the longer one");
        // As a program it was just starting has one, for a moment.
        let copy = app.own.lock().unwrap().as_ref().unwrap().try_clone().unwrap();
        drop(app);
        assert_eq!(holds("b"), Ok(false), "the app that wrote it is gone");
        drop(copy);
        // The next one starts without the replies of the last.
        let app = Publisher::new(home.path());
        app.publish(&[]).unwrap();
        assert_eq!(holds("b"), Ok(false));
        assert!(!list(home.path(), 2).exists(), "it takes over the list no app holds");
    }

    #[test]
    fn a_list_that_cannot_be_read_does_not_say_none() {
        let home = TestDir::new("app-drafts-unreadable");
        let app = Publisher::new(home.path());
        app.publish(&["a".into()]).unwrap();
        // Emptied and not written yet, or the disk was full; then cut short.
        for text in ["", "[\"a"] {
            std::fs::write(list(home.path(), 1), text).unwrap();
            assert!(holds(home.path(), "a").is_err(), "{text:?}");
        }
        app.publish(&["a".into()]).unwrap();
        assert_eq!(holds(home.path(), "a"), Ok(true));
    }

    #[test]
    fn each_of_two_apps_of_one_home_has_its_own_list() {
        let home = TestDir::new("app-drafts-two");
        let holds = |name| holds(home.path(), name);
        let (first, second) = (Publisher::new(home.path()), Publisher::new(home.path()));
        first.publish(&["a".into()]).unwrap();
        second.publish(&["b".into()]).unwrap();
        assert_eq!((holds("a"), holds("b")), (Ok(true), Ok(true)));
        drop(first);
        assert_eq!((holds("a"), holds("b")), (Ok(false), Ok(true)), "the second still runs");
        std::fs::write(list(home.path(), 2), "").unwrap();
        assert!(holds("a").is_err(), "and its list is the one that counts");
    }

    /// Something else in a list's place, made before the app first wrote there: it is left as it is, the app says that
    /// it could not write, and a command does not take it for the list of an app that is gone.
    #[test]
    fn a_link_in_a_lists_place_is_refused_and_what_it_leads_to_keeps_its_text() {
        let home = TestDir::new("app-drafts-links");
        let (at, notes) = (list(home.path(), 1), home.path().join("notes"));
        let refused = |what: &str| {
            let (path, (tell, told)) = (home.path().to_path_buf(), std::sync::mpsc::channel());
            std::thread::spawn(move || {
                let app = Publisher::new(&path);
                tell.send([app.publish(&["a".into()]).is_err(), app.publish(&[]).is_err(), holds(&path, "b").is_err()])
            });
            // With a limit, as opening a pipe can wait for good.
            assert_eq!(told.recv_timeout(std::time::Duration::from_secs(10)), Ok([true; 3]), "{what}");
            assert!(!list(home.path(), 2).exists(), "{what}: and it does not go on to the next");
        };
        std::os::unix::fs::symlink(&notes, &at).unwrap();
        refused("a symbolic link to nothing");
        assert!(!notes.exists(), "nothing was made at its other end");
        std::fs::write(&notes, "kept").unwrap();
        refused("a symbolic link");
        std::fs::remove_file(&at).unwrap();
        std::fs::hard_link(&notes, &at).unwrap();
        refused("a hard link");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "kept");
        std::fs::remove_file(&at).unwrap();
        std::fs::create_dir(&at).unwrap();
        refused("a folder");
        std::fs::remove_dir(&at).unwrap();
        let pipe = std::ffi::CString::new(at.to_str().unwrap()).unwrap();
        // SAFETY: mkfifo only reads the path.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        refused("a pipe");
        std::fs::remove_file(&at).unwrap();
        // With the way clear, the app that was refused writes its list.
        Publisher::new(home.path()).publish(&["a".into()]).unwrap();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "[\"a\"]");
    }
}
