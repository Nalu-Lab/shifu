//! 项目经理：左边图标栏里常驻的那个 Claude。它在自己的文件夹里开（`<home>/pm`），那里的 CLAUDE.md（Codex、Kimi
//! 读 AGENTS.md）写着它的职责和两条命令（`shifu status`、`shifu tell`），所以重开、续接、/clear 之后都还记得。

use crate::config::Config;

pub const TASK_NAME: &str = "项目经理";

fn brief(shifu: &str, chinese: bool) -> String {
    let template = if chinese {
        include_str!("../role-notes/project-manager.zh.md")
    } else {
        include_str!("../role-notes/project-manager.en.md")
    };
    template.replace("{shifu}", &shifu::launch::sh_word(shifu))
}

/// What the user is told when no `shifu` CLI can be run at all (sidebar notice, and why the 项目经理 does not start).
pub const NO_CLI: &str = "找不到 shifu 命令行：对话状态不会更新，不会有提醒，项目经理也开不了。请从安装包重新把 Shifu.app 拖进「应用程序」（App 里自带配套的命令行），然后重开 Shifu。";
pub const NO_CLI_EN: &str = "The shifu command line was not found: conversation status will not update, there will be no alerts, and the Project Manager cannot open. Drag Shifu.app from the package into Applications again (the app carries its own command line), then reopen Shifu.";

/// The 项目经理 starts only with a `shifu` it can run: its instructions begin with `shifu status`.
pub fn require_cli(cfg: &Config) -> Result<(), String> {
    if shifu::clis::shifu_usable(&cfg.shifu_bin) { Ok(()) } else { Err(crate::tr(NO_CLI, NO_CLI_EN).into()) }
}

/// The role directory follows the desktop language and configured CLI path for unmodified defaults.
/// Returns the folder as tasks store it (canonical).
pub fn ensure_dir(cfg: &Config) -> Result<String, String> {
    ensure_dir_for(cfg, crate::ui_chinese())
}

fn ensure_dir_for(cfg: &Config, chinese: bool) -> Result<String, String> {
    let legacy = (!chinese).then(|| brief(&cfg.shifu_bin, true));
    ensure_role_dir(cfg, "pm", &brief(&cfg.shifu_bin, chinese), legacy.as_deref())
}

/// Where a pinned role's folder `<home>/<folder>` is, as tasks store it (canonical), without making it: the sidebar
/// needs the path to tell the role's task apart, but the folder and its instructions are prepared only when the
/// role is opened (`ensure_role_dir`), so a new user who never adds it gets none (#313).
pub fn role_dir_path(cfg: &Config, folder: &str) -> Result<String, String> {
    let dir = cfg.home.join(folder);
    let real = match dir.canonicalize() {
        Ok(real) => real,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(&cfg.home).map_err(|e| format!("create {} failed: {e}", cfg.home.display()))?;
            cfg.home.canonicalize().map_err(|e| format!("{}: {e}", cfg.home.display()))?.join(folder)
        }
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    Ok(real.to_string_lossy().into_owned())
}

/// The pinned roles whose folder is already there: an earlier version made both at every start, so a folder means
/// the person used Shifu before and keeps the roles they had in 我的 Bot (#313).
pub fn roles_present(cfg: &Config) -> Vec<String> {
    ["pm", "daily"].into_iter().filter(|folder| cfg.home.join(folder).is_dir()).map(str::to_string).collect()
}

/// Shifu's own text as of the last start, kept beside the instructions so an edited file can be told apart.
const SHIPPED: &str = ".shifu-default";

