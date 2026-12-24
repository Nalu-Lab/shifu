//! The one-click actions of the setup checklist and the first-run guide (setupcheck.ts): install an agent, sign in,
//! set up browser use in a visible Shifu terminal tab; install the Computer Use helper and open its permission
//! window; open the notification settings. Each runs only when the person clicks it. Which commands run is decided
//! here from the agent table (`clis::Found`), never sent by the page.

use crate::config::Config;
use crate::tasks::{Changed, Pick, Tasks};
use serde::Serialize;
use shifu::launch::sh_quote;
use std::process::{Command, Stdio};
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

/// What a checklist click runs in a terminal tab, or `None` when that agent has no such command. `get_node`: there is
/// no npm on the sessions' PATH and Shifu can download its own Node (`shifu node`), so the browser runtime, which
/// needs Node, gets it first.
pub fn terminal_command(found: &[shifu::clis::Found], kind: &str, action: &str, shifu_bin: &str, get_node: bool) -> Option<String> {
    let shifu = sh_quote(shifu_bin);
    match action {
        "browser" if get_node => return Some(format!("{shifu} node install && {shifu} browser install")),
        "browser" => return Some(format!("{shifu} browser install")),
        "node" => return Some(format!("{shifu} node install")),
        "node-update" => return Some(format!("{shifu} node update")),
        _ => {}
    }
    let agent = found.iter().find(|a| a.kind == kind)?;
    match action {
        "install" => agent.install_command.clone(),
        "login" => agent.login_command.clone(),
        _ => None,
    }
}

fn user_home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// Opens a tab for the action: in task `task` when it still exists, else in a new task in the home folder named
/// `label`. A command (install, sign-in command, browser runtime) is typed into a terminal there, so the person sees
/// it and its progress and can answer its questions; an agent without a sign-in command is opened itself, since it
/// asks to sign in when it starts.
#[tauri::command]
pub async fn setup_run(app: AppHandle, kind: String, action: String, task: Option<String>, label: String) -> Result<Changed, String> {
    // It starts a terminal through tmux and types into it: off the main thread.
    tauri::async_runtime::spawn_blocking(move || run_in_tab(&app.state::<Config>(), &app.state::<Tasks>(), &kind, &action, task, &label))
        .await
        .map_err(|e| e.to_string())?
}

fn run_in_tab(cfg: &Config, tasks: &Tasks, kind: &str, action: &str, task: Option<String>, label: &str) -> Result<Changed, String> {
    let path = shifu::clis::agent_path().unwrap_or_default();
    let found = shifu::clis::detect(&path);
    let get_node = shifu::node_runtime::platform().is_some() && shifu::clis::find_program(&path, &["npm"]).is_none();
    let command = terminal_command(&found, kind, action, &cfg.shifu_bin, get_node)
        .map(|c| if action == "install" { shifu::clis::install_line_here(&c, &path, &user_home(), &cfg.shifu_bin) } else { c });
    let opens = match (&command, action) {
        (Some(_), _) => "terminal",
        (None, "login") if found.iter().any(|a| a.kind == kind && a.path.is_some()) => kind,
        _ => return Err(format!("nothing to run for {kind} {action}")),
    };
    let pick = Pick { model: None, effort: None };
    let existing = task.filter(|id| tasks.load(cfg).is_ok_and(|f| f.tasks.iter().any(|t| &t.id == id)));
    let changed = match existing {
        Some(id) => tasks.add_agent(cfg, &id, opens, pick)?,
        // Marked as setup's own: it is not the user's first project (#313).
        None => tasks.create_setup(cfg, &user_home(), label, opens, pick)?,
    };
    if let (Some(command), Some(name)) = (command, changed.agent.as_deref()) {
        type_line(name, &command, label)?;
    }
    Ok(changed)
}

/// Names the tab and types `command` into its shell, with Return.
fn type_line(name: &str, command: &str, label: &str) -> Result<(), String> {
    let _lock = shifu::agent::lock()?;
    let mut record = shifu::agent::load(name)?.ok_or("the new terminal is gone")?;
    record.label = Some(label.to_string());
    shifu::agent::save(&record)?;
    let pane = record.pane_id.ok_or("the new terminal has no pane")?;
    let tmux = shifu::tmux::Tmux::from_env();
    tmux.run(["send-keys", "-t", &pane, "-l", command])?;
    tmux.run(["send-keys", "-t", &pane, "Enter"]).map(|_| ())
}

/// Whether the shell in terminal tab `agent` is waiting at its prompt: the command typed there has exited (or not
/// started yet). The tab's shell is its pane's process, which holds the terminal's foreground exactly when nothing
/// it started does. `None` when the tab or its pane is gone.
#[tauri::command]
pub async fn setup_tab_idle(agent: String) -> Result<Option<bool>, String> {
    // tmux and `ps`: off the main thread.
    tauri::async_runtime::spawn_blocking(move || tab_idle(&agent)).await.map_err(|e| e.to_string())
}

