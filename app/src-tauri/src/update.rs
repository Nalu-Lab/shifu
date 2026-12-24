//! In-app updates with Tauri's updater plugin, and keeping an installed Computer Use helper in step.
//!
//! The feed is `latest.json` on the fixed `update-feed-preview` release (tauri.conf.json `plugins.updater`):
//! the release workflow attaches one to every draft, and `update-feed.yml` copies it there once the draft is
//! published and the run has been approved (by Eddie, or by the release's claimant as AGENTS.md rule 3 allows), so
//! the app is only ever offered a release people can download. The package it names is the signed `Shifu.app` as a
//! `.app.tar.gz`; the plugin checks its minisign signature (and that the signature was made for the announced
//! version) before anything is replaced.
//!
//! Relaunching is safe for the work in progress: agents run in tmux, which outlives the app.

use crate::config::Config;
use serde::Serialize;
use serde_json::{Value, json};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};

/// The quiet check at launch runs at most this often.
const BACKGROUND_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// A check that has had no answer by then fails, so that a feed that stops answering ends on an error with Try Again
/// rather than "Checking for updates…" for good (a manual check that is waiting takes further clicks, update.ts).
/// Only the check: the updater's own `timeout` would bound the download too, which has no limit.
const CHECK_LIMIT: Duration = Duration::from_secs(30);
const HELPER: &str = "Shifu Computer Use.app";
const HELPER_ID: &str = "dev.longado.shifu.computer-use";
/// Helpers from the releases signed with Shifu's own "Shifu Release Signing" certificate (0.4.1 to the last release
/// before notarization) are tied to this certificate.
const OLD_RELEASE_LEAF: &str = "656f84a16146cebd29c641a87c361defa0c45e53";
/// The Apple Developer team whose Developer ID signs this build (package.sh exports it when it signs with one).
/// Only then may an installed helper move from the old certificate to this team's signature.
const APPLE_TEAM: Option<&str> = option_env!("SHIFU_APPLE_TEAM_ID");

/// `HOME` and the `SHIFU_*` variables this process was started with, before `config::init` exports its own:
/// the relaunch goes through LaunchServices, which would otherwise drop them (and with them a test's
/// separate home and tmux socket).
static LAUNCH_ENV: OnceLock<Vec<(String, String)>> = OnceLock::new();

pub fn remember_launch_env() {
    let _ = LAUNCH_ENV.set(std::env::vars().filter(|(k, _)| k == "HOME" || k.starts_with("SHIFU_")).collect());
}

/// For testing only: `SHIFU_UPDATE_ENDPOINT` replaces the feed URL. Plain http is accepted for a loopback address
/// only (the package's signature is checked either way).
pub fn configure<R: tauri::Runtime>(context: &mut tauri::Context<R>) {
    let Some(endpoint) = std::env::var("SHIFU_UPDATE_ENDPOINT").ok().filter(|e| !e.is_empty()) else { return };
    let Some(updater) = context.config_mut().plugins.0.get_mut("updater").and_then(Value::as_object_mut) else { return };
    updater.insert("endpoints".into(), json!([endpoint]));
    if loopback_http(&endpoint) {
        updater.insert("dangerousInsecureTransportProtocol".into(), json!(true));
    }
}

fn loopback_http(url: &str) -> bool {
    ["http://127.0.0.1", "http://localhost"].iter().any(|p| {
        url.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with(':') || rest.starts_with('/'))
    })
}

/// The `.app` an executable at `X.app/Contents/MacOS/<name>` belongs to.
fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension()? == "app").then(|| app.to_path_buf())
}

/// Why this copy cannot update itself, as (Chinese, English).
fn unsupported(exe: &Path) -> Option<(&'static str, &'static str)> {
    if bundle_of(exe).is_none() {
        return Some(("开发版不检查更新：只有打包好的 Shifu.app 能更新自己。", "Development builds do not check for updates; only a packaged Shifu.app can update itself."));
    }
    if exe.to_string_lossy().contains("/AppTranslocation/") {
        return Some((
            "macOS 正从一个只读的临时位置运行 Shifu，没法原地更新。先退出 Shifu，把 Shifu.app 移到「应用程序」或 ~/Applications，再打开。",
            "macOS is running Shifu from a read-only temporary location, so it cannot update in place. Quit Shifu, move Shifu.app to Applications or ~/Applications, then open it again.",
        ));
    }
    None
}

