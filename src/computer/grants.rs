//! Per-task grants (phase 3, PR D of docs/design/computer-use.md). An agent asks (`shifu computer request`), the
//! person approves in the desktop app, and the relay lets a caller read or act only inside a grant it holds the token
//! for.
//!
//! The token is a launch secret: Shifu puts a fresh random `SHIFU_COMPUTER_TOKEN` in the environment of each
//! conversation's agent process when it starts it (beside `SHIFU_ID`), and an MCP connection started any other way
//! makes its own in memory. It is never written anywhere as it is. A caller that picks a conversation's name
//! (`SHIFU_ID`, `--session`) without inheriting its token holds nothing.
//!
//! Who holds a token comes from the token too: when Shifu launches an agent it registers the token's hash with the
//! Shifu home, conversation and title it launched (`launches/`). The card, the task a grant is approved in and the
//! task checked on every call all come from that record, never from a name or a home the caller picks. A token
//! with no record (an MCP client Shifu did not start) asks as such, and its grant holds in no particular task.
//!
//! Files live at the fixed place of `record.rs` (`~/.shifu/computer/` under the system's home directory):
//! - `launches/<token's SHA-256>.json`: `{"v":1,"home","homeTag","conversation","title","launchedAt"}`, written when
//!   Shifu launches an agent; gone when the conversation is relaunched or closed, and after `LAUNCH_LIFETIME`.
//! - `grant-requests/<id>.json`: what an agent asked for and why, with the SHA-256 of its token.
//! - `grants/<first 32 hex of the token's hash>.json`: `{"v":1,"caller","conversation","task","tokenSha256","apps",
//!   "foreground","menubar","standalone","expiresAt","approvedAt","revokedAt","generation"}`, written only by the desktop app's
//!   approval (there is no command that approves). Valid while not revoked, not expired, `generation` is the
//!   current `stopGeneration` and the launched conversation is still in `task` (`standalone`: no task to be in).
use super::record;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The environment variable a conversation's launch secret is handed in.
pub const ENV_TOKEN: &str = super::LAUNCH_TOKEN_ENV;
pub const GRANTS: &str = "grants";
pub const REQUESTS: &str = "grant-requests";
pub const LAUNCHES: &str = "launches";
/// How long Shifu remembers a launch: an agent running longer is relaunched (resume or restart) to ask again.
pub const LAUNCH_LIFETIME: Duration = Duration::from_secs(7 * 24 * 3600);
/// `--for` when not given.
pub const DEFAULT_DURATION: Duration = Duration::from_secs(2 * 3600);
pub const MAX_DURATION: Duration = Duration::from_secs(24 * 3600);
/// A request nobody answered within this long is dropped; the agent asks again.
pub const REQUEST_LIFETIME: Duration = Duration::from_secs(24 * 3600);
/// How long `request --wait` waits for the person's answer when `--timeout` is not given (at most `MAX_DURATION`).
pub const DEFAULT_WAIT: Duration = Duration::from_secs(30 * 60);
/// How often `request --wait` reads the request and grant files.
pub const WAIT_POLL: Duration = Duration::from_secs(1);
const MAX_APPS: usize = 20;
const MAX_REASON: usize = 500;
const FILE_LIMIT: u64 = 64 * 1024;

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

pub fn sha256_hex(text: &str) -> String { hex(&Sha256::digest(text.as_bytes())) }

fn is_hex(text: &str, len: usize) -> bool { text.len() == len && text.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) }

// ---------------------------------------------------------------------------------------------------------------
// Who is asking

/// Who asks, for the card and the record: not what lets it act (that is the token).
#[derive(Debug, Clone, PartialEq)]
pub struct Caller {
    /// The conversation (or `--session`) name, as people see it.
    pub name: String,
    /// `name`, or `name@tag` for a Shifu home other than the default one.
    pub key: String,
}

/// A short tag for a Shifu home other than `default_home`, so conversations of the same name in two homes never
/// look the same on a card. `None` for the default home (and when it is unknown).
pub fn home_tag(shifu_home: &Path, default_home: Option<&Path>) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let home = canonical(shifu_home);
    if default_home.is_some_and(|d| canonical(d) == home) { return None; }
    Some(hex(&Sha256::digest(home.as_os_str().as_bytes()))[..12].to_string())
}

/// The caller: `SHIFU_ID` when it is a safe name, else an explicit `--session`; `None` with neither.
pub fn caller(shifu_id: Option<&str>, session: Option<&str>, shifu_home: &Path, default_home: Option<&Path>) -> Option<Caller> {
    let safe = |n: &&str| crate::agent::is_safe_name(n) && n.len() <= 120;
    let name = shifu_id.filter(safe).or(session.filter(safe))?;
    let key = match home_tag(shifu_home, default_home) { Some(tag) => format!("{name}@{tag}"), None => name.to_string() };
    Some(Caller { name: name.to_string(), key })
}

fn safe_key(key: &str) -> bool {
    let (name, tag) = match key.split_once('@') { Some((n, t)) => (n, Some(t)), None => (key, None) };
    crate::agent::is_safe_name(name) && name.len() <= 120 && tag.is_none_or(|t| is_hex(t, 12))
}

// ---------------------------------------------------------------------------------------------------------------
// Launches

/// What Shifu noted when it launched the agent holding a token: the only source of who that token is.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    /// The Shifu home the conversation lives in (its tasks are looked up there).
    pub home: PathBuf,
    /// `home_tag` of `home`: `None` for the default home.
    pub home_tag: Option<String>,
    pub conversation: String,
    /// The name the person gave the conversation, when it had one at launch.
    pub title: Option<String>,
}

impl Launch {
    /// Who asks, as cards and grants name it.
    pub fn caller(&self) -> Caller {
        let key = match &self.home_tag { Some(tag) => format!("{}@{tag}", self.conversation), None => self.conversation.clone() };
        Caller { name: self.conversation.clone(), key }
    }
}

fn launch_path(dir: &Path, hash: &str) -> PathBuf { dir.join(LAUNCHES).join(format!("{hash}.json")) }

