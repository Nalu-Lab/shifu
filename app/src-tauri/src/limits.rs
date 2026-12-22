//! Plan limits for the sidebar footer (APP-SPEC-B3): how much of each usage window is spent and when it resets.
//! Codex/Claude: query their installed clients, with local records as a read-only fallback.
//! Kimi: asked from its server every few minutes with the login Kimi Code keeps fresh while it runs. Shifu only
//! reads that login and never refreshes it (the refresh token changes on every refresh: a second refresher would
//! log Kimi out); with no fresh login the last numbers stay.
//! CodeBuddy: the per-turn usage it writes into its own session files (read-only too).
//! Qwen: the tokens in Shifu's own Qwen transcripts, and the Bailian Token Plan quota through the installed `bl`.

use crate::config::Config;
use crate::statusline::capture_path;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

const POLL: Duration = Duration::from_secs(3);
/// While the window is hidden nobody reads the limits bar; it is read again at once when the window shows.
const POLL_HIDDEN: Duration = Duration::from_secs(30);
/// The Qwen and CodeBuddy readers re-parse two days of records; while hidden, this often.
const READERS_HIDDEN: Duration = Duration::from_secs(120);
/// A rollout file can be tens of MB; the last `token_count` is almost always in the tail. Grow the read only when
/// it is not found.
const TAIL_SIZES: [u64; 3] = [256 * 1024, 4 * 1024 * 1024, 32 * 1024 * 1024];
/// A file that Codex has just opened has no `token_count` yet; look at the next newest ones before giving up.
const FILES_TRIED: usize = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub used_percent: f64,
    pub window_minutes: u64,
    /// Unix seconds.
    pub resets_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VendorLimits {
    pub windows: Vec<Window>,
    /// The balance as Codex writes it, only when the account has credits.
    pub credits: Option<String>,
    /// Unix seconds of the quota reading, not the last unrelated write to a transcript.
    pub updated_at: u64,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Limits {
    pub claude: Option<VendorLimits>,
    pub codex: Option<VendorLimits>,
    pub kimi: Option<VendorLimits>,
    pub codebuddy: Option<CodeBuddyUse>,
    pub antigravity: crate::antigravity::Usage,
    /// The tokens Qwen's own transcripts recorded.
    pub qwen: Option<crate::qwen::QwenUse>,
    /// The Bailian Token Plan windows behind Qwen, from the installed `bl` client.
    pub qwen_quota: Option<VendorLimits>,
}

/// CodeBuddy has no windows on the paid models, only credits per turn; the free model also reports how much of its
/// quota is gone.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CodeBuddyUse {
    /// Every charged turn of the last two days as [Unix ms, credits]; the page adds up what falls on its today.
    pub spends: Vec<(u64, f64)>,
    /// The newest free-model quota seen, while its reset is still ahead.
    pub free: Option<FreeQuota>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FreeQuota {
    pub used_percent: f64,
    /// Unix seconds.
    pub resets_at: u64,
}

/// Windows and the credits balance (when the account has credits) of one `token_count` record.
#[cfg(test)]
pub type CodexRecord = (Vec<Window>, Option<String>);

fn window_of(v: &Value, percent_key: &str, minutes: Option<u64>) -> Option<Window> {
    Some(Window {
        used_percent: v.get(percent_key)?.as_f64()?,
        window_minutes: minutes.or_else(|| v.get("window_minutes").and_then(Value::as_u64))?,
        resets_at: v.get("resets_at")?.as_u64()?,
    })
}

/// The last record in `text` (JSON lines) that is a `token_count` event with at least one window.
#[cfg(test)]
pub fn parse_codex(text: &str) -> Option<CodexRecord> {
    parse_codex_snapshot(text).map(|v| (v.windows, v.credits))
}

fn parse_codex_snapshot(text: &str) -> Option<VendorLimits> {
    text.lines().rev().filter(|l| l.contains("\"token_count\"") && l.contains("\"rate_limits\"")).find_map(|line| {
        let v: Value = serde_json::from_str(line).ok()?;
        if v.get("type")?.as_str()? != "event_msg" || v.pointer("/payload/type")?.as_str()? != "token_count" {
            return None;
        }
        let limits = v.pointer("/payload/rate_limits")?;
        let windows: Vec<Window> =
            ["primary", "secondary"].iter().filter_map(|k| window_of(limits.get(*k)?, "used_percent", None)).collect();
        if windows.is_empty() {
            return None;
        }
        let credits = limits
            .get("credits")
            .filter(|c| c.get("has_credits").and_then(Value::as_bool) == Some(true))
            .and_then(|c| c.get("balance")?.as_str())
            .map(str::to_string);
        let updated_at = v["timestamp"].as_str().and_then(utc_seconds).unwrap_or(0);
        Some(VendorLimits { windows, credits, updated_at, error: None })
    })
}

/// The 5-hour and 7-day windows out of the statusLine input; a window missing a field is left out.
pub fn parse_claude(json: &str) -> Option<Vec<Window>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let limits = v.get("rate_limits")?;
    let windows: Vec<Window> = [("five_hour", 300), ("seven_day", 10080)]
        .iter()
        .filter_map(|(key, minutes)| window_of(limits.get(*key)?, "used_percentage", Some(*minutes)))
        .collect();
    (!windows.is_empty()).then_some(windows)
}

pub(crate) fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The last `size` bytes as text, without the line that the cut may have split.
fn read_tail(path: &Path, size: u64) -> Result<(String, bool), String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("open {} failed: {e}", path.display()))?;
    #[cfg(test)]
    codex_io::count(0, 0, 1);
    let len = file.metadata().map_err(|e| format!("stat {} failed: {e}", path.display()))?.len();
    let start = len.saturating_sub(size);
    file.seek(SeekFrom::Start(start)).map_err(|e| format!("seek {} failed: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| format!("read {} failed: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let text = if start > 0 { text.split_once('\n').map(|(_, rest)| rest).unwrap_or("") } else { &text };
    Ok((text.to_string(), start == 0))
}

/// Rollout files under `sessions` (any depth), newest modification time first. Long and resumed conversations keep
/// writing to their file in its old date folder, so the folder names say nothing and every folder is listed. Only a
/// rollout file is looked up (a `stat`): whether an entry is a folder comes with the listing, so the compressed
/// `.jsonl.zst` files beside them, half of the folder's entries, cost nothing (#516).
fn rollouts_newest_first(sessions: &Path) -> Vec<(PathBuf, SystemTime, u64)> {
    let mut found = Vec::new();
    let mut dirs = vec![sessions.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        #[cfg(test)]
        codex_io::count(1, 0, 0);
        for entry in entries.flatten() {
            // Not followed through a link, as the `stat` (`DirEntry::metadata`) is not either.
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                dirs.push(entry.path());
                continue;
            }
            if !entry.file_name().to_str().is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl")) {
                continue;
            }
            #[cfg(test)]
            codex_io::count(0, 1, 0);
            if let Ok(meta) = entry.metadata()
                && let Ok(modified) = meta.modified()
            {
                found.push((entry.path(), modified, meta.len()));
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.1));
    found
}

/// Tail of one file, reading more only if the record is not in what was read.
fn codex_from_file(path: &Path) -> Result<Option<VendorLimits>, String> {
    for size in TAIL_SIZES {
        let (text, whole) = read_tail(path, size)?;
        if let Some(found) = parse_codex_snapshot(&text) {
            return Ok(Some(found));
        }
        if whole {
            break;
        }
    }
    Ok(None)
}