/// `update_check: false` in settings.json turns the launch check off; the menu item still works.
fn background_enabled(home: &Path) -> bool {
    std::fs::read_to_string(home.join("settings.json")).ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["update_check"].as_bool())
        .unwrap_or(true)
}

fn last_check(home: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(home.join("update-check.json")).ok()?;
    serde_json::from_str::<Value>(&text).ok()?["checked_at"].as_u64()
}

fn background_due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|t| now < t || now - t >= BACKGROUND_EVERY.as_secs())
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Serialize, Default)]
pub struct Check {
    /// "available", "latest", "skipped" (the quiet check was not due or is off) or "unsupported".
    status: &'static str,
    current: String,
    version: Option<String>,
    notes: Option<String>,
    date: Option<String>,
    message: Option<String>,
}

/// The update found by the last check, kept for `update_install`.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[tauri::command]
pub async fn update_check(app: AppHandle, cfg: State<'_, Config>, pending: State<'_, Pending>, manual: bool) -> Result<Check, String> {
    let zh = crate::ui_chinese();
    let current = app.package_info().version.to_string();
    let mut check = Check { status: "skipped", current, ..Default::default() };
    let now = now_secs();
    if !manual && !(background_enabled(&cfg.home) && background_due(last_check(&cfg.home), now)) {
        return Ok(check);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some((cn, en)) = unsupported(&exe) {
        if manual {
            check.status = "unsupported";
            check.message = Some(if zh { cn } else { en }.into());
        }
        return Ok(check);
    }
    // Recorded before asking, so a launch without network does not retry on every start.
    let _ = crate::config::write_atomic(&cfg.home.join("update-check.json"), &json!({ "checked_at": now }).to_string());
    let found = limited(CHECK_LIMIT, zh, app.updater().map_err(|e| e.to_string())?.check()).await?;
    match found {
        Some(update) => {
            check.status = "available";
            check.version = Some(update.version.clone());
            check.notes = update.body.clone().filter(|b| !b.trim().is_empty());
            check.date = update.date.map(|d| d.date().to_string());
            *pending.0.lock().unwrap() = Some(update);
        }
        None => check.status = "latest",
    }
    Ok(check)
}

/// `check`'s answer, or the error the card shows: its own, or that it had none within `limit`.
async fn limited<T, E: std::fmt::Display>(limit: Duration, zh: bool, check: impl Future<Output = Result<T, E>>) -> Result<T, String> {
    let e = match tokio::time::timeout(limit, check).await {
        Ok(Ok(found)) => return Ok(found),
        Ok(Err(e)) => e.to_string(),
        Err(_) if zh => format!("{} 秒内没有回应", limit.as_secs()),
        Err(_) => format!("no answer within {} seconds", limit.as_secs()),
    };
    Err(if zh { format!("检查更新失败：{e}") } else { format!("Could not check for updates: {e}") })
}

/// Downloads the pending update with progress (`update-progress`), checks its signature, replaces this Shifu.app
/// and relaunches it.
#[tauri::command]
pub async fn update_install(app: AppHandle, pending: State<'_, Pending>) -> Result<(), String> {
    let update = pending.0.lock().unwrap().take().ok_or("No update is waiting; check again.")?;
    let mut downloaded = 0u64;
    let mut last = Instant::now() - Duration::from_secs(1);
    let progress = app.clone();
    let installing = app.clone();
    let result = update.download_and_install(
        |chunk, total| {
            downloaded += chunk as u64;
            if last.elapsed() >= Duration::from_millis(100) || Some(downloaded) == total {
                last = Instant::now();
                let _ = progress.emit("update-progress", json!({ "phase": "download", "downloaded": downloaded, "total": total }));
            }
        },
        || { let _ = installing.emit("update-progress", json!({ "phase": "install" })); },
    ).await;
    if let Err(e) = result {
        // Kept so 「更新并重启」 can be tried again without another check.
        *pending.0.lock().unwrap() = Some(update);
        return Err(e.to_string());
    }
    let _ = app.emit("update-progress", json!({ "phase": "restart" }));
    relaunch(&app)
}

/// Opens the (now replaced) bundle again once this process has exited, through LaunchServices as Finder would.
pub(crate) fn relaunch(app: &AppHandle) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bundle = bundle_of(&exe).ok_or("not running from Shifu.app")?;
    let mut command = Command::new("/bin/sh");
    command.args(["-c", RELAUNCH, "sh", &std::process::id().to_string()]);
    for (k, v) in LAUNCH_ENV.get().into_iter().flatten() {
        command.arg("--env").arg(format!("{k}={v}"));
    }
    command.arg(&bundle).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    command.spawn().map_err(|e| format!("cannot relaunch {}: {e}", bundle.display()))?;
    app.exit(0);
    Ok(())
}

