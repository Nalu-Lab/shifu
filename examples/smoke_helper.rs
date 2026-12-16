//! Helper for `scripts/dev/smoke-real-agents.sh`, the real-agent smoke test run before each release
//! (docs/RELEASING.md). It does two things the desktop app does, without a window:
//!
//! - `pump`: delivers queued messages (`shifu tell`, the answer `shifu reply` queues for `shifu ask --you`) into the
//!   conversations' panes, as the app's watcher does every half second (`spawn_watcher` in
//!   app/src-tauri/src/agents.rs). Without the app nothing types a queued message in.
//! - `grant <project> <folder>`: remembers a folder a Claude conversation in `<project>` may read without asking, as
//!   the app's folder dialog does (#433).
//!
//! It works only on a temporary Shifu home and a private tmux server: it refuses to run when `SHIFU_HOME` or
//! `SHIFU_SOCKET` is unset or names the person's own Shifu, or when `TMUX_TMPDIR` is unset (tmux's default socket
//! folder is where the running Shifu's servers live).

use shifu::{agent, inbox::InboxPump, read_grants, tmux::Tmux};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The same pace as the app's watcher (`POLL` in app/src-tauri/src/agents.rs).
const POLL: Duration = Duration::from_millis(500);

fn checked_home() -> Result<PathBuf, String> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let home = var("SHIFU_HOME").ok_or("SHIFU_HOME is not set: this helper only works on a temporary Shifu home")?;
    let socket = var("SHIFU_SOCKET").ok_or("SHIFU_SOCKET is not set: this helper only works on a private tmux server")?;
    var("TMUX_TMPDIR").ok_or("TMUX_TMPDIR is not set: tmux's default socket folder is the running Shifu's")?;
    if matches!(socket.as_str(), "shifu" | "shifu-app") {
        return Err(format!("SHIFU_SOCKET={socket} is the running Shifu's server"));
    }
    // Compared as the file system resolves them, so a link to the person's own Shifu home does not pass for another.
    let home = PathBuf::from(&home)
        .canonicalize()
        .map_err(|e| format!("SHIFU_HOME={home} cannot be used ({e}); the smoke test makes it before starting this"))?;
    // Without HOME there is no telling where the person's own Shifu is: refuse rather than guess.
    let user = var("HOME").map(PathBuf::from).ok_or("HOME is not set: cannot tell the person's own Shifu home apart")?;
    // The desktop app's home may itself be a link out of ~/.shifu: each is resolved on its own.
    for own in [user.join(".shifu"), user.join(".shifu/app")] {
        let own = own.canonicalize().unwrap_or(own);
        if home.starts_with(&own) {
            return Err(format!("SHIFU_HOME={} is inside the person's own {}", home.display(), own.display()));
        }
    }
    Ok(home)
}

fn pump(home: &Path) -> Result<(), String> {
    let mut pump = InboxPump::default();
    loop {
        // Orphaned (the script that started it is gone): stop rather than keep typing into panes.
        if std::os::unix::process::parent_id() == 1 {
            return Ok(());
        }
        let tmux = Tmux::from_env();
        let (mut agents, _) = agent::list();
        let table = tmux.pane_snapshot(&agents);
        for a in &mut agents {
            a.status = a.effective_status(&table.panes);
        }
        if let Err(e) = pump.tick(home, &agents, &tmux, |_, send| send()) {
            eprintln!("smoke pump: {e}");
        }
        std::thread::sleep(POLL);
    }
}

fn grant(home: &Path, project: &str, folder: &str) -> Result<(), String> {
    let grant = read_grants::Grant::new(Path::new(project), Path::new(folder))?;
    read_grants::set(home, &grant, true)
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = checked_home().and_then(|home| match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["pump"] => pump(&home),
        ["grant", project, folder] => grant(&home, project, folder),
        _ => Err("usage: smoke_helper pump | smoke_helper grant <project> <folder>".into()),
    });
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("smoke_helper: {e}");
            std::process::ExitCode::from(2)
        }
    }
}
