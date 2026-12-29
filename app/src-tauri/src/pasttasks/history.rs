//! A Past Tasks check needs a unique, stable source for each member. Never feed a
//! compressed path to search, closing, delivery or any code that might resume a session.
use crate::search::{CODEX_DEPTH, CODEX_ENTRIES, session_id_is_a_file_name};
use shifu::agent::{Agent, Kind};
use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 256 << 20;
const WINDOW_LOG_MAX: u32 = 23; // An 8 MiB Zstandard window, independent of the decoded length.

#[derive(PartialEq, Eq)]
struct Source {
    path: PathBuf,
    identity: (u64, u64),
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Source {
    fn at(path: PathBuf, m: &Metadata) -> Option<Self> {
        if !m.is_file() || m.nlink() != 1 || m.len() > MAX_BYTES { return None; }
        Some(Self {
            path, identity: (m.dev(), m.ino()), length: m.len(),
            modified: (m.mtime(), m.mtime_nsec()), changed: (m.ctime(), m.ctime_nsec()),
        })
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Histories<'a>(HashMap<&'a str, Option<Source>>);

impl<'a> Histories<'a> {
    /// One bounded walk for all members. A first match is insufficient: it could
    /// be a stale copy with no question while the other file has a pending one.
    pub(super) fn find(root: &Path, members: &'a [Agent]) -> io::Result<Self> {
        let ids: Vec<_> = members.iter().filter(|m| m.kind == Kind::Codex)
            .filter_map(|m| m.session_id.as_deref()).filter(|id| session_id_is_a_file_name(id))
            .map(|id| (id, format!("-{id}.jsonl"))).collect();
        let mut found = HashMap::new();
        if ids.is_empty() { return Ok(Self(found)); }
        let mut dirs = vec![(root.to_path_buf(), CODEX_DEPTH)];
        let mut left = CODEX_ENTRIES;
        while let Some((dir, depth)) = dirs.pop() {
            if !dir.symlink_metadata()?.is_dir() { return Err(io::Error::other("invalid sessions folder")); }
            for entry in fs::read_dir(dir)? {
                left = left.checked_sub(1).ok_or_else(|| io::Error::other("too many session entries"))?;
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    let next = depth.checked_sub(1).ok_or_else(|| io::Error::other("session depth exceeded"))?;
                    dirs.push((entry.path(), next));
                }
                let name = entry.file_name();
                let name = name.as_encoded_bytes();
                let plain = name.strip_suffix(b".zst").unwrap_or(name);
                for &(id, ref suffix) in &ids {
                    if !plain.ends_with(suffix.as_bytes()) { continue; }
                    let source = Source::at(entry.path(), &entry.metadata()?);
                    found.entry(id).and_modify(|item| *item = None).or_insert(source);
                }
            }
        }
        Ok(Self(found))
    }

    pub(super) fn questions(&self, id: &str) -> io::Result<usize> {
        let source = self.0.get(id).and_then(Option::as_ref).ok_or_else(|| io::Error::other("no unique history"))?;
        let file = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&source.path)?;
        if Source::at(source.path.clone(), &file.metadata()?).as_ref() != Some(source) {
            return Err(io::Error::other("history changed"));
        }
        if source.path.extension().is_some_and(|ext| ext == "zst") {
            // Read every frame to EOF. Stopping at the first one can miss a later question or a corrupt tail.
            let mut decoder = zstd::stream::read::Decoder::new(file)?;
            decoder.window_log_max(WINDOW_LOG_MAX)?;
            count(decoder, id, MAX_BYTES)
        } else {
            count(file, id, MAX_BYTES)
        }
    }
}

fn count(input: impl Read, id: &str, limit: u64) -> io::Result<usize> {
    // A limit ending exactly on a newline must never look like a complete history.
    let mut bounded = input.take(limit + 1);
    let count = shifu::codex_questions::strict_session_questions(&mut bounded, id).map_err(io::Error::other)?;
    if bounded.limit() == 0 { return Err(io::Error::other("history too long")); }
    Ok(count)
}

#[test]
fn a_limit_at_an_event_boundary_is_not_eof() {
    let text = "{\"type\":\"session_meta\",\"payload\":{\"id\":\"s\"}}\n";
    let size = text.len() as u64;
    assert_eq!(count(text.as_bytes(), "s", size).unwrap(), 0);
    assert!(count(text.as_bytes(), "s", size - 1).is_err());
}
