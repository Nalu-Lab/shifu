//! A Past Tasks check needs a unique, stable source for each member. Never feed a
//! compressed path to search, closing, delivery or any code that might resume a session.
use crate::search::{CODEX_DEPTH, CODEX_ENTRIES, session_id_is_a_file_name};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
#[cfg(target_os = "macos")]
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 256 << 20;
const WINDOW_LOG_MAX: u32 = 23; // An 8 MiB Zstandard window, independent of the decoded length.

// Listing a File Provider directory can trigger a download just like opening a transcript.
fn offloaded(m: &Metadata) -> bool {
    #[cfg(target_os = "macos")]
    { m.st_flags() & 0x4000_0000 != 0 } // UF_DATALESS
    #[cfg(not(target_os = "macos"))]
    { let _ = m; false }
}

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
        if !m.is_file() || m.nlink() != 1 || m.len() > MAX_BYTES || offloaded(m) { return None; }
        Some(Self {
            path, identity: (m.dev(), m.ino()), length: m.len(),
            modified: (m.mtime(), m.mtime_nsec()), changed: (m.ctime(), m.ctime_nsec()),
        })
    }
}

/// The histories one check reads, and what each was when it was read.
pub(super) struct Histories {
    root: PathBuf,
    read: RefCell<HashMap<String, Source>>,
}

impl Histories {
    pub(super) fn under(root: PathBuf) -> Self {
        Self { root, read: RefCell::default() }
    }

    /// Unanswered question tools in the one history of session `id`.
    pub(super) fn questions(&self, id: &str) -> io::Result<usize> {
        let source = find(&self.root, &[id])?.remove(id).flatten().ok_or_else(|| io::Error::other("no unique history"))?;
        let file = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&source.path)?;
        if Source::at(source.path.clone(), &file.metadata()?).as_ref() != Some(&source) {
            return Err(io::Error::other("history changed"));
        }
        let compressed = source.path.extension().is_some_and(|ext| ext == "zst");
        let open = read_source(file, source.length, compressed, id)?;
        self.read.borrow_mut().insert(id.to_string(), source);
        Ok(open)
    }

    /// Whether each history that was read is still the only one of its session, and as it was then.
    pub(super) fn unchanged(&self) -> bool {
        let read = self.read.borrow();
        let ids: Vec<&str> = read.keys().map(String::as_str).collect();
        find(&self.root, &ids).is_ok_and(|now| read.iter().all(|(id, source)| now.get(id.as_str()).and_then(Option::as_ref) == Some(source)))
    }
}

/// One bounded walk for all of `ids`. A first match is insufficient: it could be a stale copy with no question while the
/// other file has a pending one, so a session with two is `None`.
fn find<'a>(root: &Path, ids: &[&'a str]) -> io::Result<HashMap<&'a str, Option<Source>>> {
    let ids: Vec<_> = ids.iter().filter(|id| session_id_is_a_file_name(id)).map(|id| (*id, format!("-{id}.jsonl"))).collect();
    let mut found = HashMap::new();
    if ids.is_empty() { return Ok(found); }
    let mut dirs = vec![(root.to_path_buf(), CODEX_DEPTH)];
    let mut left = CODEX_ENTRIES;
    while let Some((dir, depth)) = dirs.pop() {
        let metadata = dir.symlink_metadata()?;
        if !metadata.is_dir() || offloaded(&metadata) { return Err(io::Error::other("invalid sessions folder")); }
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
    Ok(found)
}

fn read_source(input: impl Read, length: u64, compressed: bool, id: &str) -> io::Result<usize> {
    // A growing stream can contain skippable frames that produce no decoded bytes.
    // Allow one probe byte beyond the snapshot, then reject both short and long reads.
    let mut raw = input.take(length + 1);
    let questions = if compressed {
        // Read every frame. Stopping at the first can miss a later question or a corrupt tail.
        let mut decoder = zstd::stream::read::Decoder::new(&mut raw)?;
        decoder.window_log_max(WINDOW_LOG_MAX)?;
        count(decoder, id, MAX_BYTES)?
    } else {
        count(&mut raw, id, MAX_BYTES)?
    };
    if raw.limit() != 1 { return Err(io::Error::other("history length changed")); }
    Ok(questions)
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
    let longer = format!("{text}{{\"type\":\"event_msg\",\"payload\":{{}}}}\n");
    assert_eq!(count(longer.as_bytes(), "s", longer.len() as u64).unwrap(), 0);
    assert!(count(longer.as_bytes(), "s", size).is_err(), "limit exactly after a complete event");
}

#[test]
fn the_raw_limit_also_bounds_growth_that_decodes_to_nothing() {
    let mut bytes = zstd::stream::encode_all(&b"{\"type\":\"session_meta\",\"payload\":{\"id\":\"s\"}}\n"[..], 1).unwrap();
    let size = bytes.len() as u64;
    assert!(read_source(&bytes[..], size + 1, true, "s").is_err(), "short file");
    // A valid empty Zstandard skippable frame appended after the file was measured.
    bytes.extend_from_slice(&[0x50, 0x2a, 0x4d, 0x18, 0, 0, 0, 0]);
    assert_eq!(read_source(&bytes[..], size + 8, true, "s").unwrap(), 0);
    let mut growing = &bytes[..];
    assert!(read_source(&mut growing, size, true, "s").is_err());
    assert_eq!(growing.len(), 7, "the decoder must not consume the growing tail");
}

#[test]
fn a_later_frame_cannot_request_a_larger_decoder_window() {
    use std::io::Write;
    let header = b"{\"type\":\"session_meta\",\"payload\":{\"id\":\"s\"}}\n";
    let mut bytes = zstd::stream::encode_all(&header[..], 1).unwrap();
    let mut encoder = zstd::stream::write::Encoder::new(&mut bytes, 1).unwrap();
    encoder.window_log(24).unwrap();
    encoder.write_all(b"{\"type\":\"event_msg\",\"payload\":{}}\n").unwrap();
    // Emit the frame header before the encoder knows the small final content size.
    encoder.flush().unwrap();
    encoder.finish().unwrap();
    let decoded = zstd::stream::decode_all(&bytes[..]).unwrap();
    assert_eq!(count(&decoded[..], "s", MAX_BYTES).unwrap(), 0);
    assert!(read_source(&bytes[..], bytes.len() as u64, true, "s").is_err());
}
