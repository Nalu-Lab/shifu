//! The language of what the CLI says to people and to agents: the messages of `status`, `tell`, `ask`, `reply` and
//! `read`, and the notes Shifu puts into new conversations. The app follows the Mac's language (`ui_chinese` in
//! app/src-tauri/src/main.rs) and records it in `<SHIFU_HOME>/system-language`; the CLI and the hooks run inside
//! agents read it there, so an English Mac gets English throughout.
//!
//! Chosen, first that is set: settings.json `language` (`en` / `zh`, the person's own choice), then the recorded
//! `system-language` (`zh…` is Chinese, anything else English), then, for the person's own homes only (`~/.shifu`
//! and `~/.shifu/app`), the Mac's language read directly (`mac_language`): a newcomer's first `shifu` commands, before
//! the app has ever run, speak the Mac's language. Nothing set in any other home (every test home, a home set up on
//! purpose elsewhere) stays Chinese, as the CLI was before, so a locale exported in a test's shell does not change
//! what the tests expect.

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
/// `mac` is the Mac's own language, asked only when nothing is chosen or recorded (it may start `defaults`).
fn decide(home: &Path, app_home: Option<&Path>, mac: impl FnOnce() -> Option<bool>) -> bool {
    let chosen = std::fs::read_to_string(home.join("settings.json")).ok().and_then(|text| english_in(&text));
    let recorded = |dir: &Path| std::fs::read_to_string(dir.join(SYSTEM_LANGUAGE_FILE)).ok().and_then(|tag| english_tag(&tag));
    chosen.or_else(|| recorded(home)).or_else(|| app_home.and_then(recorded)).or_else(mac).unwrap_or(false)
}

/// Whether `home` is one of the person's own Shifu homes (`$HOME/.shifu`, `$HOME/.shifu/app`), the only ones whose
/// language falls back to the Mac's: any other home (a test's, one set up on purpose) answers for itself.
fn own_home(home: &Path, user_home: &Path) -> bool {
    !user_home.as_os_str().is_empty() && (home == user_home.join(".shifu") || home == user_home.join(".shifu/app"))
}

/// A locale variable's language: `en_US.UTF-8` is English, `zh_CN.UTF-8` Chinese; the neutral `C` / `POSIX` (and
/// `C.UTF-8`) say nothing about the person, so they count as unset.
fn locale_tag(value: &str) -> Option<bool> {
    let base = value.trim().split(['.', '@']).next().unwrap_or("");
    if base.is_empty() || base == "C" || base == "POSIX" {
        return None;
    }
    english_tag(base)
}

/// The first language in `defaults read -g AppleLanguages` output (`(\n    "en-US",\n    "zh-Hans-US"\n)`).
fn first_apple_language(output: &str) -> Option<bool> {
    output.lines().map(|l| l.trim().trim_matches(['(', ')', ',', '"', ' '])).find(|l| !l.is_empty()).and_then(english_tag)
}

/// The Mac's own language, from what is at hand: the locale variables a terminal sets (`LC_ALL`, `LC_MESSAGES`,
/// `LANG`, first that names a language), else the first of the person's preferred languages (`AppleLanguages`, as
/// the app's menu reads them). `var` and `apple_languages` are injected so tests never read the real system.
fn mac_language(var: impl Fn(&str) -> Option<String>, apple_languages: impl FnOnce() -> Option<String>) -> Option<bool> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| var(name).as_deref().and_then(locale_tag))
        .or_else(|| apple_languages().as_deref().and_then(first_apple_language))
}

fn system_apple_languages() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", "AppleLanguages"])
        .stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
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
    *ENGLISH.get_or_init(|| {
        let home = crate::agent::shifu_home();
        let user_home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let mac = || own_home(&home, &user_home).then(|| mac_language(|name| std::env::var(name).ok(), system_apple_languages)).flatten();
        decide(&home, app_home().as_deref(), mac)
    })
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
        assert!(!decide(&home, None, || None));
        save_system_language(&home, "en-US").unwrap();
        assert!(decide(&home, None, || None));
        std::fs::write(home.join("settings.json"), r#"{"language":"zh"}"#).unwrap();
        assert!(!decide(&home, None, || None));
        std::fs::write(home.join("settings.json"), "{not json").unwrap();
        assert!(decide(&home, None, || None), "an unreadable settings.json falls back to the Mac's language");
        save_system_language(&home, "zh-Hans-CN").unwrap();
        assert!(!decide(&home, None, || None));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_home_without_a_recorded_language_follows_the_app_s_record() {
        let base = std::env::temp_dir().join(format!("shifu-lang-app-{}", std::process::id()));
        let (terminal, app) = (base.join("terminal"), base.join("app"));
        std::fs::create_dir_all(&terminal).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        assert!(!decide(&terminal, Some(&app), || None));
        save_system_language(&app, "en-US").unwrap();
        assert!(decide(&terminal, Some(&app), || None), "the terminal edition's home follows the Mac's recorded language");
        std::fs::write(terminal.join("settings.json"), r#"{"language":"zh"}"#).unwrap();
        assert!(!decide(&terminal, Some(&app), || None), "a choice in the home itself still wins");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_mac_s_language_comes_before_the_chinese_default() {
        let base = std::env::temp_dir().join(format!("shifu-lang-mac-{}", std::process::id()));
        let (terminal, app) = (base.join("terminal"), base.join("app"));
        std::fs::create_dir_all(&terminal).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        assert!(decide(&terminal, Some(&app), || Some(true)), "nothing recorded: the Mac's English");
        assert!(!decide(&terminal, Some(&app), || Some(false)));
        assert!(!decide(&terminal, Some(&app), || None), "nothing known at all stays Chinese");
        save_system_language(&app, "zh-Hans-CN").unwrap();
        assert!(!decide(&terminal, Some(&app), || panic!("the app's record answers first")));
        std::fs::write(terminal.join("settings.json"), r#"{"language":"en"}"#).unwrap();
        assert!(decide(&terminal, Some(&app), || panic!("the person's choice answers first")));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_mac_s_language_reads_the_locale_then_the_preferred_languages() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string());
        let apple = |text: &'static str| move || Some(text.to_string());
        let chinese_first = "(\n    \"zh-Hans-CN\",\n    \"en-US\"\n)\n";
        let english_first = "(\n    \"en-US\",\n    \"zh-Hans-US\"\n)\n";
        assert_eq!(mac_language(env(&[("LANG", "en_US.UTF-8")]), apple(chinese_first)), Some(true));
        assert_eq!(mac_language(env(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "zh_CN.UTF-8")]), apple(english_first)), Some(false));
        assert_eq!(mac_language(env(&[("LC_MESSAGES", "zh_TW.UTF-8"), ("LANG", "en_US.UTF-8")]), apple(english_first)), Some(false));
        assert_eq!(mac_language(env(&[("LANG", "C.UTF-8"), ("LC_ALL", "POSIX")]), apple(chinese_first)), Some(false), "a neutral locale defers to the Mac");
        assert_eq!(mac_language(env(&[]), apple(english_first)), Some(true));
        assert_eq!(mac_language(env(&[]), apple("(\n)\n")), None);
        assert_eq!(mac_language(env(&[]), || None), None);
    }

    #[test]
    fn only_the_person_s_own_homes_ask_the_mac() {
        let user = Path::new("/Users/someone");
        assert!(own_home(Path::new("/Users/someone/.shifu"), user));
        assert!(own_home(Path::new("/Users/someone/.shifu/app/"), user));
        assert!(!own_home(Path::new("/tmp/shifu-test"), user));
        assert!(!own_home(Path::new("/.shifu"), Path::new("")));
    }
}
