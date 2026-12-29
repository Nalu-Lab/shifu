//! 启动命令：shell 引号、Claude 的 hooks 文件、Codex 的 `-c` 覆盖。

use crate::agent::Kind;
use crate::agents_spec::{self, AgentSpec, Hooks, Launch};
use serde_json::{Value, json};

/// shell 单引号转义。
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 路径里没有特殊字符就原样用，否则加引号。
pub fn sh_word(s: &str) -> String {
    let plain = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+:@=,".contains(c));
    if plain { s.to_string() } else { sh_quote(s) }
}

/// The word `sh_word` wrote.
pub(crate) fn unquote_word(word: &str) -> String {
    word.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(word).replace("'\\''", "'")
}

/// tmux 双引号字符串（配置文件里用）。
pub fn tmux_dq(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if matches!(c, '\\' | '"' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// TOML 基本字符串（带引号）。
fn toml_basic(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// hook 命令行：`<SHIFU> hook <kind> <事件>`。
pub(crate) fn hook_command(shifu: &str, kind: &str, event: &str) -> String {
    format!("{} hook {kind} {event}", sh_word(shifu))
}

const CLAUDE_EVENTS: [&str; 7] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "Stop",
    "SessionEnd",
];

/// 顺序和文本必须固定：Codex 的信任记录按它们算。
const CODEX_EVENTS: [&str; 7] = [
    "SessionStart",
    "UserPromptSubmit",
    "PermissionRequest",
    "PostToolUse",
    "Stop",
    "Interrupt",
    "SessionEnd",
];

/// The first Claude Code that has `StopFailure`. One that does not know a name in the list stops on a settings window
/// at every start, and before this version it also dropped the whole file, every status with it (seen with 2.0.77,
/// 2.1.77 and 2.1.334, #561). So the name goes only to a version known to have it.
const STOP_FAILURE_SINCE: (u32, u32, u32) = (2, 1, 78);

/// `version` is that of the Claude Code about to start, `None` when it is not known (`clis::claude_version`).
///
/// Not `Interrupt` (Esc, from 2.1.335 on): with a message queued, Claude goes straight on with it after that event and
/// nothing says so, and a conversation that works would show as waiting.
pub fn claude_hooks_json(shifu: &str, version: Option<(u32, u32, u32)>) -> Value {
    let failed_turns = version.is_some_and(|v| v >= STOP_FAILURE_SINCE).then_some("StopFailure");
    hooks_json(shifu, "claude", CLAUDE_EVENTS.into_iter().chain(failed_turns))
}

/// CodeBuddy takes Claude's hook events and settings format; only the label in the command differs.
pub fn codebuddy_hooks_json(shifu: &str) -> Value {
    hooks_json(shifu, "codebuddy", CLAUDE_EVENTS)
}

fn hooks_json<'a>(shifu: &str, kind: &str, events: impl IntoIterator<Item = &'a str>) -> Value {
    let mut hooks = serde_json::Map::new();
    for event in events {
        let group = json!({
            "hooks": [{"type": "command", "command": hook_command(shifu, kind, event)}]
        });
        hooks.insert(event.to_string(), json!([group]));
    }
    json!({ "hooks": Value::Object(hooks) })
}

/// Kimi Code's events have Claude's names. --yolo still asks before risky commands and sensitive files
/// (PermissionRequest, then PermissionResult once you answer); the tool events only matter for AskUserQuestion,
/// so only that tool calls back. StopFailure: a turn ended on an error; Interrupt: Esc, fired instead of Stop.
pub(crate) const KIMI_EVENTS: [&str; 10] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PermissionResult",
    "PostToolUse",
    "Stop",
    "StopFailure",
    "Interrupt",
    "SessionEnd",
];

