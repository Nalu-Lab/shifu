/// Test folders and tmux servers that clean up after themselves, shared with the CLI's tests.
#[cfg(test)]
#[path = "../../../tests/common/test_dir.rs"]
mod test_dir;
mod agents;
mod bots;
mod antigravity;
mod clamshell;
mod clis;
mod computerwatch;
mod config;
mod files;
mod folder_access;
mod fullscreen;
mod githead;
mod goals;
mod hidden;
mod models;
mod workbuddy;
mod layout;
mod limits;
mod quota;
mod qwen;
mod jev;
mod language;
mod notify;
mod nudge;
mod daily;
mod dragpaths;
mod pm;
mod power;
mod preview;
mod projectscan;
mod lid;
mod pty;
mod read_grants;
mod resources;
mod storage;
mod remote;
mod remotecontrol;
mod search;
mod seen;
mod session;
mod setup;
mod stale;
mod statusline;
mod tasks;
mod pasttasks;
mod taskgoals;
mod teamdaily;
mod update;

use agents::{Branches, HeldMessages, PendingQuestions};
use config::Config;
use portable_pty::PtySize;
use pty::Ptys;
use tasks::{Changed, Pick, TaskFile, Tasks};
use shifu::menu::load_recent;
use shifu::tmux::find_tmux_bin;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, State};

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }
}

#[tauri::command]
async fn pty_write(ptys: State<'_, Ptys>, id: u32, data: String) -> Result<(), String> {
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || ptys.write(id, &data)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pty_resize(ptys: State<'_, Ptys>, id: u32, cols: u16, rows: u16) -> Result<(), String> {
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || ptys.resize(id, size(cols, rows))).await.map_err(|e| e.to_string())?
}

/// Runs `work` on the blocking pool, so neither the main thread (sync commands run there) nor an async worker waits
/// on tmux, a subprocess or the disk.
async fn off_main<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())
}

/// A task-list (or bot) operation on the blocking pool: a launch can hold their locks for seconds, and the main
/// thread must never be the one waiting.
async fn with_state<T: Send + 'static>(app: AppHandle, work: impl FnOnce(&Config, &Tasks, &bots::Bots) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    off_main(move || work(&app.state::<Config>(), &app.state::<Tasks>(), &app.state::<bots::Bots>())).await?
}

/// Output after the bytes already written by xterm. The next read acknowledges the previous batch.
#[tauri::command]
async fn pty_read(ptys: State<'_, Ptys>, id: u32, written: u64) -> Result<pty::Batch, String> {
    ptys.read(id, written)
}

/// A newly loaded page (`owner`: its instance id; `navigated_at`: its `performance.timeOrigin`) retires the
/// terminals an earlier document attached. A claim from an older document than the current owner is refused.
#[tauri::command]
async fn pty_claim(ptys: State<'_, Ptys>, owner: String, navigated_at: f64) -> Result<(), String> {
    let ptys = ptys.inner().clone();
    off_main(move || ptys.claim(&owner, navigated_at)).await?
}

#[tauri::command]
async fn pty_kill(ptys: State<'_, Ptys>, id: u32) -> Result<(), String> {
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || ptys.kill(id)).await.map_err(|e| e.to_string())?
}

/// `questions`: read the Codex transcripts now too, for the questions only they tell of; the list has those of the last
/// look, up to two seconds ago (`PendingQuestions::poll`).
#[tauri::command]
async fn agents_list(app: AppHandle, questions: Option<bool>) -> Result<agents::Stamped, String> {
    // Off the main thread: the read runs tmux, and waits its turn behind the watcher's read (`SnapshotClock`).
    off_main(move || {
        if questions == Some(true) {
            app.state::<PendingQuestions>().poll(&mut shifu::agent::Records::default(), &app.state::<search::SearchCache>());
        }
        agents::snapshot(&app.state::<agents::SnapshotClock>(), &app.state::<Branches>(), &app.state::<PendingQuestions>(), &app.state::<HeldMessages>())
    }).await
}

#[tauri::command]
async fn reply_to_wait(name: String, session_id: String, pane_id: String, wait_id: String,
                       request_id: String, text: String) -> Result<shifu::inbox::Phase, String> {
    off_main(move || {
        let record = shifu::agent::load(&name)?.filter(|a| a.name == name).ok_or("stale_wait")?;
        agents::queue_reply(&shifu::agent::shifu_home(), &record, &session_id, &pane_id, &wait_id, &request_id, &text)
    }).await?
}

#[tauri::command]
async fn wait_reply_status(name: String, request_id: String) -> Result<shifu::inbox::Phase, String> {
    off_main(move || shifu::inbox::reply_status(&shifu::agent::shifu_home(), &name, &format!("reply-{request_id}"))).await?
}

/// One tap on an option of a `shifu ask --you` question, or its free-text answer (decision queue step 4).
#[tauri::command]
async fn answer_ask(name: String, ask_id: String, session_id: String, pane_id: String, wait_id: String,
                    text: String) -> Result<agents::AskAnswer, String> {
    off_main(move || {
        let mut record = shifu::agent::load(&name)?.filter(|a| a.name == name).ok_or("stale_wait")?;
        // As `shifu reply` does: the status corrected against the live panes, so a conversation whose pane is gone
        // cannot have its question claimed by a button.
        record.status = record.effective_status(&shifu::tmux::Tmux::from_env().panes());
        agents::answer_ask(&shifu::agent::shifu_home(), &record, &ask_id, &session_id, &pane_id, &wait_id, &text)
    }).await?
}

/// "Not now" on a Waiting row (decision queue step 5): puts the wait the row showed aside until `until` (Unix seconds,
/// worked out by the page in local time, app/src/snooze.ts). Kept in the Shifu home, so the CLI and the phone see it.
#[tauri::command]
async fn snooze_wait(name: String, wait_id: String, until: u64) -> Result<(), String> {
    off_main(move || {
        let record = shifu::agent::load(&name)?.filter(|a| a.name == name).ok_or("stale_wait")?;
        shifu::snooze::set(&shifu::agent::shifu_home(), &record, &wait_id, until, shifu::agent::now_secs()).map(|_| ())
    }).await?
}

/// "Done, let it rest" on a Waiting row (#542): ends the wait the row showed, a finished turn that asks nothing, in the
/// Shifu home. `stale_wait`, with nothing written, when that is no longer its wait.
#[tauri::command]
async fn rest_wait(name: String, wait_id: String) -> Result<(), String> {
    off_main(move || shifu::rest::let_rest(&name, &wait_id, &shifu::tmux::Tmux::from_env().known_panes()?)).await?
}

/// The × beside a question that a conversation's row says it asked earlier: takes question `id` off it, in its record.
/// False, with nothing written, when that is not the question it says (any more).
#[tauri::command]
async fn dismiss_question(name: String, id: String) -> Result<bool, String> {
    off_main(move || shifu::earlier::dismiss(&name, &id)).await?
}

/// Tasks awaiting the master's sign-off, listed read-only in Waiting for you: signing is `shifu sign --master`, typed
/// by the person in a terminal of their own, never from the window.
#[tauri::command]
async fn signoffs_awaiting() -> Result<Vec<shifu::sign::AwaitingSignoff>, String> {
    off_main(|| shifu::sign::awaiting_master(&shifu::agent::shifu_home())).await?
}

#[tauri::command]
async fn ask_answer_status(name: String, input: String) -> Result<shifu::inbox::Phase, String> {
    off_main(move || agents::ask_answer_status(&shifu::agent::shifu_home(), &name, &input)).await?
}

/// Progress page (GOALS.md files and where each agent works). Reads transcripts, so it runs off the main thread.
#[tauri::command]
async fn goals_get() -> Result<goals::Goals, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let (agents, _) = shifu::agent::list();
        let places: Vec<goals::AgentWhere> = agents
            .iter()
            .map(|a| goals::AgentWhere { name: &a.name, kind: a.kind.as_str(), cwd: &a.cwd, session_id: a.session_id.as_deref() })
            .collect();
        goals::collect(&places)
    }).await.map_err(|e| e.to_string())
}