/// What the Codex reader did on this thread, in test builds: folders listed, entries looked up (a `stat` each) and
/// files opened. Per thread, so tests running side by side count only their own reads.
#[cfg(test)]
pub(crate) mod codex_io {
    use std::cell::Cell;
    thread_local! {
        static IO: Cell<(u64, u64, u64)> = const { Cell::new((0, 0, 0)) };
    }
    pub fn count(dirs: u64, stats: u64, opens: u64) {
        IO.with(|io| {
            let (d, s, o) = io.get();
            io.set((d + dirs, s + stats, o + opens));
        });
    }
    /// What was counted since the last call, and starts again from zero.
    pub fn take() -> (u64, u64, u64) {
        IO.with(|io| io.replace((0, 0, 0)))
    }
}

/// What the last read of the newest rollout file produced; the key says whether it is still current.
#[derive(Default)]
pub struct CodexCache {
    key: Option<(PathBuf, SystemTime, u64)>,
    value: Option<VendorLimits>,
    /// When the sessions folder was last walked (`CODEX_EVERY`).
    walked_at: Option<Instant>,
}

/// How long the Codex reader answers with its last look before it walks the sessions folder again. The limits watcher
/// asks every `POLL` and the page with `limits_get`; this bounds the walks, and the reads of the newest file's tail
/// while Codex writes to it, to one per 15 s (#516).
const CODEX_EVERY: Duration = Duration::from_secs(15);

pub fn read_codex(sessions: &Path, cache: &mut CodexCache) -> Option<VendorLimits> {
    read_codex_at(sessions, cache, Instant::now())
}

/// `read_codex` at `now`: the last look's numbers until `CODEX_EVERY` has passed since it, then a new look.
fn read_codex_at(sessions: &Path, cache: &mut CodexCache, now: Instant) -> Option<VendorLimits> {
    if cache.walked_at.is_some_and(|at| now.saturating_duration_since(at) < CODEX_EVERY) {
        return cache.value.clone();
    }
    cache.walked_at = Some(now);
    let files = rollouts_newest_first(sessions);
    let Some(newest) = files.first() else {
        // No rollout file: no numbers, until a later look finds one and reads it.
        (cache.key, cache.value) = (None, None);
        return None;
    };
    if cache.key.as_ref() == Some(newest) {
        return cache.value.clone();
    }
    let value = files.iter().take(FILES_TRIED).find_map(|(path, _, _)| match codex_from_file(path) {
        Ok(found) => found,
        Err(e) => {
            eprintln!("shifu-app: limits: {e}");
            None
        }
    });
    cache.key = Some(newest.clone());
    cache.value = value.clone();
    value
}

pub fn read_claude(home: &Path) -> Option<VendorLimits> {
    let path = capture_path(home);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("shifu-app: limits: read {} failed: {e}", path.display());
            return None;
        }
    };
    let windows = parse_claude(&text)?;
    let updated_at = std::fs::metadata(&path).and_then(|m| m.modified()).map(secs).unwrap_or(0);
    Some(VendorLimits { windows, credits: None, updated_at, error: None })
}

/// `$CODEX_HOME/sessions`, else `~/.codex/sessions` (Codex itself honours `CODEX_HOME`).
pub fn codex_sessions_dir() -> PathBuf {
    let base = match std::env::var("CODEX_HOME").ok().filter(|h| !h.is_empty()) {
        Some(h) => PathBuf::from(h),
        None => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".codex"),
    };
    base.join("sessions")
}

/// What the slower readers found last, kept between their rounds; each is filled by its own thread (`spawn_watcher`).
#[derive(Default)]
pub struct Slow {
    pub claude: Mutex<Option<VendorLimits>>,
    pub codex: Mutex<Option<VendorLimits>>,
    pub kimi: Mutex<Option<VendorLimits>>,
    pub codebuddy: Mutex<Option<CodeBuddyUse>>,
    pub antigravity: Mutex<crate::antigravity::Usage>,
    pub qwen: Mutex<Option<crate::qwen::QwenUse>>,
    pub qwen_quota: Mutex<Option<VendorLimits>>,
    pub refresh: Refresh,
    /// The newest Codex rollout's last read, shared by the watcher and `limits_get` so neither walks the sessions
    /// folder and re-reads the file when nothing changed.
    codex_files: Mutex<CodexCache>,
}
pub type SlowLimits = Arc<Slow>;

impl Slow {
    pub fn codex_cache(&self) -> std::sync::MutexGuard<'_, CodexCache> {
        // A panic mid-read leaves at worst a stale key: the next newer file replaces it.
        self.codex_files.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// How soon a quota reader asks its client again (docs/design/performance.md, row 9). Each round starts a CLI or a
/// request (`claude`, `codex app-server`, `agy`, `bl`, `curl`), so they run only as often as someone can read them.
/// After the page asked (its Refresh button, the window coming forward, every minute while it has the keyboard):
const ASKED: Duration = Duration::from_secs(60);
/// While the window is shown, and so the limits bar in its bottom bar:
const SHOWN: Duration = Duration::from_secs(300);
/// While it is not: the window is covered, minimized, on another Space or the app hidden (the bar sits in the window's
/// bottom bar, so a window merely behind another one still shows it). Numbers past 10 minutes old are marked stale on the
/// page; coming back on screen after longer than `SHOWN` starts a round at once.
const UNSEEN: Duration = Duration::from_secs(1800);
/// A request this soon after a round ended is answered by it: on a reveal in front the window's report wakes the
/// reader and the page's request follows, and a quick round (Kimi's `curl`) can end before that request arrives.
const SAME_OCCASION: Duration = Duration::from_secs(5);

/// All explicit requests wake the existing reader threads; a client is never queried concurrently.
/// Repeated opens/focus events coalesce to at most one query per minute per provider.
pub struct Refresh {
    schedule: Mutex<Schedule>,
    wake: Condvar,
    /// `SAME_OCCASION`; shorter in tests.
    same_occasion: Duration,
}

#[derive(Clone, Copy)]
struct Schedule {
    /// Requests from the page so far.
    generation: u64,
    /// Whether the window is shown, as `hidden::report` passes it on. Until the page says, it is taken to be.
    shown: bool,
    /// When the last request came.
    asked_at: Option<Instant>,
}

impl Default for Refresh {
    fn default() -> Self {
        Self { schedule: Mutex::new(Schedule { generation: 0, shown: true, asked_at: None }), wake: Condvar::new(), same_occasion: SAME_OCCASION }
    }
}

/// When a reader's round started. Its age is the larger of the monotonic and the wall clock's: macOS's monotonic clock
/// stops while the Mac sleeps, and numbers from before a night's sleep are old however little the Mac was awake.
#[derive(Clone, Copy)]
struct Started {
    mono: Instant,
    wall: SystemTime,
}

impl Started {
    fn now() -> Self {
        Self { mono: Instant::now(), wall: SystemTime::now() }
    }

    #[cfg(test)]
    fn ago(age: Duration) -> Self {
        Self { mono: Instant::now() - age, wall: SystemTime::now() - age }
    }

    fn elapsed(&self) -> Duration {
        self.mono.elapsed().max(self.wall.elapsed().unwrap_or_default())
    }
}

/// How much longer a reader whose last round started `elapsed` ago waits; `None`: its next round is due now.
fn wait_left(schedule: Schedule, seen: u64, elapsed: Duration) -> Option<Duration> {
    let period = if schedule.generation != seen { ASKED } else if schedule.shown { SHOWN } else { UNSEEN };
    period.checked_sub(elapsed).filter(|left| !left.is_zero())
}

/// Whether the last request, made `asked_at`, is answered by a round that ended at `ended`: it came while the round
/// ran, or within `same_occasion` after it.
fn answered_by_round(asked_at: Option<Instant>, ended: Instant, same_occasion: Duration) -> bool {
    asked_at.is_some_and(|at| at.saturating_duration_since(ended) < same_occasion)
}

impl Refresh {
    fn lock(&self) -> std::sync::MutexGuard<'_, Schedule> {
        self.schedule.lock().expect("quota refresh lock")
    }