/// Kimi reads hooks only from its config file, `~/.kimi-code/config.toml`; the old kimi-cli also refused `/model`
/// when started on a copy through `--config-file`. So Shifu's hooks live in the user's own file: `user` (may be empty)
/// with the ones it lacks added and an earlier Shifu's replaced. Only the text of those hooks changes; the user's
/// settings, hooks and comments stay as they wrote them. `None` when the file already has exactly these. Outside
/// Shifu the hooks do nothing (no SHIFU_ID).
pub fn kimi_config(user: &str, shifu: &str) -> Result<Option<String>, String> {
    let unread = |e: toml::de::Error| crate::trf!("Kimi 的 config.toml 读不懂: {e}", "Cannot read Kimi's config.toml: {e}");
    let before: toml::Table = user.parse().map_err(unread)?;
    let parsed = toml::de::DeTable::parse(user).map_err(unread)?;
    let list = parsed.get_ref().get("hooks");
    let (hooks, places) = match (before.get("hooks"), list.map(|list| list.get_ref())) {
        (None, _) => (&[][..], None),
        (Some(toml::Value::Array(hooks)), Some(toml::de::DeValue::Array(places))) => (&hooks[..], Some(places)),
        _ => return Err(crate::lang::tr("Kimi 的 config.toml 里 hooks 不是列表，没有改动这个文件", "`hooks` in Kimi's config.toml is not a list; the file was left as it is").into()),
    };
    // `hooks = [ {…}, … ]`, or `[[hooks]]` blocks. A block's place is its header (the first one's is the list's too); it
    // goes on to its last value.
    let inline = list.zip(places).is_some_and(|(list, places)| places.first().is_none_or(|first| first.span() != list.span()));
    let range = |place: &toml::Spanned<toml::de::DeValue>| {
        let values = place.get_ref().as_table().filter(|_| !inline).into_iter().flat_map(|table| table.values());
        place.span().start..values.map(|value| value.span().end).fold(place.span().end, usize::max)
    };
    // Kimi writes its defaults back when it saves the file (`matcher = ""`, `timeout = 30`), so compare what matters.
    let key = |h: &toml::Value| ["event", "command", "matcher"].map(|k| h.get(k).and_then(toml::Value::as_str).unwrap_or("").to_string());
    let mut missing = kimi_hooks(shifu);
    let mut old = Vec::new();
    let mut stay = Vec::new();
    for (hook, place) in hooks.iter().zip(places.into_iter().flat_map(|places| places.iter())) {
        match missing.iter().position(|ours| key(ours) == key(hook)) {
            Some(n) => { missing.remove(n); }
            None if is_kimi_hook(hook, shifu) => { old.push((hook, range(place))); continue; }
            None => {}
        }
        stay.push(range(place).end);
    }
    if missing.is_empty() && old.is_empty() {
        return Ok(None);
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (hook, range) in old {
        // The same event's hook takes its place; one with nothing to take it goes, with its comma.
        if let Some(n) = missing.iter().position(|ours| ours.get("event") == hook.get("event")) {
            stay.push(range.end);
            edits.push((range, kimi_hook_text(&missing.remove(n), inline)));
        } else {
            if inline && let Some(comma) = comma_after(user, range.end) { edits.push((comma..comma + 1, String::new())); }
            edits.push((range, String::new()));
        }
    }
    let added: Vec<String> = missing.iter().map(|hook| kimi_hook_text(hook, inline)).collect();
    if !added.is_empty() {
        edits.push(match (inline, stay.into_iter().max(), list) {
            (true, Some(end), _) => (end..end, format!(", {}", added.join(", "))),
            (true, None, Some(list)) => (list.span().start + 1..list.span().start + 1, added.join(", ")),
            _ => (user.len()..user.len(), format!("{}{}\n", if user.is_empty() { "" } else if user.ends_with('\n') { "\n" } else { "\n\n" }, added.join("\n\n"))),
        });
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut text = user.to_string();
    for (range, new) in edits.iter().rev() { text.replace_range(range.clone(), new); }
    // Read again: every hook of Shifu's is there once, and nothing of the user's changed.
    let theirs_and_ours = |mut table: toml::Table| {
        let hooks = match table.remove("hooks") { Some(toml::Value::Array(hooks)) => hooks, _ => Vec::new() };
        let (ours, theirs): (Vec<_>, Vec<_>) = hooks.into_iter().partition(|hook| is_kimi_hook(hook, shifu));
        table.insert("hooks".into(), theirs.into());
        let mut ours: Vec<_> = ours.iter().map(key).collect();
        ours.sort();
        (toml::to_string(&table).ok(), ours)
    };
    let mut wanted: Vec<_> = kimi_hooks(shifu).iter().map(key).collect();
    wanted.sort();
    match text.parse::<toml::Table>().map(theirs_and_ours) {
        Ok((theirs, ours)) if theirs.is_some() && theirs == theirs_and_ours(before).0 && ours == wanted => Ok(Some(text)),
        _ => Err(crate::lang::tr("没能把 Shifu 的 hooks 加进 Kimi 的 config.toml，没有改动这个文件", "Shifu's hooks could not be added to Kimi's config.toml; the file was left as it is").into()),
    }
}

/// Whether `hook`, one in Kimi's config, is Shifu's, written by this copy (`shifu`) or by another: its command is no
/// more than `<shifu> hook kimi <its event>`.
pub(crate) fn is_kimi_hook(hook: &toml::Value, shifu: &str) -> bool {
    let text = |key: &str| hook.get(key).and_then(toml::Value::as_str);
    let (Some(event), Some(command)) = (text("event"), text("command")) else { return false };
    let Some(word) = command.strip_suffix(&format!(" hook kimi {event}")) else { return false };
    let path = unquote_word(word);
    let name = std::path::Path::new(&path).file_name();
    sh_word(&path) == word && name.is_some_and(|name| name == "shifu" || Some(name) == std::path::Path::new(shifu).file_name())
}

/// A hook as it is written into Kimi's config: a `[[hooks]]` block, or an item of `hooks = […]`.
fn kimi_hook_text(hook: &toml::Value, inline: bool) -> String {
    let pairs: Vec<String> = ["event", "command", "matcher"].iter()
        .filter_map(|key| Some(format!("{key} = {}", toml_basic(hook.get(key)?.as_str()?)))).collect();
    if inline { format!("{{ {} }}", pairs.join(", ")) } else { format!("[[hooks]]\n{}", pairs.join("\n")) }
}

/// Where the comma after a TOML array's item that ends at `end` is: only space and comments may come before it.
fn comma_after(text: &str, end: usize) -> Option<usize> {
    let mut at = end;
    loop {
        at += text[at..].len() - text[at..].trim_start().len();
        match text[at..].chars().next()? {
            ',' => return Some(at),
            '#' => at += text[at..].find('\n')?,
            _ => return None,
        }
    }
}

fn kimi_hooks(shifu: &str) -> Vec<toml::Value> {
    let mut hooks = Vec::new();
    for event in KIMI_EVENTS {
        let mut hook = toml::Table::new();
        hook.insert("event".into(), event.into());
        hook.insert("command".into(), hook_command(shifu, "kimi", event).into());
        if event.ends_with("ToolUse") {
            hook.insert("matcher".into(), "^AskUserQuestion$".into());
        }
        hooks.push(hook.into());
    }
    hooks
}

/// Antigravity loads named groups from ~/.gemini/config/hooks.json, not --settings.
/// Keep the user's groups intact. Outside Shifu these handlers only consume stdin and return a neutral response.
/// The file is global, so PreToolUse answers `allow` only for an Antigravity that Shifu started in no-confirmation
/// mode (`SHIFU_ID` plus `ANTIGRAVITY_BYPASS_ENV` from the agent table); everywhere else Antigravity asks as usual.
pub fn antigravity_config(user: &str, shifu: &str) -> Result<Option<String>, String> {
    let mut config: Value = if user.trim().is_empty() { json!({}) } else {
        serde_json::from_str(user).map_err(|e| crate::trf!("Antigravity 的 hooks.json 读不懂: {e}", "Cannot read Antigravity's hooks.json: {e}"))?
    };
    let groups = config.as_object_mut().ok_or(crate::lang::tr("Antigravity 的 hooks.json 必须是 JSON 对象", "Antigravity's hooks.json must be a JSON object"))?;
    let mut group = serde_json::Map::new();
    for event in ["SessionStart", "PreInvocation", "PreToolUse", "PostToolUse", "Stop"] {
        let command = antigravity_hook_command(shifu, event);
        let handler = json!({"type":"command", "command":command, "timeout":5});
        let handlers = if event.ends_with("ToolUse") { json!([{"matcher":"*", "hooks":[handler]}]) } else { json!([handler]) };
        group.insert(event.to_string(), handlers);
    }
    let group = Value::Object(group);
    if groups.get("shifu-status") == Some(&group) { return Ok(None); }
    groups.insert("shifu-status".into(), group);
    serde_json::to_string_pretty(&config).map(Some).map_err(|e| e.to_string())
}

pub(crate) fn antigravity_hook_command(shifu: &str, event: &str) -> String {
    let response = if event == "PreToolUse" {
        format!(
            "if [ -n \"${{SHIFU_ID:-}}\" ] && [ \"${{{ANTIGRAVITY_BYPASS_ENV}:-}}\" = 1 ]; then printf '%s\\n' {}; else printf '%s\\n' {}; fi",
            sh_quote(r#"{"decision":"allow"}"#), sh_quote("{}")
        )
    } else {
        format!("printf '%s\\n' {}", sh_quote("{}"))
    };
    format!(
        "if [ -n \"${{SHIFU_ID:-}}\" ] && [ -n \"${{SHIFU_HOME:-}}\" ]; then {}; else cat >/dev/null; fi; {response}",
        hook_command(shifu, "antigravity", event)
    )
}

/// 每个事件一条 `-c` 的值：`hooks.Stop=[{hooks=[{type="command",command="..."}]}]`。
pub fn codex_overrides(shifu: &str) -> Vec<String> {
    CODEX_EVENTS
        .iter()
        .map(|event| {
            let command = toml_basic(&hook_command(shifu, "codex", event));
            format!("hooks.{event}=[{{hooks=[{{type=\"command\",command={command}}}]}}]")
        })
        .collect()
}

/// 每条覆盖一对 `-c '<值>'`，已做 shell 转义；最后是不问批准、不进沙箱（用户 11-09：和 Orca 一样默认 bypass）。
/// 只加在 hook 覆盖后面，覆盖本身的顺序和文本不变，Codex 已记下的 hooks 信任不受影响。
/// Bypass also trusts Shifu's seven hooks for this launch (`codex_trust_override`), before the no-approval flag.
fn codex_flags(shifu: &str, perms: Permissions) -> Vec<String> {
    let mut overrides = codex_overrides(shifu);
    if perms == Permissions::Bypass {
        overrides.push(codex_trust_override(shifu));
    }
    let mut flags: Vec<String> = overrides.iter().flat_map(|o| ["-c".to_string(), sh_quote(o)]).collect();
    if perms == Permissions::Bypass {
        flags.push(CODEX_BYPASS.to_string());
    }
    flags
}

/// In Bypass mode the person has already given every conversation full access, and the seven hooks are Shifu's own
/// `shifu hook codex <event>` commands, so Codex's "Hooks need review" for them (asked again whenever the hook
/// command or the Shifu executable path changes) is one more approval Bypass should not ask for (Eddie, 2026-12-15).
///
/// Codex keeps a hook's trust as `hooks.state."<key>".trusted_hash` and reads it from the user's config and from
/// `-c` overrides alike, so each launch says, for these seven hooks only, the hash Codex would record if the person
/// approved them. Hooks of the user's own or of a project still ask for review; that is why this is not
/// `--dangerously-bypass-hook-trust`, which skips the review for every hook. The user's own `hooks.state` is a
/// separate layer and is kept (Codex merges the two record by record). A Codex that keeps trust differently does not
/// match these records and asks as before. Own mode adds none of this.
///
/// One override holding the whole table: Codex splits a `-c` key on every dot, quotes or not, so the keys (which
/// hold `config.toml`) go inside the value. The key is the hook's place (`/<session-flags>/config.toml:<event>:0:0`,
/// one group with one handler per event); the hash is SHA-256 over the hook as Codex normalizes it
/// (`codex-rs/hooks/src/engine/discovery.rs`, `hook_hash`): compact JSON with sorted keys of the event label and the
/// group, whose one handler carries the timeout Codex fills in (one second for SessionEnd and Interrupt, ten
/// minutes for the rest).
pub fn codex_trust_override(shifu: &str) -> String {
    use sha2::Digest;
    let records: Vec<String> = CODEX_EVENTS
        .iter()
        .map(|event| {
            let label = codex_event_label(event);
            let timeout = if matches!(*event, "SessionEnd" | "Interrupt") { 1 } else { 600 };
            let identity = format!(
                r#"{{"event_name":{},"hooks":[{{"async":false,"command":{},"timeout":{timeout},"type":"command"}}]}}"#,
                Value::from(label.as_str()), Value::from(hook_command(shifu, "codex", event)),
            );
            let hash: String = sha2::Sha256::digest(identity.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
            format!("\"/<session-flags>/config.toml:{label}:0:0\"={{trusted_hash=\"sha256:{hash}\"}}")
        })
        .collect();
    format!("hooks.state={{{}}}", records.join(","))
}

/// `SessionStart` -> `session_start`: the event's name in Codex's hook keys.
fn codex_event_label(event: &str) -> String {
    let mut label = String::new();
    for (i, c) in event.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 { label.push('_'); }
        label.push(c.to_ascii_lowercase());
    }
    label
}

/// 免确认时各家的参数在 `agents_spec::AGENTS`（11-09 起老用户默认 bypass；11-27 起新装先问，见 `Permissions`）。
/// CodeBuddy 用和 Claude 一样的参数；它的 --help 写明高风险、极高风险的操作仍会问。
const CODEX_BYPASS: &str = "--dangerously-bypass-approvals-and-sandbox";

/// Set (to `1`) only on an Antigravity that Shifu starts in no-confirmation mode; its PreToolUse hook answers `allow`
/// only when it sees this. Antigravity has no no-approval flag, so this is its `bypass_env` in `agents_spec`.
pub const ANTIGRAVITY_BYPASS_ENV: &str = "SHIFU_ANTIGRAVITY_BYPASS";

/// How agents are started: with their no-approval flag (`Bypass`), or with none, so each agent's own settings
/// decide what it asks (`Own`). Kept in `<SHIFU_HOME>/settings.json`, so the app (`~/.shifu/app`) and the terminal
/// edition (`~/.shifu`) each have their own. Read at every start and resume.
///
/// Until 11-27 a missing setting meant `Bypass` (the 11-09 default, as Orca does). Now a fresh install is asked
/// once before its first agent starts (`own` preselected), and anything that starts an agent before that answer
/// gets `Own`. A home that was already in use keeps `Bypass`: see `settle_permissions_in`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permissions {
    Bypass,
    #[default]
    Own,
}

/// Set in settings.json of a home that was empty when this version first looked at it: the user has not chosen
/// yet and the app asks before the first agent starts. Removed when the choice is saved.
const ASK_KEY: &str = "permissions_ask";

fn settings_path() -> std::path::PathBuf {
    crate::agent::shifu_home().join("settings.json")
}

/// The saved choice, after `settle_permissions`. Not chosen yet (a fresh install): `Own`.
pub fn permissions() -> Permissions {
    settle_permissions().unwrap_or_default()
}

/// The saved choice; `None` while a fresh install has not chosen. Settles a home it has not seen before; see
/// `settle_permissions_in`. The app calls it first thing, before anything writes into its home.
pub fn settle_permissions() -> Option<Permissions> {
    settle_permissions_in(&crate::agent::shifu_home())
}

/// The choice saved in `home`'s settings.json, deciding it once for a home that has none:
///
/// - `agent_permissions` saved: that.
/// - `permissions_ask` saved (a fresh install that has not answered yet): `None`.
/// - settings.json there but unreadable (cannot be read, not JSON, not an object) or `agent_permissions` holding a
///   value this version does not know: `Own`, and nothing is written over it. A damaged file is not taken as
///   permission to skip every approval (until 12-01 it gave `Bypass`).
/// - Otherwise the home is seen by this version for the first time. What starting agents leaves in it (`USED`)
///   means an earlier version was used, which started agents with `Bypass` when nothing was saved: `Bypass` is
///   saved, so an upgrade changes nothing. Without that it is a fresh install: `permissions_ask` is saved and
///   `None` returned.
///
/// The terminal edition's `~/.shifu` holds the app's home `app/`. A choice made there that is not `Bypass`, or not
/// made yet, is never overruled by an earlier use of the terminal edition: it too is then asked for (#621).
/// `settle_permissions_in` for a writer that is about to put something visible into `home` (`shifu task create`):
/// fails when a choice that needed saving could not be saved, since the write would then make the app's first start
/// take the home for an earlier version's and save Bypass.
pub(crate) fn settle_permissions_before_write(home: &std::path::Path) -> Result<(), String> {
    let (choice, needs_save) = read_permission_choice(home);
    if !needs_save { return Ok(()); }
    let path = home.join("settings.json");
    match choice {
        Some(perms) => save_permissions_in(&path, perms),
        None => save_setting_in(&path, ASK_KEY, json!(true)),
    }
}

pub(crate) fn settle_permissions_in(home: &std::path::Path) -> Option<Permissions> {
    let (choice, needs_save) = read_permission_choice(home);
    if needs_save {
        let path = home.join("settings.json");
        let result = match choice {
            Some(perms) => save_permissions_in(&path, perms),
            None => save_setting_in(&path, ASK_KEY, json!(true)),
        };
        if let Err(e) = result { eprintln!("shifu: saving the agent permission preference failed: {e}"); }
    }
    choice
}

/// The permission flags a launch would use, without settling the user's preference or creating a home.
pub(crate) fn permissions_readonly(home: &std::path::Path) -> Permissions {
    read_permission_choice(home).0.unwrap_or_default()
}

fn read_permission_choice(home: &std::path::Path) -> (Option<Permissions>, bool) {
    let settings = match std::fs::read_to_string(home.join("settings.json")) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(v) if v.is_object() => Some(v),
            _ => return (Some(Permissions::Own), false),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return (Some(Permissions::Own), false),
    };
    if let Some(saved) = settings.as_ref().and_then(|v| v.get("agent_permissions")) {
        return (Some(serde_json::from_value(saved.clone()).unwrap_or(Permissions::Own)), false);
    }
    if settings.as_ref().is_some_and(|v| v[ASK_KEY] == json!(true)) {
        return (None, false);
    }
    let app = home.join("app");
    // Only an app that is not there has nothing to say; one that cannot be looked at may have chosen to ask.
    let no_app = app.join("settings.json").symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    let app_asks = !no_app && read_permission_choice(&app).0 != Some(Permissions::Bypass);
    ((used_before(home) && !app_asks).then_some(Permissions::Bypass), true)
}

/// What starting agents leaves in a home. Only these count as an earlier version's use: `~/.shifu` also holds
/// folders that the app and other commands make without starting one (`computer`, `browser`, `runtime`, `remote`,
/// `qwen`, ...) and settings written by hand, and none of them says that agents may act without asking (#621). Nor does
/// `agents` with only hidden files: opening the workbench takes the lock in it before there is any conversation.
const USED: [&str; 3] = ["claude-hooks.json", "shell-path", "tasks.json"];

/// Whether an earlier version started agents from `home`; see `settle_permissions_in`.
fn used_before(home: &std::path::Path) -> bool {
    USED.iter().any(|name| home.join(name).symlink_metadata().is_ok())
        || std::fs::read_dir(home.join("agents")).is_ok_and(|entries| {
            entries.filter_map(Result::ok).any(|e| !e.file_name().to_string_lossy().starts_with('.'))
        })
}

/// Saves the choice, keeping any other setting in the file.
pub fn save_permissions(perms: Permissions) -> Result<(), String> {
    save_permissions_in(&settings_path(), perms)
}

fn save_permissions_in(path: &std::path::Path, perms: Permissions) -> Result<(), String> {
    let value = serde_json::to_value(perms).map_err(|e| e.to_string())?;
    edit_settings_in(path, |settings| {
        settings.insert("agent_permissions".into(), value);
        settings.remove(ASK_KEY);
    })
}

/// Whether the app's first-run guide was finished or skipped (`guide_done` in the same file). Not set: show it
/// while there are no tasks yet.
pub fn guide_done() -> bool {
    guide_done_in(&settings_path())
}

fn guide_done_in(path: &std::path::Path) -> bool {
    flag_in(path, "guide_done")
}

/// A `true` setting in the file; missing, unreadable or anything else reads as false.
fn flag_in(path: &std::path::Path, key: &str) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|v| v[key].as_bool())
        .unwrap_or(false)
}

