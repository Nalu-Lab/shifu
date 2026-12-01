//! The remote gateway is a separate program, so the desktop and hooks do not load a web server. The release app
//! carries it (`Shifu.app/Contents/Resources/remote/shifu-remote`); a source install puts it in
//! `~/.shifu/remote/bin` (scripts/install-remote.sh).

use crate::agent::Res;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where to look for the gateway, in order: `SHIFU_REMOTE_BIN`; a source install in `~/.shifu/remote/bin`; the copy
/// in the app this CLI belongs to (`Resources/bin/shifu` next to `Resources/remote/shifu-remote`); the app in
/// `~/Applications`.
fn candidates(env: Option<PathBuf>, home: &Path, exe: Option<&Path>) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = env.into_iter().collect();
    found.push(home.join(".shifu/remote/bin/shifu-remote"));
    if let Some(resources) = exe.and_then(Path::parent).and_then(Path::parent) {
        found.push(resources.join("remote/shifu-remote"));
    }
    found.push(home.join("Applications/Shifu.app/Contents/Resources/remote/shifu-remote"));
    found
}

pub fn run(args: &[String]) -> Res<()> {
    crate::bridge::default_to_app();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let exe = std::env::current_exe().ok();
    let env = std::env::var_os("SHIFU_REMOTE_BIN").map(PathBuf::from);
    let explicit = env.is_some();
    let list = candidates(env, &home, exe.as_deref());
    // A path set on purpose is used or reported, never skipped for another.
    let binary = if explicit { list.into_iter().next() } else { list.into_iter().find(|p| p.is_file()) };
    let Some(binary) = binary.filter(|p| p.is_file()) else {
        return Err(crate::lang::tr(
            "找不到远程入口。用发布版 Shifu.app（自带远程入口），或在 Shifu 源码里运行 bash scripts/install-remote.sh。",
            "The remote gateway was not found. Use the release Shifu.app (it carries one), or run bash scripts/install-remote.sh in the Shifu source.",
        )
        .into());
    };
    use std::os::unix::process::CommandExt;
    Err(crate::trf!("启动远程入口失败: {}", "Starting the remote gateway failed: {}", Command::new(binary).args(args).exec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_s_own_gateway_is_found_after_an_installed_one() {
        let home = Path::new("/Users/me");
        let exe = Path::new("/Users/me/Applications/Shifu.app/Contents/Resources/bin/shifu");
        let list = candidates(None, home, Some(exe));
        assert_eq!(list[0], home.join(".shifu/remote/bin/shifu-remote"));
        assert_eq!(list[1], PathBuf::from("/Users/me/Applications/Shifu.app/Contents/Resources/remote/shifu-remote"));
        let set = candidates(Some(PathBuf::from("/opt/gw")), home, Some(exe));
        assert_eq!(set[0], PathBuf::from("/opt/gw"));
    }
}