/// The live agents whose conversations mention `query`. Reads transcripts, so it runs off the main thread.
#[tauri::command]
async fn search_conversations(app: AppHandle, query: String) -> Result<Vec<search::Hit>, String> {
    off_main(move || {
        let agents = shifu::agent::list().0;
        app.state::<search::SearchCache>().search(&search_sessions(&agents), &query)
    }).await
}

/// Fetch only the requested Codex session's file labels, and the titles of its other links (`CodexLinkLabel`), using
/// the existing incremental transcript cache.
#[tauri::command]
async fn codex_file_link_labels(app: AppHandle, name: String, session_id: String) -> Result<Vec<search::CodexLinkLabel>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        shifu::agent::check_name(&name)?;
        let record = shifu::agent::load(&name)?.ok_or("conversation not found")?;
        if record.kind != shifu::agent::Kind::Codex || record.session_id.as_deref() != Some(session_id.as_str()) {
            return Err("conversation changed".to_string());
        }
        let session = search::Session { agent: &name, kind: "codex", session_id: &session_id };
        let labels = app.state::<search::SearchCache>().codex_link_labels(&session);
        Ok(labels)
    }).await.map_err(|e| e.to_string())?
}

fn search_sessions(agents: &[shifu::agent::Agent]) -> Vec<search::Session<'_>> {
    agents
        .iter()
        .filter_map(|a| Some(search::Session { agent: &a.name, kind: a.kind.as_str(), session_id: a.session_id.as_deref()? }))
        .collect()
}

/// Memory per live agent and for the machine. Spawns `ps` and tmux, so off the main thread.
#[tauri::command]
async fn resources_get() -> Result<resources::Resources, String> {
    off_main(resources::collect).await
}

/// Explicit, cancellable metadata inspection. No agent or transcript reader is started.
#[tauri::command]
async fn storage_inspect(app: AppHandle, id: String, session_ids: Vec<String>) -> Result<storage::Reading, String> {
    let stop = app.state::<storage::Scans>().start(&id)?;
    let home = app.state::<Config>().home.clone();
    let codex = limits::codex_sessions_dir().parent().ok_or("missing Codex home")?.to_path_buf();
    let screenshots = std::env::var_os("SHIFU_COMPUTER_HOME").map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".shifu/computer")).join("screenshots");
    let worker_app = app.clone();
    off_main(move || {
        let result = storage::collect(&codex, &home, &screenshots, session_ids, &stop);
        worker_app.state::<storage::Scans>().finish(&id);
        result
    }).await?
}