    pub fn request(&self) {
        let mut schedule = self.lock();
        schedule.generation += 1;
        schedule.asked_at = Some(Instant::now());
        self.wake.notify_all();
    }

    /// The window was shown or hidden (`hidden::report`, the one place the page's word arrives). Shown again wakes
    /// the readers: one whose numbers are older than `SHOWN` asks at once.
    pub fn set_shown(&self, shown: bool) {
        let mut schedule = self.lock();
        if schedule.shown != shown {
            schedule.shown = shown;
            self.wake.notify_all();
        }
    }

    /// After a round that started at `started`, waits until the next is due. Requests made while the round ran, or
    /// within `SAME_OCCASION` after it ended, are answered by it: on a reveal in front the window's report wakes the
    /// reader and the page's request follows a moment later, and one round answers both, whichever comes first and
    /// however quick the round. `on_screen_pace`: the reader keeps the on-screen pace even while the window is hidden.
    fn after_round(&self, started: Started, on_screen_pace: bool) {
        let ended = Instant::now();
        let mut schedule = self.lock();
        let mut seen = schedule.generation;
        let pace = |s: Schedule| Schedule { shown: s.shown || on_screen_pace, ..s };
        loop {
            if answered_by_round(schedule.asked_at, ended, self.same_occasion) {
                seen = schedule.generation;
            }
            let Some(left) = wait_left(pace(*schedule), seen, started.elapsed()) else { return };
            schedule = self.wake.wait_timeout(schedule, left).expect("quota refresh wait").0;
        }
    }
}

/// One round of a reader whose client is the `kind` CLI: it runs only while that CLI is installed. Otherwise nothing
/// is started and `skip` empties the slot, so neither old numbers nor a "not found" error stay on the panel.
fn round(kind: &str, installed: impl Fn(&str) -> bool, read: &dyn Fn(), skip: &dyn Fn()) {
    if installed(kind) { read() } else { skip() }
}

/// Installation is looked at every round: a CLI installed while Shifu runs is read from the next round on.
/// Kimi keeps the on-screen pace while the window is hidden: its login stays fresh only for a while after Kimi
/// Code last ran, so a short Kimi session could otherwise end, and its login go stale, between two rounds, and its
/// usage be missed until Kimi runs again. Its round is one `curl`.
fn spawn_reader(slow: &SlowLimits, kind: &'static str, read: impl Fn() + Send + 'static, skip: impl Fn() + Send + 'static) {
    let slow = slow.clone();
    let on_screen_pace = kind == "kimi";
    std::thread::spawn(move || {
        loop {
            let started = Started::now();
            round(kind, crate::clis::installed, &read, &skip);
            slow.refresh.after_round(started, on_screen_pace);
        }
    });
}

fn clear<T: Default>(slot: &Mutex<T>) {
    if let Ok(mut value) = slot.lock() {
        *value = T::default();
    }
}

fn keep_result(slot: &Mutex<Option<VendorLimits>>, result: Result<VendorLimits, String>) {
    if let Ok(mut current) = slot.lock() {
        match result {
            Ok(fresh) => *current = Some(fresh),
            Err(error) => current.get_or_insert_with(VendorLimits::default).error = Some(error),
        }
    }
}

fn newest(local: Option<VendorLimits>, live: Option<VendorLimits>) -> Option<VendorLimits> {
    match (local, live) {
        (Some(mut local), Some(live)) if local.updated_at > live.updated_at => {
            local.error = live.error;
            Some(local)
        }
        (Some(local), None) => Some(local),
        (_, live) => live,
    }
}

fn claude_limits(home: &Path, live: Option<VendorLimits>) -> Option<VendorLimits> {
    // A statusLine redraw can rewrite cached quota without fetching it again.
    if live.as_ref().is_some_and(|reading| reading.error.is_none()) {
        return live;
    }
    newest(read_claude(home), live)
}

pub fn collect(cfg: &Config, cache: &mut CodexCache, slow: &SlowLimits) -> Limits {
    Limits {
        claude: claude_limits(&cfg.home, slow.claude.lock().ok().and_then(|v| v.clone())),
        codex: newest(read_codex(&codex_sessions_dir(), cache), slow.codex.lock().ok().and_then(|v| v.clone())),
        kimi: slow.kimi.lock().map(|k| k.clone()).unwrap_or(None),
        codebuddy: slow.codebuddy.lock().map(|c| c.clone()).unwrap_or(None),
        antigravity: slow.antigravity.lock().map(|v| v.clone()).unwrap_or_default(),
        qwen: slow.qwen.lock().map(|q| q.clone()).unwrap_or(None),
        qwen_quota: slow.qwen_quota.lock().map(|q| q.clone()).unwrap_or(None),
    }
}

/// Charged turns (time, credit) and the newest free-model quota with the time it was written.
pub type CodeBuddyUsage = (Vec<(u64, f64)>, Option<(u64, FreeQuota)>);

/// One CodeBuddy session file: its charged turns since `since_ms`, and its newest free-model quota with the time it
/// was written. Lines it cannot read are skipped (a file being written ends mid-line).
pub fn parse_codebuddy(text: &str, since_ms: u64) -> CodeBuddyUsage {
    let mut spends = Vec::new();
    let mut quota: Option<(u64, FreeQuota)> = None;
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let at = v["timestamp"].as_u64().unwrap_or(0);
        let usage = &v["providerData"]["rawUsage"];
        if let Some(credit) = usage["credit"].as_f64().filter(|c| *c > 0.0)
            && at >= since_ms
        {
            spends.push((at, credit));
        }
        let q = &usage["quota"];
        let reset = q["reset_at"].as_u64().or_else(|| q["reset_at"].as_str().and_then(|s| s.parse().ok()));
        if let (Some(used_percent), Some(resets_at)) = (q["percent"].as_f64(), reset)
            && quota.as_ref().is_none_or(|(t, _)| at >= *t)
        {
            quota = Some((at, FreeQuota { used_percent, resets_at }));
        }
    }
    (spends, quota)
}

const CODEBUDDY_EVERY: Duration = Duration::from_secs(30);
const TWO_DAYS: Duration = Duration::from_secs(2 * 86400);

/// Every session file (sub-agents' too: they spend as well) written in the last two days.
fn read_codebuddy(projects: &Path) -> CodeBuddyUse {
    let now = SystemTime::now();
    let since = now - TWO_DAYS;
    let since_ms = since.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let mut use_ = CodeBuddyUse::default();
    let mut newest: Option<(u64, FreeQuota)> = None;
    let mut dirs = vec![projects.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|x| x == "jsonl") && meta.modified().is_ok_and(|m| m >= since) {
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                let (spends, quota) = parse_codebuddy(&text, since_ms);
                use_.spends.extend(spends);
                if let Some(q) = quota.filter(|(t, _)| newest.as_ref().is_none_or(|(n, _)| t > n)) {
                    newest = Some(q);
                }
            }
        }
    }
    use_.spends.sort_by_key(|(t, _)| *t);
    use_.free = newest.map(|(_, q)| q).filter(|q| q.resets_at > secs(now));
    use_
}

fn kimi_home() -> PathBuf {
    match std::env::var("KIMI_CODE_HOME").ok().filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".kimi-code"),
    }
}

/// The access token of Kimi Code's login while it is still good for a minute; `None` when Kimi Code is not logged
/// in or has not run lately.
pub fn fresh_kimi_token(credentials: &str, now: u64) -> Option<String> {
    let v: Value = serde_json::from_str(credentials).ok()?;
    let expires = v["expires_at"].as_u64()?;
    let token = v["access_token"].as_str().filter(|t| !t.is_empty())?;
    (expires > now + 60).then(|| token.to_string())
}