/// Notes that Shifu launched conversation `conversation` of Shifu home `home` (absolute) with `token`, under
/// `control.lock`. The conversation's earlier launches are forgotten (that process is replaced), and so are launches
/// older than `LAUNCH_LIFETIME`.
pub fn register_launch(dir: &Path, token: &str, home: &Path, conversation: &str, title: Option<&str>, now: SystemTime) -> Result<(), String> {
    if !valid_token(token) || !home.is_absolute() || !crate::agent::is_safe_name(conversation) || conversation.len() > 120 {
        return Err(crate::lang::tr("启动记录无效", "Invalid launch record").into());
    }
    let tag = home_tag(home, record::default_shifu_home().as_deref());
    let title = title.map(clean_reason).filter(|t| !t.is_empty()).map(|t| t.chars().take(120).collect::<String>());
    let entry = json!({"v":1,"home":home.to_string_lossy(),"homeTag":tag,"conversation":conversation,"title":title,
        "launchedAt":record::iso_time(now)});
    let _lock = record::lock_control(dir)?;
    prune_launches(dir, now, Some((home, conversation)));
    let folder = dir.join(LAUNCHES);
    record::private_dir(&folder)?;
    record::write_atomic(&launch_path(dir, &sha256_hex(token)), &serde_json::to_vec_pretty(&entry).map_err(|e| e.to_string())?)
}

fn parse_launch(path: &Path, value: &Value, now: SystemTime) -> Option<Launch> {
    if value["v"] != 1 || !is_hex(&stem(path), 64) { return None; }
    let launched = parse_time(value["launchedAt"].as_str()?)?;
    if now.duration_since(launched).is_ok_and(|age| age > LAUNCH_LIFETIME) { return None; }
    let home = PathBuf::from(value["home"].as_str()?);
    let conversation = value["conversation"].as_str().filter(|n| crate::agent::is_safe_name(n) && n.len() <= 120)?.to_string();
    if !home.is_absolute() { return None; }
    Some(Launch { home, home_tag: value["homeTag"].as_str().filter(|t| is_hex(t, 12)).map(str::to_string), conversation,
        title: value["title"].as_str().map(clean_reason).filter(|t| !t.is_empty()) })
}

/// Deletes launches too old or malformed, and those of conversation `of` (a home and a name). A file that is not named
/// as `launch_path` names it, or does not say when it was launched, is none, and not Shifu's to delete.
fn prune_launches(dir: &Path, now: SystemTime, of: Option<(&Path, &str)>) {
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let of = of.map(|(home, name)| (canonical(home), name));
    for (path, value) in json_files(&dir.join(LAUNCHES)).into_iter().filter(|(path, value)| is_hex(&stem(path), 64) && value["launchedAt"].is_string()) {
        let gone = match parse_launch(&path, &value, now) {
            None => true,
            Some(launch) => of.as_ref().is_some_and(|(home, name)| launch.conversation == *name && canonical(&launch.home) == *home),
        };
        if gone { let _ = fs::remove_file(&path); }
    }
}

/// The launch of the token whose SHA-256 is `hash`, when Shifu still remembers it.
pub fn launch_of(dir: &Path, hash: &str, now: SystemTime) -> Option<Launch> {
    if !is_hex(hash, 64) { return None; }
    let path = launch_path(dir, hash);
    let value: Value = serde_json::from_str(&read_small(&path)?).ok()?;
    parse_launch(&path, &value, now)
}

/// The conversation ended (closed): Shifu forgets its launches, so its token no longer stands for anyone.
pub fn forget_launches(dir: &Path, home: &Path, conversation: &str, now: SystemTime) {
    if !dir.join(LAUNCHES).is_dir() { return; }
    if let Ok(_lock) = record::lock_control(dir) { prune_launches(dir, now, Some((home, conversation))); }
}

/// A token Shifu has no launch for (relaunched, closed, or older than `LAUNCH_LIFETIME`): it stands for no one.
pub fn launch_unknown_refusal() -> Value {
    refusal("grant_required", crate::lang::tr("Shifu 没有这个进程的启动记录（对话已重启或关闭，或启动超过 7 天），授权无从核对，请求未发送。请本人在 Shifu 里恢复或重启这个对话，再重新申请",
        "Shifu has no launch record for this process (the conversation was restarted or closed, or started more than 7 days ago), so no grant can be checked; nothing was sent. Ask the person to resume or restart the conversation in Shifu, then ask again").to_string(), "stop")
}

// ---------------------------------------------------------------------------------------------------------------
// Tokens

/// A fresh launch secret: 32 random bytes, hex.
pub fn new_token() -> Result<String, String> {
    let mut random = [0u8; 32];
    File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut random)).map_err(|e| e.to_string())?;
    Ok(hex(&random))
}

pub fn valid_token(token: &str) -> bool { is_hex(token, 64) }

/// The launch secret this process was given, when it is one.
pub fn env_token() -> Option<String> { std::env::var(ENV_TOKEN).ok().filter(|t| valid_token(t)) }

/// The grant file of the token with hash `hash`.
fn grant_path(dir: &Path, hash: &str) -> PathBuf { dir.join(GRANTS).join(format!("{}.json", &hash[..32.min(hash.len())])) }

/// A regular file's text, at most `FILE_LIMIT` bytes; no link is followed.
fn read_small(path: &Path) -> Option<String> { try_small(path).ok().flatten() }

/// `read_small`, telling a file that cannot be read now (an error) from what is no such text at all (`None`): not there,
/// a folder, a link, too big, not UTF-8.
fn try_small(path: &Path) -> std::io::Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {}
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => return Ok(None),
    }
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() { return Ok(None); }
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= FILE_LIMIT).then(|| String::from_utf8(bytes).ok()).flatten())
}

// ---------------------------------------------------------------------------------------------------------------
// Time

/// `2026-12-07T09:30:00Z` or with milliseconds, as `record::iso_time` writes it; UTC only.
pub fn parse_time(text: &str) -> Option<SystemTime> {
    let b = text.as_bytes();
    if !text.is_ascii() || b.len() < 20 || !text.ends_with('Z') || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' { return None; }
    let num = |r: std::ops::Range<usize>| -> Option<i64> { let s = text.get(r)?; s.bytes().all(|c| c.is_ascii_digit()).then(|| s.parse().ok()).flatten() };
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hour, minute, second) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let millis = match &text[19..text.len() - 1] {
        "" => 0,
        frac if frac.len() == 4 && frac.starts_with('.') => num(20..23)?,
        _ => return None,
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 59 { return None; }
    // Days from civil (Howard Hinnant's algorithm), the inverse of `record::iso_time`.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second;
    let secs = u64::try_from(secs).ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_millis(millis as u64))
}

// ---------------------------------------------------------------------------------------------------------------
// Asking

/// What an agent asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// Empty only when the ask is for the menu bar alone.
    pub apps: Vec<String>,
    pub foreground: bool,
    /// The menu bar strip (`zoom --menubar`, issue #504): whatever is on screen in the top strip of a display, so every
    /// app's menu bar icons, the clock, notification indicators and the top edge of any window reaching into it. A scope
    /// of its own that the card names.
    pub menubar: bool,
    pub duration: Duration,
    pub reason: String,
}