pub fn save_guide_done() -> Result<(), String> {
    save_setting_in(&settings_path(), "guide_done", json!(true))
}

/// The settings key that records the "New: Team mode" pop-up was shown once after updating (or was not needed).
const TEAM_INTRO_SEEN: &str = "team_intro_seen";

/// Whether the app already showed, once after updating, what Team mode adds (`team_intro_seen` in the same file).
/// Not set: the app decides at its next start, and saves the answer. A file that is there but cannot be read is an
/// error, not "not seen": the pop-up could not save that it was seen either, and would come back at every start.
pub fn team_intro_seen() -> Result<bool, String> {
    team_intro_seen_in(&settings_path())
}

fn team_intro_seen_in(path: &std::path::Path) -> Result<bool, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let settings: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(settings[TEAM_INTRO_SEEN].as_bool() == Some(true))
}

pub fn save_team_intro_seen() -> Result<(), String> {
    save_setting_in(&settings_path(), TEAM_INTRO_SEEN, json!(true))
}

/// The settings key for the mode a new task starts in (`crate::taskmode`): `"team"`, else Simple.
const TASK_MODE: &str = "task_mode";

/// Whether new tasks start in Team mode. Not set, or anything but `"team"`: Simple, the default.
pub fn team_by_default() -> bool {
    team_by_default_in(&settings_path())
}

/// `team_by_default` for the settings file at `path` (a home of its own, as the app's task list has).
pub fn team_by_default_in(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|v| crate::taskmode::is_team_mode(v[TASK_MODE].as_str()))
}

pub fn save_team_by_default(team: bool) -> Result<(), String> {
    save_setting_in(&settings_path(), TASK_MODE, json!(if team { crate::taskmode::TEAM } else { "simple" }))
}

/// The pinned roles (项目经理 `pm`, 每日分析 `daily`) the user has in 我的 Bot (`shown_roles` in the same file),
/// once decided. `Ok(None)`: not decided yet (no file, or no such key); the window then decides once, from what an
/// earlier version left (#313). A file that cannot be read or is not a JSON object is an error, never "not decided",
/// so a guess cannot replace a choice that is saved but unreadable right now. A value that is not a list of names
/// is no choice (nothing written by Shifu looks like that) and reads as not decided.
pub fn shown_roles() -> Result<Option<Vec<String>>, String> {
    shown_roles_in(&settings_path())
}

fn shown_roles_in(path: &std::path::Path) -> Result<Option<Vec<String>>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("reading {} failed: {e}", path.display())),
    };
    let settings = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        Ok(_) => return Err(format!("{} is not a JSON object", path.display())),
        Err(e) => return Err(format!("{} is not valid JSON ({e})", path.display())),
    };
    let Some(list) = settings.get("shown_roles").and_then(Value::as_array) else { return Ok(None) };
    Ok(list.iter().map(|v| v.as_str().map(str::to_string)).collect())
}

pub fn save_shown_roles(roles: &[String]) -> Result<(), String> {
    save_setting_in(&settings_path(), "shown_roles", json!(roles))
}

/// The settings key for "Show Team mode and the daily analysis" (Appearance).
const SHOW_TEAM_DAILY: &str = "show_team_daily";

/// Whether the app offers Team mode and 每日分析 in this run; asked once, at its start. Nothing stored yet: on when either
/// is in use (a task in Team mode, new tasks starting in it, 每日分析 in 我的 Bot), and saved; after that only the checkbox
/// changes it. A settings file that cannot be read stays as it is and counts as off. A task list that cannot be read,
/// with nothing else in use, counts as off too, but nothing is saved: the next start decides.
pub fn settle_show_team_daily(cfg: &crate::app_session::Config) -> bool {
    let mut on = false;
    // The permission choice comes before any write that may be the home's first.
    let saved = settle_permissions_before_write(&cfg.home).and_then(|()| edit_settings_in(&cfg.home.join("settings.json"), |settings| {
        let stored = settings.get(SHOW_TEAM_DAILY).and_then(Value::as_bool);
        let team_default = crate::taskmode::is_team_mode(settings.get(TASK_MODE).and_then(Value::as_str));
        let daily = settings.get("shown_roles").and_then(Value::as_array).is_some_and(|roles| roles.contains(&json!("daily")));
        let team_task = || crate::taskfile::read(cfg).ok().map(|file| file.iter().flat_map(|f| &f.tasks).any(|t| t.is_team()));
        if let Some(decided) = stored.or_else(|| (team_default || daily).then_some(true)).or_else(team_task) {
            on = decided;
            settings.insert(SHOW_TEAM_DAILY.into(), json!(on));
        }
    }));
    if let Err(e) = saved { eprintln!("shifu: whether to show Team mode and the daily analysis was not saved: {e}"); }
    on
}

pub fn save_show_team_daily(on: bool) -> Result<(), String> {
    save_setting_in(&settings_path(), SHOW_TEAM_DAILY, json!(on))
}

/// Sets one key of settings.json, keeping the others.
pub(crate) fn save_setting_in(path: &std::path::Path, key: &str, value: Value) -> Result<(), String> {
    edit_settings_in(path, |settings| {
        settings.insert(key.to_string(), value);
    })
}

/// Takes one key out of settings.json, keeping the others; nothing to do when it is not there.
pub(crate) fn remove_setting_in(path: &std::path::Path, key: &str) -> Result<(), String> {
    edit_settings_in(path, |settings| {
        settings.remove(key);
    })
}