/// "2026-11-09T19:47:46Z" (fractions ignored) as Unix seconds.
pub(crate) fn utc_seconds(text: &str) -> Option<u64> {
    let (t, offset) = if let Some(t) = text.strip_suffix('Z') { (t, 0) } else {
        let split = text.rfind(['+', '-'])?;
        let (t, zone) = text.split_at(split);
        let (h, m) = zone[1..].split_once(':')?;
        let offset = h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60;
        (t, if zone.starts_with('-') { -offset } else { offset })
    };
    let (date, time) = t.split_once('T')?;
    let num = |s: &str| s.parse::<i64>().ok();
    let mut d = date.split('-').map(num);
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut c = time.split('.').next()?.split(':').map(num);
    let (h, min, sec) = (c.next()??, c.next()??, c.next()??);
    // Days from civil (Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    u64::try_from(days * 86400 + h * 3600 + min * 60 + sec - offset).ok()
}

/// Kimi's `/usages` answer: the short windows from "limits", then the weekly one from "usage", as Kimi's /usage
/// lists them. Counts come as strings.
pub fn parse_kimi(text: &str) -> Result<Vec<Window>, String> {
    let v: Value = serde_json::from_str(text.trim()).map_err(|e| format!("读不懂: {e}"))?;
    let count = |x: &Value| x.as_str().and_then(|s| s.parse::<f64>().ok()).or(x.as_f64());
    let window = |d: &Value, minutes: u64| -> Option<Window> {
        let limit = count(&d["limit"]).filter(|l| *l > 0.0)?;
        let used = count(&d["used"]).or_else(|| count(&d["remaining"]).map(|r| limit - r))?;
        let resets_at = utc_seconds(d["resetTime"].as_str()?)?;
        Some(Window { used_percent: (used * 10000.0 / limit).round() / 100.0, window_minutes: minutes, resets_at })
    };
    let unit = |u: &str| match u {
        "TIME_UNIT_MINUTE" => 1,
        "TIME_UNIT_HOUR" => 60,
        "TIME_UNIT_DAY" => 1440,
        _ => 0,
    };
    let mut found: Vec<Window> = v["limits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let minutes = item["window"]["duration"].as_u64()? * unit(item["window"]["timeUnit"].as_str()?);
            window(if item["detail"].is_object() { &item["detail"] } else { item }, minutes).filter(|_| minutes > 0)
        })
        .collect();
    found.extend(window(&v["usage"], 7 * 1440));
    if found.is_empty() { Err(crate::tr("没有用量窗口", "No usage windows").into()) } else { Ok(found) }
}

/// The token goes to curl on stdin, not in its arguments, where any process could read it.
fn ask_kimi(token: &str) -> Result<VendorLimits, String> {
    let base = std::env::var("KIMI_CODE_BASE_URL").unwrap_or_else(|_| "https://api.kimi.com/coding/v1".to_string());
    let (args, config) = kimi_request(&base, token)?;
    // The config is one short line, well under a pipe's buffer: written whole before curl starts.
    let (reader, mut writer) = std::io::pipe().map_err(|e| e.to_string())?;
    writer.write_all(config.as_bytes()).map_err(|e| e.to_string())?;
    drop(writer);
    let mut command = Command::new("curl");
    command.args(&args).stdin(reader);
    let limits = shifu::subprocess::Limits { timeout: Duration::from_secs(25), max_bytes: 1 << 20, own_group: true };
    let out = shifu::subprocess::run(&mut command, &limits).map_err(|e| crate::trf!("启动 curl 失败: {e}", "Could not start curl: {e}"))?;
    match out.status {
        Some(status) if status.success() && !out.stdout_truncated => {}
        Some(_) => return Err(crate::trf!("查用量失败: {}", "Usage check failed: {}", String::from_utf8_lossy(&out.stderr).trim())),
        None => return Err(crate::tr("查用量超时", "Usage check timed out").into()),
    }
    let windows = parse_kimi(&String::from_utf8_lossy(&out.stdout))?;
    Ok(VendorLimits { windows, credits: None, updated_at: secs(SystemTime::now()), error: None })
}

/// curl's arguments and the config it reads on stdin for Kimi's `/usages`. Nothing given can become a curl option
/// or directive: the URL is the value of `--url` (a separate argument, never read as an option) and must be a plain
/// http(s) address, and the token, the only thing in the config, may hold only the characters of a bearer token
/// (no quote, backslash, space or line break that would end its line and start another directive).
fn kimi_request(base: &str, token: &str) -> Result<(Vec<String>, String), String> {
    let bad_base = || crate::trf!("KIMI_CODE_BASE_URL 不是有效的地址：{base:?}", "KIMI_CODE_BASE_URL is not a valid address: {base:?}");
    if base.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\\')) {
        return Err(bad_base());
    }
    let url = tauri::Url::parse(base).map_err(|_| bad_base())?;
    if !matches!(url.scheme(), "https" | "http") || !url.username().is_empty() || url.password().is_some()
        || url.query().is_some() || url.fragment().is_some() || url.host_str().is_none_or(str::is_empty)
    {
        return Err(bad_base());
    }
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_alphanumeric() || "-._~+/=".contains(c)) {
        return Err(crate::tr("Kimi 登录信息里的令牌格式不对", "The token in Kimi's sign-in is not in the expected format").into());
    }
    let address = format!("{}/usages", url.as_str().trim_end_matches('/'));
    let args = ["-sS", "--fail", "--max-time", "20", "--proto", "=https,http", "-K", "-", "--url", &address]
        .map(String::from)
        .to_vec();
    Ok((args, format!("header = \"Authorization: Bearer {token}\"\n")))
}

/// Kimi's last answer, kept across restarts: Shifu can ask only while Kimi Code's own login is fresh (about a quarter of
/// an hour after Kimi last ran), and nothing is spent on the plan while Kimi is closed, so the last answer stays right
/// until Kimi runs again .
fn kimi_saved() -> PathBuf {
    shifu::agent::shifu_home().join("kimi-limits.json")
}

pub fn load_kimi(path: &Path) -> Option<VendorLimits> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Written whole and renamed into place, so a reader never sees half a file.
pub fn save_kimi(path: &Path, limits: &VendorLimits) -> Result<(), String> {
    crate::config::write_atomic(path, &serde_json::to_string(limits).map_err(|e| e.to_string())?)
}

