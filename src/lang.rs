//! The language of what the CLI says to people and to agents: the messages of `status`, `tell`, `ask`, `reply` and
//! `read`, and the notes Shifu puts into new conversations. The app follows the Mac's language (`ui_chinese` in
//! app/src-tauri/src/main.rs) and records it in `<SHIFU_HOME>/settings.json` as `system_language`; the CLI and the
//! hooks run inside agents read it there, so an English Mac gets English throughout.
//!
//! Chosen, first that is set: `SHIFU_LANG` (`en` / `zh`), settings.json `language` (the person's own choice),
//! `system_language` (`zh…` is Chinese, anything else English). Nothing set (the terminal edition before the app
//! ran, and every test home) stays Chinese, as the CLI was before.

use serde_json::Value;
use std::path::Path;

/// English for a language tag like `en-US`, Chinese for `zh…`; `None` for an empty or missing one.
fn english_tag(tag: &str) -> Option<bool> {
    let tag = tag.trim();
    (!tag.is_empty()).then(|| !tag.to_lowercase().starts_with("zh"))
}

/// The choice in a settings.json text; `None` when it names none.
pub fn english_in(settings: &str) -> Option<bool> {
    let v: Value = serde_json::from_str(settings).ok()?;
    ["language", "system_language"].iter().find_map(|key| v[key].as_str().and_then(english_tag))
}

fn decide(env: Option<&str>, home: &Path) -> bool {
    if let Some(choice) = env.and_then(english_tag) {
        return choice;
    }
    std::fs::read_to_string(home.join("settings.json")).ok().and_then(|text| english_in(&text)).unwrap_or(false)
}

/// Whether to speak English. Decided once per process.
pub fn english() -> bool {
    static ENGLISH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENGLISH.get_or_init(|| decide(std::env::var("SHIFU_LANG").ok().as_deref(), &crate::agent::shifu_home()))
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
        assert_eq!(english_in(r#"{"system_language":"en-US"}"#), Some(true));
        assert_eq!(english_in(r#"{"system_language":"zh-Hans-CN"}"#), Some(false));
        assert_eq!(english_in(r#"{"language":"zh","system_language":"en-US"}"#), Some(false));
        assert_eq!(english_in(r#"{"language":"","system_language":"en-GB"}"#), Some(true));
        assert_eq!(english_in(r#"{"agent_permissions":"bypass"}"#), None);
        assert_eq!(english_in("not json"), None);
        let home = std::env::temp_dir().join(format!("shifu-lang-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        assert!(!decide(None, &home));
        std::fs::write(home.join("settings.json"), r#"{"system_language":"en-US"}"#).unwrap();
        assert!(decide(None, &home));
        assert!(!decide(Some("zh"), &home));
        assert!(decide(Some("en"), Path::new("/nonexistent")));
        std::fs::remove_dir_all(&home).unwrap();
    }
}
