//! Where a dropped file really is, for a file too big to copy (#398).
//!
//! WebKit hands a Finder drop to the page as bytes with no path, and copies are capped at `files::MAX_DROP`. For a
//! file over the cap the page asks here instead: macOS still holds the drag's file URLs on the drag pasteboard, and a
//! path from there is handed back only when it names a regular file with the dropped file's own name and size. Any
//! other case gives `None`, and the page tells the person how to paste the path themselves. Nothing is copied or
//! uploaded either way. Tauri's own drag and drop stays off: it would swallow every HTML5 drag in the window.

use std::path::PathBuf;

use serde::Deserialize;

/// What the page knows of one dropped file.
#[derive(Debug, Clone, Deserialize)]
pub struct Dropped {
    pub name: String,
    pub size: u64,
}

/// The file paths the drag pasteboard names, in its order. A trait so tests can stand in a fake pasteboard.
pub trait DragPasteboard {
    fn file_paths(&self) -> Vec<PathBuf>;
}

/// Paths already read off a pasteboard (on the main thread), matched elsewhere.
impl DragPasteboard for Vec<PathBuf> {
    fn file_paths(&self) -> Vec<PathBuf> {
        self.clone()
    }
}

/// For each of `wanted`, the one path on `pasteboard` whose file has the same name and size, or `None`. Only a file
/// over the copy cap is looked for; a path is used for at most one file, and a name and size that two paths share
/// gives `None` rather than a guess.
pub fn match_dropped(wanted: &[Dropped], pasteboard: &dyn DragPasteboard) -> Vec<Option<String>> {
    let mut found: Vec<Option<(String, String, u64)>> = pasteboard
        .file_paths()
        .into_iter()
        .map(|path| {
            let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
            let name = path.file_name()?.to_str()?.to_string();
            Some((path.to_str()?.to_string(), precomposed(&name), meta.len()))
        })
        .collect();
    wanted
        .iter()
        .map(|w| {
            if w.size <= crate::files::MAX_DROP as u64 {
                return None;
            }
            let name = precomposed(&w.name);
            let hits: Vec<usize> = found
                .iter()
                .enumerate()
                .filter(|(_, f)| f.as_ref().is_some_and(|(_, n, s)| *n == name && *s == w.size))
                .map(|(i, _)| i)
                .collect();
            match hits[..] {
                [i] => found[i].take().map(|(path, _, _)| path),
                _ => None,
            }
        })
        .collect()
}

/// A file name in Unicode's composed form, so `é` written as one character or as `e` and an accent compare equal
/// (the page and the file system need not agree on which).
#[cfg(target_os = "macos")]
fn precomposed(name: &str) -> String {
    objc2_foundation::NSString::from_str(name).precomposedStringWithCanonicalMapping().to_string()
}

#[cfg(not(target_os = "macos"))]
fn precomposed(name: &str) -> String {
    name.to_string()
}

/// The system's drag pasteboard: what the last drag into any app carried, still there after the drop.
#[cfg(target_os = "macos")]
pub struct SystemDragPasteboard;

#[cfg(target_os = "macos")]
impl DragPasteboard for SystemDragPasteboard {
    fn file_paths(&self) -> Vec<PathBuf> {
        // SAFETY: a constant string AppKit exports.
        let name = unsafe { objc2_app_kit::NSPasteboardNameDrag };
        objc2::rc::autoreleasepool(|_| file_paths_on(&objc2_app_kit::NSPasteboard::pasteboardWithName(name)))
    }
}

