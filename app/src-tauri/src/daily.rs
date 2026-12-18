//! 每日分析：侧栏里钉在项目经理下面的常驻 agent。它在自己的文件夹里开（`<home>/daily`），那里的 CLAUDE.md／AGENTS.md
//! 写着职责。可手动请求分析；定时触发由用户自行配置。

use crate::config::Config;

pub const TASK_NAME: &str = "每日分析";

const ZH: &str = include_str!("../role-notes/daily-analysis.zh.md");
const EN: &str = include_str!("../role-notes/daily-analysis.en.md");

/// The folder exists and its instructions are current. Returns the folder as tasks store it (canonical).
pub fn ensure_dir(cfg: &Config) -> Result<String, String> {
    ensure_dir_for(cfg, crate::ui_chinese())
}

fn ensure_dir_for(cfg: &Config, chinese: bool) -> Result<String, String> {
    crate::pm::ensure_role_dir(cfg, "daily", if chinese { ZH } else { EN }, Some(ZH))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_accepts_the_english_request_and_the_existing_scheduler_trigger() {
        let home = crate::test_dir::root().join(format!("shifu-daily-locales-{}", std::process::id()));
        let cfg = Config { home: home.clone(), socket: "s".into(), shifu_bin: "shifu".into(), user_statusline: None };
        let dir = std::path::PathBuf::from(ensure_dir_for(&cfg, true).unwrap());
        let agents = dir.join("AGENTS.md");
        let original = std::fs::read_to_string(&agents).unwrap();
        assert!(original.contains("开始分析 <日期>"));
        // Before Shifu recorded the default, only an exact copy of the known old default can be migrated.
        std::fs::remove_file(dir.join(".shifu-default")).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "My own daily reports").unwrap();
        ensure_dir_for(&cfg, false).unwrap();
        let english = std::fs::read_to_string(&agents).unwrap();
        assert!(english.contains("Start analysis <date>") && english.contains("开始分析"));
        assert!(english.contains("Work and reply in English") && english.contains("shifu status --json"));
        assert_eq!(std::fs::read_to_string(dir.join("CLAUDE.md")).unwrap(), "My own daily reports");
        ensure_dir_for(&cfg, true).unwrap();
        assert_eq!(std::fs::read_to_string(agents).unwrap(), original);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn daily_gets_its_own_folder_with_instructions_next_to_the_project_manager() {
        let home = crate::test_dir::root().join(format!("shifu-daily-test-{}", std::process::id()));
        let cfg = Config { home: home.clone(), socket: "s".into(), shifu_bin: "shifu".into(), user_statusline: None };
        let daily = ensure_dir(&cfg).unwrap();
        let pm = crate::pm::ensure_dir(&cfg).unwrap();
        assert_ne!(daily, pm);
        let brief = std::fs::read_to_string(std::path::Path::new(&daily).join("CLAUDE.md")).unwrap();
        assert!(brief.contains("开始分析 <日期>"));
        assert_eq!(brief, std::fs::read_to_string(std::path::Path::new(&daily).join("AGENTS.md")).unwrap());
        std::fs::remove_dir_all(home).unwrap();
    }
}