/// `com.apple.TextEdit`: letters, digits, `.`, `-` and `_`, with at least one dot.
pub fn valid_bundle_id(id: &str) -> bool {
    (3..=255).contains(&id.len()) && id.contains('.') && !id.starts_with('.') && !id.ends_with('.')
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

pub fn parse_apps(text: &str) -> Result<Vec<String>, String> {
    let mut apps: Vec<String> = Vec::new();
    for app in text.split(',').map(str::trim).filter(|a| !a.is_empty()) {
        if !valid_bundle_id(app) {
            return Err(crate::trf!("{app} 不是 bundle ID（形如 com.apple.TextEdit；可用 osascript -e 'id of app \"TextEdit\"' 查）", "{app} is not a bundle ID (like com.apple.TextEdit; find one with osascript -e 'id of app \"TextEdit\"')"));
        }
        if !apps.iter().any(|a| a.eq_ignore_ascii_case(app)) { apps.push(app.to_string()); }
    }
    if apps.is_empty() { return Err(crate::lang::tr("--app 至少要一个 bundle ID", "--app needs at least one bundle ID").into()); }
    if apps.len() > MAX_APPS { return Err(crate::trf!("一次最多申请 {MAX_APPS} 个应用", "Ask for at most {MAX_APPS} apps at once")); }
    Ok(apps)
}

/// `30m`, `2h` or `90m`; from one minute to 24 hours.
pub fn parse_duration(text: &str) -> Result<Duration, String> { parse_duration_of("--for", text) }

/// `parse_duration` for option `flag`, which its error names.
fn parse_duration_of(flag: &str, text: &str) -> Result<Duration, String> {
    let bad = || crate::trf!("{flag} 需要像 30m 或 2h 这样的时长（最长 24h），收到 {text}", "{flag} needs a duration like 30m or 2h (at most 24h), got {text}");
    let text = text.trim();
    let (digits, unit) = match (text.strip_suffix('m'), text.strip_suffix('h')) {
        (Some(digits), _) => (digits, 60),
        (_, Some(digits)) => (digits, 3600),
        _ => return Err(bad()),
    };
    let n: u64 = digits.parse().map_err(|_| bad())?;
    let duration = Duration::from_secs(n.saturating_mul(unit));
    if duration < Duration::from_secs(60) || duration > MAX_DURATION { return Err(bad()); }
    Ok(duration)
}

fn clean_reason(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    clean.trim().chars().take(MAX_REASON).collect()
}

/// `shifu computer request`'s options, and an explicit `--session`.
pub fn parse_ask(args: &[String]) -> Result<(Ask, Option<String>), String> { parse_request(args).map(|(ask, session, _)| (ask, session)) }

/// `parse_ask`, and how long `--wait` waits for the person's answer (`--timeout`, `DEFAULT_WAIT` when not given;
/// `None` without `--wait`).
pub fn parse_request(args: &[String]) -> Result<(Ask, Option<String>, Option<Duration>), String> {
    let (mut apps, mut foreground, mut menubar, mut duration, mut reason, mut session) = (None, false, false, None, None, None);
    let (mut wait, mut timeout) = (false, None);
    let mut words = args.iter();
    while let Some(flag) = words.next() {
        let mut value = || words.next().cloned().ok_or_else(|| crate::trf!("{flag} 缺少值", "{flag} needs a value"));
        match flag.as_str() {
            "--json" => {}
            "--foreground" => foreground = true,
            "--menubar" => menubar = true,
            "--wait" => wait = true,
            "--app" if apps.is_none() => apps = Some(parse_apps(&value()?)?),
            "--for" if duration.is_none() => duration = Some(parse_duration(&value()?)?),
            "--reason" if reason.is_none() => reason = Some(clean_reason(&value()?)),
            "--session" if session.is_none() => session = Some(value()?),
            "--timeout" if timeout.is_none() => timeout = Some(parse_duration_of("--timeout", &value()?)?),
            "--app" | "--for" | "--reason" | "--session" | "--timeout" => return Err(crate::trf!("选项重复：{flag}", "Repeated option: {flag}")),
            _ => return Err(crate::trf!("不认识的选项 {flag}", "Unknown option {flag}")),
        }
    }
    if timeout.is_some() && !wait { return Err(crate::lang::tr("--timeout 只和 --wait 一起用", "--timeout goes with --wait").into()); }
    // The menu bar alone names no app.
    let apps = match apps {
        Some(apps) => apps,
        None if menubar => Vec::new(),
        None => return Err(crate::lang::tr("用 --app <bundle-id>[,…] 说明要操作哪些应用（只看菜单栏时用 --menubar）", "Name the apps with --app <bundle-id>[,…] (or --menubar for the menu bar alone)").into()),
    };
    let reason = reason.filter(|r| !r.is_empty()).ok_or(crate::lang::tr("用 --reason <文字> 告诉本人为什么要操作这些应用", "Tell the person why with --reason <text>"))?;
    Ok((Ask { apps, foreground, menubar, duration: duration.unwrap_or(DEFAULT_DURATION), reason }, session, wait.then(|| timeout.unwrap_or(DEFAULT_WAIT))))
}

fn request_id(now: SystemTime) -> Result<String, String> {
    let ms = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Ok(format!("{ms:013}-{}", &new_token()?[..8]))
}

/// Whether `request_id` makes such an ID.
pub(super) fn is_request_id(id: &str) -> bool {
    id.split_once('-').is_some_and(|(ms, rest)| ms.len() >= 13 && ms.bytes().all(|b| b.is_ascii_digit()) && is_hex(rest, 8))
}

/// `90m` or `2h`, as `--for` and `--timeout` take it.
pub fn human_duration(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    if minutes.is_multiple_of(60) { format!("{}h", minutes / 60) } else { format!("{minutes}m") }
}

/// What a card says about who asks, besides the caller: from the token's launch, or that no Shifu launch stands
/// behind it (an MCP client Shifu did not start).
#[derive(Debug, Clone, Default)]
pub struct Card<'a> {
    pub launch: Option<&'a Launch>,
    pub standalone: bool,
}

/// `request_with` and an empty card: a request that says nothing of a launch.
pub fn request(dir: &Path, caller: &Caller, token: &str, task: Option<&str>, ask: &Ask, now: SystemTime) -> Result<Value, String> {
    request_with(dir, caller, &Card::default(), token, task, ask, now)
}