/// The paths of the file URLs on `pasteboard`, one per item that has one.
#[cfg(target_os = "macos")]
fn file_paths_on(pasteboard: &objc2_app_kit::NSPasteboard) -> Vec<PathBuf> {
    // SAFETY: a constant string AppKit exports.
    let file_url = unsafe { objc2_app_kit::NSPasteboardTypeFileURL };
    let Some(items) = pasteboard.pasteboardItems() else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            let text = item.stringForType(file_url)?;
            let url = objc2_foundation::NSURL::URLWithString(&text)?;
            // Finder writes file reference URLs (file:///.file/id=...); this turns them into paths.
            let path = url.filePathURL()?.path()?;
            Some(PathBuf::from(path.to_string()))
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
pub struct SystemDragPasteboard;

#[cfg(not(target_os = "macos"))]
impl DragPasteboard for SystemDragPasteboard {
    fn file_paths(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::MAX_DROP;
    use std::path::Path;
    #[cfg(target_os = "macos")]
    use objc2::rc::Retained;

    // A fake pasteboard is the list of paths it holds (`Vec<PathBuf>` is a `DragPasteboard`).

    /// A folder this test made itself, removed when the test ends. `create_dir` fails on a folder that is already
    /// there, so a name someone else holds is skipped, never adopted and later deleted.
    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            for n in 0..1000 {
                let dir = crate::test_dir::root().join(format!("shifu-dragpaths-{tag}-{}-{nanos}-{n}", std::process::id()));
                match std::fs::create_dir(&dir) {
                    Ok(()) => return Dir(dir),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("cannot make {}: {e}", dir.display()),
                }
            }
            panic!("no free folder name for {tag}");
        }
        /// A sparse file of `size` bytes: takes no room on disk.
        fn file(&self, sub: &str, size: u64) -> PathBuf {
            let path = self.0.join(sub);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::File::create(&path).unwrap().set_len(size).unwrap();
            path
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const BIG: u64 = MAX_DROP as u64 + 1;
    fn dropped(name: &str, size: u64) -> Dropped {
        Dropped { name: name.into(), size }
    }
    fn s(p: &Path) -> Option<String> {
        Some(p.to_str().unwrap().to_string())
    }

    #[test]
    fn a_big_file_gets_the_path_with_its_name_and_size() {
        let dir = Dir::new("match");
        let other = dir.file("notes.txt", 12);
        let video = dir.file("会议 录像.mp4", BIG + 5);
        let got = match_dropped(&[dropped("会议 录像.mp4", BIG + 5)], &vec![other, video.clone()]);
        assert_eq!(got, vec![s(&video)]);
    }

    #[test]
    fn a_path_that_differs_in_name_or_size_is_never_given() {
        let dir = Dir::new("mismatch");
        let video = dir.file("a.mp4", BIG + 1);
        let pasteboard = vec![video, dir.0.join("gone.mp4"), dir.0.clone()];
        // Same name, other size; same size, other name; a missing file; a folder.
        assert_eq!(match_dropped(&[dropped("a.mp4", BIG)], &pasteboard), vec![None]);
        assert_eq!(match_dropped(&[dropped("b.mp4", BIG + 1)], &pasteboard), vec![None]);
        assert_eq!(match_dropped(&[dropped("gone.mp4", BIG)], &pasteboard), vec![None]);
        let folder = dir.0.file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!(match_dropped(&[dropped(&folder, BIG)], &pasteboard), vec![None]);
        // An empty pasteboard: nothing to give.
        assert_eq!(match_dropped(&[dropped("a.mp4", BIG + 1)], &vec![]), vec![None]);
    }

    #[test]
    fn a_file_under_the_cap_is_not_looked_up() {
        let dir = Dir::new("small");
        let small = dir.file("small.png", 10);
        let cap = dir.file("cap.mov", MAX_DROP as u64);
        assert_eq!(match_dropped(&[dropped("small.png", 10), dropped("cap.mov", MAX_DROP as u64)], &vec![small, cap]), vec![None, None]);
    }

    #[test]
    fn two_files_alike_in_name_and_size_give_no_guess() {
        let dir = Dir::new("twins");
        let one = dir.file("x/clip.mov", BIG);
        let two = dir.file("y/clip.mov", BIG);
        assert_eq!(match_dropped(&[dropped("clip.mov", BIG)], &vec![one, two]), vec![None]);
    }

    #[test]
    fn several_big_files_each_get_their_own_path() {
        let dir = Dir::new("several");
        let one = dir.file("x/clip.mov", BIG);
        let two = dir.file("y/clip.mov", BIG + 2);
        let wanted = [dropped("clip.mov", BIG + 2), dropped("clip.mov", BIG), dropped("clip.mov", BIG)];
        // The third asks for a path the second already took.
        assert_eq!(match_dropped(&wanted, &vec![one.clone(), two.clone()]), vec![s(&two), s(&one), None]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn names_compare_in_composed_form() {
        let dir = Dir::new("nfc");
        let decomposed = dir.file("cafe\u{301}.mov", BIG);
        assert_eq!(match_dropped(&[dropped("caf\u{e9}.mov", BIG)], &vec![decomposed.clone()]), vec![s(&decomposed)]);
    }
    /// The real reading code against a private pasteboard of the test's own (never the drag or the general one):
    /// a plain file URL, a file reference URL as Finder writes them, and an item with no file URL.
    #[cfg(target_os = "macos")]
    #[test]
    fn file_urls_on_a_pasteboard_become_paths() {
        use objc2::runtime::ProtocolObject;
        use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypeString, NSPasteboardWriting};
        use objc2_foundation::{NSArray, NSString, NSURL};
        let dir = Dir::new("pasteboard");
        let plain = dir.file("plain clip.mov", 3).canonicalize().unwrap();
        let referenced = dir.file("参考.mp4", 4).canonicalize().unwrap();
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        let item = |text: Option<Retained<NSString>>, kind: &NSString| {
            let item = NSPasteboardItem::new();
            assert!(item.setString_forType(&text.unwrap(), kind));
            ProtocolObject::<dyn NSPasteboardWriting>::from_retained(item)
        };
        let url = |p: &Path| NSURL::fileURLWithPath(&NSString::from_str(p.to_str().unwrap()));
        let (file_url, string) = unsafe { (NSPasteboardTypeFileURL, NSPasteboardTypeString) };
        let reference = url(&referenced).fileReferenceURL().expect("a file reference URL");
        let items = NSArray::from_retained_slice(&[
            item(url(&plain).absoluteString(), file_url),
            item(Some(NSString::from_str("just text")), string),
            item(reference.absoluteString(), file_url),
        ]);
        pasteboard.clearContents();
        assert!(pasteboard.writeObjects(&items));
        let got = file_paths_on(&pasteboard);
        let _: () = unsafe { objc2::msg_send![&pasteboard, releaseGlobally] };
        let got: Vec<PathBuf> = got.into_iter().map(|p| p.canonicalize().unwrap()).collect();
        assert_eq!(got, vec![plain, referenced]);
    }
}