/// Waits up to 30 s for the old process (`$1`) to go, then `open -n` with the rest of the arguments.
const RELAUNCH: &str = r#"pid=$1; shift; i=0
while kill -0 "$pid" 2>/dev/null && [ "$i" -lt 150 ]; do sleep 0.2; i=$((i+1)); done
exec /usr/bin/open -n "$@""#;

// ---------- Computer Use helper ----------

/// A release Shifu.app carries the Computer Use helper built with it (Contents/Resources/helpers). When the person
/// installed the helper (`~/Applications/Shifu Computer Use.app`, from the download package) and it differs from
/// the one inside this app, it is replaced, so an in-app update brings the helper along. Only a helper with the
/// same designated requirement (same certificate and identifier) is replaced: macOS then keeps its Accessibility
/// and Screen Recording permissions. The one exception is the move to Apple's Developer ID: a helper signed with
/// the old Shifu Release Signing certificate is replaced by one signed by this build's own team, once, and the
/// person is told that macOS will ask for both permissions again. `Some(notice)` after that move, and when the
/// helper should have been updated and could not be.
#[tauri::command]
pub async fn computer_helper_sync(cfg: State<'_, Config>) -> Result<Option<String>, String> {
    let cli = cfg.shifu_bin.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let zh = crate::ui_chinese();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let Some(bundled) = bundle_of(&exe).map(|b| b.join("Contents/Resources/helpers").join(HELPER)) else { return Ok(None) };
        let installed = installed_helper();
        match sync_helper(&bundled, &installed, &computer_home(), &cli) {
            Ok(Some(Replaced { backup, new_signature: false })) => {
                eprintln!("shifu-app: updated {} (previous copy in {})", installed.display(), backup.display());
                Ok(None)
            }
            Ok(Some(Replaced { backup, new_signature: true })) => {
                eprintln!("shifu-app: moved {} to the Developer ID signature (previous copy in {})", installed.display(), backup.display());
                Ok(Some(if zh {
                    "电脑操作组件已换成 Apple 公证过的新签名，macOS 会把它当成新程序：下次用电脑操作时，请在「系统设置 → 隐私与安全性」里给 Shifu Computer Use 重新打开「辅助功能」和「屏幕录制」（列表里旧的那一项可以先用“−”删掉）。只需这一次，以后更新都会保留。".into()
                } else {
                    "The Computer Use helper now carries Apple's notarized signature, so macOS treats it as a new app: the next time you use Computer Use, turn Accessibility and Screen Recording back on for Shifu Computer Use in System Settings → Privacy & Security (remove the old entry with − first). This happens once; later updates keep them.".into()
                }))
            }
            Ok(None) => Ok(None),
            Err(e) => {
                eprintln!("shifu-app: Computer Use helper not updated: {e}");
                Ok(Some(if zh {
                    format!("电脑操作组件没能跟着 Shifu 一起更新（{e}）。可以从同版本下载包手动替换 {}，步骤见包内 INSTALL 说明。", installed.display())
                } else {
                    format!("The Computer Use helper was not updated with Shifu ({e}). Replace {} from the same version's download package; see INSTALL in the package.", installed.display())
                }))
            }
        }
    }).await.map_err(|e| e.to_string())?
}

/// Where `shifu computer` looks for the helper (`SHIFU_COMPUTER_HELPER` is its executable).
fn installed_helper() -> PathBuf {
    if let Some(exe) = std::env::var_os("SHIFU_COMPUTER_HELPER").map(PathBuf::from)
        && let Some(app) = exe.parent().and_then(Path::parent).and_then(Path::parent) {
        return app.to_path_buf();
    }
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Applications").join(HELPER)
}