/// `shifu computer request` (and MCP's `request_access`): a request the person sees, carrying only the hash of the
/// caller's launch token. Never changes a grant: the person approves it or not. The same token's earlier request, if
/// one still waits, is withdrawn: this one replaces it. Its grant, if it has one, keeps working meanwhile.
pub fn request_with(dir: &Path, caller: &Caller, card: &Card, token: &str, task: Option<&str>, ask: &Ask, now: SystemTime) -> Result<Value, String> {
    if !safe_key(&caller.key) { return Err(crate::lang::tr("对话名不能用作文件名", "The conversation name cannot be used as a file name").into()); }
    if !valid_token(token) { return Err(crate::lang::tr("没有可用的启动令牌", "No usable launch token").into()); }
    let hash = sha256_hex(token);
    let _lock = record::lock_control(dir)?;
    prune_requests(dir, now);
    // The same holder asking again: its earlier waiting request is withdrawn. Another holder's never is.
    for (path, value) in requests(dir) {
        if value["tokenSha256"] == hash.as_str() { let _ = fs::remove_file(&path); }
    }
    let id = request_id(now)?;
    let task = if card.standalone { None } else { task };
    let entry = json!({"v":1,"id":id,"caller":caller.key,"conversation":caller.name,"task":task,"tokenSha256":hash,
        "apps":ask.apps,"foreground":ask.foreground,"menubar":ask.menubar,"durationSeconds":ask.duration.as_secs(),"reason":ask.reason,
        "title":card.launch.and_then(|l| l.title.clone()),"home":card.launch.map(|l| l.home.to_string_lossy()),
        "standalone":card.standalone,"createdAt":record::iso_time(now)});
    let folder = dir.join(REQUESTS);
    record::private_dir(&folder)?;
    record::write_atomic(&folder.join(format!("{id}.json")), &serde_json::to_vec_pretty(&entry).map_err(|e| e.to_string())?)?;
    let next = crate::lang::tr("等本人在 Shifu 桌面应用（菜单 电脑操作…）里批准；批准前所有 shifu computer 读取和操作都会被拒绝（grant_required）。不要重复申请，也不要绕过；批准后再运行原来的命令",
        "Wait for the person to approve it in the Shifu desktop app (menu Computer Use…); until then every shifu computer read and action is refused (grant_required). Do not ask again or get around it; once approved, run your command again");
    Ok(json!({"ok":true,"result":{"requestId":id,"conversation":caller.name,"apps":ask.apps,"foreground":ask.foreground,"menubar":ask.menubar,
        "for":human_duration(ask.duration),"state":"waiting","nextStep":next}}))
}

/// What has become of request `id`, which the holder of `token` filed at `since` or later, by the files alone:
/// `None` while it waits for the person (`request --wait`). Approved (the request gone, and the token's grant
/// approved at `since` or later): `request`'s answer with `state: "approved"`, or why that grant no longer holds.
/// Gone otherwise: replaced by a newer request of the same token, dropped unanswered after `REQUEST_LIFETIME`, or
/// turned down by the person, each a refusal of its own. Every refusal names `id` (`result.requestId`).
pub fn answer(dir: &Path, id: &str, token: &str, since: SystemTime, now: SystemTime) -> Option<Value> {
    let path = dir.join(REQUESTS).join(format!("{id}.json"));
    let expired = || wait_refusal(id, "grant_request_expired", crate::trf!("申请 {id} 一天内没有人处理，已失效。还需要的话重新申请",
        "Nobody answered request {id} within a day, so it lapsed. If you still need it, ask again"), "request_grant");
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // There (or not to be told): waiting, unless it is too old to be approved.
        _ => {
            let stale = read_small(&path).and_then(|t| serde_json::from_str::<Value>(&t).ok()).is_some_and(|v| pending(&path, &v, now).is_none());
            return stale.then(expired);
        }
    }
    // Gone: told under `control.lock`, which a newer request of the same token holds from withdrawing this one to
    // filing itself, as an approval and a denial hold it. Not to be had now: told at the next look.
    let Ok(_lock) = record::lock_control(dir) else { return None };
    let hash = sha256_hex(token);
    // `approvedAt` is written to the millisecond.
    let since = UNIX_EPOCH + Duration::from_millis(since.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64));
    let approved = read_small(&grant_path(dir, &hash)).and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|g| g["tokenSha256"] == hash.as_str() && g["approvedAt"].as_str().and_then(parse_time).is_some_and(|at| at >= since));
    if approved {
        // As the next command would find it: live in this stop generation, and in the task it was approved for.
        let held = record::read_control(dir).map_err(|e| record::stopped_refusal(Some(e)))
            .and_then(|control| find(dir, &[token.to_string()], control.generation, now).map_err(|denial| denial_refusal(&denial)))
            .and_then(|grant| check_task(dir, &grant, now).map(|()| grant));
        return Some(match held {
            Ok(grant) => json!({"ok":true,"result":{"requestId":id,"conversation":grant.conversation,"apps":grant.apps,"foreground":grant.foreground,
                "menubar":grant.menubar,"expiresAt":record::iso_time(grant.expires_at),"state":"approved",
                "nextStep":crate::lang::tr("本人已批准；现在运行原来的命令", "The person approved it; run your command now")}}),
            Err(refused) => naming(refused, id),
        });
    }
    if json_files(&dir.join(REQUESTS)).iter().any(|(_, value)| value["tokenSha256"] == hash.as_str()) {
        return Some(wait_refusal(id, "grant_request_replaced", crate::trf!("申请 {id} 已被这个对话后来的一次申请替换；等那一次的答复",
            "Request {id} was replaced by a newer request from this conversation; wait for the answer to that one"), "wait_for_approval"));
    }
    if now.duration_since(since).is_ok_and(|age| age > REQUEST_LIFETIME) { return Some(expired()); }
    Some(wait_refusal(id, "grant_denied", crate::trf!("本人拒绝了申请 {id}，没有授权。不要重复申请，也不要绕过；告诉本人，只有本人希望继续时才重新申请",
        "The person turned down request {id}; nothing was granted. Do not ask again or get around it; tell the person, and ask again only if they want you to continue"), "stop"))
}