/// Reads every `POLL`, emits `limits` only when the numbers changed. Kimi and CodeBuddy have their own threads.
pub fn spawn_watcher(app: AppHandle) {
    let slow: SlowLimits = app.state::<SlowLimits>().inner().clone();
    for (client, name) in [(crate::quota::Client::Codex, "codex"), (crate::quota::Client::Claude, "claude")] {
        let slot = slow.clone();
        let directory = app.state::<Config>().home.join("usage-probe").join(name);
        let empty = slow.clone();
        spawn_reader(&slow, name, move || {
            let result = crate::quota::read(client, &directory);
            keep_result(match client { crate::quota::Client::Codex => &slot.codex, crate::quota::Client::Claude => &slot.claude }, result);
        }, move || clear(match client { crate::quota::Client::Codex => &empty.codex, crate::quota::Client::Claude => &empty.claude }));
    }
    {
        let slot = slow.clone();
        let empty = slow.clone();
        spawn_reader(&slow, "antigravity", move || {
            let result = crate::antigravity::read_usage();
            if let Ok(mut usage) = slot.antigravity.lock() {
                match result {
                    Ok(fresh) => *usage = fresh,
                    Err(error) => usage.error = Some(error),
                }
            }
        }, move || clear(&empty.antigravity));
    }
    // The plan quota sits behind a Bailian console login Shifu never performs, so a round that cannot reach it keeps
    // the last numbers instead of emptying the row.
    {
        let slot = slow.clone();
        let empty = slow.clone();
        spawn_reader(&slow, "qwen", move || keep_result(&slot.qwen_quota, crate::qwen::read_quota()), move || clear(&empty.qwen_quota));
    }
    {
        let slow = slow.clone();
        std::thread::spawn(move || loop {
            let found = crate::qwen::read_usage();
            if let Ok(mut q) = slow.qwen.lock() {
                *q = Some(found);
            }
            crate::hidden::WINDOW.pause(crate::qwen::EVERY, READERS_HIDDEN);
        });
    }
    {
        let slow = slow.clone();
        if let (Some(saved), Ok(mut k)) = (load_kimi(&kimi_saved()), slow.kimi.lock()) {
            *k = Some(saved);
        }
        // Looked for every round: Kimi Code may log in, or start and refresh its login, while Shifu runs.
        let slot = slow.clone();
        let empty = slow.clone();
        spawn_reader(&slow, "kimi", move || {
            let credentials = std::fs::read_to_string(kimi_home().join("credentials/kimi-code.json")).unwrap_or_default();
            match fresh_kimi_token(&credentials, secs(SystemTime::now())).map(|token| ask_kimi(&token)) {
                Some(Ok(v)) => {
                    if let Err(e) = save_kimi(&kimi_saved(), &v) {
                        eprintln!("shifu-app: limits: Kimi not saved: {e}");
                    }
                    keep_result(&slot.kimi, Ok(v));
                }
                Some(Err(e)) => keep_result(&slot.kimi, Err(e)),
                None => keep_result(&slot.kimi, Err(crate::tr("Kimi 登录已过期或不可用，请先打开 Kimi Code 更新登录", "Kimi sign-in expired or unavailable; open Kimi Code to sign in again").into())),
            }
        }, move || clear(&empty.kimi));
    }
    let projects = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".codebuddy/projects");
    {
        // Checked on every round, like the other providers: CodeBuddy installed or first run after the app started
        // is picked up without a restart.
        let slow = slow.clone();
        std::thread::spawn(move || loop {
            let found = (projects.is_dir() && crate::clis::installed("codebuddy")).then(|| read_codebuddy(&projects));
            if let Ok(mut c) = slow.codebuddy.lock() {
                *c = found;
            }
            crate::hidden::WINDOW.pause(CODEBUDDY_EVERY, READERS_HIDDEN);
        });
    }
    std::thread::spawn(move || {
        let cfg = app.state::<Config>();
        let mut last: Option<Limits> = None;
        loop {
            let limits = collect(&cfg, &mut slow.codex_cache(), &slow);
            if last.as_ref() != Some(&limits) {
                if let Err(e) = app.emit("limits", &limits) {
                    eprintln!("shifu-app: emit limits failed: {e}");
                }
                last = Some(limits);
            }
            crate::hidden::WINDOW.pause(POLL, POLL_HIDDEN);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real record shape (11-06): one weekly window, no secondary, credits on.
    const REAL: &str = r#"{"timestamp":"2026-11-06T15:35:09.953Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","limit_name":null,"primary":{"used_percent":100.0,"window_minutes":10080,"resets_at":1794201111},"secondary":null,"credits":{"has_credits":true,"unlimited":false,"balance":"29855.1005840000"},"plan_type":"pro"}}}"#;

    fn w(percent: f64, minutes: u64, resets: u64) -> Window {
        Window { used_percent: percent, window_minutes: minutes, resets_at: resets }
    }

    #[test]
    fn codebuddy_turns_give_credits_and_the_newest_free_quota() {
        // Shaped like the user's session of 11-09: free-model turns carry a quota and cost 0, paid ones cost credits.
        let line = |at: u64, credit: f64, quota: &str| {
            format!(r#"{{"timestamp":{at},"providerData":{{"model":"hy4","rawUsage":{{"total_tokens":9,"credit":{credit},"quota":{quota}}}}}}}"#)
        };
        let text = [
            line(1000, 0.0, r#"{"model":"hy4","percent":9,"reset_at":"1794290954","shared_models":[]}"#),
            line(2000, 0.0, r#"{"model":"hy4","percent":12,"reset_at":"1794290954","shared_models":[]}"#),
            line(3000, 15.06, "null"),
            "{\"type\":\"user\"}".to_string(),
            line(4000, 1.75, "null"),
            "{\"timestamp\":5000,\"provid".to_string(),
        ]
        .join("\n");
        let (spends, quota) = parse_codebuddy(&text, 3500);
        assert_eq!(spends, vec![(4000, 1.75)]);
        assert_eq!(quota, Some((2000, FreeQuota { used_percent: 12.0, resets_at: 1794290954 })));
        assert_eq!(parse_codebuddy(&text, 0).0.len(), 2);
    }

    #[test]
    fn kimi_answer_gives_its_windows_or_says_why_not() {
        // What /usages answered for the user's account on 11-09 (its "usages" ratios left out).
        let real = r#"{"usage":{"limit":"100","used":"6","remaining":"94","resetTime":"2026-11-11T01:47:46Z"},
            "limits":[{"window":{"duration":300,"timeUnit":"TIME_UNIT_MINUTE"},
            "detail":{"limit":"100","used":"13","remaining":"87","resetTime":"2026-11-09T19:47:46.123Z"}}]}"#;
        assert_eq!(parse_kimi(real).unwrap(), vec![w(13.0, 300, 1794253666), w(6.0, 10080, 1794361666)]);
        let only_remaining = r#"{"usage":{"limit":"200","remaining":"150","resetTime":"2026-11-11T01:47:46Z"}}"#;
        assert_eq!(parse_kimi(only_remaining).unwrap(), vec![w(25.0, 10080, 1794361666)]);
        assert!(parse_kimi(r#"{"error":{"code":"unauthorized"}}"#).is_err());
        assert!(parse_kimi("<html>").is_err());
    }

    #[test]
    fn kimi_request_keeps_every_value_out_of_curls_options() {
        let (args, config) = kimi_request("https://api.kimi.com/coding/v1/", "eyJ.a-b_c+d/e=").unwrap();
        assert_eq!(args[args.len() - 2..], ["--url".to_string(), "https://api.kimi.com/coding/v1/usages".to_string()]);
        assert_eq!(config, "header = \"Authorization: Bearer eyJ.a-b_c+d/e=\"\n");
        assert!(kimi_request("http://127.0.0.1:8080", "t").is_ok());
        // Each would add a curl directive or option: another url/output/config line, or a value read as a flag.
        for token in ["t\"\nurl = \"https://evil.example", "t\noutput = /tmp/x", "t\\\"", "t t", "", "t\r-K /etc/passwd"] {
            assert!(kimi_request("https://api.kimi.com/coding/v1", token).is_err(), "{token:?}");
        }
        for base in ["-K/etc/passwd", "--config=/etc/passwd", "https://a.example/\"\nurl = \"https://evil", "https://a.example/\n-o /tmp/x",
            "file:///etc/passwd", "https://u:p@a.example", "https://a.example/?x=1", "https://a.example/ -K x", "a.example"] {
            assert!(kimi_request(base, "t").is_err(), "{base:?}");
        }
    }

    #[test]
    #[ignore = "asks the user's Kimi account; run with --ignored while Kimi Code has run in the last 15 minutes"]
    fn kimi_real_account() {
        let credentials = std::fs::read_to_string(kimi_home().join("credentials/kimi-code.json")).unwrap();
        let token = fresh_kimi_token(&credentials, secs(SystemTime::now())).expect("no fresh Kimi Code login");
        let got = ask_kimi(&token).unwrap();
        eprintln!("{:?}", got.windows);
        assert!(!got.windows.is_empty());
    }

    #[test]
    fn kimi_answer_is_kept_across_restarts() {
        let dir = temp_dir("kimi-saved");
        let path = dir.join("kimi-limits.json");
        assert_eq!(load_kimi(&path), None);
        let v = VendorLimits { windows: vec![w(13.0, 300, 1794253666)], credits: None, updated_at: 1794240000, error: None };
        save_kimi(&path, &v).unwrap();
        assert_eq!(load_kimi(&path), Some(v));
        std::fs::write(&path, "half").unwrap();
        assert_eq!(load_kimi(&path), None);
    }

    #[test]
    fn kimi_login_is_used_only_while_fresh() {
        let c = r#"{"access_token":"tok","refresh_token":"r","expires_at":1000,"expires_in":900}"#;
        assert_eq!(fresh_kimi_token(c, 500).as_deref(), Some("tok"));
        assert_eq!(fresh_kimi_token(c, 950), None);
        assert_eq!(fresh_kimi_token("", 500), None);
        assert_eq!(fresh_kimi_token(r#"{"access_token":"","expires_at":1000}"#, 500), None);
    }

    #[test]
    fn real_codex_record_gives_the_weekly_window_and_credits() {
        let (windows, credits) = parse_codex(REAL).unwrap();
        assert_eq!(windows, vec![w(100.0, 10080, 1794201111)]);
        assert_eq!(credits.as_deref(), Some("29855.1005840000"));
    }

    #[test]
    fn last_usable_record_wins_and_unusable_ones_are_skipped() {
        let older = REAL.replace("100.0", "40.0");
        let no_limits = r#"{"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":null}}"#;
        let empty = r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":null,"secondary":null}}}"#;
        let other_event = REAL.replace("\"event_msg\"", "\"response_item\"");
        let text = format!("{older}\n{REAL}\n{no_limits}\n{empty}\n{other_event}\nnot json token_count rate_limits\n");
        assert_eq!(parse_codex(&text).unwrap().0[0].used_percent, 100.0);
        assert_eq!(parse_codex(&format!("{older}\n{no_limits}\n")).unwrap().0[0].used_percent, 40.0);
        assert_eq!(parse_codex(&format!("{no_limits}\n{empty}\n")), None);
    }

    #[test]
    fn both_windows_and_no_credits() {
        let line = r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":12.5,"window_minutes":300,"resets_at":10},"secondary":{"used_percent":3.0,"window_minutes":10080,"resets_at":20},"credits":{"has_credits":false,"balance":"0"}}}}"#;
        let (windows, credits) = parse_codex(line).unwrap();
        assert_eq!(windows, vec![w(12.5, 300, 10), w(3.0, 10080, 20)]);
        assert_eq!(credits, None);
    }

    #[test]
    fn claude_input_with_only_the_seven_day_window() {
        let json = r#"{"model":{"id":"x"},"rate_limits":{"seven_day":{"used_percentage":71,"resets_at":1794164400}}}"#;
        assert_eq!(parse_claude(json).unwrap(), vec![w(71.0, 10080, 1794164400)]);
    }

    #[test]
    fn claude_input_with_both_windows_and_decimals() {
        let json = r#"{"rate_limits":{"five_hour":{"used_percentage":42.5,"resets_at":100},"seven_day":{"used_percentage":63,"resets_at":200}}}"#;
        assert_eq!(parse_claude(json).unwrap(), vec![w(42.5, 300, 100), w(63.0, 10080, 200)]);
    }

    #[test]
    fn claude_input_with_missing_fields_is_left_out() {
        assert_eq!(parse_claude(r#"{"model":{}}"#), None);
        assert_eq!(parse_claude(r#"{"rate_limits":{}}"#), None);
        assert_eq!(parse_claude(r#"{"rate_limits":{"five_hour":{"used_percentage":5}}}"#), None);
        let json = r#"{"rate_limits":{"five_hour":{"resets_at":5},"seven_day":{"used_percentage":9,"resets_at":7}}}"#;
        assert_eq!(parse_claude(json).unwrap(), vec![w(9.0, 10080, 7)]);
        assert_eq!(parse_claude("{oops"), None);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = crate::test_dir::root().join(format!("shifu-limits-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn newest_file_by_modification_time_wins_even_in_an_old_date_folder_and_only_the_tail_is_read() {
        let root = temp_dir("tail");
        let old_day = root.join("2026/11/03");
        let new_day = root.join("2026/11/06");
        std::fs::create_dir_all(&old_day).unwrap();
        std::fs::create_dir_all(&new_day).unwrap();
        // Written first, in the newer folder, with different numbers.
        std::fs::write(new_day.join("rollout-b.jsonl"), REAL.replace("100.0", "1.0")).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        // A long conversation: a big line of padding, then the record, then a trailing line; the cut lands inside padding.
        let padding = "x".repeat(600 * 1024);
        let content = format!("{{\"pad\":\"{padding}\"}}\n{REAL}\n{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"agent_message\"}}}}\n");
        std::fs::write(old_day.join("rollout-a.jsonl"), content).unwrap();
        std::fs::write(old_day.join("notes.txt"), "ignored").unwrap();
        let got = read_codex(&root, &mut CodexCache::default()).unwrap();
        assert_eq!(got.windows[0].used_percent, 100.0);
        assert_eq!(got.credits.as_deref(), Some("29855.1005840000"));
        assert!(got.updated_at > 1_700_000_000);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Measures the Codex reader's file work per minute at the shown pace (#516): one read every `POLL`, as the limits
    /// watcher makes it, over a sessions folder shaped like a real one (768 rollouts and 800 compressed `.jsonl.zst`
    /// in 32 day folders), first with nothing written, then with one conversation in an old day folder writing a
    /// line every second. `CODEX_TICKS` reads per scene (20, a minute):
    /// `scripts/dev/isolated-test.sh cargo test --locked --manifest-path app/src-tauri/Cargo.toml idle_cpu_codex_reader -- --ignored --nocapture`
    #[test]
    #[ignore = "measurement; runs for two minutes"]
    fn idle_cpu_codex_reader() {
        let ticks: u64 = std::env::var("CODEX_TICKS").ok().and_then(|t| t.parse().ok()).unwrap_or(20);
        let root = crate::test_dir::root().join(format!("shifu-limits-measure-{}", std::process::id()));
        std::fs::create_dir(&root).expect("a folder of this run's own");
        for day in 0..32u32 {
            let (month, date) = if day < 10 { (11, 21 + day) } else { (12, day - 9) };
            let folder = root.join(format!("2026/{month:02}/{date:02}"));
            std::fs::create_dir_all(&folder).unwrap();
            for n in 0..25 {
                std::fs::write(folder.join(format!("rollout-2026-{month:02}-{date:02}T00-00-{n:02}-z.jsonl.zst")), "z").unwrap();
                if n < 24 { std::fs::write(folder.join(format!("rollout-2026-{month:02}-{date:02}T00-00-{n:02}.jsonl")), format!("{REAL}\n")).unwrap(); }
            }
        }
        let active = root.join("2026/12/19/rollout-2026-12-19T00-00-00.jsonl");
        let mut report = Vec::new();
        for writing in [false, true] {
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let writer = writing.then(|| {
                let (stop, active) = (stop.clone(), active.clone());
                std::thread::spawn(move || while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let mut file = std::fs::OpenOptions::new().append(true).open(&active).unwrap();
                    writeln!(file, "{REAL}").unwrap();
                    std::thread::sleep(Duration::from_secs(1));
                })
            });
            let mut cache = CodexCache::default();
            codex_io::take();
            let started = Instant::now();
            for tick in 0..ticks {
                assert!(read_codex(&root, &mut cache).is_some());
                if tick + 1 < ticks { std::thread::sleep(POLL); }
            }
            let seconds = started.elapsed().as_secs_f64().max(1.0);
            let (dirs, stats, opens) = codex_io::take();
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(writer) = writer { writer.join().unwrap(); }
            let per_minute = |n: u64| n as f64 * 60.0 / seconds;
            report.push(format!("{:<28} {ticks} reads in {seconds:.0} s: per minute {:>6.0} folders listed, {:>7.0} entries looked up, {:>4.0} files opened",
                if writing { "one conversation writing:" } else { "nothing written:" }, per_minute(dirs), per_minute(stats), per_minute(opens)));
        }
        std::fs::remove_dir_all(&root).unwrap();
        println!("\n{}", report.join("\n"));
    }

    /// #516: between two looks 15 s apart the reader answers from its last one and touches no file, and a look lists
    /// every day folder but looks up only the rollout files in them.
    #[test]
    fn the_codex_reader_looks_again_only_after_15_seconds_and_looks_up_only_rollout_files() {
        let root = crate::test_dir::root().join(format!("shifu-limits-paced-{}", std::process::id()));
        std::fs::create_dir(&root).expect("a folder of this test's own");
        let (old_day, new_day) = (root.join("2026/12/19"), root.join("2026/12/22"));
        std::fs::create_dir_all(&old_day).unwrap();
        std::fs::create_dir_all(&new_day).unwrap();
        let (old_file, new_file) = (old_day.join("rollout-a.jsonl"), new_day.join("rollout-b.jsonl"));
        std::fs::write(&old_file, format!("{}\n", REAL.replace("100.0", "40.0"))).unwrap();
        std::fs::write(&new_file, format!("{}\n", REAL.replace("100.0", "1.0"))).unwrap();
        for (path, hours) in [(&old_file, 2), (&new_file, 1)] {
            std::fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
        }
        for day in [&old_day, &new_day] {
            std::fs::write(day.join("rollout-old.jsonl.zst"), "z").unwrap();
            std::fs::write(day.join("notes.txt"), "ignored").unwrap();
        }
        let start = Instant::now();
        let mut cache = CodexCache::default();
        codex_io::take();
        let first = read_codex_at(&root, &mut cache, start).unwrap();
        assert_eq!(first.windows[0].used_percent, 1.0, "the newest file");
        let (dirs, stats, opens) = codex_io::take();
        assert_eq!((dirs, stats, opens), (5, 2, 1), "every folder listed, only the two rollouts looked up, the newest read");
        // A resumed conversation writes newer numbers into its file in the old day's folder.
        writeln!(std::fs::OpenOptions::new().append(true).open(&old_file).unwrap(), "{}", REAL.replace("100.0", "55.0")).unwrap();
        for seconds in [3, 6, 14] {
            assert_eq!(read_codex_at(&root, &mut cache, start + Duration::from_secs(seconds)), Some(first.clone()), "{seconds} s");
        }
        assert_eq!(codex_io::take(), (0, 0, 0), "nothing touched before 15 s");
        let later = read_codex_at(&root, &mut cache, start + CODEX_EVERY).unwrap();
        assert_eq!(later.windows[0].used_percent, 55.0, "found in the old day's folder");
        assert_eq!(codex_io::take(), (5, 2, 1));
        // With no rollout file left, a look finds no numbers, as before.
        std::fs::remove_file(&old_file).unwrap();
        std::fs::remove_file(&new_file).unwrap();
        assert_eq!(read_codex_at(&root, &mut cache, start + CODEX_EVERY * 2), None);
        assert_eq!(read_codex_at(&root, &mut cache, start + CODEX_EVERY * 2 + Duration::from_secs(3)), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_just_opened_file_without_a_record_falls_back_to_the_next_newest() {
        let root = temp_dir("fallback");
        std::fs::write(root.join("rollout-old.jsonl"), format!("{REAL}\n")).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(root.join("rollout-new.jsonl"), "{\"type\":\"session_meta\"}\n").unwrap();
        let mut cache = CodexCache::default();
        let start = Instant::now();
        assert_eq!(read_codex_at(&root, &mut cache, start).unwrap().windows[0].resets_at, 1794201111);
        // Unchanged files are not read again at the next look: the cached value comes back even if the old file vanishes.
        std::fs::remove_file(root.join("rollout-old.jsonl")).unwrap();
        codex_io::take();
        assert!(read_codex_at(&root, &mut cache, start + CODEX_EVERY).is_some());
        assert_eq!(codex_io::take(), (1, 1, 0), "the folder looked at again, no file opened");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn no_sessions_folder_or_no_files_means_no_codex_data() {
        let root = temp_dir("none");
        assert_eq!(read_codex(&root.join("missing"), &mut CodexCache::default()), None);
        assert_eq!(read_codex(&root, &mut CodexCache::default()), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn claude_capture_file_is_read_with_its_modification_time() {
        let home = temp_dir("claude");
        assert_eq!(read_claude(&home), None);
        std::fs::write(capture_path(&home), r#"{"rate_limits":{"seven_day":{"used_percentage":71,"resets_at":5}}}"#).unwrap();
        let got = read_claude(&home).unwrap();
        assert_eq!(got.windows, vec![w(71.0, 10080, 5)]);
        assert!(got.updated_at > 1_700_000_000 && got.credits.is_none());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn claude_statusline_redraw_cannot_replace_a_successful_quota_query() {
        let home = temp_dir("claude-query");
        std::fs::write(capture_path(&home), r#"{"rate_limits":{"seven_day":{"used_percentage":25,"resets_at":2000000000}}}"#).unwrap();
        let local = read_claude(&home).unwrap();
        let live = VendorLimits {
            windows: vec![w(36.0, 10080, 2_000_000_000)],
            updated_at: local.updated_at - 1,
            ..Default::default()
        };
        assert_eq!(claude_limits(&home, Some(live.clone())), Some(live.clone()));
        assert_eq!(claude_limits(&home, None), Some(local.clone()));

        let error = Some("Claude 查询超时".to_string());
        let failed_query = VendorLimits { error: error.clone(), ..live };
        assert_eq!(claude_limits(&home, Some(failed_query)), Some(VendorLimits { error, ..local }));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn unrelated_transcript_writes_do_not_make_old_quota_look_fresh() {
        let root = temp_dir("quota-time");
        let path = root.join("rollout-example.jsonl");
        std::fs::write(&path, format!("{REAL}\n{{\"timestamp\":\"2030-01-01T00:00:00Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"agent_message\"}}}}\n")).unwrap();
        let snapshot = read_codex(&root, &mut CodexCache::default()).unwrap();
        assert_eq!(snapshot.updated_at, utc_seconds("2026-11-06T15:35:09.953Z").unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn live_failure_retains_data_and_success_clears_the_reason() {
        let previous = VendorLimits { windows: vec![w(34.0, 300, 1000)], updated_at: 123, ..Default::default() };
        let slot = Mutex::new(Some(previous.clone()));
        keep_result(&slot, Err("查询超时".into()));
        let failed = slot.lock().unwrap().clone().unwrap();
        assert_eq!(failed.updated_at, 123);
        assert_eq!(failed.windows, previous.windows);
        assert_eq!(failed.error.as_deref(), Some("查询超时"));
        let later_local = VendorLimits { updated_at: 124, ..previous.clone() };
        let chosen = newest(Some(later_local), Some(failed)).unwrap();
        assert_eq!(chosen.updated_at, 124);
        assert_eq!(chosen.error.as_deref(), Some("查询超时"));
        keep_result(&slot, Ok(VendorLimits { updated_at: 125, ..previous }));
        assert!(slot.lock().unwrap().as_ref().unwrap().error.is_none());
    }

    #[test]
    fn a_reader_starts_nothing_for_a_cli_that_is_not_installed_and_empties_its_slot() {
        use std::cell::Cell;
        let (reads, skips) = (Cell::new(0), Cell::new(0));
        let installed = |kind: &str| kind == "claude";
        for kind in ["claude", "antigravity", "kimi", "claude"] {
            round(kind, installed, &|| reads.set(reads.get() + 1), &|| skips.set(skips.get() + 1));
        }
        assert_eq!((reads.get(), skips.get()), (2, 2));

        let slow = Slow::default();
        *slow.antigravity.lock().unwrap() =
            crate::antigravity::Usage { error: Some("未找到 agy，请先安装 Antigravity CLI".into()), ..Default::default() };
        *slow.kimi.lock().unwrap() = Some(VendorLimits { windows: vec![w(10.0, 300, 1)], ..Default::default() });
        round("antigravity", installed, &|| panic!("agy is not installed"), &|| clear(&slow.antigravity));
        round("kimi", installed, &|| panic!("kimi is not installed"), &|| clear(&slow.kimi));
        assert_eq!(*slow.antigravity.lock().unwrap(), crate::antigravity::Usage::default());
        assert_eq!(*slow.kimi.lock().unwrap(), None);
    }

    #[test]
    fn queued_refreshes_coalesce_and_wake_the_existing_reader() {
        let refresh = quick();
        // Twenty requests before a round ends (the window coming forward, Refresh clicked while it ran) are answered
        // by it: the reader waits its normal period, here 3 more minutes.
        for _ in 0..20 { refresh.request(); }
        let signal = refresh.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            signal.after_round(Started::ago(Duration::from_secs(120)), false);
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(25)).is_err());
        // One after it, with the round over a minute old, wakes the reader at once (well before its 5 minutes).
        ask_until_woken(&refresh, &rx);
        reader.join().unwrap();
    }

    /// A schedule whose `SAME_OCCASION` is 200 ms, so that a test need not wait 5 seconds to ask again.
    fn quick() -> Arc<Refresh> {
        Arc::new(Refresh { same_occasion: Duration::from_millis(200), ..Refresh::default() })
    }

    /// Asks until the reader is woken. A request is answered by the round before it when the reader has not yet taken
    /// its count after that round; on a busy machine the thread may not have got there, so one request is not proof.
    fn ask_until_woken(refresh: &Refresh, woken: &std::sync::mpsc::Receiver<()>) {
        for _ in 0..100 {
            refresh.request();
            if woken.recv_timeout(Duration::from_millis(50)).is_ok() {
                return;
            }
        }
        panic!("the reader was not woken");
    }

    /// What can happen to a reader's schedule, at a second on a fake clock.
    enum Change {
        Shown(bool),
        Asked,
    }

    /// The seconds at which one quota reader starts a round in the first `hours` (end excluded), on a fake clock,
    /// given what the page says when. The reader's first round is at 0, as when the app starts.
    fn rounds(hours: u64, changes: &[(u64, Change)]) -> Vec<u64> {
        let end = hours * 3600;
        let mut schedule = Schedule { generation: 0, shown: true, asked_at: None };
        let (mut seen, mut last, mut now, mut next) = (0, 0, 0, 0);
        let mut started = vec![0];
        loop {
            match wait_left(schedule, seen, Duration::from_secs(now - last)) {
                None => {
                    started.push(now);
                    last = now;
                    seen = schedule.generation;
                }
                Some(left) => {
                    let due = now + left.as_secs();
                    let change = changes.get(next).map_or(u64::MAX, |(at, _)| *at);
                    if due <= change && due < end {
                        now = due;
                    } else if change < end {
                        now = change;
                        match changes[next].1 {
                            Change::Shown(shown) => schedule.shown = shown,
                            Change::Asked => schedule.generation += 1,
                        }
                        next += 1;
                    } else {
                        return started;
                    }
                }
            }
        }
    }

    #[test]
    fn quota_readers_ask_every_5_minutes_on_screen_and_every_30_off_it() {
        // On screen, untouched: 12 rounds an hour, as before.
        assert_eq!(rounds(1, &[]), (0..3600).step_by(300).collect::<Vec<_>>());
        // Off screen from the start: 2 an hour instead of 12.
        assert_eq!(rounds(1, &[(0, Change::Shown(false))]), vec![0, 1800]);
        assert_eq!(rounds(24, &[(0, Change::Shown(false))]).len(), 48);
        // Back on screen after 40 minutes: the numbers are 10 minutes old, so a round starts at once, then every 5.
        assert_eq!(rounds(1, &[(0, Change::Shown(false)), (2400, Change::Shown(true))]), vec![0, 1800, 2400, 2700, 3000, 3300]);
        // Back after a short absence: the numbers are under 5 minutes old and the next round keeps its time.
        assert_eq!(rounds(1, &[(10, Change::Shown(false)), (200, Change::Shown(true))])[..3], [0, 300, 600]);
        // The page asking (Refresh, the window coming forward, each minute while it has the keyboard) still means at
        // most one round a minute, on screen or not.
        assert_eq!(rounds(1, &[(0, Change::Shown(false)), (30, Change::Asked)])[..3], [0, 60, 1860]);
        let each_minute: Vec<_> = (1..60).map(|m| (m * 60, Change::Asked)).collect();
        assert_eq!(rounds(1, &each_minute).len(), 60);
    }

    #[test]
    fn coming_on_screen_wakes_a_reader_whose_numbers_are_old() {
        let refresh = quick();
        refresh.set_shown(false);
        let signal = refresh.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            // The last round was 10 minutes ago: not due while hidden (30 minutes), due once shown (5).
            signal.after_round(Started::ago(Duration::from_secs(600)), false);
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        // Kimi's reader keeps the on-screen pace while hidden too: 10 minutes after its last round, it is due.
        refresh.after_round(Started::ago(Duration::from_secs(600)), true);
        // Asleep: the monotonic clock says a minute, the wall clock ten hours; the reader is due as soon as it is shown.
        let slept = Started { mono: Instant::now() - Duration::from_secs(60), wall: SystemTime::now() - Duration::from_secs(36_000) };
        assert!(slept.elapsed() >= Duration::from_secs(36_000));
        refresh.set_shown(true);
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        reader.join().unwrap();
    }

    #[test]
    fn a_reveal_in_front_starts_one_round_not_two() {
        // The window shows: its report woke the reader and a round started (here 90 seconds ago, so that a second
        // round a minute after it would be due now). The page, in front, asks too, while that round runs.
        let refresh = quick();
        let started = Started::ago(Duration::from_secs(90));
        refresh.request();
        let signal = refresh.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            signal.after_round(started, false);
            tx.send(()).unwrap();
        });
        // The round answered the page's request: the next is 5 minutes after it, not one minute.
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        // The other order (the page's request woke the reader first, the window's report came during the round)
        // changes nothing either: the window was already counted as shown.
        refresh.set_shown(true);
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        // Only a request after the round brings the next one forward.
        ask_until_woken(&refresh, &rx);
        reader.join().unwrap();
    }

    #[test]
    fn a_request_while_a_round_runs_or_just_after_it_is_answered_by_it() {
        let ended = Instant::now();
        // While it ran: the page's request on a reveal in front, after the window's report woke the reader.
        assert!(answered_by_round(Some(ended - Duration::from_secs(10)), ended, SAME_OCCASION));
        // A moment after: a quick round (Kimi's `curl`) ended before the page's request arrived.
        assert!(answered_by_round(Some(ended + Duration::from_secs(1)), ended, SAME_OCCASION));
        // Later: a new request (Refresh, the next minute in front), which brings a round a minute after the last.
        assert!(!answered_by_round(Some(ended + Duration::from_secs(6)), ended, SAME_OCCASION));
        assert!(!answered_by_round(None, ended, SAME_OCCASION));
    }

    #[test]
    fn quota_timestamps_accept_utc_offsets_and_fractions() {
        let utc = utc_seconds("2026-11-06T15:35:09Z").unwrap();
        assert_eq!(utc_seconds("2026-11-06T15:35:09.953Z"), Some(utc));
        assert_eq!(utc_seconds("2026-11-06T23:35:09+08:00"), Some(utc));
        assert_eq!(utc_seconds("2026-11-06T10:35:09-05:00"), Some(utc));
        assert!(utc_seconds("invalid").is_none());
    }
}