fn computer_home() -> PathBuf {
    std::env::var_os("SHIFU_COMPUTER_HOME").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".shifu/computer"))
}

#[derive(Debug, PartialEq)]
struct Replaced {
    /// The folder holding the previous copy.
    backup: PathBuf,
    /// The helper moved from the old certificate to the Developer ID one: macOS asks for its permissions again.
    new_signature: bool,
}

/// `Ok(Some(_))` after a replacement; `Ok(None)` when there is nothing to do.
fn sync_helper(bundled: &Path, installed: &Path, computer_home: &Path, cli: &str) -> Result<Option<Replaced>, String> {
    if !bundled.is_dir() || !installed.is_dir() || same_helper(bundled, installed) {
        return Ok(None);
    }
    let new_signature = match (designated(bundled), designated(installed)) {
        (Ok(a), Ok(b)) if a == b => false,
        _ if moves_to_developer_id(bundled, installed, APPLE_TEAM) => true,
        // Another signature (a local build, an old ad-hoc copy): replacing it would cost the person their
        // permissions, so it is left to them.
        _ => return Ok(None),
    };
    let parent = installed.parent().ok_or("no folder")?;
    let stage = parent.join(format!(".shifu-computer-update.{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let result = (|| {
        let staged = stage.join(HELPER);
        run(Command::new("/usr/bin/ditto").arg(bundled).arg(&staged))?;
        run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&staged))?;
        // The copy that is about to be installed, checked again (the bundled one could change in between).
        if new_signature && !APPLE_TEAM.and_then(developer_id_requirement).is_some_and(|r| satisfies(&staged, &r)) {
            return Err("the new helper is not signed by this build's Apple team".into());
        }
        // The bridge runs the old helper until stopped; the next `shifu computer` starts the new one.
        run(Command::new(cli).args(["computer", "stop"]))?;
        let backups = computer_home.join("backups");
        std::fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
        // One previous copy is kept.
        remove_old_copies(&backups, &shipped_requirements(bundled)).map_err(|e| e.to_string())?;
        let backup = backups.join(format!("app-update-{}", now_secs()));
        // A folder of its own: one that is there already is not this update's.
        std::fs::create_dir(&backup).map_err(|e| e.to_string())?;
        let kept = backup.join(HELPER);
        std::fs::rename(installed, &kept).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::rename(&staged, installed) {
            let _ = std::fs::rename(&kept, installed);
            return Err(e.to_string());
        }
        Ok(backup)
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result.map(|backup| Some(Replaced { backup, new_signature }))
}

/// Everything a helper that Shifu shipped consists of: its files, and its folders, innermost first. Notarized ones also
/// have Apple's ticket, `Contents/CodeResources`.
const HELPER_FILES: [&str; 5] = [
    "Contents/_CodeSignature/CodeResources", "Contents/MacOS/shifu-computer-use-macos", "Contents/Resources/icon.icns",
    "Contents/Resources/Orca-LICENSE", "Contents/Info.plist",
];
const HELPER_FOLDERS: [&str; 4] = ["Contents/_CodeSignature", "Contents/MacOS", "Contents/Resources", "Contents"];

/// How the helpers were signed that `sync_helper` can have put aside: as the bundled one is, or with the old certificate.
fn shipped_requirements(bundled: &Path) -> Vec<String> {
    designated(bundled).into_iter().chain([old_release_requirement()]).collect()
}

