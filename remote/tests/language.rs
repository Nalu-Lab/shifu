//! The gateway speaks the language `shifu` chose: settings.json `language`, then the recorded `system-language`,
//! with the app's home deciding when SHIFU_HOME is unset; nothing set stays Chinese. Data stays as it is.
//! Each run uses its own temporary homes; nothing touches ~/.shifu and no service is started.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temporary(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shifu-remote-lang-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs the gateway with HOME at `home`, its own state under it, and SHIFU_HOME set only when given.
fn gateway(home: &Path, shifu_home: Option<&Path>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_shifu-remote"));
    command.args(args).env("HOME", home).env("SHIFU_REMOTE_HOME", home.join("remote")).env_remove("SHIFU_HOME");
    if let Some(dir) = shifu_home {
        command.env("SHIFU_HOME", dir);
    }
    command.output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn help_and_errors_follow_the_recorded_language() {
    let base = temporary("recorded");
    let app = base.join("app");
    std::fs::create_dir_all(&app).unwrap();

    let help = stdout(&gateway(&base, Some(&app), &["help"]));
    assert!(help.starts_with("Shifu 远程入口"), "nothing recorded stays Chinese: {help}");

    std::fs::write(app.join("system-language"), "en-US").unwrap();
    let help = stdout(&gateway(&base, Some(&app), &["help"]));
    assert!(help.starts_with("Shifu remote gateway"), "{help}");
    assert!(help.contains("Control a paired remote Mac"), "the control commands' help too: {help}");
    assert!(!help.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)), "no Chinese left in the English help: {help}");

    let unknown = gateway(&base, Some(&app), &["bogus"]);
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("Unknown command \"bogus\""), "{}", stderr(&unknown));

    // A control command with no saved Mac, refused before anything is reached.
    let agents = gateway(&base, Some(&app), &["agents"]);
    assert!(stderr(&agents).contains("No remote Mac is saved yet"), "{}", stderr(&agents));

    let relay_help = stdout(&gateway(&base, Some(&app), &["relay", "help"]));
    assert!(relay_help.contains("HTTPS reverse proxy"), "{relay_help}");

    std::fs::write(app.join("system-language"), "zh-Hans-CN").unwrap();
    let agents = gateway(&base, Some(&app), &["agents"]);
    assert!(stderr(&agents).contains("还没有保存远端 Mac"), "{}", stderr(&agents));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_person_s_choice_beats_the_recorded_language() {
    let base = temporary("choice");
    let app = base.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("system-language"), "en-US").unwrap();
    std::fs::write(app.join("settings.json"), r#"{"language":"zh"}"#).unwrap();
    let help = stdout(&gateway(&base, Some(&app), &["help"]));
    assert!(help.starts_with("Shifu 远程入口"), "{help}");

    std::fs::write(app.join("system-language"), "zh-Hans-CN").unwrap();
    std::fs::write(app.join("settings.json"), r#"{"language":"en"}"#).unwrap();
    let help = stdout(&gateway(&base, Some(&app), &["help"]));
    assert!(help.starts_with("Shifu remote gateway"), "{help}");
    let _ = std::fs::remove_dir_all(&base);
}

/// As launchd starts it: no SHIFU_HOME, so the desktop app's home (`$HOME/.shifu/app`) decides.
#[test]
fn without_shifu_home_the_app_s_home_decides() {
    let base = temporary("unset");
    let app = base.join(".shifu/app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("system-language"), "en-US").unwrap();
    let help = stdout(&gateway(&base, None, &["help"]));
    assert!(help.starts_with("Shifu remote gateway"), "{help}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn data_stays_the_same_in_english() {
    let base = temporary("data");
    let app = base.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("system-language"), "en-US").unwrap();
    let devices = gateway(&base, Some(&app), &["devices"]);
    assert!(devices.status.success(), "{}", stderr(&devices));
    assert_eq!(stdout(&devices).trim(), r#"{"devices":[],"pending":[]}"#);
    let macs = gateway(&base, Some(&app), &["macs"]);
    assert!(macs.status.success(), "{}", stderr(&macs));
    assert_eq!(stdout(&macs).trim(), "");
    let _ = std::fs::remove_dir_all(&base);
}