/// `request --wait` while the person has stopped computer use (Stop), or while the switch cannot be read (which
/// counts as stopped): nothing can be approved until they resume, so there is nothing to wait for (#536). `None`
/// while it runs. `id` is the request a running wait was for, which stays filed (the person can approve it once they
/// resume); without one, nothing has been asked.
pub fn stopped_wait(dir: &Path, id: Option<&str>) -> Option<Value> {
    let refused = match record::read_control(dir) {
        Ok(control) if !control.stopped => return None,
        Ok(_) => refusal("computer_stopped", match id {
            Some(id) => crate::trf!("等待期间本人停止了电脑操作（Stop），申请 {id} 没有获批；恢复之前什么都批准不了。不要重复申请，也不要绕过；告诉本人，等本人恢复电脑操作并希望你继续时再重新申请",
                "The person stopped computer use (Stop) while request {id} was waiting; nothing was granted, and nothing can be approved until they resume. Do not ask again or get around it; tell the person, and ask again only once they have resumed computer use and want you to continue"),
            None => crate::lang::tr("本人已停止电脑操作（Stop），恢复之前什么都批准不了，所以没有申请。不要重复申请，也不要绕过；告诉本人，等本人恢复电脑操作并希望你继续时再重新申请",
                "The person has stopped computer use (Stop), and nothing can be approved until they resume, so nothing was asked. Do not ask again or get around it; tell the person, and ask again only once they have resumed computer use and want you to continue").to_string(),
        }, "stop"),
        Err(e) => record::stopped_refusal(Some(e)),
    };
    Some(match id { Some(id) => naming(refused, id), None => refused })
}

/// `request --wait`: reads what has become of request `id` (`answer`) every `poll` until it is known, until the
/// person stops computer use while it still waits (`stopped_wait`), or until `timeout` has passed by the wall clock
/// (a Mac asleep meanwhile counts), when the request stays open.
pub fn wait_for_answer(dir: &Path, id: &str, token: &str, since: SystemTime, timeout: Duration, poll: Duration) -> Value {
    let deadline = SystemTime::now() + timeout;
    loop {
        let now = SystemTime::now();
        if let Some(answer) = answer(dir, id, token, since, now) { return answer; }
        // Still waiting, and only then: what `answer` reads (an approval, a denial) is told as it is.
        if let Some(stopped) = stopped_wait(dir, Some(id)) { return stopped; }
        let Ok(left) = deadline.duration_since(now) else { break };
        if left.is_zero() { break; }
        std::thread::sleep(poll.min(left));
    }
    let waited = human_duration(timeout);
    wait_refusal(id, "grant_wait_timeout", crate::trf!("等了 {waited}，申请 {id} 还在等本人批准；申请仍然有效，本人随时可以批准。告诉本人你在等；要接着等，再运行一次同样的 request --wait（新卡片替换这一张）",
        "Request {id} is still waiting for the person after {waited}; it stays open, and the person can still approve it. Tell the person you are waiting; to keep waiting, run the same request with --wait again (its card replaces this one)"), "wait_for_approval")
}

fn wait_refusal(id: &str, code: &str, message: String, next_step: &str) -> Value { naming(refusal(code, message, next_step), id) }

/// `refused`, saying which request it answers.
fn naming(mut refused: Value, id: &str) -> Value {
    refused["result"]["requestId"] = json!(id);
    refused
}

/// Every `*.json` in `folder` that is a regular file holding a JSON object, with its path.
fn json_files(folder: &Path) -> Vec<(PathBuf, Value)> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut out: Vec<(PathBuf, Value)> = entries.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && p.file_name().is_some_and(|n| !n.to_string_lossy().starts_with('.')))
        .filter_map(|p| { let value: Value = serde_json::from_str(&read_small(&p)?).ok()?; value.is_object().then_some((p, value)) })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn stem(path: &Path) -> String { path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() }

/// The request files: each is named by an ID as `request_id` makes them, and says that ID. Any other file there, a copy
/// of one too, is not Shifu's to delete.
fn requests(dir: &Path) -> Vec<(PathBuf, Value)> {
    json_files(&dir.join(REQUESTS)).into_iter().filter(|(path, value)| is_request_id(&stem(path)) && value["id"] == stem(path).as_str()).collect()
}

/// A request as the person sees it, or `None` when it is malformed or too old.
fn pending(path: &Path, value: &Value, now: SystemTime) -> Option<Value> {
    let id = value["id"].as_str().filter(|id| is_request_id(id) && *id == stem(path))?;
    let created = parse_time(value["createdAt"].as_str()?)?;
    if now.duration_since(created).is_ok_and(|age| age > REQUEST_LIFETIME) { return None; }
    let caller = value["caller"].as_str().filter(|k| safe_key(k))?;
    let apps: Vec<&str> = value["apps"].as_array()?.iter().map(Value::as_str).collect::<Option<_>>()?;
    let menubar = value["menubar"] == true;
    if (apps.is_empty() && !menubar) || apps.len() > MAX_APPS || !apps.iter().all(|a| valid_bundle_id(a)) { return None; }
    let duration = value["durationSeconds"].as_u64().filter(|d| (60..=MAX_DURATION.as_secs()).contains(d))?;
    value["tokenSha256"].as_str().filter(|h| is_hex(h, 64))?;
    let standalone = value["standalone"] == true;
    Some(json!({"id":id,"caller":caller,"conversation":value["conversation"].as_str().unwrap_or(caller),
        "task":if standalone { None } else { value["task"].as_str() },
        "title":value["title"].as_str().map(clean_reason).filter(|t| !t.is_empty()),
        "home":value["home"].as_str().filter(|h| Path::new(h).is_absolute()),"standalone":standalone,
        "apps":apps,"foreground":value["foreground"] == true,"menubar":menubar,"durationSeconds":duration,
        "reason":clean_reason(value["reason"].as_str().unwrap_or("")),"createdAt":value["createdAt"]}))
}

/// Deletes requests nobody answered in time, and malformed ones.
fn prune_requests(dir: &Path, now: SystemTime) {
    for (path, value) in requests(dir) {
        if pending(&path, &value, now).is_none() { let _ = fs::remove_file(&path); }
    }
}