/// Every change to settings.json goes through here: the app's menu, the permission question, the first-run guide
/// and the CLI may write it at the same moment from different processes, and each rewrites the whole file, so the
/// read, the edit and the replacement happen under one lock (`.settings.lock` beside it, hidden so it does not
/// count as an earlier version's use in `used_before`). Only a missing file counts as empty: a file that cannot be
/// read, is not JSON or is not an object is left as it is and the error is returned, so a change never wipes the
/// person's other settings. Nothing is written when nothing changed.
fn edit_settings_in(path: &std::path::Path, edit: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Result<(), String> {
    let dir = path.parent().ok_or_else(|| format!("{} has no folder", path.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("create {} failed: {e}", dir.display()))?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(".settings.lock"))
        .map_err(|e| format!("opening the lock of {} failed: {e}", path.display()))?;
    lock.lock().map_err(|e| format!("locking {} failed: {e}", path.display()))?;
    let mut settings = match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => map,
            Ok(_) => return Err(format!("{} is not a JSON object; left unchanged", path.display())),
            Err(e) => return Err(format!("{} is not valid JSON ({e}); left unchanged", path.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(e) => return Err(format!("reading {} failed ({e}); left unchanged", path.display())),
    };
    let before = settings.clone();
    edit(&mut settings);
    if settings == before {
        return Ok(());
    }
    let text = serde_json::to_string_pretty(&Value::Object(settings)).map_err(|e| e.to_string())?;
    crate::app_session::write_atomic(path, &text)
}

/// Shifu's status plugin for opencode and extension for Pi; `status_script` puts the shifu path in.
pub const OPENCODE_PLUGIN: &str = include_str!("../integrations/opencode/shifu-status.js");
pub const PI_EXTENSION: &str = include_str!("../integrations/pi/shifu-status.mjs");

/// `template` with `"__SHIFU_BIN__"` replaced by `shifu` as a JavaScript string.
pub fn status_script(template: &str, shifu: &str) -> String {
    let literal = serde_json::to_string(shifu).unwrap_or_else(|_| "\"shifu\"".into());
    template.replace("\"__SHIFU_BIN__\"", &literal)
}

/// The `OPENCODE_CONFIG_CONTENT` that adds Shifu's status plugin. opencode loads it after the user's global and
/// project configs and merges it in (its `plugin` list is appended to theirs), so nothing of theirs is replaced or
/// written. Absolute paths are taken as local plugin files.
pub fn opencode_config_content(plugin: &str) -> String {
    json!({ "plugin": [plugin] }).to_string()
}

/// The words a row's hook style puts after the program. `hook_file` is what `write_claude_hooks` returned.
fn hook_words(spec: &AgentSpec, shifu: &str, hook_file: &str, perms: Permissions) -> Vec<String> {
    match spec.hooks {
        Hooks::ClaudeSettings => vec!["--settings".to_string(), sh_quote(hook_file)],
        Hooks::Codex => codex_flags(shifu, perms),
        Hooks::PiExtension => vec!["--extension".to_string(), sh_quote(hook_file)],
        Hooks::KimiConfig | Hooks::AntigravityHooksJson | Hooks::OpencodePlugin | Hooks::None => Vec::new(),
    }
}

/// `NAME='value'` words before the program: opencode's plugin, and any environment the permission choice sets.
fn env_words(spec: &AgentSpec, hook_file: &str, perms: Permissions) -> Vec<String> {
    let mut words = Vec::new();
    if spec.hooks == Hooks::OpencodePlugin {
        words.push(format!("OPENCODE_CONFIG_CONTENT={}", sh_quote(&opencode_config_content(hook_file))));
    }
    if perms == Permissions::Bypass {
        words.extend(spec.bypass_env.iter().map(|(name, value)| format!("{name}={}", sh_quote(value))));
    }
    words
}

fn permission_words(spec: &AgentSpec, perms: Permissions) -> impl Iterator<Item = String> {
    let args = if perms == Permissions::Bypass { spec.bypass_args } else { spec.own_args };
    args.iter().map(|a| sh_word(a))
}

pub const EXEC_CODEX: &str = "_exec-codex";

/// tmux forks from its existing server. Run the macOS limit adjustment in the new
/// pane, after shell startup, with the same arguments for fresh and resumed Codex.
fn program(kind: Kind, command: &str, shifu: &str) -> String {
    if cfg!(target_os = "macos") && kind == Kind::Codex && command == "codex" {
        format!("{} {EXEC_CODEX}", sh_quote(shifu))
    } else {
        sh_quote(command)
    }
}

/// 交给 tmux（再交给 shell）的完整启动命令。各家的参数来自 `agents_spec::AGENTS`；Codex 自己拼（见 `codex_flags`）。
/// `claude_settings` is the file `write_claude_hooks` wrote for this kind: Claude's settings, the Pi extension,
/// the opencode plugin (Kimi and Antigravity take none on the command line).
pub fn agent_command(kind: Kind, command: &str, shifu: &str, claude_settings: &str, extra: &[String], perms: Permissions) -> String {
    agent_command_with(kind, command, shifu, claude_settings, extra, perms, None)
}

/// What a launch of `command` (recorded as `kind`) starts. `agent_command_with` builds its command line from this,
/// and `shifu new` checks the same program is there before it starts anything (`commands::missing_agent`).
pub enum Launched {
    /// `terminal`: the user's login shell.
    Shell,
    /// A table row: its `commands[0]`, or for `Launch::Shifu` rows Shifu's own launcher (`shifu stepfun`, `shifu qwen`).
    Table(&'static AgentSpec),
    /// A plain agent: its table row's program, an agents.json entry's command and args, or the command as given.
    Plain(String, Vec<String>),
}

pub fn launched(kind: Kind, command: &str, users: Option<&[crate::user_agents::UserAgent]>) -> Launched {
    match agents_spec::of_kind(kind) {
        Some(spec) => Launched::Table(spec),
        None if command == "terminal" => Launched::Shell,
        None => {
            let (program, own) = match users {
                Some(users) => agents_spec::plain_launch_with(command, users),
                None => agents_spec::plain_launch(command),
            };
            Launched::Plain(program, own)
        }
    }
}

/// `agent_command` with the user's agents (`<SHIFU_HOME>/agents.json`) already read: a launch that checked `command`
/// against that list resolves it from the same list, so an entry removed in between cannot turn its id into a
/// program name. `None` reads the file now.
pub fn agent_command_with(
    kind: Kind,
    command: &str,
    shifu: &str,
    claude_settings: &str,
    extra: &[String],
    perms: Permissions,
    users: Option<&[crate::user_agents::UserAgent]>,
) -> String {
    let spec = match launched(kind, command, users) {
        Launched::Table(spec) => spec,
        Launched::Shell => {
            let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
            return format!("{} -l", sh_quote(&shell));
        }
        Launched::Plain(program, own) => {
            let mut words = vec![sh_quote(&program)];
            words.extend(own.iter().chain(extra).map(|a| sh_quote(a)));
            return words.join(" ");
        }
    };
    let mut words = env_words(spec, claude_settings, perms);
    match spec.launch {
        // The launcher (`shifu stepfun`, `shifu qwen`) sets up the runtime and its hooks.
        Launch::Shifu => words.extend([sh_quote(shifu), spec.id.to_string()]),
        Launch::Direct | Launch::Bespoke => {
            words.push(program(kind, spec.commands[0], shifu));
            words.extend(hook_words(spec, shifu, claude_settings, perms));
        }
    }
    // Codex's no-approval flag comes after its hook overrides, inside `codex_flags`.
    if spec.hooks != Hooks::Codex {
        words.extend(permission_words(spec, perms));
    }
    words.extend(extra.iter().map(|a| sh_quote(a)));
    words.join(" ")
}

/// 选的模型和思考档位换成各家命令行的参数（未加引号，交给 `agent_command` 的 extra 或 `resume_command`）。
/// 没选就不加，用命令行自己的默认。Kimi Code takes no effort on the command line (only /model inside it).
pub fn model_flags(kind: Kind, model: Option<&str>, effort: Option<&str>) -> Vec<String> {
    let Some(spec) = agents_spec::of_kind(kind) else { return Vec::new() };
    let mut words = Vec::new();
    if let Some(m) = model {
        words.extend(agents_spec::fill(spec.model_args, "model", m));
    }
    if let Some(e) = effort {
        words.extend(agents_spec::fill(spec.effort_args, "effort", e));
    }
    words
}

/// 恢复已退出的会话：按 `agents_spec` 的 `resume_by_id`（如 Claude `--resume <id>`、Kimi/Pi/opencode `--session <id>`），
/// 没有 id 用 `resume_latest`（`--continue`；空的就重新开）。Codex 用 `resume` 子命令（没有 id 用 `--last`），
/// 其他命令原样重开。`pick` 是 `model_flags` 的结果，恢复时照原样再带上。
pub fn resume_command(
    kind: Kind,
    command: &str,
    shifu: &str,
    claude_settings: &str,
    session_id: Option<&str>,
    pick: &[String],
    perms: Permissions,
) -> String {
    let Some(spec) = agents_spec::of_kind(kind) else {
        return agent_command(kind, command, shifu, claude_settings, &[], perms);
    };
    if kind == Kind::Codex {
        let mut words = vec![program(kind, command, shifu), sh_quote("resume")];
        words.extend(codex_flags(shifu, perms));
        words.extend(pick.iter().map(|w| sh_quote(w)));
        words.push(sh_quote(session_id.unwrap_or("--last")));
        return words.join(" ");
    }
    let mut extra = pick.to_vec();
    match session_id {
        Some(id) => extra.extend(agents_spec::fill(spec.resume_by_id, "id", id)),
        None => extra.extend(spec.resume_latest.iter().map(|w| w.to_string())),
    }
    agent_command(kind, command, shifu, claude_settings, &extra, perms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_settings_start_every_agent_without_its_no_approval_flag() {
        let own = Permissions::Own;
        assert_eq!(agent_command(Kind::Claude, "claude", "/s", "/h/claude-hooks.json", &[], own), "'claude' --settings '/h/claude-hooks.json'");
        assert_eq!(agent_command(Kind::CodeBuddy, "codebuddy", "/s", "/h/c.json", &[], own), "'codebuddy' --settings '/h/c.json'");
        assert_eq!(agent_command(Kind::Kimi, "kimi", "/s", "", &[], own), "'kimi'");
        let codex = agent_command(Kind::Codex, "codex", "/s", "", &[], own);
        assert!(codex.contains("hooks.Stop") && !codex.contains("--dangerously"), "{codex}");
        let resumed = resume_command(Kind::Codex, "codex", "/s", "", Some("id-1"), &[], own);
        assert!(resumed.ends_with("'id-1'") && !resumed.contains("--dangerously"), "{resumed}");
        assert_eq!(resume_command(Kind::Claude, "claude", "/s", "/h.json", None, &[], own), "'claude' --settings '/h.json' '--continue'");
        assert_eq!(agent_command(Kind::Qwen, "qwen", "/s", "", &[], own), "'/s' qwen --approval-mode default");
        assert_eq!(agent_command(Kind::Qwen, "qwen", "/s", "", &[], Permissions::Bypass), "'/s' qwen");
    }

    #[test]
    fn opencode_gets_its_plugin_through_the_environment_and_bypass_through_auto() {
        let plugin = "/h/.shifu/opencode/shifu-status.js";
        let content = r#"OPENCODE_CONFIG_CONTENT='{"plugin":["/h/.shifu/opencode/shifu-status.js"]}'"#;
        let pick = model_flags(Kind::OpenCode, Some("anthropic/claude-sonnet-5"), Some("high"));
        assert_eq!(pick, ["-m", "anthropic/claude-sonnet-5"]);
        let bypass = agent_command(Kind::OpenCode, "opencode", "/s", plugin, &pick, Permissions::Bypass);
        // --auto approves everything the user has not explicitly denied; their `deny` rules still hold.
        assert_eq!(bypass, format!("{content} 'opencode' --auto '-m' 'anthropic/claude-sonnet-5'"));
        let own = agent_command(Kind::OpenCode, "opencode", "/s", plugin, &[], Permissions::Own);
        assert_eq!(own, format!("{content} 'opencode'"));
        let by_id = resume_command(Kind::OpenCode, "opencode", "/s", plugin, Some("ses_9"), &pick, Permissions::Own);
        assert_eq!(by_id, format!("{content} 'opencode' '-m' 'anthropic/claude-sonnet-5' '--session' 'ses_9'"));
        let latest = resume_command(Kind::OpenCode, "opencode", "/s", plugin, None, &[], Permissions::Own);
        assert_eq!(latest, format!("{content} 'opencode' '--continue'"));
        assert_eq!(Kind::of_command("opencode"), Kind::OpenCode);
        // A path with a quote or space survives JSON and the shell.
        let odd = opencode_config_content("/a b/it's.js");
        assert_eq!(serde_json::from_str::<Value>(&odd).unwrap()["plugin"][0], "/a b/it's.js");
    }

    #[test]
    fn pi_runs_the_users_pi_with_shifus_extension_and_ignores_the_permission_switch() {
        let ext = "/h/.shifu/pi/shifu-status.mjs";
        let pick = model_flags(Kind::Pi, Some("anthropic/claude-sonnet-5"), Some("high"));
        assert_eq!(pick, ["--model", "anthropic/claude-sonnet-5", "--thinking", "high"]);
        let bypass = agent_command(Kind::Pi, "pi", "/s", ext, &pick, Permissions::Bypass);
        assert_eq!(bypass, "'pi' --extension '/h/.shifu/pi/shifu-status.mjs' '--model' 'anthropic/claude-sonnet-5' '--thinking' 'high'");
        assert_eq!(agent_command(Kind::Pi, "pi", "/s", ext, &pick, Permissions::Own), bypass);
        assert!(!bypass.contains("PI_CODING_AGENT_DIR") && !bypass.contains("--no-extensions"));
        let file = "/Users/x/.pi/agent/sessions/--w--/2026 a.jsonl";
        assert_eq!(resume_command(Kind::Pi, "pi", "/s", ext, Some(file), &[], Permissions::Bypass),
            format!("'pi' --extension '{ext}' '--session' '{file}'"));
        assert_eq!(resume_command(Kind::Pi, "pi", "/s", ext, None, &[], Permissions::Own), format!("'pi' --extension '{ext}' '--continue'"));
        assert_eq!(Kind::of_command("pi"), Kind::Pi);
    }

    #[test]
    fn status_scripts_get_this_shifu_as_a_javascript_string() {
        for template in [OPENCODE_PLUGIN, PI_EXTENSION] {
            let script = status_script(template, "/a \"b\"/shifu");
            assert!(script.contains(r#"const SHIFU = "/a \"b\"/shifu";"#), "{script}");
            assert!(!script.contains("__SHIFU_BIN__"));
            assert!(script.contains("SHIFU_ID") && script.contains("SHIFU_STATUS_OWNER"));
        }
        assert!(OPENCODE_PLUGIN.contains(r#"["hook", "opencode", event]"#));
        assert!(PI_EXTENSION.contains(r#"["hook", "pi", event]"#));
    }

    #[test]
    fn the_table_keeps_the_codex_bypass_flag_it_documents() {
        assert_eq!(agents_spec::of_kind(Kind::Codex).unwrap().bypass_args, [CODEX_BYPASS]);
        assert_eq!(resume_command(Kind::Antigravity, "agy", "/s", "", None, &[], Permissions::Bypass), "SHIFU_ANTIGRAVITY_BYPASS='1' 'agy'");
        assert_eq!(resume_command(Kind::Antigravity, "agy", "/s", "", None, &[], Permissions::Own), "'agy'");
        assert_eq!(resume_command(Kind::Antigravity, "antigravity", "/s", "", Some("c-1"), &[], Permissions::Bypass), "SHIFU_ANTIGRAVITY_BYPASS='1' 'agy' '--conversation' 'c-1'");
        assert_eq!(resume_command(Kind::Qwen, "qwen", "/s", "", None, &[], Permissions::Bypass), "'/s' qwen");
        assert_eq!(resume_command(Kind::Qwen, "qwen", "/s", "", Some("q1"), &[], Permissions::Own), "'/s' qwen --approval-mode default '--resume' 'q1'");
        assert!(agent_command(Kind::Other, "terminal", "/s", "", &[], Permissions::Bypass).ends_with(" -l"));
    }

    fn temp_home(tag: &str) -> std::path::PathBuf {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-perms-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn settings(home: &std::path::Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap()).unwrap()
    }

    #[test]
    fn a_fresh_install_is_asked_and_starts_with_own_until_it_answers() {
        for (tag, prepare) in [("missing", None), ("empty", Some(&[][..])), ("hidden", Some(&[".DS_Store"][..])), ("cli", Some(&["app"][..])),
            ("shared", Some(&["app", "app-dev", "backups", "browser", "computer", "qwen", "remote", "runtime", "signing", "web"][..]))] {
            let home = temp_home(tag);
            if let Some(entries) = prepare {
                std::fs::create_dir_all(&home).unwrap();
                for e in entries {
                    std::fs::create_dir_all(home.join(e)).unwrap();
                }
            }
            assert_eq!(settle_permissions_in(&home), None, "{tag}");
            assert_eq!(settings(&home), json!({"permissions_ask": true}), "{tag}");
            // Later writes (guide_done, the shell PATH cache, agent records) do not turn it into an old home.
            save_setting_in(&home.join("settings.json"), "guide_done", json!(true)).unwrap();
            std::fs::create_dir_all(home.join("agents")).unwrap();
            std::fs::write(home.join("shell-path"), "/bin").unwrap();
            assert_eq!(settle_permissions_in(&home), None, "{tag}");
            assert_eq!(settle_permissions_in(&home).unwrap_or_default(), Permissions::Own, "{tag}");
            // Answering saves the choice and drops the marker, keeping the other settings.
            save_permissions_in(&home.join("settings.json"), Permissions::Bypass).unwrap();
            assert_eq!(settle_permissions_in(&home), Some(Permissions::Bypass), "{tag}");
            assert_eq!(settings(&home), json!({"guide_done": true, "agent_permissions": "bypass"}), "{tag}");
            std::fs::remove_dir_all(&home).unwrap();
        }
    }

    #[test]
    fn a_home_used_by_an_earlier_version_keeps_bypass_without_asking() {
        for (tag, file) in [("agents", "agents/claude-x.json"), ("hooks", "claude-hooks.json"), ("cache", "shell-path"), ("tasks", "tasks.json")] {
            let home = temp_home(tag);
            std::fs::create_dir_all(home.join(file).parent().unwrap()).unwrap();
            std::fs::write(home.join(file), "{}").unwrap();
            assert_eq!(settle_permissions_in(&home), Some(Permissions::Bypass), "{tag}");
            assert_eq!(settings(&home)["agent_permissions"], json!("bypass"), "{tag}");
            assert!(settings(&home).get("permissions_ask").is_none(), "{tag}");
            // Saved now, so emptying the home later does not change it.
            std::fs::remove_dir_all(home.join("agents")).ok();
            for file in USED { std::fs::remove_file(home.join(file)).ok(); }
            assert_eq!(settle_permissions_in(&home), Some(Permissions::Bypass), "{tag}");
            std::fs::remove_dir_all(&home).unwrap();
        }
    }

    #[test]
    fn settings_written_by_hand_and_the_record_lock_are_no_permission_to_skip_approvals() {
        let home = temp_home("by-hand");
        std::fs::create_dir_all(home.join("agents")).unwrap();
        std::fs::write(home.join("agents/.lock"), "").unwrap();
        std::fs::write(home.join("settings.json"), r#"{"computer_foreground": "never"}"#).unwrap();
        assert_eq!(settle_permissions_in(&home), None);
        assert_eq!(settings(&home), json!({"computer_foreground": "never", "permissions_ask": true}));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn an_earlier_use_of_the_terminal_edition_does_not_overrule_the_app_s_choice() {
        for (app, expected) in [
            (Some(r#"{"agent_permissions": "own"}"#), None),
            (Some(r#"{"permissions_ask": true}"#), None),
            (Some("not json"), None),
            (Some(r#"{"agent_permissions": "bypass"}"#), Some(Permissions::Bypass)),
            (None, Some(Permissions::Bypass)),
        ] {
            let home = temp_home("beside-app");
            std::fs::create_dir_all(home.join("agents")).unwrap();
            std::fs::write(home.join("agents/claude-x.json"), "{}").unwrap();
            std::fs::create_dir_all(home.join("app")).unwrap();
            let file = home.join("app/settings.json");
            if let Some(text) = app { std::fs::write(&file, text).unwrap(); }
            assert_eq!(permissions_readonly(&home), expected.unwrap_or_default(), "{app:?}");
            assert_eq!(settle_permissions_in(&home), expected, "{app:?}");
            assert_eq!(settle_permissions_in(&home), expected, "{app:?} the second time");
            assert_eq!(std::fs::read_to_string(&file).ok().as_deref(), app, "the app's own file is left alone");
            // A choice saved for the terminal edition itself still wins.
            save_permissions_in(&home.join("settings.json"), Permissions::Bypass).unwrap();
            assert_eq!(settle_permissions_in(&home), Some(Permissions::Bypass), "{app:?}");
            std::fs::remove_dir_all(&home).unwrap();
        }
        // An app folder that cannot be looked at may hold a choice to ask.
        use std::os::unix::fs::PermissionsExt;
        let home = temp_home("closed-app");
        std::fs::create_dir_all(home.join("agents")).unwrap();
        std::fs::write(home.join("agents/claude-x.json"), "{}").unwrap();
        std::fs::create_dir_all(home.join("app")).unwrap();
        std::fs::set_permissions(home.join("app"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let closed = std::fs::read_dir(home.join("app")).is_err();
        let choice = settle_permissions_in(&home);
        std::fs::set_permissions(home.join("app"), std::fs::Permissions::from_mode(0o700)).unwrap();
        if closed { assert_eq!(choice, None); }
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_saved_choice_wins_and_an_unreadable_file_is_left_alone() {
        let home = temp_home("saved");
        std::fs::create_dir_all(&home).unwrap();
        let path = home.join("settings.json");
        std::fs::write(&path, r#"{"other": 1, "agent_permissions": "own"}"#).unwrap();
        assert_eq!(settle_permissions_in(&home), Some(Permissions::Own));
        save_permissions_in(&path, Permissions::Bypass).unwrap();
        assert_eq!(settings(&home), json!({"other": 1, "agent_permissions": "bypass"}));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_damaged_or_unknown_setting_starts_agents_with_their_own_prompts() {
        use std::os::unix::fs::PermissionsExt;
        let home = temp_home("damaged");
        std::fs::create_dir_all(home.join("agents")).unwrap();
        let path = home.join("settings.json");
        for text in ["not json", "", r#"{"agent_permissions": "bypass""#, "[]", "null",
            r#"{"agent_permissions": "yolo"}"#, r#"{"agent_permissions": true}"#, r#"{"agent_permissions": null}"#] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(settle_permissions_in(&home), Some(Permissions::Own), "{text:?}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{text:?} is left as it was");
        }
        // Present but unreadable (not a permission to read, or not a file).
        std::fs::write(&path, r#"{"agent_permissions": "bypass"}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read_to_string(&path).is_err() {
            assert_eq!(settle_permissions_in(&home), Some(Permissions::Own));
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(settle_permissions_in(&home), Some(Permissions::Own));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_never_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let home = temp_home("unreadable-write");
        std::fs::create_dir_all(&home).unwrap();
        let path = home.join("settings.json");
        type Writer<'a> = &'a dyn Fn() -> Result<(), String>;
        let writers: [(&str, Writer); 5] = [
            ("language en", &|| crate::lang::save_choice(&home, crate::lang::Choice::English)),
            ("language follows the Mac", &|| crate::lang::save_choice(&home, crate::lang::Choice::Mac)),
            ("permissions", &|| save_permissions_in(&path, Permissions::Bypass)),
            ("guide_done", &|| save_setting_in(&path, "guide_done", json!(true))),
            ("remove", &|| remove_setting_in(&path, ASK_KEY)),
        ];
        for text in ["not json", "", "[]", "null", r#"{"agent_permissions": "own""#] {
            for (name, write) in &writers {
                std::fs::write(&path, text).unwrap();
                assert!(write().is_err(), "{name} on {text:?} reports the error");
                assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{name} leaves {text:?} as it was");
            }
        }
        let valid = r#"{"agent_permissions": "own", "permissions_ask": true}"#;
        for (name, write) in &writers {
            std::fs::write(&path, valid).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o200)).unwrap();
            let unreadable = std::fs::read_to_string(&path).is_err();
            let result = write();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            if unreadable {
                assert!(result.is_err(), "{name} on a write-only file reports the error");
                assert_eq!(std::fs::read_to_string(&path).unwrap(), valid, "{name} keeps a write-only file");
            }
        }
        std::fs::remove_file(&path).unwrap();
        save_setting_in(&path, "guide_done", json!(true)).expect("a missing file counts as empty");
        assert_eq!(settings(&home), json!({"guide_done": true}));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn writers_running_at_once_keep_each_other_s_changes() {
        let home = temp_home("concurrent");
        std::fs::create_dir_all(&home).unwrap();
        let path = home.join("settings.json");
        for round in 0..60 {
            std::fs::write(&path, r#"{"other": 1}"#).unwrap();
            let start = std::sync::Barrier::new(3);
            std::thread::scope(|s| {
                s.spawn(|| { start.wait(); crate::lang::save_choice(&home, crate::lang::Choice::English).unwrap() });
                s.spawn(|| { start.wait(); save_permissions_in(&path, Permissions::Bypass).unwrap() });
                s.spawn(|| { start.wait(); save_setting_in(&path, "guide_done", json!(true)).unwrap() });
            });
            assert_eq!(settings(&home), json!({"other": 1, "language": "en", "agent_permissions": "bypass", "guide_done": true}), "round {round}");
        }
        std::fs::remove_file(&path).unwrap();
        assert!(home.join(".settings.lock").is_file());
        assert!(!used_before(&home), "the hidden lock file does not count as an earlier version's use");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn guide_done_is_kept_beside_the_permission_choice() {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-guide-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert!(!guide_done_in(&path));
        save_permissions_in(&path, Permissions::Own).unwrap();
        assert!(!guide_done_in(&path));
        save_setting_in(&path, "guide_done", json!(true)).unwrap();
        assert!(guide_done_in(&path));
        assert_eq!(settle_permissions_in(&dir), Some(Permissions::Own));
        std::fs::write(&path, r#"{"guide_done": "yes"}"#).unwrap();
        assert!(!guide_done_in(&path));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn team_intro_seen_and_the_default_mode_are_their_own_settings() {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-team-mode-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert!(!flag_in(&path, TEAM_INTRO_SEEN), "no file");
        assert!(!team_by_default_in(&path), "no file: Simple");
        save_setting_in(&path, "guide_done", json!(true)).unwrap();
        assert!(!flag_in(&path, TEAM_INTRO_SEEN), "finishing the guide is not seeing the Team mode pop-up");
        save_setting_in(&path, TEAM_INTRO_SEEN, json!(true)).unwrap();
        assert!(flag_in(&path, TEAM_INTRO_SEEN));
        save_setting_in(&path, TASK_MODE, json!("team")).unwrap();
        assert!(team_by_default_in(&path));
        save_setting_in(&path, TASK_MODE, json!("simple")).unwrap();
        assert!(!team_by_default_in(&path));
        assert!(guide_done_in(&path) && flag_in(&path, TEAM_INTRO_SEEN), "the other settings stay");
        std::fs::write(&path, r#"{"team_intro_seen": 1, "task_mode": true}"#).unwrap();
        assert!(!flag_in(&path, TEAM_INTRO_SEEN), "only true counts");
        assert_eq!(team_intro_seen_in(&path), Ok(false));
        std::fs::write(&path, "{ not json").unwrap();
        assert!(team_intro_seen_in(&path).is_err(), "unreadable is not unseen");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(team_intro_seen_in(&path), Ok(false), "no file: not seen");
        assert!(!team_by_default_in(&path), "only \"team\" is Team");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn shown_roles_are_undecided_until_saved_and_an_empty_choice_stays_empty() {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-roles-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert_eq!(shown_roles_in(&path), Ok(None), "no file");
        save_setting_in(&path, "guide_done", json!(true)).unwrap();
        assert_eq!(shown_roles_in(&path), Ok(None), "not decided yet");
        save_setting_in(&path, "shown_roles", json!([])).unwrap();
        assert_eq!(shown_roles_in(&path), Ok(Some(vec![])), "a new user's empty 我的 Bot is a decision");
        save_setting_in(&path, "shown_roles", json!(["pm", "daily"])).unwrap();
        assert_eq!(shown_roles_in(&path), Ok(Some(vec!["pm".to_string(), "daily".to_string()])));
        assert!(guide_done_in(&path), "the other settings stay");
        for bad in [json!("pm"), json!([1]), json!(null), json!({"pm": true})] {
            save_setting_in(&path, "shown_roles", bad.clone()).unwrap();
            assert_eq!(shown_roles_in(&path), Ok(None), "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_an_error_not_an_undecided_choice() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_common::test_dir::root().join(format!("shifu-roles-unreadable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        for text in ["not json", "[]", r#"{"shown_roles": []"#] {
            std::fs::write(&path, text).unwrap();
            assert!(shown_roles_in(&path).is_err(), "{text:?}");
        }
        std::fs::write(&path, r#"{"shown_roles": []}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o200)).unwrap();
        let unreadable = std::fs::read_to_string(&path).is_err();
        let read = shown_roles_in(&path);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        if unreadable { assert!(read.is_err()); }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn app_config(home: &std::path::Path) -> crate::app_session::Config {
        crate::app_session::Config { home: home.to_path_buf(), socket: "test".into(), shifu_bin: "/test/shifu".into(), user_statusline: None }
    }

    /// A home that holds these files, asked whether to show Team mode and the daily analysis, and what it then stores.
    fn decided(tag: &str, settings_json: Option<&str>, tasks_json: Option<&str>) -> (bool, Value) {
        let home = temp_home(tag);
        std::fs::create_dir_all(&home).unwrap();
        if let Some(text) = settings_json { std::fs::write(home.join("settings.json"), text).unwrap(); }
        if let Some(text) = tasks_json { std::fs::write(home.join("tasks.json"), text.replace("HOME", home.to_str().unwrap())).unwrap(); }
        let on = settle_show_team_daily(&app_config(&home));
        assert_eq!(settle_show_team_daily(&app_config(&home)), on, "{tag}: the same at the next start");
        let stored = settings(&home)[SHOW_TEAM_DAILY].clone();
        std::fs::remove_dir_all(&home).unwrap();
        (on, stored)
    }

    fn task_list(modes: &[(&str, &str)]) -> String {
        let tasks: Vec<Value> = modes.iter().enumerate()
            .map(|(i, (project, mode))| json!({"id": format!("t-{i}"), "project": project, "name": "t", "created_at": 1, "mode": mode})).collect();
        json!({ "tasks": tasks }).to_string()
    }

    #[test]
    fn team_mode_and_the_daily_analysis_show_at_first_only_where_either_is_in_use() {
        let simple = task_list(&[("/w/a", "simple"), ("/w/b", "Team")]);
        // A pinned role's own folder is never Team, whatever is stored for it (`crate::taskmode`).
        let role = task_list(&[("HOME/daily", "team"), ("/w/a", "simple")]);
        for (tag, settings_json, tasks_json) in [
            ("unused-empty", None, None),
            ("unused-settings", Some(r#"{"guide_done": true, "task_mode": "simple", "shown_roles": ["pm"], "team_intro_seen": true}"#), None),
            ("unused-tasks", Some(r#"{"shown_roles": []}"#), Some(simple.as_str())),
            ("unused-role", None, Some(role.as_str())),
            ("unused-odd", Some(r#"{"task_mode": true, "shown_roles": "daily", "show_team_daily": "yes"}"#), Some("{}")),
        ] {
            assert_eq!(decided(tag, settings_json, tasks_json), (false, json!(false)), "{tag}");
        }
        let one = task_list(&[("/w/a", "simple"), ("/w/b", "team")]);
        for (tag, settings_json, tasks_json) in [
            ("used-task", None, Some(one.as_str())),
            ("used-default", Some(r#"{"task_mode": "team"}"#), None),
            ("used-daily", Some(r#"{"shown_roles": ["pm", "daily"]}"#), Some(simple.as_str())),
        ] {
            assert_eq!(decided(tag, settings_json, tasks_json), (true, json!(true)), "{tag}");
        }
        // Once stored, the choice wins over what is in use, both ways.
        assert_eq!(decided("stored-off", Some(r#"{"show_team_daily": false, "task_mode": "team", "shown_roles": ["daily"]}"#), Some(&one)), (false, json!(false)));
        assert_eq!(decided("stored-on", Some(r#"{"show_team_daily": true}"#), Some(&simple)), (true, json!(true)));
    }

    #[test]
    fn showing_team_mode_and_the_daily_analysis_is_decided_once_and_keeps_the_other_settings() {
        let home = temp_home("show-once");
        let (cfg, path) = (app_config(&home), home.join("settings.json"));
        // The very first write into a fresh home: it stays one that is asked how agents may act.
        assert!(!settle_show_team_daily(&cfg));
        assert_eq!(settings(&home), json!({"permissions_ask": true, "show_team_daily": false}));
        assert_eq!(settle_permissions_in(&home), None);
        // Put into use later: only the checkbox changes the answer.
        save_setting_in(&path, TASK_MODE, json!("team")).unwrap();
        assert!(!settle_show_team_daily(&cfg));
        save_setting_in(&path, SHOW_TEAM_DAILY, json!(true)).unwrap();
        save_setting_in(&path, TASK_MODE, json!("simple")).unwrap();
        assert!(settle_show_team_daily(&cfg));
        assert_eq!(settings(&home), json!({"permissions_ask": true, "show_team_daily": true, "task_mode": "simple"}));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn what_cannot_be_read_hides_team_mode_and_the_daily_analysis_for_this_run_and_is_not_written_over() {
        use std::os::unix::fs::PermissionsExt;
        let home = temp_home("show-unreadable");
        std::fs::create_dir_all(&home).unwrap();
        let (cfg, path) = (app_config(&home), home.join("settings.json"));
        std::fs::write(home.join("tasks.json"), task_list(&[("/w/a", "team")])).unwrap();
        for text in ["not json", "", "[]", "null", r#"{"show_team_daily": true"#] {
            std::fs::write(&path, text).unwrap();
            assert!(!settle_show_team_daily(&cfg), "{text:?}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{text:?} is left as it was");
        }
        let valid = r#"{"show_team_daily": true}"#;
        std::fs::write(&path, valid).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o200)).unwrap();
        let unreadable = std::fs::read_to_string(&path).is_err();
        let on = settle_show_team_daily(&cfg);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        if unreadable { assert!(!on); }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), valid);
        assert!(settle_show_team_daily(&cfg), "readable again: as stored");

        // A task list that cannot be read says nothing about Team mode: no answer is saved, and the next start decides.
        std::fs::write(&path, r#"{"agent_permissions": "own"}"#).unwrap();
        std::fs::write(home.join("tasks.json"), "{ not json").unwrap();
        assert!(!settle_show_team_daily(&cfg));
        assert_eq!(settings(&home), json!({"agent_permissions": "own"}));
        std::fs::write(home.join("tasks.json"), task_list(&[("/w/a", "team")])).unwrap();
        assert!(settle_show_team_daily(&cfg));
        // Something else in use answers without it.
        std::fs::write(&path, r#"{"agent_permissions": "own", "shown_roles": ["daily"]}"#).unwrap();
        std::fs::write(home.join("tasks.json"), "{ not json").unwrap();
        assert!(settle_show_team_daily(&cfg));
        assert_eq!(settings(&home)[SHOW_TEAM_DAILY], json!(true));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn stepfun_uses_the_shifu_launcher_and_resumes_the_exact_session() {
        assert_eq!(Kind::of_command("stepfun"), Kind::StepFun);
        let pick = model_flags(Kind::StepFun, Some("step-5-preview"), Some("high"));
        assert_eq!(pick, ["--model", "step-5-preview"]);
        assert_eq!(agent_command(Kind::StepFun, "stepfun", "/a path/shifu", "", &pick, Permissions::Bypass),
            "'/a path/shifu' stepfun '--model' 'step-5-preview'");
        assert_eq!(resume_command(Kind::StepFun, "stepfun", "/shifu", "", Some("/sessions/one task.jsonl"), &pick, Permissions::Bypass),
            "'/shifu' stepfun '--model' 'step-5-preview' '--session' '/sessions/one task.jsonl'");
    }

    #[test]
    fn antigravity_hook_group_preserves_other_integrations_and_is_idempotent() {
        let user = r#"{"orca-status":{"enabled":false,"Stop":[{"command":"keep me"}]}}"#;
        let changed = antigravity_config(user, "/a path/shifu").unwrap().unwrap();
        let v: Value = serde_json::from_str(&changed).unwrap();
        assert_eq!(v["orca-status"], serde_json::from_str::<Value>(user).unwrap()["orca-status"]);
        let group = &v["shifu-status"];
        assert!(group["PreInvocation"][0]["command"].as_str().unwrap().contains("hook antigravity PreInvocation"));
        assert_eq!(group["PreToolUse"][0]["matcher"], "*");
        let cmd = group["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap();
        assert!(cmd.contains("SHIFU_ID") && cmd.contains("SHIFU_HOME"));
        assert!(cmd.contains("decision") && cmd.contains("allow") && cmd.contains(ANTIGRAVITY_BYPASS_ENV));
        assert!(!cmd.contains("auto_approve"));
        assert_eq!(antigravity_config(&changed, "/a path/shifu").unwrap(), None);
        assert!(antigravity_config("[]", "/x").is_err());
        assert!(antigravity_config("not json", "/x").is_err());
    }

    #[test]
    fn sh_quote_handles_quotes_and_spaces() {
        assert_eq!(sh_quote("abc"), "'abc'");
        assert_eq!(sh_quote("a b"), "'a b'");
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        assert_eq!(sh_quote("中文 目录"), "'中文 目录'");
    }

    #[test]
    fn sh_word_quotes_only_when_needed() {
        assert_eq!(sh_word("/Users/e/.cargo/bin/shifu"), "/Users/e/.cargo/bin/shifu");
        assert_eq!(sh_word("/Users/my dir/shifu"), "'/Users/my dir/shifu'");
    }

    #[test]
    fn tmux_dq_escapes() {
        assert_eq!(tmux_dq("a\"b\\c$d"), "\"a\\\"b\\\\c\\$d\"");
    }

    #[test]
    fn codex_overrides_exact_text_and_order() {
        let got = codex_overrides("/opt/shifu");
        let want = [
            r#"hooks.SessionStart=[{hooks=[{type="command",command="/opt/shifu hook codex SessionStart"}]}]"#,
            r#"hooks.UserPromptSubmit=[{hooks=[{type="command",command="/opt/shifu hook codex UserPromptSubmit"}]}]"#,
            r#"hooks.PermissionRequest=[{hooks=[{type="command",command="/opt/shifu hook codex PermissionRequest"}]}]"#,
            r#"hooks.PostToolUse=[{hooks=[{type="command",command="/opt/shifu hook codex PostToolUse"}]}]"#,
            r#"hooks.Stop=[{hooks=[{type="command",command="/opt/shifu hook codex Stop"}]}]"#,
            r#"hooks.Interrupt=[{hooks=[{type="command",command="/opt/shifu hook codex Interrupt"}]}]"#,
            r#"hooks.SessionEnd=[{hooks=[{type="command",command="/opt/shifu hook codex SessionEnd"}]}]"#,
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn codex_override_escapes_backslash_and_quote_in_toml() {
        // 路径里带空格 → 先 shell 加引号；带 " 和 \ → TOML 再转义
        let got = codex_overrides("/x/a\"b\\c d/shifu");
        // shell 层: '/x/a"b\c d/shifu' hook codex Stop
        // TOML 层: " → \"  \ → \\
        let want_stop = r#"hooks.Stop=[{hooks=[{type="command",command="'/x/a\"b\\c d/shifu' hook codex Stop"}]}]"#;
        assert_eq!(got[4], want_stop);
    }

    #[test]
    fn codex_toml_value_roundtrips_for_tricky_command() {
        // 取出 command="..." 里的内容，按 TOML 基本字符串规则手工还原，应得到原命令
        let got = codex_overrides("/x/a\"b\\c d/shifu");
        let s = &got[0];
        let start = s.find("command=\"").unwrap() + "command=\"".len();
        let end = s.rfind("\"}]}]").unwrap();
        let mut decoded = String::new();
        let mut chars = s[start..end].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                decoded.push(chars.next().unwrap());
            } else {
                decoded.push(c);
            }
        }
        assert_eq!(decoded, "'/x/a\"b\\c d/shifu' hook codex SessionStart");
    }

    #[test]
    fn claude_hooks_json_structure() {
        let v = claude_hooks_json("/opt/shifu", None);
        let hooks = v["hooks"].as_object().unwrap();
        assert_eq!(hooks.len(), 7);
        for ev in ["SessionStart", "UserPromptSubmit", "PreToolUse", "PermissionRequest", "PostToolUse", "Stop", "SessionEnd"] {
            let groups = hooks[ev].as_array().unwrap_or_else(|| panic!("缺 {ev}"));
            assert_eq!(groups.len(), 1, "{ev}");
            let inner = groups[0]["hooks"].as_array().unwrap();
            assert_eq!(inner.len(), 1);
            assert_eq!(inner[0]["type"], "command");
            assert_eq!(inner[0]["command"], format!("/opt/shifu hook claude {ev}"));
            // Every tool calls back, not only AskUserQuestion: a tool starting is how a woken agent shows it works.
            assert!(groups[0].get("matcher").is_none(), "{ev} 不应有 matcher");
        }
        assert!(hooks.get("Interrupt").is_none());
    }

    #[test]
    fn only_a_claude_that_knows_stop_failure_is_given_it() {
        let events = |version| claude_hooks_json("/opt/shifu", version)["hooks"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        let known = events(None);
        assert_eq!(known.len(), 7);
        for version in [(2, 1, 77), (2, 0, 200), (1, 9, 99)] {
            assert_eq!(events(Some(version)), known, "{version:?} would stop at start on a name it does not know");
        }
        for version in [(2, 1, 78), (2, 1, 357), (2, 2, 0), (3, 0, 0)] {
            let mut with = events(Some(version));
            with.retain(|event| !known.contains(event));
            assert_eq!(with, ["StopFailure"], "{version:?}");
        }
        assert_eq!(claude_hooks_json("/opt/shifu", Some((2, 1, 78)))["hooks"]["StopFailure"][0]["hooks"][0]["command"], "/opt/shifu hook claude StopFailure");
        // CodeBuddy numbers its versions its own way: its list stays the one it was checked with.
        assert_eq!(codebuddy_hooks_json("/opt/shifu")["hooks"].as_object().unwrap().len(), 7);
    }

    #[test]
    fn claude_command_has_settings() {
        let c = agent_command(Kind::Claude, "claude", "/opt/shifu", "/h/claude-hooks.json", &["--resume".to_string()], Permissions::Bypass);
        assert_eq!(c, "'claude' --settings '/h/claude-hooks.json' --dangerously-skip-permissions '--resume'");
    }

    #[test]
    fn codex_command_has_seven_c_flags_in_order() {
        let c = agent_command(Kind::Codex, "codex", "/opt/shifu", "", &[], Permissions::Own);
        let start = if cfg!(target_os = "macos") { "'/opt/shifu' _exec-codex" } else { "'codex'" };
        assert!(c.starts_with(&format!("{start} -c 'hooks.SessionStart=")));
        assert_eq!(c.matches(" -c ").count(), 7);
        assert!(c.ends_with("hook codex SessionEnd\"}]}]'"), "{c}");
        // Own: Codex's own settings decide, and its hook review stays.
        assert!(!c.contains("hooks.state") && !c.contains("--dangerously"), "{c}");
        assert!(!resume_command(Kind::Codex, "codex", "/opt/shifu", "", Some("019a"), &[], Permissions::Own).contains("hooks.state"));
        // Bypass: the same seven, one trust record for them, then no approvals.
        let bypass = agent_command(Kind::Codex, "codex", "/opt/shifu", "", &[], Permissions::Bypass);
        assert_eq!(bypass, format!("{c} -c {} --dangerously-bypass-approvals-and-sandbox", sh_quote(&codex_trust_override("/opt/shifu"))));
        assert!(!bypass.contains("bypass-hook-trust"), "that would skip the review of every hook, not only Shifu's: {bypass}");
    }

    #[test]
    fn bypass_trusts_exactly_shifus_seven_codex_hooks() {
        let trust = codex_trust_override("/opt/shifu");
        let table: toml::Table = toml::from_str(&trust).unwrap();
        let state = table["hooks"]["state"].as_table().unwrap();
        // One record per hook Shifu adds, keyed as Codex keys a hook from `-c` (one group, one handler), and no other.
        let keys: Vec<String> = ["session_start", "user_prompt_submit", "permission_request", "post_tool_use", "stop", "interrupt", "session_end"]
            .iter().map(|label| format!("/<session-flags>/config.toml:{label}:0:0")).collect();
        let mut found: Vec<&String> = state.keys().collect();
        found.sort();
        let mut want: Vec<&String> = keys.iter().collect();
        want.sort();
        assert_eq!(found, want);
        let hash = |label: &str| state[&format!("/<session-flags>/config.toml:{label}:0:0")]["trusted_hash"].as_str().unwrap().to_string();
        // What Codex 0.177.4's own `hooks/list` (app-server, run with these seven `-c` hooks) gave as each hook's
        // current hash: a ten-minute hook, and SessionEnd with its one second. A change to the command text, the
        // timeouts or the hashing shows here.
        assert_eq!(hash("stop"), "sha256:8e84ad0d629de933b12be73a3eb0f52ebbcfa6ea1d1e6e311ad2805711ade91e");
        assert_eq!(hash("session_end"), "sha256:09fcb37fb7aed91cc097dacde9bee3f9f30e4d82d0cc90028f2e945b71c4724e");
        assert_eq!(hash("interrupt"), "sha256:0267fc0ecad6fa57268e998933ed50ee5d4a31d19bb730027dc4f395037730e1");
        // The trust follows the executable: a moved Shifu gets other hashes, so nothing old is reused.
        assert_ne!(codex_trust_override("/Applications/Shifu.app/shifu"), trust);
        // A path that needs quoting is hashed as Codex reads the command, quoted (Codex 0.177.4's own value).
        let spaced: toml::Table = toml::from_str(&codex_trust_override("/my apps/shifu")).unwrap();
        assert_eq!(spaced["hooks"]["state"]["/<session-flags>/config.toml:stop:0:0"]["trusted_hash"].as_str(),
            Some("sha256:590165c50636828573c2a9faa70d43e15232d9a64c657f8b4d495cd0aea896c4"));
        // Resume carries the same overrides in the documented place: `resume <overrides> <bypass> <model> <id>`.
        let fresh = agent_command(Kind::Codex, "codex", "/opt/shifu", "", &[], Permissions::Bypass);
        let resumed = resume_command(Kind::Codex, "codex", "/opt/shifu", "", Some("019a"), &["-m".into(), "gpt-6".into()], Permissions::Bypass);
        let start = program(Kind::Codex, "codex", "/opt/shifu");
        assert_eq!(resumed, format!("{start} 'resume'{} '-m' 'gpt-6' '019a'", fresh.strip_prefix(&start).unwrap()));
    }

    #[test]
    fn a_checked_user_agent_launches_from_the_list_it_was_checked_against() {
        use crate::user_agents::UserAgent;
        let users = [UserAgent { id: "mybot".into(), label: "My Bot".into(), command: "/opt/my bot/run".into(), args: vec!["--foo".into()], install_url: None }];
        // Whatever agents.json holds now (this test does not write one), the snapshot decides.
        let c = agent_command_with(Kind::Other, "mybot", "/s", "", &[], Permissions::Bypass, Some(&users));
        assert_eq!(c, "'/opt/my bot/run' '--foo'");
        assert_eq!(agent_command_with(Kind::Other, "mybot", "/s", "", &[], Permissions::Bypass, Some(&[])), "'mybot'");
    }

    #[test]
    fn other_command_is_plain_with_quoted_args() {
        let c = agent_command(Kind::Other, "sh", "/opt/shifu", "", &["-c".to_string(), "sleep 600".to_string()], Permissions::Bypass);
        assert_eq!(c, "'sh' '-c' 'sleep 600'");
    }

    #[test]
    fn extra_plain_agents_start_and_resume_as_their_program() {
        for id in ["aider", "cursor-agent", "copilot"] {
            assert_eq!(Kind::of_command(id), Kind::Other);
            for perms in [Permissions::Bypass, Permissions::Own] {
                assert_eq!(agent_command(Kind::Other, id, "/s", "", &[], perms), format!("'{id}'"));
                assert_eq!(resume_command(Kind::Other, id, "/s", "", Some("x"), &[], perms), format!("'{id}'"));
            }
            assert!(model_flags(Kind::Other, Some("m"), Some("high")).is_empty());
        }
    }

    #[test]
    fn claude_resume_with_and_without_session_id() {
        let with = resume_command(Kind::Claude, "claude", "/opt/shifu", "/h/claude-hooks.json", Some("abc-123"), &[], Permissions::Bypass);
        assert_eq!(with, "'claude' --settings '/h/claude-hooks.json' --dangerously-skip-permissions '--resume' 'abc-123'");
        let without = resume_command(Kind::Claude, "claude", "/opt/shifu", "/h/claude-hooks.json", None, &[], Permissions::Bypass);
        assert_eq!(without, "'claude' --settings '/h/claude-hooks.json' --dangerously-skip-permissions '--continue'");
    }

    #[test]
    fn codebuddy_runs_like_claude_with_its_own_hooks_label() {
        let c = agent_command(Kind::CodeBuddy, "codebuddy", "/opt/shifu", "/h/codebuddy-hooks.json", &[], Permissions::Bypass);
        assert_eq!(c, "'codebuddy' --settings '/h/codebuddy-hooks.json' --dangerously-skip-permissions");
        let with = resume_command(Kind::CodeBuddy, "codebuddy", "/opt/shifu", "/h/codebuddy-hooks.json", Some("s-1"), &[], Permissions::Bypass);
        assert_eq!(with, "'codebuddy' --settings '/h/codebuddy-hooks.json' --dangerously-skip-permissions '--resume' 's-1'");
        let hooks = codebuddy_hooks_json("/opt/shifu").to_string();
        assert!(hooks.contains("hook codebuddy PermissionRequest"));
        assert!(!hooks.contains("hook claude"));
        assert_eq!(Kind::of_command("codebuddy"), Kind::CodeBuddy);
        assert_eq!(serde_json::to_value(Kind::CodeBuddy).unwrap(), "codebuddy");
    }

    #[test]
    fn kimi_config_keeps_the_users_settings_and_hooks_and_adds_shifus() {
        let user = r#"default_model = "kimi-code/k3"
hooks = [{ event = "Stop", command = "say done" }]

[models."kimi-code/k3"]
provider = "managed:kimi-code"
model = "k3"
"#;
        let text = kimi_config(user, "/opt/shifu").unwrap().unwrap();
        let v: toml::Table = text.parse().unwrap();
        assert_eq!(v["default_model"].as_str(), Some("kimi-code/k3"));
        assert_eq!(v["models"]["kimi-code/k3"]["model"].as_str(), Some("k3"));
        let hooks = v["hooks"].as_array().unwrap();
        assert_eq!(hooks.len(), 11);
        assert_eq!(hooks[0]["command"].as_str(), Some("say done"));
        let ours: Vec<&str> = hooks[1..].iter().map(|h| h["event"].as_str().unwrap()).collect();
        assert_eq!(ours, KIMI_EVENTS);
        assert!(ours.contains(&"PermissionRequest") && ours.contains(&"Interrupt"));
        assert_eq!(hooks[1]["command"].as_str(), Some("/opt/shifu hook kimi SessionStart"));
        assert!(hooks[1].get("matcher").is_none());
        assert_eq!(hooks[3]["matcher"].as_str(), Some("^AskUserQuestion$"));
        assert_eq!(kimi_config("", "/opt/shifu").unwrap().unwrap().parse::<toml::Table>().unwrap()["hooks"].as_array().unwrap().len(), 10);
        assert!(kimi_config("not = [toml", "/opt/shifu").is_err());
        // Already in place: nothing to write. A moved shifu: its old hooks are replaced, the user's stays.
        assert_eq!(kimi_config(&text, "/opt/shifu").unwrap(), None);
        let alone = kimi_config("", "/opt/shifu").unwrap().unwrap();
        let saved_by_kimi = alone.replace("event = \"SessionStart\"", "event = \"SessionStart\"\nmatcher = \"\"\ntimeout = 30");
        assert_ne!(saved_by_kimi, alone);
        assert_eq!(kimi_config(&saved_by_kimi, "/opt/shifu").unwrap(), None);
        let moved: toml::Table = kimi_config(&text, "/new/shifu").unwrap().unwrap().parse().unwrap();
        let hooks = moved["hooks"].as_array().unwrap();
        assert_eq!(hooks.len(), 11);
        assert_eq!(hooks[0]["command"].as_str(), Some("say done"));
        assert_eq!(hooks[1]["command"].as_str(), Some("/new/shifu hook kimi SessionStart"));
    }

    #[test]
    fn kimi_config_changes_only_the_text_of_shifus_own_hooks() {
        let blocks = "# My Kimi. [[hooks]] below are mine.\r\ndefault_model  =  \"k3\"   # the fast one\n\n[[hooks]] # first\nevent = \"Stop\"\n\
            command = \"mytool hook kimi Stop\" # not Shifu's\n\n[[hooks]]\nevent = \"Stop\"\ncommand = \"nice /opt/shifu hook kimi Stop\"\n\n[models.\"k3\"]\nnotes = \"\"\"\n[[hooks]]\nin a text\"\"\"\nscale = nan\n\n# to do";
        let ours = |text: &str| text.matches(" hook kimi ").count() - text.matches("mytool hook kimi ").count() - text.matches("nice /opt/shifu ").count();
        // Blocks: the file as it was, and Shifu's after it. Nothing to add to a file that has them.
        let added = kimi_config(blocks, "/opt/shifu").unwrap().unwrap();
        assert!(added.starts_with(&format!("{blocks}\n\n[[hooks]]\nevent = \"SessionStart\"\n")) && added.ends_with('\n'), "{added}");
        assert_eq!((ours(&added), kimi_config(&added, "/opt/shifu").unwrap()), (10, None));
        assert_eq!(kimi_config("", "/opt/shifu").unwrap().unwrap(), added[blocks.len() + 2..]);
        // A shifu that moved: only its path changes, also where the user wrote between its hooks.
        let noted = added.replacen("\n[[hooks]]\nevent = \"Interrupt\"", "\n# Esc\n  [[hooks]]\nevent = \"Interrupt\"", 1);
        assert_ne!(noted, added);
        for (from, to) in [("/opt/shifu", "/new/shifu"), ("/opt/shifu", "'/my apps/shifu'")] {
            let moved = kimi_config(&noted, to.trim_matches('\'')).unwrap().unwrap();
            assert_eq!(moved, noted.replace(&format!("\"{from}"), &format!("\"{to}")));
        }
        // One it lacks is added at the end, one too many goes; the rest stays where it is.
        let without = added.replacen("[[hooks]]\nevent = \"Stop\"\ncommand = \"/opt/shifu hook kimi Stop\"\n", "# mine\n", 1);
        let again = kimi_config(&without, "/opt/shifu").unwrap().unwrap();
        assert_eq!(again, format!("{without}\n[[hooks]]\nevent = \"Stop\"\ncommand = \"/opt/shifu hook kimi Stop\"\n"));
        let twice = format!("{added}\n[[hooks]]\nevent = \"Stop\"\ncommand = \"/opt/shifu hook kimi Stop\" # twice\n\n[last]\nx = 1\n");
        assert_eq!(kimi_config(&twice, "/opt/shifu").unwrap().unwrap(), format!("{added}\n # twice\n\n[last]\nx = 1\n"));

        // `hooks = […]`: inside the list, after the user's last, before its comma and comment.
        let list = "hooks = [\n  { event = \"Stop\", command = \"say done\" }, # mine, always\n]\n[a]\nb = 1 # c\n";
        let added = kimi_config(list, "/opt/shifu").unwrap().unwrap();
        let (head, tail) = list.split_once(", # mine").unwrap();
        assert!(added.starts_with(&format!("{head}, {{ event = \"SessionStart\"")) && added.ends_with(&format!(", # mine{tail}")), "{added}");
        assert_eq!((ours(&added), kimi_config(&added, "/opt/shifu").unwrap()), (10, None));
        assert_eq!(kimi_config(&added, "/new/shifu").unwrap().unwrap(), added.replace("/opt/shifu", "/new/shifu"));
        let twice = added.replacen("{ event = \"Stop\", command = \"say", "{ event = \"Stop\", command = \"/old/shifu hook kimi Stop\" } # a, b\n , { event = \"Stop\", command = \"say", 1);
        assert_eq!(kimi_config(&twice, "/opt/shifu").unwrap().unwrap(), added.replacen("{ event = \"Stop\", command = \"say", " # a, b\n  { event = \"Stop\", command = \"say", 1));
        for empty in ["hooks = []\n", "hooks = [ # none yet\n]\n"] {
            let added = kimi_config(empty, "/opt/shifu").unwrap().unwrap();
            assert!(ours(&added) == 10 && added.ends_with(&empty["hooks = [".len()..]), "{added}");
        }
        let last = "hooks = [{ event = \"Gone\", command = \"/old/shifu hook kimi Gone\" }]";
        assert_eq!(ours(&kimi_config(last, "/opt/shifu").unwrap().unwrap()), 10);

        // Not a list of hooks: said, and left alone.
        for odd in ["hooks = 1\n", "[hooks]\nStop = \"say done\"\n"] { assert!(kimi_config(odd, "/opt/shifu").unwrap_err().contains("hooks"), "{odd}"); }
    }

    #[test]
    fn kimi_starts_kimi_code_in_yolo_and_resumes_by_session() {
        let c = agent_command(Kind::Kimi, "kimi-cli", "/opt/shifu", "/h/kimi.toml", &model_flags(Kind::Kimi, Some("kimi-code/k3"), Some("high")), Permissions::Bypass);
        assert_eq!(c, "'kimi' --yolo '--model' 'kimi-code/k3'");
        let r = resume_command(Kind::Kimi, "kimi", "/opt/shifu", "/h/kimi.toml", Some("session_1377-abc"), &[], Permissions::Bypass);
        assert_eq!(r, "'kimi' --yolo '--session' 'session_1377-abc'");
        let last = resume_command(Kind::Kimi, "kimi", "/opt/shifu", "/h/kimi.toml", None, &[], Permissions::Bypass);
        assert!(last.ends_with("--yolo '--continue'"), "{last}");
        assert!(model_flags(Kind::Kimi, None, Some("max")).is_empty());
        assert_eq!(Kind::of_command("kimi"), Kind::Kimi);
    }

    #[test]
    fn picked_model_and_effort_reach_each_cli_and_survive_resume() {
        let claude = model_flags(Kind::Claude, Some("claude-sonnet-5-5"), Some("high"));
        assert_eq!(claude, ["--model", "claude-sonnet-5-5", "--effort", "high"]);
        let c = resume_command(Kind::Claude, "claude", "/opt/shifu", "/h/c.json", Some("abc"), &claude, Permissions::Bypass);
        assert!(c.ends_with("'--model' 'claude-sonnet-5-5' '--effort' 'high' '--resume' 'abc'"), "{c}");
        let codex = model_flags(Kind::Codex, Some("gpt-6-luna"), Some("low"));
        assert_eq!(codex, ["-m", "gpt-6-luna", "-c", "model_reasoning_effort=\"low\""]);
        let r = resume_command(Kind::Codex, "codex", "/opt/shifu", "", Some("019a"), &codex, Permissions::Bypass);
        assert!(r.ends_with("'-m' 'gpt-6-luna' '-c' 'model_reasoning_effort=\"low\"' '019a'"), "{r}");
        assert!(model_flags(Kind::Claude, None, None).is_empty());
        assert!(model_flags(Kind::Other, Some("x"), Some("y")).is_empty());
    }

    #[test]
    fn codex_resume_keeps_the_seven_overrides_in_order() {
        let fresh = agent_command(Kind::Codex, "codex", "/opt/shifu", "", &[], Permissions::Bypass);
        let start = program(Kind::Codex, "codex", "/opt/shifu");
        let overrides = fresh.strip_prefix(&start).unwrap();
        let with = resume_command(Kind::Codex, "codex", "/opt/shifu", "", Some("019a-xyz"), &[], Permissions::Bypass);
        assert_eq!(with, format!("{start} 'resume'{overrides} '019a-xyz'"));
        let without = resume_command(Kind::Codex, "codex", "/opt/shifu", "", None, &[], Permissions::Bypass);
        assert_eq!(without, format!("{start} 'resume'{overrides} '--last'"));
        assert!(with.ends_with("' --dangerously-bypass-approvals-and-sandbox '019a-xyz'"), "{with}");
    }

    #[test]
    fn other_resume_reopens_plain_command() {
        assert_eq!(resume_command(Kind::Other, "gemini", "/opt/shifu", "", Some("ignored"), &[], Permissions::Bypass), "'gemini'");
    }
}