/// A pinned role's own folder `<home>/<folder>` with its instructions (CLAUDE.md for Claude, AGENTS.md for Codex
/// and Kimi). Shared by the 项目经理 and 每日分析 rows. A file the user has edited is theirs and stays as it is;
/// one that is missing, or still what Shifu last wrote, follows the current text.
pub fn ensure_role_dir(cfg: &Config, folder: &str, text: &str, legacy_default: Option<&str>) -> Result<String, String> {
    let dir = cfg.home.join(folder);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {} failed: {e}", dir.display()))?;
    let marker = dir.join(SHIPPED);
    let shipped = shifu::app_session::read_optional_text(&marker).map_err(|e| format!("read {} failed: {e}", marker.display()))?;
    // Homes from before the marker can migrate only an exact known default. Once tracked, the marker is authoritative.
    let previous = shipped.as_deref().or(legacy_default).map(str::as_bytes);
    for name in ["CLAUDE.md", "AGENTS.md"] {
        let path = dir.join(name);
        let current = match std::fs::symlink_metadata(&path) {
            Ok(meta) if !meta.is_file() => continue,
            Ok(_) => Some(std::fs::read(&path).map_err(|e| format!("read {} failed: {e}", path.display()))?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("inspect {} failed: {e}", path.display())),
        };
        if current.as_deref() != Some(text.as_bytes()) && (current.is_none() || current.as_deref() == previous) {
            shifu::app_session::write_atomic(&path, text)?;
        }
    }
    if shipped.as_deref() != Some(text) {
        shifu::app_session::write_atomic(&marker, text)?;
    }
    let real = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(real.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn brief_names_the_installed_shifu_for_both_commands() {
        let b = brief("/Users/e/.cargo/bin/shifu", true);
        assert!(b.contains("`/Users/e/.cargo/bin/shifu status`"));
        assert!(b.contains("`/Users/e/.cargo/bin/shifu tell <对话> --from 项目经理"));
    }
    #[test]
    fn brief_exposes_computer_guide_without_replacing_existing_duties() {
        let b = brief("/Users/e/.cargo/bin/shifu", true);
        assert!(b.contains("/Users/e/.cargo/bin/shifu computer guide"));
        assert!(!b.contains(" waimai"));
        assert!(b.contains("/Users/e/.cargo/bin/shifu status"));
    }

    #[test]
    fn a_path_with_spaces_is_quoted_so_the_commands_still_run() {
        for chinese in [true, false] {
            let text = brief("/Users/e/My Apps/Shifu.app/Contents/Resources/bin/shifu", chinese);
            assert!(text.contains("`'/Users/e/My Apps/Shifu.app/Contents/Resources/bin/shifu' status`"));
            assert!(text.contains("shifu' computer guide") && text.contains("shifu' browser guide"));
        }
    }

    #[test]
    fn the_project_manager_starts_only_with_a_shifu_cli_that_runs() {
        use std::os::unix::fs::PermissionsExt;
        let mut cfg = role_home("gate");
        cfg.shifu_bin = cfg.home.join("bin/shifu").to_string_lossy().into_owned();
        assert_eq!(require_cli(&cfg), Err(NO_CLI.to_string()));
        assert!(NO_CLI.contains("项目经理") && NO_CLI.contains("对话状态") && NO_CLI.contains("提醒"));
        std::fs::create_dir_all(cfg.home.join("bin")).unwrap();
        std::fs::write(&cfg.shifu_bin, "#!/bin/sh\n").unwrap();
        assert!(require_cli(&cfg).is_err(), "not executable yet");
        std::fs::set_permissions(&cfg.shifu_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(require_cli(&cfg), Ok(()));
        std::fs::remove_dir_all(&cfg.home).unwrap();
    }

    fn role_home(tag: &str) -> Config {
        let home = crate::test_dir::root().join(format!("shifu-role-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        Config { home, socket: "s".into(), shifu_bin: "shifu".into(), user_statusline: None }
    }

    #[test]
    fn the_role_path_is_known_before_its_folder_is_made_and_matches_the_made_one() {
        let cfg = role_home("path");
        std::fs::create_dir_all(&cfg.home).unwrap();
        let before = role_dir_path(&cfg, "pm").unwrap();
        assert!(!cfg.home.join("pm").exists(), "asking for the path makes nothing");
        assert!(roles_present(&cfg).is_empty());
        assert_eq!(ensure_role_dir(&cfg, "pm", "duties", None).unwrap(), before, "the task found by path is the role's");
        assert_eq!(role_dir_path(&cfg, "pm").unwrap(), before);
        assert_eq!(roles_present(&cfg), ["pm"]);
        std::fs::remove_dir_all(&cfg.home).unwrap();
    }

    #[test]
    fn instructions_the_user_edited_survive_a_restart_and_a_new_default() {
        let cfg = role_home("edited");
        let dir = ensure_role_dir(&cfg, "pm", "first default", None).unwrap();
        let claude = Path::new(&dir).join("CLAUDE.md");
        std::fs::write(&claude, "my own duties").unwrap();
        ensure_role_dir(&cfg, "pm", "first default", None).unwrap();
        ensure_role_dir(&cfg, "pm", "second default", None).unwrap();
        assert_eq!(std::fs::read_to_string(&claude).unwrap(), "my own duties");
        // The one left alone keeps following Shifu.
        assert_eq!(std::fs::read_to_string(Path::new(&dir).join("AGENTS.md")).unwrap(), "second default");
        std::fs::remove_dir_all(&cfg.home).unwrap();
    }

    #[test]
    fn english_default_replaces_shipped_chinese_and_preserves_user_edits_independently() {
        let cfg = role_home("languages");
        let dir = std::path::PathBuf::from(ensure_dir_for(&cfg, true).unwrap());
        let claude = dir.join("CLAUDE.md");
        let agents = dir.join("AGENTS.md");
        let zh = std::fs::read_to_string(&agents).unwrap();
        assert!(zh.contains("用中文"));
        std::fs::write(&claude, "My own Project Manager instructions").unwrap();
        ensure_dir_for(&cfg, false).unwrap();
        let en = std::fs::read_to_string(&agents).unwrap();
        assert!(en.contains("Work and reply in English"));
        assert!(en.contains("shifu tell <conversation> --from 'Project Manager'"));
        assert_eq!(std::fs::read_to_string(&claude).unwrap(), "My own Project Manager instructions");
        ensure_dir_for(&cfg, true).unwrap();
        assert_eq!(std::fs::read_to_string(&agents).unwrap(), zh);
        std::fs::remove_dir_all(cfg.home).unwrap();
    }

    #[test]
    fn a_markerless_install_keeps_binary_edits_and_migrates_only_the_known_default() {
        let cfg = role_home("markerless");
        let dir = cfg.home.join("pm");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), [255, 254]).unwrap();
        std::fs::write(dir.join("AGENTS.md"), brief(&cfg.shifu_bin, true)).unwrap();
        ensure_dir_for(&cfg, false).unwrap();
        assert_eq!(std::fs::read(dir.join("CLAUDE.md")).unwrap(), [255, 254]);
        assert_eq!(std::fs::read_to_string(dir.join("AGENTS.md")).unwrap(), brief(&cfg.shifu_bin, false));
        std::fs::remove_dir_all(cfg.home).unwrap();
    }

    #[test]
    fn instructions_from_before_shifu_kept_track_are_treated_as_the_users() {
        let cfg = role_home("legacy");
        let dir = cfg.home.join("pm");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "written by an older build or by hand").unwrap();
        ensure_role_dir(&cfg, "pm", "current default", None).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("CLAUDE.md")).unwrap(), "written by an older build or by hand");
        assert_eq!(std::fs::read_to_string(dir.join("AGENTS.md")).unwrap(), "current default");
        std::fs::remove_dir_all(&cfg.home).unwrap();
    }
}