fn tab_idle(agent: &str) -> Option<bool> {
    let pane = shifu::agent::load(agent).ok()??.pane_id?;
    let pid = shifu::tmux::Tmux::from_env().run(["display-message", "-p", "-t", &pane, "#{pane_pid}"]).ok()?;
    let pid = pid.trim().to_string();
    let limits = shifu::subprocess::Limits { timeout: std::time::Duration::from_secs(5), max_bytes: 4096, own_group: true };
    let out = shifu::subprocess::run(Command::new(shifu::subprocess::system_tool("ps")).args(["-o", "tpgid=", "-p", &pid]).stdin(Stdio::null()), &limits).ok()?;
    shell_idle(&pid, &String::from_utf8_lossy(&out.stdout))
}

/// `tpgid` (`ps -o tpgid=` of the pane's shell `pid`) is the terminal's foreground process group: the shell's own
/// when it is at its prompt.
fn shell_idle(pid: &str, tpgid: &str) -> Option<bool> {
    let (pid, tpgid) = (pid.trim(), tpgid.trim());
    (!pid.is_empty() && !tpgid.is_empty()).then(|| pid == tpgid)
}

#[derive(Serialize, Debug, Default)]
pub struct Extras {
    /// The browser runtime is installed (`shifu browser doctor`).
    pub browser: bool,
    /// `ready`, `permissions` (installed, not yet allowed), `install` (Shifu carries it, not installed) or
    /// `missing` (not installed and not carried).
    pub computer: String,
}

/// The read-only doctors answer in a moment; the Computer Use one may wait some seconds for its helper to start.
const DOCTOR_TIMEOUT: Duration = Duration::from_secs(30);
/// Copying the Computer Use helper into place and checking its signature.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(120);
/// Asking macOS to open a window.
const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
/// `shifu computer permissions`: macOS asks the owner to confirm first (Touch ID or password), then opens the window.
const PERMISSIONS_TIMEOUT: Duration = Duration::from_secs(120);

