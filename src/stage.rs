//! A folder for one piece of work, gone when that is done.

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

/// Makes `<parent>/<prefix>.<process>.<n>`, private to this user, with the first `n` that is free. It is always a new
/// folder: one that is there already may hold somebody's files, so it is neither used nor cleared.
pub fn make(parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
    let mut n = 0u32;
    loop {
        let stage = parent.join(format!("{prefix}.{}.{n}", std::process::id()));
        match std::fs::DirBuilder::new().mode(0o700).create(&stage) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            made => return made.map(|()| stage),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_folder_that_is_there_already_is_neither_used_nor_cleared() {
        let parent = crate::test_common::test_dir::TestDir::new("stage");
        let at = |n: u32| parent.path().join(format!("work.{}.{n}", std::process::id()));
        // A folder with a file in it, and a link that leads to one.
        let other = parent.path().join("other");
        for folder in [&at(0), &other] {
            std::fs::create_dir(folder).unwrap();
            std::fs::write(folder.join("shot.png"), "mine").unwrap();
        }
        std::os::unix::fs::symlink(&other, at(1)).unwrap();

        let stage = make(parent.path(), "work").unwrap();

        assert_eq!(stage, at(2));
        assert_eq!(std::fs::read_dir(&stage).unwrap().count(), 0);
        assert_eq!(std::fs::metadata(&stage).unwrap().permissions().mode() & 0o777, 0o700);
        for folder in [at(0), at(1), other] {
            assert_eq!(std::fs::read(folder.join("shot.png")).unwrap(), b"mine", "{}", folder.display());
        }
        assert!(make(&parent.path().join("missing"), "work").is_err());
    }
}