#[tauri::command]
fn storage_cancel(scans: State<'_, storage::Scans>, id: String) { scans.cancel(&id); }

/// The conversations on screen in the window, sent by the page on every tab, split and focus change; a close in
/// flight stops for one of them (`app_session::set_on_screen`). Cheap: no I/O.
#[tauri::command]
fn on_screen_set(names: Vec<String>) {
    session::set_on_screen(names);
}

/// Ends one idle conversation the user confirmed, as they saw it, to free memory; it reopens exactly later
/// (`app_session::close_idle`). The page sends one at a time, each right after checking it is not on screen. Before
/// every step of the close, a Codex conversation's whole transcript is read again for unanswered question tools (not
/// the search cache or the watcher's two-second copy); one with any, or where that cannot be known for sure, is left
/// open. The backend also stops for one that comes on screen meanwhile (`on_screen_set`).
#[tauri::command]
async fn agent_close_idle(seen: shifu::app_session::Seen) -> Result<(), String> {
    off_main(move || {
        let check = |record: &shifu::agent::Agent| -> Result<(), String> {
            if record.kind != shifu::agent::Kind::Codex {
                return Ok(());
            }
            let open = record.session_id.as_deref().ok_or_else(|| "no session id".to_string()).and_then(search::SearchCache::open_questions_now);
            match open {
                Ok(0) => Ok(()),
                Ok(_) => Err(format!("{}{}", tr("在等你回答它的提问，没有关闭：", "Waiting on an answer to its question; left open: "), record.name)),
                Err(why) => Err(format!("{}{} ({why})", tr("没能确认它没有未答的提问，没有关闭：", "Could not confirm it has no open question; left open: "), record.name)),
            }
        };
        session::close_idle(&seen, &check)
    })
    .await?
}

#[tauri::command]
async fn power_get(app: AppHandle) -> Result<power::Status, String> {
    off_main(move || app.state::<power::Power>().get()).await?
}

#[tauri::command]
async fn power_set(app: AppHandle, mode: power::Mode) -> Result<power::Status, String> {
    off_main(move || app.state::<power::Power>().set(mode)).await?
}

#[tauri::command]
async fn power_timer(app: AppHandle, minutes: Option<u32>) -> Result<power::Status, String> {
    off_main(move || app.state::<power::Power>().timer(minutes)).await?
}

#[tauri::command]
async fn power_lid(app: AppHandle, enabled: bool) -> Result<power::Status, String> {
    off_main(move || app.state::<power::Power>().set_lid(enabled)).await?
}

#[tauri::command]
async fn power_lid_setup(app: AppHandle) -> Result<power::Status, String> {
    off_main(move || app.state::<power::Power>().authorize_lid()).await?
}

/// How new and resumed agents start: "bypass" (no-approval flags) or "own" (each agent's own settings). A fresh
/// install that has not chosen yet reads as "own", which is what its agents would get.
#[tauri::command]
fn permissions_get() -> shifu::launch::Permissions {
    shifu::launch::permissions()
}

/// Whether the choice was made (or carried over from an earlier version). `false` only on a fresh install that
/// has not answered: the window asks before the first agent starts.
#[tauri::command]
fn permissions_chosen() -> bool {
    shifu::launch::settle_permissions().is_some()
}

#[tauri::command]
fn permissions_set(mode: shifu::launch::Permissions) -> Result<(), String> {
    shifu::launch::save_permissions(mode)
}

/// Whether the first-run guide was finished or skipped (settings.json `guide_done`).
#[tauri::command]
fn guide_done_get() -> bool {
    shifu::launch::guide_done()
}

#[tauri::command]
fn guide_done_set() -> Result<(), String> {
    shifu::launch::save_guide_done()
}

/// Whether the "New: Team mode" pop-up was shown once after updating (settings.json `team_intro_seen`).
#[tauri::command]
fn team_intro_seen_get() -> Result<bool, String> {
    shifu::launch::team_intro_seen()
}

#[tauri::command]
fn team_intro_seen_set() -> Result<(), String> {
    shifu::launch::save_team_intro_seen()
}

/// Whether new tasks start in Team mode (settings.json `task_mode`; Simple unless `"team"`).
#[tauri::command]
fn team_default_get() -> bool {
    shifu::launch::team_by_default()
}

#[tauri::command]
fn team_default_set(team: bool) -> Result<(), String> {
    shifu::launch::save_team_by_default(team)
}

/// Models each agent CLI offers here (Claude, Codex, CodeBuddy). Starts two CLIs briefly, so off the main thread.
#[tauri::command]
async fn models_list(cfg: State<'_, Config>) -> Result<Vec<models::AgentModels>, String> {
    let probe = cfg.home.join("model-probe");
    off_main(move || models::collect(&probe)).await
}

#[tauri::command]
async fn agent_new(app: AppHandle, kind: String, cwd: String) -> Result<String, String> {
    off_main(move || session::create_offered_agent(&app.state::<Config>(), &kind, &cwd, None, None)).await?
}

/// Ends the agent and takes it off its task.
#[tauri::command]
async fn agent_kill(app: AppHandle, name: String) -> Result<TaskFile, String> {
    off_main(move || app.state::<Tasks>().kill_agent(&app.state::<Config>(), &name)).await?
}

/// `null` before the first start of this version.
#[tauri::command]
fn seen_load(cfg: State<Config>) -> Result<Option<seen::Seen>, String> {
    seen::load(&cfg)
}

#[tauri::command]
fn seen_save(cfg: State<Config>, seen: seen::Seen) -> Result<(), String> {
    seen::save(&cfg, &seen)
}

/// Window title and Dock badge: how many agents need the user.
#[tauri::command]
fn set_attention(app: AppHandle, count: usize) {
    agents::show_waiting(&app, count);
}

/// A macOS notification for an agent that needs the user; a click on it comes back as the `notify-jump` event.
#[tauri::command]
fn notify_send(app: AppHandle, agent: String, title: String, body: String) -> Result<(), String> {
    notify::send(app, agent, title, body)
}

/// The daily nudge (decision queue step 6): true when this window is the first to take `day` (`YYYY-MM-DD`, local),
/// so the summary goes out once a day however many windows run or restart.
#[tauri::command]
async fn nudge_claim(cfg: State<'_, Config>, day: String) -> Result<bool, String> {
    let home = cfg.home.clone();
    off_main(move || nudge::claim(&home, &day)).await?
}

/// Takes these agents' notifications out of Notification Center; the others stay.
#[tauri::command]
fn notify_remove(agents: Vec<String>) {
    notify::remove(&agents)
}

/// The end of Jev's `waiting-log.jsonl` (APP-SPEC-C1); `None` when there is no such file.
#[tauri::command]
fn jev_log_tail() -> Option<String> {
    jev::log_tail()
}

/// Plan limits for the sidebar footer; later changes arrive as the `limits` event. Shares the watcher's Codex cache.
#[tauri::command]
async fn limits_get(app: AppHandle) -> Result<limits::Limits, String> {
    off_main(move || {
        let slow = app.state::<limits::SlowLimits>();
        limits::collect(&app.state::<Config>(), &mut slow.codex_cache(), &slow)
    }).await
}

#[tauri::command]
fn limits_refresh(slow: State<limits::SlowLimits>) {
    slow.refresh.request();
}

#[tauri::command]
async fn cli_tabs_applied(app: AppHandle, applied: std::collections::BTreeMap<String, String>) -> Result<(), String> {
    with_state(app, move |cfg, tasks, _| tasks.tabs_applied(cfg, applied)).await
}

#[tauri::command]
async fn tasks_load(app: AppHandle) -> Result<TaskFile, String> {
    with_state(app, |cfg, tasks, _| tasks.load(cfg)).await
}

/// What to tell the user when the CLI the hooks call is not this app's match, given what `<bin> version` said.
/// A CLI from before the command existed fails it, which is a mismatch too.
fn cli_notice(bin: &str, reported: std::io::Result<std::process::Output>) -> Option<String> {
    const FIX: &str = "请用和 App 同一个安装包里的 bin/shifu 替换它，或从安装包重新把 Shifu.app 拖进「应用程序」（App 里自带配套的命令行），然后重开 Shifu。";
    const FIX_EN: &str = "Replace it with bin/shifu from the same package as the app, or drag Shifu.app from the package into Applications again (the app carries its own command line), then reopen Shifu.";
    match reported {
        Ok(out) if out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == shifu::SOURCE => None,
        Ok(_) => Some(trf!("命令行 {bin} 和这个 App 不是同一版：对话状态、提醒和项目经理可能出错。{FIX}",
            "The command line {bin} is not the same version as this app: conversation status, alerts and the Project Manager may go wrong. {FIX_EN}")),
        Err(e) => Some(trf!("命令行 {bin} 运行不了（{e}）：对话状态不会更新，不会有提醒，项目经理也开不了。{FIX}",
            "The command line {bin} does not run ({e}): conversation status will not update, there will be no alerts, and the Project Manager cannot open. {FIX_EN}")),
    }
}

/// Hooks and the 项目经理 run `cfg.shifu_bin`: the CLI inside the app, or one installed apart from it. A missing
/// one, or one from another build, goes unnoticed until a status looks wrong. `None` when it runs and matches.
#[tauri::command]
async fn cli_mismatch(cfg: State<'_, Config>) -> Result<Option<String>, String> {
    let bin = cfg.shifu_bin.clone();
    off_main(move || {
        if !shifu::clis::shifu_usable(&bin) {
            return Some(tr(pm::NO_CLI, pm::NO_CLI_EN).into());
        }
        cli_notice(&bin, cli_version(&bin))
    }).await
}

/// `<bin> version`, given at most 10 s: a CLI that hangs reads as one that does not run.
fn cli_version(bin: &str) -> std::io::Result<std::process::Output> {
    let limits = shifu::subprocess::Limits { timeout: std::time::Duration::from_secs(10), max_bytes: 4096, own_group: true };
    let out = shifu::subprocess::run(Command::new(bin).arg("version").stdin(Stdio::null()), &limits)?;
    let status = out.status.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::TimedOut, "no answer within 10 s"))?;
    Ok(std::process::Output { status, stdout: out.stdout, stderr: out.stderr })
}