/// The JSON `bin args` prints, waiting at most `timeout`; `None` when it could not run, did not answer in time (it
/// is killed then) or printed something else.
fn cli_json(bin: &str, args: &[&str], timeout: Duration) -> Option<serde_json::Value> {
    let limits = shifu::subprocess::Limits { timeout, max_bytes: 1 << 20, own_group: true };
    let out = shifu::subprocess::run(Command::new(bin).args(args).stdin(Stdio::null()), &limits).ok()?;
    if out.timed_out() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// How far browser use and Computer Use are set up. Asks the CLI's read-only doctors; the Computer Use one starts
/// the helper in the background for a moment to read its permissions, so this is asked only while the checklist is
/// open.
#[tauri::command]
pub async fn setup_extras(cfg: State<'_, Config>) -> Result<Extras, String> {
    let bin = cfg.shifu_bin.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let browser = cli_json(&bin, &["browser", "doctor", "--json"], DOCTOR_TIMEOUT).is_some_and(|v| v["result"]["installed"] == true);
        let computer = match cli_json(&bin, &["computer", "doctor", "--json"], DOCTOR_TIMEOUT) {
            Some(v) if v["ok"] == true => "ready",
            Some(v) if v["result"]["installed"] == true => "permissions",
            Some(v) if v["result"]["nextStep"].as_str().is_some_and(|s| s.contains("shifu computer install")) => "install",
            _ => "missing",
        };
        Ok(Extras { browser, computer: computer.into() })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `computer`: installs the helper Shifu carries (when it is not installed yet) and opens its permission window,
/// where the person allows it. `notifications`: opens the notification settings.
#[tauri::command]
pub async fn setup_open(cfg: State<'_, Config>, what: String) -> Result<(), String> {
    let bin = cfg.shifu_bin.clone();
    tauri::async_runtime::spawn_blocking(move || match what.as_str() {
        "computer" => {
            let installed = cli_json(&bin, &["computer", "install"], INSTALL_TIMEOUT).ok_or("the Computer Use helper could not be installed")?;
            if installed["ok"] != true {
                return Err(installed["error"]["message"].as_str().unwrap_or("the Computer Use helper could not be installed").to_string());
            }
            run(Command::new(&bin).args(["computer", "permissions"]), PERMISSIONS_TIMEOUT)
        }
        "notifications" => run(Command::new("/usr/bin/open").arg("x-apple.systempreferences:com.apple.Notifications-Settings.extension"), OPEN_TIMEOUT),
        _ => Err(format!("unknown setup item {what}")),
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Removes Shifu's own Node and the agents installed with it (`shifu node remove`); the page asks first, and says what
/// was left.
#[tauri::command]
pub async fn setup_node_remove() -> Result<Option<shifu::node_runtime::Removed>, String> {
    tauri::async_runtime::spawn_blocking(|| shifu::node_runtime::remove(&shifu::node_runtime::Layout::current()))
        .await
        .map_err(|e| e.to_string())?
}

/// Runs `command`, waiting at most `timeout`: one that does not finish is killed and reported, so a click on the
/// checklist never waits for good.
fn run(command: &mut Command, timeout: Duration) -> Result<(), String> {
    let limits = shifu::subprocess::Limits { timeout, max_bytes: 64 * 1024, own_group: true };
    let out = shifu::subprocess::run(command.stdin(Stdio::null()), &limits).map_err(|e| e.to_string())?;
    match out.status {
        Some(status) if status.success() => Ok(()),
        Some(_) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        None => Err(crate::trf!("{} 秒内没有完成，已停止", "It did not finish within {} seconds and was stopped", timeout.as_secs())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_command_that_hangs_is_given_up_on() {
        let started = std::time::Instant::now();
        assert_eq!(cli_json("/bin/sh", &["-c", "echo '{\"ok\":true}'; exec sleep 30"], Duration::from_millis(300)), None);
        let err = run(Command::new("/bin/sh").args(["-c", "exec sleep 30"]), Duration::from_millis(300)).unwrap_err();
        assert!(!err.is_empty());
        assert!(started.elapsed() < Duration::from_secs(5), "waited {:?}", started.elapsed());
        // One that answers is read as before.
        assert_eq!(cli_json("/bin/sh", &["-c", "echo '{\"ok\":true}'"], Duration::from_secs(5)).map(|v| v["ok"] == true), Some(true));
        assert_eq!(run(Command::new("/bin/sh").args(["-c", "exit 0"]), Duration::from_secs(5)), Ok(()));
        assert_eq!(run(Command::new("/bin/sh").args(["-c", "echo no >&2; exit 1"]), Duration::from_secs(5)), Err("no".into()));
    }

    #[test]
    fn the_commands_come_from_the_agent_table() {
        let mut found = shifu::clis::detect_with("/nonexistent-shifu-path", &[]);
        let claude = found.iter_mut().find(|a| a.kind == "claude").unwrap();
        claude.install_command = Some("curl -fsSL https://claude.ai/install.sh | bash".into());
        assert_eq!(terminal_command(&found, "claude", "install", "/s", false).as_deref(), Some("curl -fsSL https://claude.ai/install.sh | bash"));
        assert_eq!(terminal_command(&found, "claude", "login", "/s", false).as_deref(), Some("claude auth login"));
        assert_eq!(terminal_command(&found, "kimi", "install", "/s", false), None);
        assert_eq!(terminal_command(&found, "nobody", "install", "/s", false), None);
        assert_eq!(terminal_command(&found, "claude", "rm -rf", "/s", false), None);
        assert_eq!(terminal_command(&found, "", "browser", "/a b/shifu", false).as_deref(), Some("'/a b/shifu' browser install"));
        // Without Node, the browser runtime gets Shifu's own first; Node itself is installed and updated by the CLI.
        assert_eq!(terminal_command(&found, "", "browser", "/s", true).as_deref(), Some("'/s' node install && '/s' browser install"));
        assert_eq!(terminal_command(&found, "", "node", "/s", true).as_deref(), Some("'/s' node install"));
        assert_eq!(terminal_command(&found, "", "node-update", "/s", false).as_deref(), Some("'/s' node update"));
    }

    #[test]
    fn a_tab_is_idle_when_its_shell_holds_the_foreground() {
        assert_eq!(shell_idle("91308\n", "91308\n"), Some(true));
        assert_eq!(shell_idle("91308", " 91353"), Some(false));
        assert_eq!(shell_idle("91308", ""), None);
    }

    /// The real thing: a shell in a tmux pane, while a typed pipeline runs and after it exits.
    #[test]
    fn a_pane_shell_is_idle_only_between_commands() {
        let tmux = shifu::tmux::find_tmux_bin();
        let socket = format!("shifu-idle-{}", std::process::id());
        // Stopped, and its folder removed, when the test ends, passed or not. Every tmux command for the server is given
        // that folder (`TMUX_TMPDIR`).
        let server = crate::test_dir::TmuxServer::new(tmux, socket);
        let t = |args: &[&str]| server.tmux().args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        if !t(&["new-session", "-d", "-s", "p", "/bin/sh"]).is_ok_and(|_| t(&["has-session", "-t", "p"]).is_ok()) {
            return; // no tmux here
        }
        let idle = || {
            let pid = t(&["display-message", "-p", "-t", "p", "#{pane_pid}"]).unwrap_or_default();
            let out = Command::new("ps").args(["-o", "tpgid=", "-p", &pid]).output().unwrap();
            shell_idle(&pid, &String::from_utf8_lossy(&out.stdout))
        };
        let wait_for = |want: bool| {
            (0..100).any(|_| {
                let hit = idle() == Some(want);
                if !hit {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                hit
            })
        };
        assert!(wait_for(true));
        t(&["send-keys", "-t", "p", "sleep 2 | cat", "Enter"]).unwrap();
        let busy = wait_for(false);
        let back = wait_for(true);
        let _ = t(&["kill-server"]);
        assert!(busy && back);
    }
}
