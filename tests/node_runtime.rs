//! `shifu node …` as a person runs it, for what depends on the environment it is started in. Nothing here reaches
//! the network: every command is refused before anything is downloaded.
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn temp(name: &str) -> PathBuf {
    let dir = common::test_dir::root().join(format!("shifu-node-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `shifu node <args>` started in `cwd` with `HOME` set to `home` (`None`: unset). Returns (succeeded, stdout, stderr).
fn node(cwd: &Path, home: Option<&str>, args: &[&str]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
    cmd.arg("node").args(args).current_dir(cwd).env("SHIFU_HOME", cwd.join("shifu-home")).env("LANG", "en_US.UTF-8");
    for key in ["SHIFU_ID", "SHIFU_SOCKET", "TMUX", "TMUX_PANE", "SHIFU_NODE_MIRROR", "HOME"] {
        cmd.env_remove(key);
    }
    if let Some(home) = home {
        cmd.env("HOME", home);
    }
    let out = cmd.output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn a_relative_or_missing_home_never_makes_a_runtime_in_the_current_folder() {
    let cwd = temp("home");
    // A Node "installed" where a relative HOME would look: it must be neither reported, removed nor added to.
    let planted = cwd.join("rel/.shifu/runtime/node-v22.1.0/bin/node");
    std::fs::create_dir_all(planted.parent().unwrap()).unwrap();
    std::fs::write(&planted, "#!/bin/sh\necho v22.1.0\n").unwrap();
    for home in [None, Some(""), Some("rel"), Some(".")] {
        for verb in ["remove", "status", "install", "update"] {
            let (ok, stdout, stderr) = node(&cwd, home, &[verb]);
            assert!(!ok, "{home:?} {verb}: {stdout}{stderr}");
            assert!(stderr.contains("HOME"), "{home:?} {verb}: {stderr}");
            assert!(!cwd.join(".shifu").exists(), "{home:?} {verb} made ./.shifu");
            assert!(!cwd.join("rel/.shifu/.node-runtime.lock").exists(), "{home:?} {verb} locked ./rel/.shifu");
            assert!(planted.is_file(), "{home:?} {verb} removed what was in the current folder");
        }
    }
    std::fs::remove_dir_all(&cwd).unwrap();
}