/// Run once by the window at launch: cleans up after an update that changed the signing certificate (F28) and
/// says whether the chats' terminal server still runs under the old signature.
#[tauri::command]
async fn stale_terminal_check(cfg: State<'_, Config>) -> Result<Option<stale::Notice>, String> {
    let (home, socket) = (cfg.home.clone(), cfg.socket.clone());
    tauri::async_runtime::spawn_blocking(move || stale::sweep(&home, &socket)).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn stale_terminal_restart(cfg: State<'_, Config>) -> Result<(), String> {
    let (home, socket) = (cfg.home.clone(), cfg.socket.clone());
    tauri::async_runtime::spawn_blocking(move || stale::restart_terminal_server(&home, &socket)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn stale_terminal_dismiss(cfg: State<Config>) {
    stale::forget_old_terminal_server(&cfg.home);
}

/// Personal resident bots can be joined without starting a CLI session.
#[tauri::command]
async fn bot_list(app: AppHandle) -> Result<Vec<bots::ResidentBot>, String> {
    with_state(app, |cfg, _, bots| bots.list(cfg)).await
}

#[tauri::command]
async fn bot_join(app: AppHandle, id: String) -> Result<Vec<bots::ResidentBot>, String> {
    with_state(app, move |cfg, _, bots| bots.join(cfg, &id)).await
}

#[tauri::command]
async fn bot_leave(app: AppHandle, id: String) -> Result<Vec<bots::ResidentBot>, String> {
    with_state(app, move |cfg, _, bots| bots.leave(cfg, &id)).await
}

#[tauri::command]
async fn bot_save(app: AppHandle, id: String, profile: bots::Profile) -> Result<Vec<bots::ResidentBot>, String> {
    with_state(app, move |cfg, _, bots| bots.save(cfg, &id, profile)).await
}

/// A bot's new name from its row's Rename; its role and look stay as saved (`Bots::rename`).
#[tauri::command]
async fn bot_rename(app: AppHandle, id: String, name: String) -> Result<Vec<bots::ResidentBot>, String> {
    with_state(app, move |cfg, _, bots| bots.rename(cfg, &id, &name)).await
}

#[tauri::command]
async fn bot_open(app: AppHandle, id: String, kind: String, model: Option<String>, effort: Option<String>) -> Result<Changed, String> {
    off_main(move || {
        let (cfg, tasks) = (app.state::<Config>(), app.state::<Tasks>());
        app.state::<bots::Bots>().open(&cfg, &id, |bot| {
            tasks.open_pinned(&cfg, &bot.dir, &bot.name, &kind,
                Pick { model: model.as_deref(), effort: effort.as_deref() })
        })
    }).await?
}

/// The project manager's folder (its task is the one whose project is this folder). Made when it is opened.
#[tauri::command]
fn pm_dir(cfg: State<Config>) -> Result<String, String> {
    pm::role_dir_path(&cfg, "pm")
}

/// The folder holding every resident bot's own folder (`<home>/bots`), named without making it: the window tells a
/// bot's task by its path even when a bot's profile cannot be read (#313).
#[tauri::command]
fn bots_dir(cfg: State<Config>) -> Result<String, String> {
    pm::role_dir_path(&cfg, "bots")
}

/// A pinned role opened from the sidebar while its conversation runs: its Shifu-made instructions follow the
/// current language and version again (`pm::ensure_role_dir` keeps any the user edited). Starting it does the same.
#[tauri::command]
async fn role_refresh(app: AppHandle, role: String) -> Result<(), String> {
    off_main(move || {
        let cfg = app.state::<Config>();
        match role.as_str() {
            "pm" => pm::ensure_dir(&cfg).map(drop),
            "daily" => daily::ensure_dir(&cfg).map(drop),
            _ => Err(format!("no role {role}")),
        }
    }).await?
}

/// Which pinned roles are in 我的 Bot: `shown` once decided (settings.json `shown_roles`), and the roles whose
/// folder an earlier version left, for the window to decide with the first time (#313).
#[derive(serde::Serialize)]
struct Roles {
    shown: Option<Vec<String>>,
    present: Vec<String>,
}

/// Fails, rather than answering "not decided", when settings.json cannot be read: the window then keeps the roles
/// it cannot see as they are and saves nothing over them.
#[tauri::command]
fn roles_get(cfg: State<Config>) -> Result<Roles, String> {
    Ok(Roles { shown: shifu::launch::shown_roles()?, present: pm::roles_present(&cfg) })
}

#[tauri::command]
fn roles_set(roles: Vec<String>) -> Result<(), String> {
    shifu::launch::save_shown_roles(&roles)
}

/// The project manager's task with an agent in it (`kind`, as picked the first time): started the first time and
/// again after it was ended. It works in its own folder, which holds its instructions.
#[tauri::command]
async fn pm_open(app: AppHandle, kind: String, model: Option<String>, effort: Option<String>) -> Result<Changed, String> {
    off_main(move || {
        let (cfg, tasks) = (app.state::<Config>(), app.state::<Tasks>());
        pm::require_cli(&cfg)?;
        let dir = pm::ensure_dir(&cfg)?;
        tasks.open_pinned(&cfg, &dir, pm::TASK_NAME, &kind, Pick { model: model.as_deref(), effort: effort.as_deref() })
    }).await?
}

/// The 每日分析 folder (its task is pinned under 项目经理). Made when it is opened.
#[tauri::command]
fn daily_dir(cfg: State<Config>) -> Result<String, String> {
    pm::role_dir_path(&cfg, "daily")
}

/// The 每日分析 task with an agent in it, started like the project manager's. Scheduling is user-configured.
#[tauri::command]
async fn daily_open(app: AppHandle, kind: String, model: Option<String>, effort: Option<String>) -> Result<Changed, String> {
    off_main(move || {
        let (cfg, tasks) = (app.state::<Config>(), app.state::<Tasks>());
        let dir = daily::ensure_dir(&cfg)?;
        tasks.open_pinned(&cfg, &dir, daily::TASK_NAME, &kind, Pick { model: model.as_deref(), effort: effort.as_deref() })
    }).await?
}

/// `name` may be empty (the task is then called "任务 N").
#[tauri::command]
async fn task_new(app: AppHandle, project: String, name: String, kind: String, model: Option<String>, effort: Option<String>) -> Result<Changed, String> {
    off_main(move || app.state::<Tasks>().create(&app.state::<Config>(), &project, &name, &kind,
        Pick { model: model.as_deref(), effort: effort.as_deref() })).await?
}

#[tauri::command]
async fn task_add_agent(app: AppHandle, id: String, kind: String, model: Option<String>, effort: Option<String>) -> Result<Changed, String> {
    off_main(move || app.state::<Tasks>().add_agent(&app.state::<Config>(), &id, &kind,
        Pick { model: model.as_deref(), effort: effort.as_deref() })).await?
}

/// The user's own name for an agent (its tab); blank goes back to the conversation topic.
#[tauri::command]
async fn agent_rename(name: String, label: String) -> Result<(), String> {
    off_main(move || {
        shifu::agent::check_name(&name)?;
        let _lock = shifu::agent::lock()?;
        let mut record = shifu::agent::load(&name)?.ok_or_else(|| format!("no agent named {name}"))?;
        let label = label.trim();
        record.label = (!label.is_empty()).then(|| label.to_string());
        shifu::agent::save(&record)
    }).await?
}

#[tauri::command]
async fn task_rename(app: AppHandle, id: String, name: String) -> Result<TaskFile, String> {
    with_state(app, move |cfg, tasks, _| tasks.rename(cfg, &id, &name)).await
}

#[tauri::command]
async fn task_set_current(app: AppHandle, id: String) -> Result<TaskFile, String> {
    with_state(app, move |cfg, tasks, _| tasks.set_current(cfg, &id)).await
}

#[tauri::command]
async fn task_move_agent(app: AppHandle, name: String, to_id: String) -> Result<TaskFile, String> {
    with_state(app, move |cfg, tasks, _| tasks.move_agent(cfg, &name, &to_id)).await
}

/// A conversation dropped on a folder without tasks: a new task there takes it over.
#[tauri::command]
async fn task_new_with_agent(app: AppHandle, project: String, name: String) -> Result<TaskFile, String> {
    with_state(app, move |cfg, tasks, _| tasks.create_with_agent(cfg, &project, &name)).await
}

#[tauri::command]
async fn task_delete(app: AppHandle, id: String, expected: Option<Vec<String>>) -> Result<TaskFile, String> {
    off_main(move || app.state::<Tasks>().delete(&app.state::<Config>(), &id, expected.as_deref())).await?
}

#[tauri::command]
async fn project_reorder(app: AppHandle, paths: Vec<String>) -> Result<TaskFile, String> {
    with_state(app, move |cfg, tasks, _| tasks.reorder_projects(cfg, &paths)).await
}

#[tauri::command]
async fn task_reorder(app: AppHandle, project: String, ids: Vec<String>) -> Result<TaskFile, String> {
    with_state(app, move |cfg, tasks, _| tasks.reorder_tasks(cfg, &project, &ids)).await
}

fn task_file(cfg: &Config) -> Result<TaskFile, String> {
    Ok(tasks::read(cfg)?.unwrap_or_default())
}

/// Each task's 终点／重点／清单 file, by task id.
#[tauri::command]
async fn task_goals_get(cfg: State<'_, Config>) -> Result<std::collections::BTreeMap<String, taskgoals::TaskGoal>, String> {
    let cfg = cfg.inner().clone();
    tauri::async_runtime::spawn_blocking(move || Ok(taskgoals::read_all(&cfg.home, &task_file(&cfg)?)))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn task_goal_save(cfg: State<'_, Config>, id: String, expected: String, text: String) -> Result<taskgoals::Saved, String> {
    let cfg = cfg.inner().clone();
    tauri::async_runtime::spawn_blocking(move || taskgoals::save(&cfg, &task_file(&cfg)?, &id, &expected, &text))
        .await.map_err(|e| e.to_string())?
}

/// Queues a message to the task's conversations: `draft` asks one of them to write the file, otherwise all are
/// told where it is. Returns each submission outcome.
#[tauri::command]
async fn task_goal_tell(cfg: State<'_, Config>, ptys: State<'_, pty::Ptys>, id: String, draft: bool) -> Result<taskgoals::Told, String> {
    let cfg = cfg.inner().clone();
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (mut records, _) = shifu::agent::list();
        let tmux = shifu::tmux::Tmux::from_env();
        let panes = tmux.panes();
        for record in &mut records { record.status = record.effective_status(&panes); }
        // A conversation nobody has typed in yet gets the text pasted straight in; that must not mix with a keystroke.
        taskgoals::tell(&cfg, &task_file(&cfg)?, &id, draft, &records, &tmux, &ptys)
    }).await.map_err(|e| e.to_string())?
}

/// Gives the task's `index`th checklist line (shown as `text`) to the conversation `agent`.
#[tauri::command]
async fn task_goal_assign(cfg: State<'_, Config>, ptys: State<'_, pty::Ptys>, id: String, index: usize, text: String, agent: String) -> Result<taskgoals::Assigned, String> {
    let cfg = cfg.inner().clone();
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (mut records, _) = shifu::agent::list();
        let tmux = shifu::tmux::Tmux::from_env();
        let panes = tmux.panes();
        for record in &mut records { record.status = record.effective_status(&panes); }
        taskgoals::assign(&cfg, &task_file(&cfg)?, &id, index, &text, &agent, &records, &tmux, &ptys)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn agent_reorder(app: AppHandle, task: String, names: Vec<String>) -> Result<TaskFile, String> {
    names.iter().try_for_each(|name| shifu::agent::check_name(name))?;
    with_state(app, move |cfg, tasks, _| tasks.reorder_agents(cfg, &task, &names)).await
}

/// The team bar's "Reports back" switch (#366).
#[tauri::command]
async fn task_set_quiet_reports(app: AppHandle, task: String, quiet: bool) -> Result<TaskFile, String> {
    with_state(app, move |cfg, tasks, _| tasks.set_quiet_reports(cfg, &task, quiet)).await
}

/// A task's Team mode switch (`shifu::taskmode`). Turned on, its lead (stored order kept from before) and the
/// others are told who leads, as Make Lead tells them; turned off, nothing is told and the order stays stored.
#[tauri::command]
async fn task_set_team(app: AppHandle, task: String, team: bool) -> Result<TaskFile, String> {
    with_state(app, move |cfg, tasks, _| {
        let (file, turned_on) = tasks.set_team(cfg, &task, team)?;
        // Told once, when it becomes Team: turning on a task that already was tells nobody again.
        if turned_on {
            let (mut records, _) = shifu::agent::list();
            let panes = shifu::tmux::Tmux::from_env().panes();
            for record in &mut records { record.status = record.effective_status(&panes); }
            if let Some(lead) = taskgoals::lead_of(&file, &task, &records) {
                taskgoals::tell_lead(cfg, &file, &task, &lead, &records);
            }
        }
        Ok(file)
    }).await
}

/// "Make Lead" (#355): `names` is the task's new order, its lead first; the lead and the others are told.
#[tauri::command]
async fn task_make_lead(app: AppHandle, task: String, names: Vec<String>) -> Result<TaskFile, String> {
    names.iter().try_for_each(|name| shifu::agent::check_name(name))?;
    let lead = names.first().cloned().ok_or("no conversation named")?;
    with_state(app, move |cfg, tasks, _| {
        let file = tasks.reorder_agents(cfg, &task, &names)?;
        let (mut records, _) = shifu::agent::list();
        let panes = shifu::tmux::Tmux::from_env().panes();
        for record in &mut records { record.status = record.effective_status(&panes); }
        taskgoals::tell_lead(cfg, &file, &task, &lead, &records);
        Ok(file)
    }).await
}

/// A conversation's last lines, read-only, for the team bar's peek (#364). `None`: no pane of its own to read.
#[tauri::command]
async fn agent_peek(name: String, lines: u32) -> Result<Option<String>, String> {
    off_main(move || shifu::app_session::peek(&name, lines)).await?
}

/// The task record (#359): what the task's conversations told, asked, answered and signed, the last 200.
#[tauri::command]
async fn pasttasks_open_deliverable(path: String) -> Result<(), String> {
    off_main(move || pasttasks::open_deliverable(&path)).await?
}

#[tauri::command]
async fn pasttasks_check(app: AppHandle, task_id: String, kept: Option<String>) -> Result<pasttasks::Check, String> {
    off_main(move || pasttasks::check(&app.state::<Config>(), &task_id, kept.as_deref())).await?
}

#[tauri::command]
async fn task_record(cfg: State<'_, Config>, id: String) -> Result<Vec<shifu::record::Event>, String> {
    let home = cfg.home.clone();
    off_main(move || shifu::record::task_events(&home, &id, 200)).await?
}

/// How many record events each task has had since the time the window gives for it (#373).
#[tauri::command]
async fn task_record_new(cfg: State<'_, Config>, since: std::collections::BTreeMap<String, u64>) -> Result<std::collections::BTreeMap<String, usize>, String> {
    let home = cfg.home.clone();
    off_main(move || shifu::record::new_counts(&home, &since)).await?
}

/// What came into task `id`'s record after `after` (#373): the count, and the first `shown` the catch-up line names.
#[tauri::command]
async fn task_record_unread(cfg: State<'_, Config>, id: String, after: u64, shown: usize) -> Result<shifu::record::Unread, String> {
    let home = cfg.home.clone();
    off_main(move || shifu::record::unread(&home, &id, after, shown.min(20))).await?
}

#[tauri::command]
async fn path_reveal(path: String) -> Result<(), String> {
    off_main(move || session::reveal(&path)).await?
}

/// Codex can include this Mac's hostname in an OSC 8 file URL. Read it at click time since it can change
/// while Shifu is running. This only reads the local kernel name, without starting a process or doing DNS.
#[tauri::command]
fn file_link_hostname() -> String {
    let mut name = [0u8; 256]; // MAXHOSTNAMELEN on macOS
    // SAFETY: the whole buffer is writable. A failed or unterminated result cannot match a named host.
    if unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) } != 0 {
        return String::new();
    }
    std::ffi::CStr::from_bytes_until_nul(&name).ok()
        .and_then(|s| s.to_str().ok()).unwrap_or_default().to_owned()
}

/// Which of the paths written in a terminal exist; relative ones are taken from the agent's directory.
#[tauri::command]
fn paths_resolve(paths: Vec<String>, cwd: String) -> Vec<Option<files::Resolved>> {
    let home = std::env::var("HOME").unwrap_or_default();
    paths.iter().take(64).map(|p| files::resolve(p, &cwd, &home)).collect()
}

/// A folder in Finder, whatever it has become since the link to it was looked up: nothing is started (`reveal_inside`).
#[tauri::command]
async fn folder_open(path: String) -> Result<(), String> {
    off_main(move || session::reveal_inside(&path)).await?
}

#[tauri::command]
async fn path_open(target: String) -> Result<(), String> {
    off_main(move || files::open(&target)).await?
}

/// Only the native picker supplies the application. A cancelled choice does nothing.
#[tauri::command]
async fn path_open_with(window: tauri::WebviewWindow, path: String) -> Result<(), String> {
    use tauri_plugin_dialog::DialogExt;
    off_main(move || {
        let target = Path::new(&path);
        if !target.is_absolute() || !target.is_file() {
            return Err(crate::trf!("打不开：{path}", "Cannot open: {path}"));
        }
        let Some(choice) = window.dialog().file().set_parent(&window)
            .set_title(tr("选择其他应用", "Open With"))
            .set_directory("/Applications").add_filter(tr("应用程序", "Applications"), &["app"])
            .blocking_pick_file() else { return Ok(()) };
        let app = choice.into_path().map_err(|e| e.to_string())?;
        files::open_with(target, &app)
    }).await?
}

/// Raw bytes, so a screenshot is not inflated into a JSON number array. Up to 30 MB: off the main thread.
#[tauri::command]
async fn file_read(path: String, limit: Option<u64>) -> Result<tauri::ipc::Response, String> {
    off_main(move || files::read(&path, limit).map(tauri::ipc::Response::new)).await?
}

#[tauri::command]
async fn docx_preview(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || files::docx_preview(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn file_save(path: String, expected: String, text: String) -> Result<(), String> {
    files::save_markdown(&path, &expected, &text)
}

/// Body: the dropped file's bytes; header `x-name`: its file name (percent-encoded, headers are ASCII).
#[tauri::command]
fn drop_save(cfg: State<Config>, request: tauri::ipc::Request) -> Result<String, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err(tr("没有收到文件内容", "No file content received").into()) };
    let name = request.headers().get("x-name").and_then(|v| v.to_str().ok()).unwrap_or("");
    let name = percent_decode(name);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    files::save_drop(&cfg.home.join("drops"), &name, bytes, stamp)
}

/// For dropped files over the copy cap: each one's real path, read from the drag pasteboard and given only when its
/// name and size match (dragpaths.rs), else `null`. Nothing is read from the files themselves. The pasteboard is read
/// on the main thread, as AppKit wants; the files are looked at on a worker, so a slow volume cannot hold the window.
#[tauri::command]
async fn drop_paths(app: tauri::AppHandle, files: Vec<dragpaths::Dropped>) -> Result<Vec<Option<String>>, String> {
    use dragpaths::DragPasteboard;
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(dragpaths::SystemDragPasteboard.file_paths());
    })
    .map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let paths = rx.recv().map_err(|e| e.to_string())?;
        Ok(dragpaths::match_dropped(&files, &paths))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len())
            .then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        if let Some(v) = hex {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[tauri::command]
fn app_name() -> &'static str {
    config::app_name()
}