/// Removes the earlier helper copies `sync_helper` left in `backups`, and nothing of the person's. Only a copy that is as
/// Shifu shipped it, by its signature, is touched, and then only the files listed above, one by one. No folder is ever
/// removed with something in it, so whatever else is in the copy or beside it stays.
fn remove_old_copies(backups: &Path, shipped: &[String]) -> std::io::Result<()> {
    for old in std::fs::read_dir(backups)?.flatten() {
        let named = old.file_name().to_str().and_then(|n| n.strip_prefix("app-update-"))
            .is_some_and(|at| !at.is_empty() && at.bytes().all(|b| b.is_ascii_digit()));
        // Of the entry itself: a link is not a folder here, nor in the copy, where it would lead to files elsewhere.
        if !named || !old.file_type().is_ok_and(|t| t.is_dir()) { continue; }
        let helper = old.path().join(HELPER);
        let folders = HELPER_FOLDERS.map(|folder| helper.join(folder));
        let linked = helper.is_symlink() || folders.iter().any(|folder| folder.is_symlink());
        if !linked && shipped.iter().any(|requirement| satisfies(&helper, requirement)) {
            for file in HELPER_FILES { let _ = std::fs::remove_file(helper.join(file)); }
            // The signature does not cover the ticket: it is known by how every ticket begins.
            let ticket = helper.join("Contents/CodeResources");
            if std::fs::read(&ticket).is_ok_and(|t| t.starts_with(b"s8ch")) { let _ = std::fs::remove_file(&ticket); }
            for folder in &folders { let _ = std::fs::remove_dir(folder); }
            let _ = std::fs::remove_dir(&helper);
        }
        let _ = std::fs::remove_dir(old.path());
    }
    Ok(())
}

/// The one change of signature that is allowed: the installed helper is the old Shifu Release Signing build and the
/// bundled one is signed with Apple's Developer ID by `team`, the team this app was built for. Both are checked by
/// codesign against pinned requirements, not taken from what the helpers say about themselves.
fn moves_to_developer_id(bundled: &Path, installed: &Path, team: Option<&str>) -> bool {
    let Some(new) = team.and_then(developer_id_requirement) else { return false };
    satisfies(installed, &old_release_requirement()) && satisfies(bundled, &new)
}

fn old_release_requirement() -> String {
    format!("identifier \"{HELPER_ID}\" and certificate leaf = H\"{OLD_RELEASE_LEAF}\"")
}

/// A Developer ID Application signature of `team` (Apple's anchor, Apple's Developer ID intermediate and leaf
/// markers); `None` for anything that is not a ten-character team id.
fn developer_id_requirement(team: &str) -> Option<String> {
    (team.len() == 10 && team.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())).then(|| {
        format!(
            "identifier \"{HELPER_ID}\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
             and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"{team}\""
        )
    })
}

/// Whether `app` has a valid signature that meets `requirement`.
fn satisfies(app: &Path, requirement: &str) -> bool {
    Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(format!("-R={requirement}")).arg(app)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status().is_ok_and(|s| s.success())
}

fn run(command: &mut Command) -> Result<(), String> {
    let out = command.stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() { return Ok(()); }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(format!("{:?}: {}", command.get_program(), err.trim()))
}

/// Same executable, Info.plist and signature seal: the same build.
fn same_helper(a: &Path, b: &Path) -> bool {
    ["Contents/MacOS/shifu-computer-use-macos", "Contents/Info.plist", "Contents/_CodeSignature/CodeResources"].iter().all(|rel| {
        matches!((std::fs::read(a.join(rel)), std::fs::read(b.join(rel))), (Ok(x), Ok(y)) if x == y)
    })
}

/// The designated requirement macOS ties the helper's permissions to.
fn designated(app: &Path) -> Result<String, String> {
    let out = Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(app).output().map_err(|e| e.to_string())?;
    if !out.status.success() { return Err("unsigned".into()); }
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    parse_designated(&text).ok_or_else(|| "no designated requirement".into())
}

