//! A temporary folder that is deleted as a whole when its work is done.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Makes `<parent>/<prefix>.<process>.<time>`. It is always a new folder. One that is there already is never cleared to
/// make room: whoever made it may have put something in it.
pub fn make(parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let stage = parent.join(format!("{prefix}.{}.{at}", std::process::id()));
    std::fs::create_dir(&stage)?;
    Ok(stage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_there_already_keeps_its_files() {
        let parent = std::env::temp_dir().join(format!("shifu-stage-test-{}", std::process::id()));
        // The name every version up to 0.4.35 cleared first, and an earlier stage.
        let before = parent.join(format!("stage.{}", std::process::id()));
        std::fs::create_dir_all(&before).unwrap();
        let earlier = make(&parent, "stage").unwrap();
        for folder in [&before, &earlier] {
            std::fs::write(folder.join("shot.png"), "mine").unwrap();
        }
        let stage = make(&parent, "stage").unwrap();
        assert!(stage.is_dir() && std::fs::read_dir(&stage).unwrap().next().is_none());
        for folder in [&before, &earlier] {
            assert_ne!(folder, &stage);
            assert_eq!(std::fs::read(folder.join("shot.png")).unwrap(), b"mine");
        }
        std::fs::remove_dir_all(&parent).unwrap();
    }
}