#[tauri::command]
async fn agent_resume(app: AppHandle, name: String) -> Result<(), String> {
    shifu::agent::check_name(&name)?;
    off_main(move || session::resume_agent(&app.state::<Config>(), &name)).await?
}

#[tauri::command]
async fn agent_resume_original(app: AppHandle, task_id: String, name: String, session_id: String, cwd: String, kind: String) -> Result<(), String> {
    off_main(move || {
        let original = session::Original { task_id: &task_id, session_id: &session_id, cwd: &cwd, kind: &kind };
        session::resume_original(&app.state::<Config>(), &name, &original)
    }).await?
}

#[tauri::command]
async fn agent_retry(app: AppHandle, name: String) -> Result<(), String> {
    shifu::agent::check_name(&name)?;
    off_main(move || session::retry_agent(&app.state::<Config>(), &name)).await?
}

/// Restart from a conversation's menu: ends its agent and resumes the same conversation in its pane
/// (`app_session::restart_conversation`). `confirmed`: the person confirmed restarting it while it was working.
#[tauri::command]
async fn agent_restart(app: AppHandle, name: String, confirmed: bool) -> Result<(), String> {
    shifu::agent::check_name(&name)?;
    off_main(move || session::restart_conversation(&app.state::<Config>(), &name, confirmed)).await?
}

