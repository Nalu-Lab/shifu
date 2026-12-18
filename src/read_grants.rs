//! Claude Read rules are local to a launch directory. Never put them in the
//! shared hooks file: a concurrent launch in another project also reads it.
use crate::agent::Res;
use crate::app_session::{read_bounded_record, write_durable_private};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const FILE: &str = "claude-read-folders.json";
const LIMIT: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Directory {
    path: PathBuf,
    dev: u64,
    ino: u64,
}

impl Directory {
    fn open(path: &Path) -> Res<Self> {
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let meta = fs::metadata(&path).map_err(|e| e.to_string())?;
        if !meta.is_dir()
            || path
                .to_str()
                .is_none_or(|s| s.chars().any(char::is_control))
        {
            return Err(crate::lang::tr("请选择有效的文件夹", "Choose a valid folder").into());
        }
        Ok(Self {
            path,
            dev: meta.dev(),
            ino: meta.ino(),
        })
    }
    fn matches(&self) -> bool {
        Self::open(&self.path).is_ok_and(|current| current == *self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    project: Directory,
    folder: Directory,
}

fn rule(folder: &Path) -> Option<String> {
    let s = folder.to_str()?;
    // Do not turn literal file names into glob syntax, rule separators or negations.
    if !folder.is_absolute()
        || folder.parent().is_none()
        || std::env::home_dir().as_deref() == Some(folder)
        || s.contains(['*', '?', '[', ']', '{', '}', '(', ')', '!', ',', '\\', '|'])
        || s.chars().any(char::is_control)
    {
        return None;
    }
    Some(format!("Read(/{s}/**)"))
}

impl Grant {
    pub fn new(project: &Path, folder: &Path) -> Res<Self> {
        let grant = Self {
            project: Directory::open(project)?,
            folder: Directory::open(folder)?,
        };
        if rule(&grant.folder.path).is_none() {
            return Err(crate::lang::tr(
                "请选择具体的子目录，路径不能包含通配符或权限规则符号。",
                "Choose a specific subfolder without wildcards or rule syntax in its path.",
            )
            .into());
        }
        Ok(grant)
    }
    pub fn folder(&self) -> &Path {
        &self.folder.path
    }
    pub fn project(&self) -> &Path {
        &self.project.path
    }
    fn active(&self) -> bool {
        self.project.matches() && self.folder.matches()
    }
}

fn load(home: &Path) -> Res<Vec<Grant>> {
    match read_bounded_record(&home.join(FILE), LIMIT, "Too many saved Claude folders") {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.to_string()),
    }
}

pub fn list(home: &Path, project: &Path) -> Res<Vec<Grant>> {
    Ok(load(home)?
        .into_iter()
        .filter(|g| g.project() == project)
        .collect())
}

/// The dialog confirms this exact pair, including directory identities. An old
/// dialog cannot remove a newer replacement with the same displayed path.
pub fn set(home: &Path, grant: &Grant, allow: bool) -> Res<()> {
    let _lock = crate::agent::lock_in(home)?;
    let mut saved = load(home)?;
    if allow {
        if !grant.active() || rule(grant.folder()).is_none() {
            return Err(crate::lang::tr(
                "目录已更改，请重新选择。",
                "A folder changed. Select it again.",
            )
            .into());
        }
        saved.retain(|g| g.project() != grant.project() || g.folder() != grant.folder());
        saved.push(grant.clone());
    } else {
        saved.retain(|g| g != grant);
    }
    let text = serde_json::to_string(&saved).map_err(|e| e.to_string())?;
    if text.len() > LIMIT {
        return Err("Too many saved Claude folders".into());
    }
    write_durable_private(&home.join(FILE), &text)
}

pub(crate) fn rules(home: &Path, project: &Path) -> Vec<String> {
    // An unavailable or malformed store must never relax Claude's normal checks.
    list(home, project)
        .unwrap_or_default()
        .into_iter()
        .filter(|g| g.active())
        .filter_map(|g| rule(g.folder()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn fixture(tag: &str) -> PathBuf {
        let root = crate::test_common::test_dir::root()
            .canonicalize()
            .unwrap()
            .join(format!("shifu-reads-{tag}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for dir in ["project", "other", "会议 notes", "sibling"] {
            fs::create_dir(root.join(dir)).unwrap();
        }
        root
    }

    #[test]
    fn exact_project_multiple_folders_and_revocation() {
        let home = fixture("scope");
        let project = home.join("project");
        let a = Grant::new(&project, &home.join("会议 notes")).unwrap();
        let b = Grant::new(&project, &home.join("sibling")).unwrap();
        for grant in [&a, &a, &b] {
            set(&home, grant, true).unwrap()
        }
        assert_eq!(
            rules(&home, &project),
            [
                format!("Read(/{}/**)", a.folder().display()),
                format!("Read(/{}/**)", b.folder().display())
            ]
        );
        assert!(rules(&home, &home.join("other")).is_empty());
        assert_eq!(
            fs::metadata(home.join(FILE)).unwrap().permissions().mode() & 0o777,
            0o600
        );
        set(&home, &a, false).unwrap();
        assert_eq!(list(&home, &project).unwrap(), [b]);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn replacement_or_redirect_does_not_inherit_consent() {
        let home = fixture("identity");
        let project = home.join("project");
        let folder = home.join("sibling");
        let grant = Grant::new(&project, &folder).unwrap();
        set(&home, &grant, true).unwrap();
        fs::rename(&folder, home.join("old")).unwrap();
        symlink(home.join("other"), &folder).unwrap();
        assert!(rules(&home, &project).is_empty());
        assert!(set(&home, &grant, true).is_err());
        fs::remove_file(&folder).unwrap();
        fs::create_dir(&folder).unwrap();
        assert!(rules(&home, &project).is_empty());
        let fresh = Grant::new(&project, &folder).unwrap();
        set(&home, &fresh, true).unwrap();
        set(&home, &grant, false).unwrap();
        assert_eq!(list(&home, &project).unwrap(), [fresh]);
        fs::rename(&project, home.join("old-project")).unwrap();
        fs::create_dir(&project).unwrap();
        assert!(rules(&home, &project).is_empty());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn malformed_store_and_rule_syntax_do_not_expand_access() {
        for path in [
            "/",
            "/a/**",
            "/x[12]",
            "/dir),Edit(/**",
            "/x\ny",
            "/a?",
            "/x\\y",
            "relative",
        ] {
            assert!(rule(Path::new(path)).is_none(), "{path}");
        }
        let home = fixture("malformed");
        let project = home.join("project");
        fs::write(home.join(FILE), b"invalid").unwrap();
        assert!(rules(&home, &project).is_empty());
        assert!(
            set(
                &home,
                &Grant::new(&project, &home.join("other")).unwrap(),
                true
            )
            .is_err()
        );
        assert_eq!(fs::read(home.join(FILE)).unwrap(), b"invalid");
        fs::remove_dir_all(home).unwrap();
    }
}
