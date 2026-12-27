mod common;

use serde_json::{Value, json};
use std::{fs, path::{Path, PathBuf}, process::{Command, Output}};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let root = common::test_dir::root().join(format!("shifu-added-{}-{name}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn home(&self) -> PathBuf { self.0.join("state") }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_shifu")).arg("added").args(args)
            .env_clear().env("HOME", &self.0).env("SHIFU_HOME", self.home())
            .env("SHIFU_SOCKET", "shifu-app-test").env("PATH", self.0.join("bin"))
            .env("SHIFU_APP_SHIFU", self.0.join("bin/desktop shifu"))
            .env("SHELL", self.0.join("bin/my-tool")).env("KIMI_CODE_HOME", self.0.join("kimi")).output().unwrap()
    }

    fn report(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn executable(path: &Path) {
    common::write_script(path, "#!/bin/sh\n: > \"$HOME/was-executed\"\nexit 1\n");
}

#[test]
fn reporting_never_initializes_an_unused_home_or_migrates_legacy_settings() {
    let f = Fixture::new("permissions");
    assert_eq!(f.report(&["--json"])["permissions"], "own");
    assert!(!f.home().exists());
    let default_help = f.run(&["--help"]);
    assert!(String::from_utf8(default_help.stdout).unwrap().contains("用法"));
    fs::create_dir(f.home()).unwrap();
    fs::write(f.home().join("settings.json"), "{\"language\": \"en\"}").unwrap();
    assert_eq!(f.report(&["--json"])["permissions"], "own", "settings written by hand say nothing about earlier use");
    fs::create_dir(f.home().join("agents")).unwrap();
    fs::write(f.home().join("agents/.lock"), "").unwrap();
    assert_eq!(f.report(&["--json"])["permissions"], "own", "opening the workbench leaves a lock, not a conversation");
    fs::write(f.home().join("agents/claude-x.json"), "{}").unwrap();
    assert_eq!(f.report(&["--json"])["permissions"], "bypass");
    assert_eq!(fs::read_to_string(f.home().join("settings.json")).unwrap(), "{\"language\": \"en\"}");
    assert_eq!(fs::read_dir(f.home()).unwrap().count(), 2);
    fs::write(f.home().join("settings.json"), "{broken").unwrap();
    assert_eq!(f.report(&["--json"])["permissions"], "own");
    assert_eq!(fs::read_to_string(f.home().join("settings.json")).unwrap(), "{broken");
}

#[test]
fn report_describes_real_hooks_and_configured_launches_without_executing_them() {
    let f = Fixture::new("added");
    fs::create_dir_all(f.0.join("bin")).unwrap();
    for prog in ["desktop shifu", "codex", "my-tool"] { executable(&f.0.join("bin").join(prog)); }
    fs::create_dir_all(f.home()).unwrap();
    fs::write(f.home().join("settings.json"), r#"{"language":"en","permissions_ask":true}"#).unwrap();
    fs::write(f.home().join("agents.json"), r#"[{"id":"local","command":"my-tool","args":["two words"]}]"#).unwrap();
    fs::create_dir_all(f.0.join("kimi")).unwrap();
    fs::create_dir_all(f.0.join(".gemini/config")).unwrap();
    let kimi = f.0.join("kimi/config.toml");
    let gravity = f.0.join(".gemini/config/hooks.json");
    fs::write(&kimi, "description = 'text with hook kimi Stop'\n").unwrap();
    fs::write(&gravity, r#"{"other":{"note":"hook antigravity Stop"}}"#).unwrap();
    let report = f.report(&["--json"]);
    assert_eq!(report["your_files"][0]["hooks"], "absent");
    assert_eq!(report["your_files"][1]["hooks"], "absent");
    assert_eq!(report["launches"].as_array().unwrap().iter().find(|c| c["agent"] == "local").unwrap()["command"], "'my-tool' 'two words'");
    assert!(report["context"][0].get("text").is_none());
    let codex = report["launches"].as_array().unwrap().iter().find(|l| l["agent"] == "codex").unwrap()["command"].as_str().unwrap();
    assert!(codex.contains("desktop shifu") && !codex.contains("dangerously-bypass"));
    let generated = report["own_files"].as_array().unwrap();
    for suffix in ["stepfun/extension.mjs", "stepfun/catalog.json", "qwen/shifu-settings.json"] {
        assert!(generated.iter().any(|f| f["path"].as_str().unwrap().ends_with(suffix)));
    }
    let text = |args: &[&str]| String::from_utf8(f.run(args).stdout).unwrap();
    assert!(!text(&[]).contains("Reach the other conversations"));
    assert!(text(&["--context"]).contains("Reach the other conversations"));
    fs::write(&kimi, shifu::launch::kimi_config("", "/previous app/shifu").unwrap().unwrap()).unwrap();
    fs::write(&gravity, shifu::launch::antigravity_config("", "/previous app/shifu").unwrap().unwrap()).unwrap();
    let report = f.report(&["--json", "--context"]);
    for file in report["your_files"].as_array().unwrap() { assert_eq!(file["hooks"], "present"); }
    assert_eq!(report["your_files"][0]["backup_present"], false);
    assert!(report["context"][0]["text"].as_str().unwrap().contains("desktop shifu"));
    assert!(!f.0.join("was-executed").exists());
    assert!(String::from_utf8(f.run(&["--help"]).stdout).unwrap().contains("usage: shifu added"));
    assert!(!f.run(&["--bad"]).status.success());
    fs::write(&gravity, "{malformed").unwrap();
    assert_eq!(f.report(&["--json"])["your_files"][1]["hooks"], json!("unknown"));
}