fn parse_designated(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("designated => ")).map(|r| r.trim().to_string())
        // An ad-hoc signature's requirement is its own hash: no other build can match it.
        .filter(|r| !r.starts_with("cdhash "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_may_use_plain_http() {
        assert!(loopback_http("http://127.0.0.1:8765/latest.json") && loopback_http("http://localhost/latest.json"));
        assert!(!loopback_http("http://127.0.0.1.example.com/latest.json"));
        assert!(!loopback_http("http://example.com/latest.json") && !loopback_http("https://127.0.0.1/x"));
    }

    #[test]
    fn only_a_packaged_app_updates_itself() {
        let exe = Path::new("/Users/a/Applications/Shifu.app/Contents/MacOS/shifu-app");
        assert_eq!(bundle_of(exe), Some(PathBuf::from("/Users/a/Applications/Shifu.app")));
        assert!(unsupported(exe).is_none());
        assert!(unsupported(Path::new("/repo/target/release/shifu-app")).is_some());
        assert!(unsupported(Path::new("/private/var/folders/x/AppTranslocation/ABC/d/Shifu.app/Contents/MacOS/shifu-app")).is_some());
    }

    #[test]
    fn a_check_that_gets_no_answer_fails_in_time() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let limit = Duration::from_millis(50);
        let started = Instant::now();
        let stalled = runtime.block_on(limited(limit, false, std::future::pending::<Result<(), String>>()));
        assert_eq!(stalled, Err("Could not check for updates: no answer within 0 seconds".into()));
        assert!(started.elapsed() < Duration::from_secs(10), "took {:?}", started.elapsed());
        let stalled = runtime.block_on(limited(limit, true, std::future::pending::<Result<(), String>>()));
        assert_eq!(stalled, Err("检查更新失败：0 秒内没有回应".into()));
        assert_eq!(runtime.block_on(limited(limit, false, async { Ok::<_, String>(7) })), Ok(7));
        assert_eq!(runtime.block_on(limited(limit, false, async { Err::<(), _>("offline") })),
            Err("Could not check for updates: offline".into()));
    }

    #[test]
    fn the_quiet_check_runs_once_a_day_unless_turned_off() {
        let now = 1_800_000_000;
        assert!(background_due(None, now));
        assert!(!background_due(Some(now - 3600), now));
        assert!(background_due(Some(now - 25 * 3600), now));
        assert!(background_due(Some(now + 3600), now), "a clock set back does not stop checks");
        let home = crate::test_dir::root().join(format!("shifu-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        assert!(background_enabled(&home));
        std::fs::write(home.join("settings.json"), r#"{"permissions":"own","update_check":false}"#).unwrap();
        assert!(!background_enabled(&home));
        std::fs::write(home.join("update-check.json"), r#"{"checked_at":42}"#).unwrap();
        assert_eq!(last_check(&home), Some(42));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn ad_hoc_helpers_never_match() {
        let signed = "Executable=/x\ndesignated => identifier \"dev.longado.shifu.computer-use\" and certificate leaf = H\"ab\"\n";
        assert_eq!(parse_designated(signed).as_deref(), Some("identifier \"dev.longado.shifu.computer-use\" and certificate leaf = H\"ab\""));
        assert_eq!(parse_designated("designated => cdhash H\"0123\""), None);
        assert_eq!(parse_designated("nothing"), None);
    }

    #[test]
    fn only_a_developer_id_team_may_take_over_the_old_certificate() {
        assert_eq!(
            developer_id_requirement("AB12CD34EF").as_deref(),
            Some("identifier \"dev.longado.shifu.computer-use\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"AB12CD34EF\"")
        );
        for bad in ["", "ab12cd34ef", "AB12CD34E", "AB12CD34EF1", "AB12\" or 1"] {
            assert_eq!(developer_id_requirement(bad), None, "{bad}");
        }
        assert!(old_release_requirement().ends_with("certificate leaf = H\"656f84a16146cebd29c641a87c361defa0c45e53\""));
        let dir = crate::test_dir::root().join(format!("shifu-helper-move-test-{}", std::process::id()));
        assert!(!moves_to_developer_id(&dir.join("a.app"), &dir.join("b.app"), None), "no team built in: never");
        assert!(!moves_to_developer_id(&dir.join("a.app"), &dir.join("b.app"), Some("AB12CD34EF")), "unsigned: never");
    }

    #[test]
    fn nothing_happens_without_an_installed_or_bundled_helper() {
        let dir = crate::test_dir::root().join(format!("shifu-helper-test-{}", std::process::id()));
        let r = sync_helper(&dir.join("bundled.app"), &dir.join("installed.app"), &dir, "/bin/false");
        assert_eq!(r, Ok(None));
    }

    /// A small bundle with a helper's files, name and identifier, signed ad hoc; `icon` makes one build differ from another.
    fn signed_helper(folder: &Path, icon: &str) -> PathBuf {
        let app = folder.join(HELPER);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/shifu-computer-use-macos")).unwrap();
        std::fs::write(app.join("Contents/Resources/icon.icns"), icon).unwrap();
        std::fs::write(app.join("Contents/Resources/Orca-LICENSE"), "MIT").unwrap();
        std::fs::write(app.join("Contents/Info.plist"), format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key>\
<string>shifu-computer-use-macos</string><key>CFBundleIdentifier</key><string>{HELPER_ID}</string></dict></plist>")).unwrap();
        run(Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app)).unwrap();
        app
    }

    /// The requirement that only this build meets: the test's stand-in for a release certificate.
    fn requirement_of(app: &Path) -> String {
        let out = Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(app).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        text.lines().find_map(|l| l.trim_start_matches("# ").strip_prefix("designated => ")).unwrap().to_string()
    }

    #[test]
    fn an_update_removes_only_the_helper_copies_updates_made() {
        let backups = crate::test_dir::root().join(format!("shifu-helper-backups-test-{}", std::process::id()));
        let at = |name: &str| backups.join(name);
        let shipped = |name: &str| signed_helper(&at(name), "shipped");
        let put = |file: PathBuf, text: &str| {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
            file
        };
        let link = |to: PathBuf, from: PathBuf| {
            std::fs::create_dir_all(from.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(to, &from).unwrap();
            from
        };

        // What updates leave goes: a copy, one with Apple's ticket, one of the old certificate, an interrupted one.
        let goes = ["app-update-1", "app-update-2", "app-update-3", "app-update-4"].map(at);
        let copy = signed_helper(&goes[0], "shipped");
        put(signed_helper(&goes[1], "shipped").join("Contents/CodeResources"), "s8ch and more");
        let older = signed_helper(&goes[2], "shipped with the old certificate");
        std::fs::create_dir_all(&goes[3]).unwrap();

        let manual = shipped("manual-0.4.12");
        let mut stays = vec![
            // The person's files in a copy that is otherwise as shipped. The signature covers none of these places.
            put(shipped("app-update-10").join("Contents/_MASReceipt/shot.png"), "mine"),
            put(shipped("app-update-11").join("Contents/PkgInfo"), "mine"),
            put(shipped("app-update-12").join("Contents/CodeResources"), "mine"),
            // In places it covers, and beside a copy.
            put(shipped("app-update-13").join("Contents/Resources/shot.png"), "mine"),
            put(shipped("app-update-14").join("Contents/Resources/icon.icns"), "mine"),
            put(shipped("app-update-15").join("shot.png"), "mine"),
            put(at("app-update-16/shot.png"), "mine"),
            // Built and signed by the person, under the helper's name and identifier.
            signed_helper(&at("app-update-17"), "mine").join("Contents/Resources/icon.icns"),
            // Other things with the names of a copy.
            put(at("app-update-18").join(HELPER), "mine"),
            put(at("app-update-19").join(HELPER).join("shot.png"), "mine"),
            put(at("app-update-20/.DS_Store/shot.png"), "mine"),
            put(at("app-update-21"), "mine"),
            // Other names.
            put(at("app-update-keep/shot.png"), "mine"),
            put(at("app-update-/shot.png"), "mine"),
            shipped("app-update-mine").join("Contents/Info.plist"),
            // Links, and what they lead to.
            link(at("manual-0.4.12"), at("app-update-22")),
            link(manual.clone(), at("app-update-23").join(HELPER)),
        ];
        shipped("app-update-16");
        // The one link inside a copy that its signature allows.
        let seal = shipped("app-update-24").join("Contents/_CodeSignature");
        std::fs::remove_dir_all(&seal).unwrap();
        stays.push(link(manual.join("Contents/_CodeSignature"), seal));
        stays.extend(HELPER_FILES.map(|file| manual.join(file)));

        remove_old_copies(&backups, &[requirement_of(&copy), requirement_of(&older)]).unwrap();

        for path in &goes { assert!(!path.exists(), "{} is still there", path.display()); }
        assert!(!at("app-update-16").join(HELPER).exists());
        for path in &stays { assert!(path.exists(), "{} is gone", path.display()); }
        std::fs::remove_dir_all(&backups).unwrap();
    }

    #[test]
    fn copies_with_this_or_the_old_certificate_count_as_shipped() {
        // Any program with a certificate will do in place of the bundled helper.
        assert_eq!(shipped_requirements(Path::new("/bin/ls")), ["identifier \"com.apple.ls\" and anchor apple".to_string(), old_release_requirement()]);
    }
}