/// Why `name` ended right after it started; `None` when it did not (or its dead pane is gone).
#[tauri::command]
async fn agent_launch_failure(name: String) -> Result<Option<shifu::launch_failure::LaunchFailure>, String> {
    shifu::agent::check_name(&name)?;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(record) = shifu::agent::load(&name)? else { return Ok(None) };
        Ok(shifu::launch_failure::check(&shifu::tmux::Tmux::from_env(), &record))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn agent_reveal(name: String) -> Result<(), String> {
    shifu::agent::check_name(&name)?;
    off_main(move || {
        let record = shifu::agent::load(&name)?.ok_or_else(|| format!("no agent named {name}"))?;
        session::reveal(&record.cwd)
    }).await?
}

/// Recently used directories that still exist.
#[tauri::command]
fn recent_dirs() -> Result<Vec<String>, String> {
    Ok(load_recent()?.into_iter().filter(|d| Path::new(d).is_dir()).collect())
}

/// Opens a PTY running `tmux attach` for the agent's session.
#[tauri::command]
async fn term_attach(
    app: AppHandle,
    ptys: State<'_, Ptys>,
    cfg: State<'_, Config>,
    name: String,
    cols: u16,
    rows: u16,
    owner: String,
) -> Result<u32, String> {
    shifu::agent::check_name(&name)?;
    let ptys = ptys.inner().clone();
    let socket = cfg.socket.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let tmux = shifu::tmux::Tmux::from_env();
        if let Err(e) = session::ensure_links(&tmux) {
            eprintln!("shifu: tmux links: {e}");
        }
        let record = shifu::agent::load(&name)?.ok_or("conversation not found")?;
        let (target, pane) = session::attachment_target(&tmux, &record)?;
        let program = find_tmux_bin().to_string_lossy().into_owned();
        let args = vec!["-L".into(), socket, "attach".into(), "-t".into(), target];
        ptys.spawn(app, &program, &args, size(cols, rows), None, &[], &pane, &owner)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn term_shift_enter(ptys: State<'_, Ptys>, name: String, id: Option<u32>) -> Result<(), String> {
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(id) = id {
            return ptys.session_input(id, |pane| shifu::tmux::Tmux::from_env()
                .run(["send-keys", "-t", pane, "-l", "\x1b[13;2u"]).map(|_| ()));
        }
        shifu::agent::check_name(&name)?;
        let record = shifu::agent::load(&name)?.ok_or("conversation not found")?;
        let pane = record.pane_id.ok_or("conversation has no pane")?;
        ptys.serialize_input(&pane, || session::send_shift_enter(&name)).and_then(|sent| sent)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn term_leave_scroll(ptys: State<'_, Ptys>, name: String, id: Option<u32>) -> Result<(), String> {
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(id) = id {
            return ptys.session_input(id, |pane| {
                let cancel = format!("send-keys -t '{pane}' -X cancel");
                shifu::tmux::Tmux::from_env().run(["if-shell", "-F", "-t", pane, "#{pane_in_mode}", &cancel]).map(|_| ())
            });
        }
        shifu::agent::check_name(&name)?;
        session::leave_scroll(&name)
    }).await.map_err(|e| e.to_string())?
}

/// Text a mouse selection in tmux handed over (OSC 52). `pbcopy` reads UTF-8 because `config::init` set LANG.
#[tauri::command]
async fn clipboard_write(text: String) -> Result<(), String> {
    off_main(move || pbcopy(&text)).await?
}

fn pbcopy(text: &str) -> Result<(), String> {
    let mut child = Command::new("pbcopy").stdin(Stdio::piped()).spawn().map_err(|e| format!("pbcopy failed to start: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("pbcopy has no stdin")?;
    stdin.write_all(text.as_bytes()).map_err(|e| format!("pbcopy write failed: {e}"))?;
    drop(stdin);
    let status = child.wait().map_err(|e| format!("pbcopy failed: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("pbcopy exited with {status}")) }
}

#[tauri::command]
fn layout_save(cfg: State<Config>, task_id: String, json: String) -> Result<(), String> {
    layout::save(&cfg, &task_id, &json)
}

#[tauri::command]
fn layout_load(cfg: State<Config>, task_id: String) -> Result<Option<String>, String> {
    layout::load(&cfg, &task_id)
}

/// The first language in System Settings → Language & Region, e.g. "en-US" or "zh-Hans-CN".
#[cfg(target_os = "macos")]
fn preferred_language() -> Option<String> {
    objc2_foundation::NSLocale::preferredLanguages().firstObject().map(|l| l.to_string())
}

/// Elsewhere (CI's Linux check of this crate) there is no Mac language to follow.
#[cfg(not(target_os = "macos"))]
fn preferred_language() -> Option<String> {
    None
}

/// Chinese for a Chinese system, English for anything else, as macOS's own menu items (About, Hide, Quit) do: what
/// "Follow the Mac" means for the window and the menu bar (`language::chinese_for`).
fn menu_in_chinese(preferred: Option<&str>) -> bool {
    preferred.is_some_and(|l| l.starts_with("zh"))
}

/// The language of the window (i18n.ts), the menu bar and the messages this side sends (`tr`, `trf!`): the choice
/// in the app's home (Shifu → Language), else the Mac's language; precedence in `shifu::lang`. Read once per launch,
/// so a new choice applies after a restart. Chinese in unit tests, whose expectations are written in Chinese.
#[tauri::command]
fn ui_chinese() -> bool {
    if cfg!(test) { return true; }
    static CHINESE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHINESE.get_or_init(|| {
        language::chinese_for(shifu::lang::choice_in(&shifu::agent::shifu_home()), preferred_language().as_deref())
    })
}

/// A message the page shows, in the chosen language.
pub(crate) fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if ui_chinese() { zh } else { en }
}

/// `format!` with a Chinese and an English template, picked like `tr`.
#[macro_export]
macro_rules! trf {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::ui_chinese() { format!($zh $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}

/// Cmd+N / Cmd+T / Cmd+W / Cmd+J / Cmd+O (and Cmd+K, Cmd+B, Cmd+D, Shift+Cmd+D) live in the native menu: macOS handles menu shortcuts before the page sees the key,
/// and the stock menu would make Cmd+W close the whole window.
fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let chinese = ui_chinese();
    let tr = |zh: &'static str, en: &'static str| if chinese { zh } else { en };
    let item = |id: &str, text: &str, accel: &str| MenuItemBuilder::with_id(id, text).accelerator(accel).build(app);
    let app_menu = SubmenuBuilder::with_id(app, "shifu", "Shifu")
        .about(None)
        .item(&MenuItemBuilder::with_id("check-update", tr("检查更新…", "Check for Updates…")).build(app)?)
        .separator()
        .item(&item("appearance", tr("外观…", "Appearance…"), "CmdOrCtrl+,")?)
        .item(&language::submenu(app, chinese)?)
        .item(&MenuItemBuilder::with_id("setup-check", tr("准备情况…", "Setup Checklist…")).build(app)?)
        .item(&folder_access::submenu(app, chinese)?)
        // Always there, whether or not an agent acted lately; it says so while Stop is on (computerwatch.rs).
        .item(&MenuItemBuilder::with_id(computerwatch::MENU_ID, computerwatch::menu_label(chinese, false, 0)).build(app)?)
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let file_menu = SubmenuBuilder::new(app, tr("文件", "File"))
        .item(&item("new-task", tr("新建任务", "New Task"), "CmdOrCtrl+N")?)
        .item(&item("new", tr("在当前任务里加 agent", "Add Agent to Current Task"), "CmdOrCtrl+T")?)
        .item(&item("close", tr("关闭面板", "Close Panel"), "CmdOrCtrl+W")?)
        .item(&item("reopen-closed", tr("重新打开关闭的标签", "Reopen Closed Tab"), "CmdOrCtrl+Shift+T")?)
        .item(&item("open-file", tr("打开文件…", "Open File…"), "CmdOrCtrl+O")?)
        .separator()
        .item(&item("jump", tr("跳到下一个在等你的 agent", "Jump to Next Waiting Agent"), "CmdOrCtrl+J")?)
        .build()?;
    let edit_menu = SubmenuBuilder::new(app, tr("编辑", "Edit"))
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let view_menu = SubmenuBuilder::new(app, tr("显示", "View"))
        .item(&item("search", tr("搜索对话", "Search Conversations"), "CmdOrCtrl+K")?)
        .item(&item("sidebar", tr("显示或隐藏侧栏", "Show or Hide Sidebar"), "CmdOrCtrl+B")?)
        .separator()
        .item(&item("font-bigger", tr("终端字号放大", "Bigger Terminal Text"), "CmdOrCtrl+=")?)
        .item(&item("font-smaller", tr("终端字号缩小", "Smaller Terminal Text"), "CmdOrCtrl+-")?)
        .item(&item("font-default", tr("终端默认字号", "Default Terminal Text Size"), "CmdOrCtrl+0")?)
        .item(&item("sidebar-font-bigger", tr("侧栏字号放大", "Bigger Sidebar Text"), "Alt+CmdOrCtrl+=")?)
        .item(&item("sidebar-font-smaller", tr("侧栏字号缩小", "Smaller Sidebar Text"), "Alt+CmdOrCtrl+-")?)
        .item(&item("sidebar-font-default", tr("侧栏默认字号", "Default Sidebar Text Size"), "Alt+CmdOrCtrl+0")?)
        .separator()
        .item(&item("split-down", tr("上下分屏", "Split Down"), "CmdOrCtrl+Shift+D")?)
        .item(&item("split-right", tr("左右分屏", "Split Right"), "CmdOrCtrl+D")?)
        .build()?;
    let window_menu = SubmenuBuilder::new(app, tr("窗口", "Window")).minimize().maximize().build()?;
    // macOS's own Help menu (its id makes it the one with the search field). The first-run guide is shown once by
    // itself; this opens it again (#313).
    let help_menu = SubmenuBuilder::with_id(app, tauri::menu::HELP_SUBMENU_ID, tr("帮助", "Help"))
        .item(&MenuItemBuilder::with_id("welcome-guide", tr("欢迎指南", "Welcome Guide")).build(app)?)
        .build()?;
    MenuBuilder::new(app).items(&[&app_menu, &file_menu, &edit_menu, &view_menu, &window_menu, &help_menu]).build()
}

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 2 && args[1] == "--source-version" {
        println!("{}", shifu::SOURCE);
        return;
    }
    if args.get(1).is_some_and(|a| a == "--power-watchdog") {
        if let Some(file) = args.get(2) {
            if let Err(e) = lid::watchdog(Path::new(file)) { eprintln!("Shifu 合盖恢复：{e}"); std::process::exit(1); }
        } else { std::process::exit(2); }
        return;
    }
    update::remember_launch_env();
    let cfg = config::init();
    // Before anything writes into the home: an existing user's home keeps starting agents as before (`bypass`),
    // a fresh one is marked so the window asks before its first agent (`shifu::launch::settle_permissions_in`).
    shifu::launch::settle_permissions();
    teamdaily::SHOWN.store(shifu::launch::settle_show_team_daily(&cfg), std::sync::atomic::Ordering::Relaxed);
    std::fs::create_dir_all(&cfg.home).unwrap_or_else(|e| panic!("cannot create {}: {e}", cfg.home.display()));
    if let Err(e) = tasks::mark_shared(&cfg) { eprintln!("shifu: marking the task list failed: {e}"); }
    // Recorded for the CLI and the agents' hooks, which follow the Mac when no language is chosen (`shifu::lang`).
    if let Some(tag) = preferred_language()
        && let Err(e) = shifu::lang::save_system_language(&cfg.home, &tag)
    {
        eprintln!("shifu-app: system language not recorded: {e}");
    }
    // Read before the window can start an agent: one new session and the tmux server no longer looks gone.
    let power = power::Power::new(&cfg.home);
    let mut context = tauri::generate_context!();
    update::configure(&mut context);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Pending::default())
        .manage(cfg)
        .manage(Ptys::default())
        .manage(Branches::default())
        .manage(agents::SnapshotClock::default())
        .manage(PendingQuestions::default())
        .manage(HeldMessages::default())
        .manage(Tasks::default())
        .manage(bots::Bots::default())
        .manage(limits::SlowLimits::default())
        .manage(search::SearchCache::default())
        .manage(storage::Scans::default())
        .manage(power)
        .manage(remotecontrol::RemoteMacs::default())
        .manage(preview::Grants::default())
        .manage(computerwatch::HotkeyState::default())
        .register_asynchronous_uri_scheme_protocol(preview::SCHEME, |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(preview::respond(&app.state::<preview::Grants>(), &request));
            });
        })
        // A window that loads its page again (reload, web process restart) drops what the old page was previewing.
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Started {
                webview.app_handle().state::<preview::Grants>().page_loaded(webview.label());
                // The new page reports whether it is hidden once it runs; until then nothing waits on the old one's word.
                hidden::report(webview.app_handle(), false);
            }
        })
        // Entering full screen resizes the window: the full-screen watcher, which otherwise looks only every two
        // seconds, looks at once (#524).
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Resized(_)) {
                fullscreen::window_resized();
            }
        })
        .menu(build_menu)
        .on_menu_event(|app, event| {
            if folder_access::handle(app, event.id().as_ref()) { return; }
            if let Err(e) = app.emit("menu", event.id().as_ref()) {
                eprintln!("shifu-app: emit menu failed: {e}");
            }
        })
        .setup(|app| {
            teamdaily::mark_menu(app.handle());
            clis::spawn_shell_read(app.handle().clone(), app.state::<Config>().home.clone());
            power::spawn_watcher(app.handle().clone());
            agents::spawn_watcher(app.handle().clone());
            limits::spawn_watcher(app.handle().clone());
            fullscreen::spawn_watcher(app.handle().clone());
            // Computer use (docs/design/computer-use.md, PR E): the record and the Stop switch, and ⌃⌥⌘. to stop.
            computerwatch::spawn_watcher(app.handle().clone());
            computerwatch::register_hotkey(app);
            // After a restart of the Mac nothing is reopened here: a conversation comes back when it is opened
            // (Eddie 11-22), so starting up does not relaunch every agent at once.
            // Publish pending questions before reading the rest of the history for search.
            // Keep both off the UI and inbox pump threads.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let mut records = shifu::agent::Records::default();
                let pending = handle.state::<PendingQuestions>();
                let cache = handle.state::<search::SearchCache>();
                {
                    let mut rest = pending.poll(&mut records, &cache);
                    rest.retain(|a| !PendingQuestions::watches(a));
                    cache.warm(&search_sessions(&rest));
                }
                // Check again immediately. A reply could have arrived during the warm-up.
                loop {
                    pending.poll(&mut records, &cache);
                    // Not slowed while the window is hidden: it feeds the needs-you state notifications come from.
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            remotecontrol::remote_macs_load,
            remotecontrol::remote_macs_save,
            remotecontrol::remote_macs_forget,
            remote::remote_status,
            remote::remote_start,
            remote::remote_stop,
            remote::remote_configure,
            remote::remote_pair,
            remote::remote_approve,
            remote::remote_revoke,
            remote::remote_autostart,
            power_get,
            power_set,
            power_timer,
            power_lid,
            power_lid_setup,
            pty_write,
            pty_read,
            pty_claim,
            pty_resize,
            pty_kill,
            agents_list,
            reply_to_wait,
            wait_reply_status,
            answer_ask,
            snooze_wait,
            rest_wait,
            dismiss_question,
            signoffs_awaiting,
            ask_answer_status,
            goals_get,
            search_conversations,
            codex_file_link_labels,
            cli_mismatch,
            stale_terminal_check,
            stale_terminal_restart,
            stale_terminal_dismiss,
            bot_list,
            bot_join,
            bot_leave,
            bot_save,
            bot_rename,
            bot_open,
            pm_dir,
            roles_get,
            roles_set,
            bots_dir,
            role_refresh,
            resources_get,
            storage_inspect,
            storage_cancel,
            agent_close_idle,
            on_screen_set,
            hidden::window_hidden_set,
            pm_open,
            daily_dir,
            daily_open,
            models_list,
            read_grants::claude_read_folders,
            permissions_get,
            permissions_set,
            permissions_chosen,
            guide_done_get,
            guide_done_set,
            team_intro_seen_get,
            team_intro_seen_set,
            team_default_get,
            team_default_set,
            teamdaily::show_team_daily_get,
            teamdaily::show_team_daily_set,
            task_set_team,
            clis::clis_detect,
            setup::setup_run,
            setup::setup_extras,
            setup::setup_open,
            setup::setup_tab_idle,
            setup::setup_node_remove,
            projectscan::projects_scan,
            ui_chinese,
            language::language_get,
            language::language_set,
            language::app_relaunch,
            agent_new,
            agent_kill,
            seen_load,
            seen_save,
            set_attention,
            notify_send,
            notify_remove,
            nudge_claim,
            jev_log_tail,
            limits_get,
            limits_refresh,
            tasks_load,
            cli_tabs_applied,
            task_new,
            task_add_agent,
            task_rename,
            agent_rename,
            task_set_current,
            task_move_agent,
            task_new_with_agent,
            task_delete,
            project_reorder,
            task_reorder,
            agent_reorder,
            pasttasks_check,
            pasttasks_open_deliverable,
            task_record,
            task_record_new,
            task_record_unread,
            agent_peek,
            task_set_quiet_reports,
            task_make_lead,
            task_goals_get,
            task_goal_save,
            task_goal_tell,
            task_goal_assign,
            path_reveal,
            file_link_hostname,
            paths_resolve,
            folder_open,
            path_open,
            path_open_with,
            file_read,
            docx_preview,
            preview::preview_allow,
            preview::preview_release,
            file_save,
            drop_save,
            drop_paths,
            app_name,
            agent_resume,
            agent_resume_original,
            agent_retry,
            agent_restart,
            agent_launch_failure,
            agent_reveal,
            recent_dirs,
            term_attach,
            layout_save,
            layout_load,
            clipboard_write,
            term_shift_enter,
            term_leave_scroll,
            fullscreen::fullscreen_inset,
            update::update_check,
            update::update_install,
            update::computer_helper_sync,
            computerwatch::computer_watch_get,
            computerwatch::computer_control_set,
            computerwatch::computer_shot,
            computerwatch::computer_grant_answer
        ])
        .build(context)
        .expect("error while building Shifu")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit)
                && let Err(e) = app.state::<power::Power>().shutdown() {
                eprintln!("Shifu 合盖恢复：{e}");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{cli_notice, menu_in_chinese};
    use std::process::Command;

    #[test]
    fn file_links_recognize_the_hostname_seen_by_the_terminal() {
        let output = Command::new("hostname").output().unwrap();
        assert!(output.status.success());
        let expected = String::from_utf8(output.stdout).unwrap();
        assert!(!expected.trim().is_empty() && super::file_link_hostname() == expected.trim());
    }

    /// Compiles only while `agents_list` is an async command taking the app handle: a sync command runs on the main
    /// thread, where it would wait on the watcher's read (the snapshot clock's lock) and run tmux itself (#317).
    #[test]
    fn the_agent_list_command_is_async_so_the_main_thread_never_waits_for_a_read() {
        fn is_async<F: Fn(tauri::AppHandle, Option<bool>) -> R, R: std::future::Future<Output = Result<crate::agents::Stamped, String>>>(_: F) {}
        is_async(super::agents_list);
    }

    #[test]
    fn the_menu_is_chinese_only_on_a_chinese_system() {
        assert!(menu_in_chinese(Some("zh-Hans-CN")) && menu_in_chinese(Some("zh-Hant-TW")));
        assert!(!menu_in_chinese(Some("en-US")) && !menu_in_chinese(Some("ja-JP")) && !menu_in_chinese(None));
    }

    #[test]
    fn only_a_cli_built_from_this_source_passes_without_a_notice() {
        assert_eq!(cli_notice("shifu", Command::new("echo").arg(shifu::SOURCE).output()), None);
        let other = cli_notice("/x/shifu", Command::new("echo").arg("0000000000000000").output()).unwrap();
        assert!(other.contains("/x/shifu") && other.contains("不是同一版"));
        // A CLI from before `version` existed rejects the command.
        assert!(cli_notice("shifu", Command::new("false").output()).unwrap().contains("不是同一版"));
        assert!(cli_notice("/no/such/shifu", Command::new("/no/such/shifu").output()).unwrap().contains("运行不了"));
    }
}