/// The requests waiting for the person, oldest first. The token hash is not included.
pub fn list_requests(dir: &Path, now: SystemTime) -> Vec<Value> {
    let mut out: Vec<Value> = json_files(&dir.join(REQUESTS)).iter().filter_map(|(p, v)| pending(p, v, now)).collect();
    out.sort_by(|a, b| a["createdAt"].as_str().cmp(&b["createdAt"].as_str()).then(a["id"].as_str().cmp(&b["id"].as_str())));
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The person's answer (the desktop app only)

/// Approves request `id`: writes the grant of the request's token hash, bound to the current stop generation (read
/// under `control.lock`) and replacing that token's earlier grant, then deletes the request. Returns the grant.
/// Refused while Stop is on: Resume would otherwise bring the grant to life without the person seeing it.
pub fn approve(dir: &Path, id: &str, now: SystemTime) -> Result<Value, String> {
    if !is_request_id(id) { return Err(crate::trf!("没有这个申请：{id}", "No such request: {id}")); }
    // Under the lock before the request is read: a denial or a newer request from the same caller cannot slip in
    // between, so what is approved is what is still waiting.
    let _lock = record::lock_control(dir)?;
    let path = dir.join(REQUESTS).join(format!("{id}.json"));
    let stored: Value = read_small(&path).and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| crate::trf!("申请 {id} 已不在（已处理、已过期或被新申请替换）", "Request {id} is gone (answered, expired or replaced by a newer one)"))?;
    let request = pending(&path, &stored, now).ok_or_else(|| crate::trf!("申请 {id} 已过期或无效，请让 Agent 重新申请", "Request {id} has expired or is invalid; ask the agent to ask again"))?;
    let control = record::read_control(dir).map_err(|e| crate::trf!("读不了停止开关（{e}），没有批准", "Cannot read the stop switch ({e}); nothing was approved"))?;
    if control.stopped { return Err(crate::lang::tr("Agent 已被停止（Stop）；先恢复，再批准", "Agents are stopped (Stop); resume first, then approve").into()); }
    let duration = Duration::from_secs(request["durationSeconds"].as_u64().unwrap_or(0));
    let hash = stored["tokenSha256"].as_str().unwrap_or_default().to_string();
    let grant = json!({"v":1,"caller":request["caller"],"conversation":request["conversation"],"task":request["task"],"tokenSha256":hash,
        "apps":request["apps"],"foreground":request["foreground"],"menubar":request["menubar"],"standalone":request["standalone"],"expiresAt":record::iso_time(now + duration),
        "approvedAt":record::iso_time(now),"revokedAt":null,"generation":control.generation});
    let folder = dir.join(GRANTS);
    record::private_dir(&folder)?;
    record::write_atomic(&grant_path(dir, &hash), &serde_json::to_vec_pretty(&grant).map_err(|e| e.to_string())?)?;
    let _ = fs::remove_file(&path);
    // The grant as given, without the hash, and what the record says of the answer besides (`record::answered`).
    let mut shown = grant;
    shown.as_object_mut().map(|m| m.remove("tokenSha256"));
    for key in ["id", "durationSeconds"] { shown[key] = request[key].clone(); }
    Ok(shown)
}

