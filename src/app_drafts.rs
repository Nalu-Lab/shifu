//! Which conversations have a reply open in the app that was not sent, for commands that would end one (`shifu end`,
//! #548): the text itself exists only in the window. The app keeps the names, never the text, in `app-drafts.json`
//! of its home, and holds the lock on `.app-drafts.lock` for as long as it runs, so a list left by an app that is
//! gone (its drafts went with it) is told from a current one without going by a process id.
use crate::agent::Res;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LIST: &str = "app-drafts.json";
const LOCK: &str = ".app-drafts.lock";

#[derive(Default, Serialize, Deserialize)]
struct List {
    conversations: Vec<String>,
}

/// The app's side: made once when it starts, and kept until it quits.
pub struct Publisher {
    list: PathBuf,
    _running: File,
}

impl Publisher {
    pub fn start(home: &Path) -> Res<Publisher> {
        fs::create_dir_all(home).map_err(|e| e.to_string())?;
        let path = home.join(LOCK);
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        // A command looking at it holds it for a moment; another running app of this home holds it on.
        let until = Instant::now() + Duration::from_secs(1);
        while let Err(e) = file.try_lock() {
            if matches!(e, TryLockError::Error(_)) || Instant::now() > until {
                return Err(format!("{}: {e}", path.display()));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let publisher = Publisher { list: home.join(LIST), _running: file };
        publisher.publish(Vec::new())?;
        Ok(publisher)
    }

    /// Replaces the list. When it cannot be written the old one goes, so that it is unknown rather than wrong.
    pub fn publish(&self, conversations: Vec<String>) -> Res<()> {
        let text = serde_json::to_string(&List { conversations }).map_err(|e| e.to_string())?;
        crate::app_session::write_atomic_private(&self.list, &text).inspect_err(|_| {
            let _ = fs::remove_file(&self.list);
        })
    }
}

/// Whether the running app holds an unsent reply to conversation `name`; false when no app runs. An error when an app
/// runs and what it holds cannot be read.
pub fn holds(home: &Path, name: &str) -> Res<bool> {
    let lock = match File::open(home.join(LOCK)) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    // Shared, so that two commands looking at once do not take each other for the app.
    match lock.try_lock_shared() {
        Ok(()) => return Ok(false),
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(e)) => return Err(e.to_string()),
    }
    let text = fs::read_to_string(home.join(LIST)).map_err(|e| e.to_string())?;
    let list: List = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(list.conversations.iter().any(|c| c == name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_counts_only_while_the_app_that_wrote_it_runs() {
        let home = crate::test_common::test_dir::TestDir::new("app-drafts");
        assert_eq!(holds(home.path(), "a"), Ok(false), "no app ever ran");
        let app = Publisher::start(home.path()).unwrap();
        assert_eq!(holds(home.path(), "a"), Ok(false));
        app.publish(vec!["a".into()]).unwrap();
        assert_eq!((holds(home.path(), "a"), holds(home.path(), "b")), (Ok(true), Ok(false)));
        assert!(Publisher::start(home.path()).is_err(), "one app writes it");
        fs::write(home.join(LIST), "{").unwrap();
        assert!(holds(home.path(), "a").is_err(), "unreadable is not 'none'");
        fs::remove_file(home.join(LIST)).unwrap();
        assert!(holds(home.path(), "a").is_err(), "missing is not 'none'");
        app.publish(vec!["a".into()]).unwrap();
        drop(app);
        assert_eq!(holds(home.path(), "a"), Ok(false), "the app that wrote it is gone");
        // The next one starts without the drafts of the last.
        let _app = Publisher::start(home.path()).unwrap();
        assert_eq!(holds(home.path(), "a"), Ok(false));
    }
}
