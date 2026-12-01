//! The language of what the CLI says to people and to agents: the messages of `status`, `tell`, `ask`, `reply` and
//! `read`, and the notes Shifu puts into new conversations. The app follows the Mac's language (`ui_chinese` in
//! app/src-tauri/src/main.rs) and records it in `<SHIFU_HOME>/system-language`; the CLI and the hooks run inside
//! agents read it there, so an English Mac gets English throughout.
//!
//! Chosen, first that is set: settings.json `language` (`en` / `zh`, the person's own choice), then the recorded
//! `system-language` (`zh…` is Chinese, anything else English). Nothing set (the terminal edition before the app
//! ran, and every test home) stays Chinese, as the CLI was before. No environment variable decides it, so one left
//! exported in a shell does not change what tests expect.

use serde_json::Value;
use std::path::Path;

/// The file the app records the Mac's language in: its own, so settings.json is never rewritten for it.
pub const SYSTEM_LANGUAGE_FILE: &str = "system-language";

/// English for a language tag like `en-US`, Chinese for `zh…`; `None` for an empty or missing one.
fn english_tag(tag: &str) -> Option<bool> {
    let tag = tag.trim();
    (!tag.is_empty()).then(|| !tag.to_lowercase().starts_with("zh"))
}

/// The person's own choice in a settings.json text; `None` when it names none.
pub fn english_in(settings: &str) -> Option<bool> {
    let v: Value = serde_json::from_str(settings).ok()?;
    v["language"].as_str().and_then(english_tag)
}

/// The choice in `home`, else the Mac's language as the desktop app recorded it in `app_home` (when given). The terminal
/// edition's home (`~/.shifu`, used when SHIFU_HOME is unset) has no recorded language of its own, and the language
/// is decided before a command may switch to the app's home (`bridge::default_to_app`), so it used to stay Chinese
/// on an English Mac.
fn decide(home: &Path, app_home: Option<&Path>) -> bool {
    let chosen = std::fs::read_to_string(home.join("settings.json")).ok().and_then(|text| english_in(&text));
    let recorded = |dir: &Path| std::fs::read_to_string(dir.join(SYSTEM_LANGUAGE_FILE)).ok().and_then(|tag| english_tag(&tag));
    chosen.or_else(|| recorded(home)).or_else(|| app_home.and_then(recorded)).unwrap_or(false)
}

/// The desktop app's home, where it records the Mac's language: consulted only when SHIFU_HOME is not set. A home
/// set on purpose (by the app for its agents, or by a test) answers for itself.
fn app_home() -> Option<std::path::PathBuf> {
    if std::env::var_os("SHIFU_HOME").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    Some(std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".shifu/app"))
}

/// Whether to speak English. Decided once per process. Unit tests always get the Chinese default their
/// expectations are written in, whatever home the shell running them points at (a shell inside Shifu exports
/// `SHIFU_HOME=~/.shifu/app`, whose `system-language` is the Mac's), as the app's `ui_chinese` does.
pub fn english() -> bool {
    if cfg!(test) {
        return false;
    }
    static ENGLISH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENGLISH.get_or_init(|| decide(&crate::agent::shifu_home(), app_home().as_deref()))
}

/// Records the Mac's language (`en-US`, `zh-Hans-CN`, …) for the CLI and the agents' hooks; written whole, and only
/// when it changed.
pub fn save_system_language(home: &Path, tag: &str) -> Result<(), String> {
    let path = home.join(SYSTEM_LANGUAGE_FILE);
    if std::fs::read_to_string(&path).is_ok_and(|saved| saved.trim() == tag) {
        return Ok(());
    }
    crate::app_session::write_atomic(&path, tag)
}

/// A fixed text in the chosen language.
pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { zh }
}

/// `format!` in the chosen language: `trf!("中文 {x}", "English {x}")`.
#[macro_export]
macro_rules! trf {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::english() { format!($en $(, $arg)*) } else { format!($zh $(, $arg)*) }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_person_s_choice_beats_the_mac_s_and_nothing_set_stays_chinese() {
        assert_eq!(english_in(r#"{"language":"zh"}"#), Some(false));
        assert_eq!(english_in(r#"{"language":"en"}"#), Some(true));
        assert_eq!(english_in(r#"{"language":""}"#), None);
        assert_eq!(english_in(r#"{"agent_permissions":"bypass"}"#), None);
        assert_eq!(english_in("not json"), None);
        let home = std::env::temp_dir().join(format!("shifu-lang-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        assert!(!decide(&home, None));
        save_system_language(&home, "en-US").unwrap();
        assert!(decide(&home, None));
        std::fs::write(home.join("settings.json"), r#"{"language":"zh"}"#).unwrap();
        assert!(!decide(&home, None));
        std::fs::write(home.join("settings.json"), "{not json").unwrap();
        assert!(decide(&home, None), "an unreadable settings.json falls back to the Mac's language");
        save_system_language(&home, "zh-Hans-CN").unwrap();
        assert!(!decide(&home, None));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_home_without_a_recorded_language_follows_the_app_s_record() {
        let base = std::env::temp_dir().join(format!("shifu-lang-app-{}", std::process::id()));
        let (terminal, app) = (base.join("terminal"), base.join("app"));
        std::fs::create_dir_all(&terminal).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        assert!(!decide(&terminal, Some(&app)));
        save_system_language(&app, "en-US").unwrap();
        assert!(decide(&terminal, Some(&app)), "the terminal edition's home follows the Mac's recorded language");
        std::fs::write(terminal.join("settings.json"), r#"{"language":"zh"}"#).unwrap();
        assert!(!decide(&terminal, Some(&app)), "a choice in the home itself still wins");
        std::fs::remove_dir_all(&base).unwrap();
    }
}