/// Turns request `id` down: it is deleted, and the agent keeps being refused. Returns the request as the person saw
/// it, or `None` when there was nothing left to turn down (already answered, replaced or too old).
pub fn deny(dir: &Path, id: &str, now: SystemTime) -> Result<Option<Value>, String> {
    if !is_request_id(id) { return Err(crate::trf!("没有这个申请：{id}", "No such request: {id}")); }
    let _lock = record::lock_control(dir)?;
    let path = dir.join(REQUESTS).join(format!("{id}.json"));
    // Only a file that says it is this request.
    let stored = read_small(&path).and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(|stored| stored["id"] == id);
    let Some(stored) = stored else { return Ok(None) };
    let waiting = pending(&path, &stored, now);
    match fs::remove_file(&path) {
        Ok(()) => Ok(waiting),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The number of a Stop made now, when the last one was number `last`: above it, and above the one every permission here was
/// given under. The switch that counts them may have been lost or damaged (`last` is 0 then), and what was approved before
/// must not hold again once the count is back at its number. Called under `control.lock`.
pub fn next_stop(dir: &Path, last: u64) -> u64 {
    json_files(&dir.join(GRANTS)).iter().filter_map(|(_, grant)| grant["generation"].as_u64()).fold(last, u64::max).saturating_add(1)
}

/// Which grants `revoke` takes back.
#[derive(Debug, Clone, Copy)]
pub enum Which<'a> {
    All,
    /// By conversation name (in any Shifu home) or by caller key.
    Conversation(&'a str),
    /// The grant of one token (its hash): a conversation handing its own back.
    Token(&'a str),
    /// Every grant approved before Stop number `n` (`generation` below it): that Stop's sweep, which leaves alone a
    /// grant approved after a Resume that came before the sweep did.
    Before(u64),
}

/// Takes a file whose content is not known out of the grants, unread and unchanged: `find` reads only `*.json`, and it
/// becomes `<name>.json.withdrawn`, or `.withdrawn.2` and on. Nothing by such a name is replaced.
fn put_away(path: &Path) -> std::io::Result<()> {
    let mut n = 1;
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(if n == 1 { ".withdrawn".to_string() } else { format!(".withdrawn.{n}") });
        match fs::hard_link(path, &name) {
            Ok(()) => return fs::remove_file(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Sets `revokedAt` on each matching grant that has none. A file there that is no grant (`parse_grant`, which `find` goes
/// by too, whatever the file is called) is left as it is. Anyone may: it only takes away. Returns how many.
pub fn revoke(dir: &Path, which: Which, now: SystemTime) -> Result<usize, String> {
    let folder = dir.join(GRANTS);
    let unconfirmed = |e: std::io::Error| crate::trf!("读不了授权目录（{e}），没能确认收回", "Cannot read the grants folder ({e}); revocation not confirmed");
    match fs::symlink_metadata(&folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(unconfirmed(e)),
        Ok(meta) if !meta.is_dir() => return Err(crate::trf!("{} 不是目录，没能确认收回", "{} is not a folder; revocation not confirmed", folder.display())),
        Ok(_) => {}
    }
    let _lock = record::lock_control(dir)?;
    let mut revoked = 0;
    let mut errors = Vec::new();
    let mut paths = Vec::new();
    for entry in fs::read_dir(&folder).map_err(unconfirmed)? {
        let path = entry.map_err(unconfirmed)?.path();
        if path.extension().is_some_and(|e| e == "json") && path.file_name().is_some_and(|n| !n.to_string_lossy().starts_with('.')) { paths.push(path); }
    }
    paths.sort();
    for path in paths {
        let file = stem(&path);
        let text = match try_small(&path) {
            Ok(text) => text,
            // Unreadable now, perhaps a grant again later: one that may be this sweep's is put away; one whose owner
            // cannot be told (a targeted revoke) is reported, not left as if done.
            Err(unread) => {
                match which {
                    Which::Token(hash) if hash.get(..32) != Some(file.as_str()) => {}
                    Which::Conversation(_) => errors.push(crate::trf!("{} 读不了（{unread}），不知道是不是这个对话的", "{} cannot be read ({unread}); whether it is this conversation's is unknown", path.display())),
                    _ => if let Err(e) = put_away(&path) { errors.push(format!("{}: {e}", path.display())); } else { revoked += 1; },
                }
                continue;
            }
        };
        let Some(mut grant) = text.and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(|value| parse_grant(value).is_some()) else { continue };
        let matches = match which {
            Which::All => true,
            Which::Before(n) => grant["generation"].as_u64().is_none_or(|g| g < n),
            // The name, or its caller key in another home (`name@<tag>`).
            Which::Conversation(name) => grant["conversation"] == name || grant["caller"].as_str().is_some_and(|k| k == name
                || k.strip_prefix(name).is_some_and(|rest| rest.starts_with('@'))),
            Which::Token(hash) => grant["tokenSha256"] == hash,
        };
        if !matches || !grant["revokedAt"].is_null() { continue; }
        grant["revokedAt"] = json!(record::iso_time(now));
        match serde_json::to_vec_pretty(&grant).map_err(|e| e.to_string()).and_then(|b| record::write_atomic(&path, &b)) {
            Ok(()) => revoked += 1,
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() { Ok(revoked) } else { Err(errors.join("; ")) }
}

// ---------------------------------------------------------------------------------------------------------------
// The relay's check

/// A grant that lets its holder act now.
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub conversation: Value,
    /// The task the conversation was in when the person approved; `None` when it was in none.
    pub task: Option<String>,
    /// Empty only for a grant of the menu bar alone.
    pub apps: Vec<String>,
    pub foreground: bool,
    /// The menu bar strip (`zoom --menubar`).
    pub menubar: bool,
    pub expires_at: SystemTime,
    /// The SHA-256 of the token that holds it: its launch says whose task it is.
    pub token_hash: String,
    /// Approved for a caller no Shifu launch stands behind: it holds in no particular task.
    pub standalone: bool,
}

/// Why a caller has no usable grant. Each is a refusal code the record keeps.
#[derive(Debug, Clone, PartialEq)]
pub enum Denial {
    /// No token at all: it never asked (or lost its token file).
    NoToken,
    /// Asked, and the person has not answered request `id` yet.
    Waiting(String),
    /// A token, but no grant or request for it (denied, replaced or pruned).
    Missing,
    Expired,
    /// Revoked, or approved before the last Stop.
    Revoked,
    /// None for this token, but the conversation it was launched as (its name in its Shifu home) still had a live grant
    /// under a launch Shifu no longer has: relaunched (a restart, a resume or a wake from sleep, #511), or closed and
    /// started again under the same name. The approval ended with that launch.
    Relaunched,
}

impl Denial {
    pub fn code(&self) -> &'static str {
        match self {
            Denial::NoToken | Denial::Waiting(_) | Denial::Missing | Denial::Relaunched => "grant_required",
            Denial::Expired => "grant_expired",
            Denial::Revoked => "grant_revoked",
        }
    }
}

fn parse_grant(value: &Value) -> Option<Grant> {
    let apps: Vec<String> = value["apps"].as_array()?.iter().map(|a| a.as_str().filter(|a| valid_bundle_id(a)).map(str::to_string)).collect::<Option<_>>()?;
    let menubar = value["menubar"] == true;
    if apps.is_empty() && !menubar { return None; }
    Some(Grant { conversation: value["conversation"].clone(), task: value["task"].as_str().map(str::to_string), apps, foreground: value["foreground"] == true, menubar,
        expires_at: parse_time(value["expiresAt"].as_str()?)?, token_hash: value["tokenSha256"].as_str().filter(|h| is_hex(h, 64))?.to_string(),
        standalone: value["standalone"] == true })
}

/// The grant one of `tokens` holds, checked now: not revoked, not expired, approved in stop generation `generation`.
pub fn find(dir: &Path, tokens: &[String], generation: u64, now: SystemTime) -> Result<Grant, Denial> {
    let hashes: Vec<String> = tokens.iter().filter(|t| valid_token(t)).map(|t| sha256_hex(t)).collect();
    if hashes.is_empty() { return Err(Denial::NoToken); }
    let held = |value: &Value| value["tokenSha256"].as_str().is_some_and(|h| hashes.iter().any(|mine| mine == h));
    let mut denial = None;
    for (_, value) in json_files(&dir.join(GRANTS)) {
        if !held(&value) { continue; }
        let Some(grant) = parse_grant(&value) else { continue };
        if !value["revokedAt"].is_null() || value["generation"].as_u64() != Some(generation) {
            denial = Some(Denial::Revoked);
        } else if grant.expires_at <= now {
            if denial.is_none() { denial = Some(Denial::Expired); }
        } else {
            return Ok(grant);
        }
    }
    // A request waiting for the person comes before what an older token's grant says: it is renewing it.
    for (path, value) in json_files(&dir.join(REQUESTS)) {
        if held(&value) && let Some(request) = pending(&path, &value, now) {
            return Err(Denial::Waiting(request["id"].as_str().unwrap_or_default().to_string()));
        }
    }
    if denial.is_none() && relaunched(dir, &hashes, generation, now) { return Err(Denial::Relaunched); }
    Err(denial.unwrap_or(Denial::Missing))
}

/// `value` as a grant that holds now, by its file alone: not revoked, not expired, and approved in stop generation
/// `generation`.
fn live(value: &Value, generation: u64, now: SystemTime) -> Option<Grant> {
    let grant = parse_grant(value)?;
    (value["revokedAt"].is_null() && value["generation"].as_u64() == Some(generation) && grant.expires_at > now).then_some(grant)
}

/// Whether the conversation one of `hashes` was launched as (its name in its Shifu home) still has a live grant
/// (`live`) under the token of an earlier launch, one Shifu no longer has: it was relaunched (a restart, a resume, a
/// wake from sleep), or closed and started again under the same name, and the approval ended with the launch it was
/// bound to (#511). The two cannot be told apart from these files, so the refusal names both.
fn relaunched(dir: &Path, hashes: &[String], generation: u64, now: SystemTime) -> bool {
    let callers: Vec<String> = hashes.iter().filter_map(|h| launch_of(dir, h, now)).map(|l| l.caller().key).collect();
    if callers.is_empty() { return false; }
    json_files(&dir.join(GRANTS)).iter().any(|(_, value)| {
        value["caller"].as_str().is_some_and(|key| callers.iter().any(|c| c == key))
            && live(value, generation, now).is_some_and(|g| !g.standalone && !hashes.contains(&g.token_hash) && launch_of(dir, &g.token_hash, now).is_none())
    })
}

/// Whether conversation `conversation` of Shifu home `home` holds a grant its present launch can use: one approved
/// for the token of a launch Shifu has for it now, still live (`live`) in the current stop generation. Shifu's idle
/// sleep leaves such a conversation running (#511): waking it is a new launch, with a new token, and the approval
/// would end with this one. When the switch cannot be read, a grant live by its file counts: everything is refused
/// while the switch is broken, but a Resume can mend it and keep the generation.
pub fn holds_live_grant(dir: &Path, home: &Path, conversation: &str, now: SystemTime) -> bool {
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let home = canonical(home);
    let generation = record::read_control(dir).ok().map(|c| c.generation);
    json_files(&dir.join(LAUNCHES)).iter().any(|(path, value)| {
        let hash = stem(path);
        parse_launch(path, value, now).is_some_and(|l| l.conversation == conversation && canonical(&l.home) == home)
            && read_small(&grant_path(dir, &hash)).and_then(|t| serde_json::from_str::<Value>(&t).ok()).is_some_and(|grant| {
                let generation = generation.or_else(|| grant["generation"].as_u64()).unwrap_or(0);
                grant["tokenSha256"] == hash.as_str() && live(&grant, generation, now).is_some()
            })
    })
}

fn refusal(code: &str, message: String, next_step: &str) -> Value {
    json!({"ok":false,"error":{"code":code,"message":message},
        "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":next_step,"message":message}}})
}

/// What the caller is told when it has no usable grant; nothing was sent.
pub fn denial_refusal(denial: &Denial) -> Value {
    let ask = crate::lang::tr("用 shifu computer request --app <bundle-id>[,…] --reason <为什么> 申请，等本人在 Shifu 桌面应用里批准后再试",
        "Ask with shifu computer request --app <bundle-id>[,…] --reason <why>, and try again once the person approves it in the Shifu desktop app");
    let (message, next) = match denial {
        Denial::NoToken => (crate::trf!("这个对话没有电脑操作授权，请求未发送。{ask}", "This conversation has no computer-use grant; nothing was sent. {ask}"), "request_grant"),
        Denial::Waiting(id) => (crate::trf!("申请 {id} 还在等本人批准，请求未发送。等待，不要重复申请", "Request {id} is still waiting for the person; nothing was sent. Wait; do not ask again"), "wait_for_approval"),
        Denial::Missing => (crate::trf!("没有有效的授权（申请被拒绝、被替换或已过期），请求未发送。{ask}", "No valid grant (the request was turned down, replaced or expired); nothing was sent. {ask}"), "request_grant"),
        Denial::Relaunched => (crate::trf!("本人给这个对话名批准的授权已随它上一次启动结束：对话之后被重新启动过（重启、恢复，或睡着后被叫醒），或关掉后又用同一个名字开了新的；授权只属于当时那次启动。请求未发送。请重新申请：{ask}",
            "The approval the person gave under this conversation's name ended with its earlier launch: the conversation was relaunched since (a restart, a resume, or a wake from sleep), or closed and started again under the same name, and an approval belongs to the launch it was given to. Nothing was sent. Ask again: {ask}"), "request_grant"),
        Denial::Expired => (crate::trf!("授权已到期，请求未发送。还需要的话重新申请：{ask}", "The grant has expired; nothing was sent. If you still need it, ask again: {ask}"), "request_grant"),
        Denial::Revoked => (crate::lang::tr("本人已收回授权（撤销或停止），请求未发送。不要绕过；告诉本人，只有本人希望继续时才重新申请", "The person took the grant back (revoked, or Stop); nothing was sent. Do not get around it; tell the person, and ask again only if they want you to continue").to_string(), "stop"),
    };
    refusal(denial.code(), message, next)
}

/// A foreground effect without `foreground` in the grant.
pub fn foreground_refusal() -> Value {
    refusal("grant_scope", crate::lang::tr("授权不含前台（--restore-window、--foreground-fallback、--keep-foreground、paste-text），请求未发送。改走后台路径，或用 --foreground 重新申请",
        "The grant does not cover the foreground (--restore-window, --foreground-fallback, --keep-foreground, paste-text); nothing was sent. Use the background path, or ask again with --foreground").to_string(), "request_grant")
}

/// The menu bar strip without `menubar` in the grant.
pub fn menubar_refusal() -> Value {
    refusal("grant_scope", crate::lang::tr("授权不含菜单栏，什么也没拍。要看菜单栏，用 shifu computer request --menubar 重新申请（本人会看到菜单栏截图能看到什么）",
        "The grant does not include the menu bar; nothing was captured. To look at the menu bar, ask again with shifu computer request --menubar (the person sees what the strip shows)").to_string(), "request_grant")
}

/// Whether a request captures the menu bar strip, which only a grant with `menubar` allows.
pub fn wants_menubar(method: &str, params: &Value) -> bool { method == "zoom" && params["menubar"] == true }

/// Whether the conversation is no longer in the task the grant was approved for (`current`, its task now). A grant
/// is per task: moved elsewhere, the agent asks again.
pub fn moved(grant: &Grant, current: Option<&str>) -> bool {
    // Approved in no task and now in one counts as moved too: the card never named that task.
    grant.task.as_deref() != current
}

/// Whether `grant` holds in the task its holder's conversation is in now, looked up from the token's launch (its
/// home and name) at this moment: the CLI before it starts anything and the relay just before each dispatch, after
/// any idle or typing wait. The refusal when it does not.
pub fn check_task(dir: &Path, grant: &Grant, now: SystemTime) -> Result<(), Value> {
    if grant.standalone { return Ok(()); }
    let launch = launch_of(dir, &grant.token_hash, now).ok_or_else(launch_unknown_refusal)?;
    let task = crate::sign::task_membership(&launch.home, &launch.conversation).map_err(|why| task_unknown_refusal(&why))?;
    if moved(grant, task.as_deref()) { return Err(moved_refusal()); }
    Ok(())
}

pub fn moved_refusal() -> Value {
    refusal("grant_scope", crate::lang::tr("授权是为另一个任务批准的，这个对话现在在别的任务里；请求未发送。用 shifu computer request 为当前任务重新申请",
        "The grant was approved for another task, and this conversation is in a different one now; nothing was sent. Ask again for the current task with shifu computer request").to_string(), "request_grant")
}

/// The conversation's task could not be told (the task list unreadable, or it is in two tasks): nothing is sent,
/// since whether the grant holds there is unknown.
pub fn task_unknown_refusal(why: &str) -> Value {
    refusal("task_unknown", crate::trf!("看不出这个对话现在在哪个任务里（{why}），请求未发送；稍后再试", "Which task this conversation is in now cannot be told ({why}); nothing was sent. Try again shortly"), "observe")
}

#[cfg(test)]
mod tests;
