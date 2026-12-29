//! CLI boundary for Shifu's independent macOS computer-use helper.
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::Read;

#[cfg(target_os = "macos")]
mod runtime;
/// Public for the desktop app, which reads and writes the same switch and record (and its tests run this relay).
#[cfg(target_os = "macos")]
pub mod record;
/// Per-task grants; the desktop app approves through these functions.
#[cfg(target_os = "macos")]
pub mod grants;
mod guide;
mod mcp;
mod observation;
#[cfg(any(target_os = "macos", test))]
mod shots;
pub(crate) mod foreground;

/// The environment variable that holds a conversation's computer-use launch secret.
pub const LAUNCH_TOKEN_ENV: &str = "SHIFU_COMPUTER_TOKEN";

/// The internal subcommand that starts an agent with its launch secret: `shifu _with-token <id> <launch>`.
pub const WITH_TOKEN: &str = "_with-token";

/// Where the one-shot launch secrets wait for their agent: `<home>/launch-tokens`, 0700.
fn launch_token_dir(home: &std::path::Path) -> std::path::PathBuf { home.join("launch-tokens") }

/// `launch` (a shell command, as tmux runs it) wrapped so the agent starts with a fresh launch secret in its own
/// environment: the secret goes into a one-shot private file that `shifu _with-token` reads and deletes before it
/// runs `launch` with `SHIFU_COMPUTER_TOKEN` set. It never passes through tmux (not its session or global
/// environment, not an argument: the command names only the file's generated ID), so only the agent and what it
/// starts have it, not other panes. Returns the command and the file, which the caller deletes if the launch fails;
/// when no secret could be made, start without one (that conversation cannot ask for a grant).
///
/// The secret's hash is registered as the launch of `agent` in this Shifu home
/// (`grants::register_launch`): who the token is, and which task it asks and is checked in, come from that record.
pub fn with_launch_token(shifu: &str, launch: &str, agent: &crate::agent::Agent) -> (String, Option<std::path::PathBuf>) {
    let home = crate::agent::shifu_home();
    let home = std::path::absolute(&home).unwrap_or(home);
    #[cfg(target_os = "macos")]
    let fixed = launch_registry(&home);
    #[cfg(not(target_os = "macos"))]
    let fixed: Option<std::path::PathBuf> = None;
    let (command, file) = with_launch_token_in(&home, fixed.as_deref(), shifu, launch, &agent.name, agent.label.as_deref());
    #[cfg(target_os = "macos")]
    if agent.kind == crate::agent::Kind::Codex {
        return (codex_pane_command(command, file.is_some()), file);
    }
    (command, file)
}

/// tmux forks from its server, which may still be at 256 descriptors. Use macOS's
/// /bin/sh for ulimit, then exec the original launcher with its arguments intact.
/// An older or separately configured companion CLI understands the same command.
#[cfg(target_os = "macos")]
fn codex_pane_command(command: String, with_token: bool) -> String {
    use crate::launch::sh_quote;
    // On one line: csh and tcsh refuse a line break in quotes, and the pane's command goes through the login shell.
    // No variables: assigning one the person exports would change what Codex gets.
    const LIMIT: &str = concat!(
        r#"[ "$(ulimit -Sn)" = unlimited ] || [ "$(ulimit -Sn)" -ge 4096 ] || ulimit -Sn 4096 2>/dev/null"#,
        r#" || ulimit -Sn "$(ulimit -Hn)" 2>/dev/null; "#);
    let (run, args) = if with_token {
        (r#"exec "$@""#, command)
    } else {
        // No one-shot file. The user's shell still resolves Codex, including shell functions.
        (r#"unset SHIFU_COMPUTER_TOKEN; case "$SHELL" in /*) ;; *) SHELL=/bin/sh;; esac; exec "$SHELL" -c "$1""#, sh_quote(&command))
    };
    let script = sh_quote(&format!("{LIMIT}{run}"));
    format!("/bin/sh -c {script} shifu-codex {args}")
}

/// Where launches of agents of Shifu home `home` are registered, and what they ask for is kept: the computer folder
/// (`record::fixed_dir`). A test's temporary home never reaches the person's: a debug build keeps a computer folder
/// beside it, and a release build (which honours no test override) registers nothing for it, so such an agent's
/// requests are refused.
#[cfg(target_os = "macos")]
pub(crate) fn launch_registry(home: &std::path::Path) -> Option<std::path::PathBuf> {
    if !cfg!(debug_assertions) && !cfg!(test) && record::temporary(home) { return None; }
    record::fixed_dir().ok()
}

/// The conversation `name` of this Shifu home ended: Shifu forgets its launches, so its token stands for no one.
pub fn forget_launch(name: &str) {
    #[cfg(target_os = "macos")]
    {
        let home = crate::agent::shifu_home();
        let home = std::path::absolute(&home).unwrap_or(home);
        if let Some(fixed) = launch_registry(&home) { grants::forget_launches(&fixed, &home, name, std::time::SystemTime::now()); }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = name;
}

/// Pending computer-use approval cards also keep the original task visible.
pub fn has_pending_request(name: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let home = crate::agent::shifu_home();
        let home = std::path::absolute(&home).unwrap_or(home);
        launch_registry(&home).is_some_and(|fixed| grants::list_requests(&fixed, std::time::SystemTime::now()).iter().any(|request|
            request["conversation"].as_str() == Some(name) && request["home"].as_str() == home.to_str()))
    }
    #[cfg(not(target_os = "macos"))]
    { let _ = name; false }
}

/// Whether conversation `name` of this Shifu home holds a computer-use grant its present launch can use now
/// (`grants::holds_live_grant`). Shifu's idle sleep leaves it running: waking it would be a new launch, which the
/// approval does not carry over to (#511).
pub fn holds_live_grant(name: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let home = crate::agent::shifu_home();
        let home = std::path::absolute(&home).unwrap_or(home);
        launch_registry(&home).is_some_and(|fixed| grants::holds_live_grant(&fixed, &home, name, std::time::SystemTime::now()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = name;
        false
    }
}

/// `with_launch_token` for an agent of Shifu home `home`, its launch registered in computer-use folder `fixed`.
fn with_launch_token_in(home: &std::path::Path, fixed: Option<&std::path::Path>, shifu: &str, launch: &str, conversation: &str,
    title: Option<&str>) -> (String, Option<std::path::PathBuf>) {
    let Some((id, file, token)) = write_launch_token(home) else { return (launch.to_string(), None) };
    // Without the record the token stands for no one: the agent's requests are refused, nothing else changes.
    #[cfg(target_os = "macos")]
    if let Some(fixed) = fixed { let _ = grants::register_launch(fixed, &token, home, conversation, title, std::time::SystemTime::now()); }
    #[cfg(not(target_os = "macos"))]
    let _ = (fixed, conversation, title, &token);
    (format!("{} {WITH_TOKEN} {id} {}", crate::launch::sh_quote(shifu), crate::launch::sh_quote(launch)), Some(file))
}

/// A launch secret file's ID: 16 lowercase hex digits, as `write_launch_token` makes them.
fn launch_token_id(id: &str) -> bool { id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }

/// Writes a fresh secret to a new 0600 file in the launch-token folder; its ID, path and the secret.
fn write_launch_token(home: &std::path::Path) -> Option<(String, std::path::PathBuf, String)> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    let mut random = [0u8; 40];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut random)).ok()?;
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let dir = launch_token_dir(home);
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).ok()?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok()?;
    let id = hex(&random[32..]);
    let file = dir.join(&id);
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&file).ok()?;
    let token = hex(&random[..32]);
    std::io::Write::write_all(&mut out, token.as_bytes()).ok()?;
    Some((id, file, token))
}

/// Takes the launch secret `id` from `home`'s launch-token folder: reads it and deletes that one file. Only a
/// generated ID is accepted, resolved inside the folder (which must be this user's, 0700, not a link); the file must
/// be a regular file of this user's, 0600, one link, not a link itself, holding 64 hex digits, and is deleted only
/// if it is still the file that was read. Anything else is refused and nothing is deleted. `Ok(None)` when there is
/// no such file (already taken, or another Shifu home).
fn take_launch_token(home: &std::path::Path, id: &str) -> Result<Option<String>, String> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    if !launch_token_id(id) { return Err(format!("not a launch token ID: {id:?}")); }
    let me = unsafe { libc::geteuid() };
    let dir = launch_token_dir(home);
    let folder = match std::fs::symlink_metadata(&dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    if !folder.is_dir() || folder.uid() != me || folder.mode() & 0o077 != 0 {
        return Err(format!("{} is not a private folder of this user's", dir.display()));
    }
    let path = dir.join(id);
    let mut file = match std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let opened = file.metadata().map_err(|e| e.to_string())?;
    if !opened.is_file() || opened.uid() != me || opened.mode() & 0o777 != 0o600 || opened.nlink() != 1 || opened.len() != 64 {
        return Err(format!("{} is not a launch token", path.display()));
    }
    let mut token = String::new();
    file.read_to_string(&mut token).map_err(|e| e.to_string())?;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(format!("{} is not a launch token", path.display())); }
    // Still the file that was read (nothing swapped in under the name since): then that one is deleted.
    let now = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
    if now.dev() != opened.dev() || now.ino() != opened.ino() { return Err(format!("{} changed while it was read", path.display())); }
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    Ok(Some(token))
}

/// `shifu _with-token <id> <launch>`: takes the launch secret `id` (`take_launch_token`), then replaces this process
/// with the person's shell running `launch`, the secret in its environment. A secret that is not there (another Shifu
/// home) starts the agent without one; anything that is not a launch secret of this user's refuses to start.
pub fn run_with_token(args: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let [id, launch] = args else { return Err(format!("usage: shifu {WITH_TOKEN} <id> <command>")) };
    let token = take_launch_token(&crate::agent::shifu_home(), id)?;
    let shell = std::env::var("SHELL").ok().filter(|s| s.starts_with('/')).unwrap_or_else(|| "/bin/sh".into());
    let mut command = std::process::Command::new(shell);
    command.arg("-c").arg(launch);
    match token {
        Some(token) => { command.env(LAUNCH_TOKEN_ENV, token); }
        None => { command.env_remove(LAUNCH_TOKEN_ENV); }
    }
    Err(command.exec().to_string())
}

pub const HELP: &str = "shifu computer — 操作本机窗口，不依赖 Orca

  doctor [--json]               检查辅助程序、签名和系统权限，不打开授权框
  guide [--json]
  mcp                           以 MCP 服务器（标准输入输出）提供以下操作，截图作为图片返回
  install                       把 Shifu 自带的辅助程序装到 ~/Applications（首次操作时也会自动装）
  capabilities / list-apps / permissions / stop
  stop-all                      让所有 Agent 停止改变屏幕（任何人可用）；resume 由本人恢复，macOS 确认本人
  request --app <bundle-id>[,…] [--foreground] [--menubar] [--for 2h] [--wait [--timeout 30m]] --reason <为什么>
                                申请操作这些应用（--menubar：另外看菜单栏；只看菜单栏时可不给 --app），由本人在 Shifu 桌面应用里批准（最长 24h）；
                                --wait 一直等到本人批准或拒绝再返回，按了停止时立即返回（默认最多等 30m，最长 24h）；
                                授权绑定 Shifu 启动 Agent 时给的令牌 SHIFU_COMPUTER_TOKEN
  revoke [--conversation <名字> | --all]   收回授权（任何人可用）；不加选项收回自己令牌的
  list-windows --app <bundle-id|pid:PID|应用名>
  get-app-state --app <应用> [--window-id ID] [--no-screenshot]
    [--match 文字] [--role 类型[,类型]] [--within 控件索引] [--ancestors] [--limit 数量] [--wait-for 控件文字] [--wait-for-gone 控件文字] [--timeout-ms 5000]
    [--wait-for-enabled 控件文字] [--wait-for-window 窗口标题]
    [--screenshot-format png|jpeg] [--screenshot-scale 比例] [--screenshot-max-edge 像素]
    [--foreground-fallback]
  get-desktop-state [--display ID] [--no-screenshot] [截图选项]   各显示器、前台应用和授权应用的在屏窗口；截图只拍授权应用
  zoom --app <应用> --window-id ID --x X --y Y --width 宽 --height 高 [--screenshot-format png|jpeg]
                                窗口局部点的区域，按原生分辨率裁图
  zoom --display ID --x X --y Y --width 宽 --height 高   显示器上的区域（只含授权应用的窗口）
  zoom --menubar [--display ID]  只拍屏幕最上面菜单栏这一条（默认主显示器），这一条里有什么都会拍到：各 App 的菜单栏图标、时钟、通知提示、伸进来的窗口顶边；授权要带 --menubar
  click --app <应用> --element-index N
  click --app <应用> --x X --y Y [--capture-id 截图的 captureId]
  set-value --app <应用> --element-index N --value <文字>
  type-text / paste-text --app <应用> --text <文字>
  press-key / hotkey --app <应用> --key <Return|CmdOrCtrl+A>
  scroll --app <应用> --element-index N --direction <up|down|left|right>
  drag --app <应用> --from-element-index N --to-element-index N

先申请授权：没有本人批准的授权时，除 guide、capabilities、doctor、stop-all、resume、request、revoke 外一律拒绝（grant_required），
连应用列表也看不到；授权只覆盖申请的应用，--foreground 才能占用前台。停止（Stop）会收回所有授权，恢复后要重新申请。
所有操作返回 JSON；截图保存为本地文件。先读窗口再使用返回的控件索引。子命令后加 --help 只看它的用法。
屏幕锁着时，除 capabilities 和 stop 外一律返回 screen_locked，什么都不读、不发；等本人解锁。
--snapshot-id 把控件索引绑定到读出它的那次快照（result.snapshot.id）；辅助程序手里的已不是那次快照时拒绝（observe_first）。
--text-stdin / --value-stdin 从标准输入读文字。--session 指定独立操作上下文。
--full-tree 要求动作返回完整控件树；默认可返回基于上次完整快照的变化。
--element-frames 给每个控件附上它在本次截图里的像素框 [x,y,宽,高]（snapshot.elementFrames）。
坐标点击、滚动、拖拽加 --capture-id：截图 60 秒内只能用一次；窗口移动或被新窗口挡住时不发送，返回 stale_capture。
--match / --limit 缩小控件输出，保留原索引。--role 只留某类控件（如 button，或 'text field,link'）；
--within 只读某个控件及其下级；--ancestors 给命中的控件带上所在的上级。--wait-for 等待控件文字出现。
--wait-for-gone 等待控件文字消失；控件树截断时不会据缺失判成功。
--wait-for-enabled 核对匹配控件的辅助功能可用状态。
--wait-for-window 读取时等匹配的窗口；动作后等刚出现的匹配窗口。
--expect-path / --expect-missing-path 核对绝对路径；超时报告失败，不重做动作。
--foreground-fallback 只在等待读取超时前短暂前台读取一次，再还原原应用；本人在用电脑时跳过。
--background-only 强制只读或对文本框 AXSetValue；拒绝前台恢复、点击、合成输入和剪贴板。
默认后台操作，不切前台、不动鼠标和剪贴板。--restore-window 和 paste-text 会占用前台或剪贴板：
只在本人已有 10 秒没碰键盘鼠标时执行：默认最多等 90 秒（--idle-wait-ms 可改，上限 600000；只给 --timeout-ms 时按它），仍在用才返回 user_active；结束后还原原应用、窗口和鼠标位置。
本人正在目标应用里打字时，任何动作都等本人停手再发（同一个上限，--idle-wait-ms 对后台动作也可用），一直在打字就返回 user_active。
多步前台流程的中间一步可加 --keep-foreground，暂不还原前台（鼠标仍还原）。
SHIFU_COMPUTER_FOREGROUND=never 或 settings.json 的 \"computer_foreground\": \"never\" 完全禁止前台；
SHIFU_COMPUTER_IDLE_SECONDS / \"computer_idle_seconds\" 调整空闲秒数。
改变屏幕的请求和每次拒绝记在 ~/.shifu/computer/actions/（不含输入的文字）。密码管理器、系统安全／同意提示、系统设置、
Shifu 自己的窗口和任何密码框都不接受 Agent 输入。
首次使用运行 permissions，由本人在系统设置给 Shifu Computer Use 授权。";

pub const HELP_EN: &str = "shifu computer — operate windows on this Mac, without Orca

  doctor [--json]               check the helper, its signature and system permissions; opens no permission prompt
  guide [--json]
  mcp                           serve these operations as an MCP server (stdio); screenshots come back as images
  install                       install the helper Shifu ships into ~/Applications (also done on first use)
  capabilities / list-apps / permissions / stop
  stop-all                      stop every agent from changing the screen (anyone may); resume is the person's, confirmed by macOS
  request --app <bundle-id>[,…] [--foreground] [--menubar] [--for 2h] [--wait [--timeout 30m]] --reason <why>
                                ask to operate these apps (--menubar: also look at the menu bar; --app may be left out for the menu bar alone);
                                the person approves in the Shifu desktop app (24h at most);
                                --wait returns only once the person approves or denies it, or at once on Stop (waits 30m by default, 24h at most);
                                bound to the token Shifu gave the agent at start, SHIFU_COMPUTER_TOKEN
  revoke [--conversation <name> | --all]   take grants back (anyone may); with neither, your token's own
  list-windows --app <bundle-id|pid:PID|app name>
  get-app-state --app <app> [--window-id ID] [--no-screenshot]
    [--match text] [--role type[,type]] [--within element-index] [--ancestors] [--limit count] [--wait-for element text] [--wait-for-gone element text] [--timeout-ms 5000]
    [--wait-for-enabled element text] [--wait-for-window window title]
    [--screenshot-format png|jpeg] [--screenshot-scale ratio] [--screenshot-max-edge pixels]
    [--foreground-fallback]
  get-desktop-state [--display ID] [--no-screenshot] [screenshot options]   displays, the frontmost app and the granted apps' on-screen windows; the screenshot shows only granted apps
  zoom --app <app> --window-id ID --x X --y Y --width W --height H [--screenshot-format png|jpeg]
                                a region in window points, cropped at native resolution
  zoom --display ID --x X --y Y --width W --height H   a region of a display (the granted apps' windows only)
  zoom --menubar [--display ID]  the menu bar strip at the top of the screen only (main display by default), whatever is in it: every app's menu bar icons, the clock, notification indicators, the top edge of any window reaching into it; needs a grant asked with --menubar
  click --app <app> --element-index N
  click --app <app> --x X --y Y [--capture-id the screenshot's captureId]
  set-value --app <app> --element-index N --value <text>
  type-text / paste-text --app <app> --text <text>
  press-key / hotkey --app <app> --key <Return|CmdOrCtrl+A>
  scroll --app <app> --element-index N --direction <up|down|left|right>
  drag --app <app> --from-element-index N --to-element-index N

Ask first: without a grant the person approved, everything but guide, capabilities, doctor, stop-all, resume, request and revoke
is refused (grant_required), the app list included; a grant covers only the apps asked for, and the foreground only with --foreground.
Stop takes every grant back; after Resume, ask again.
Every action returns JSON; screenshots are saved as local files. Read the window first, then use the element indexes it returns. Add --help to a subcommand for its usage alone.
While the screen is locked, everything but capabilities and stop returns screen_locked, and nothing is read or sent; wait for the person to unlock it.
--snapshot-id binds element indexes to the snapshot they were read from (result.snapshot.id); the helper refuses (observe_first) once it no longer holds that snapshot.
--text-stdin / --value-stdin read the text from standard input. --session picks a separate operation context.
--full-tree makes an action return the full element tree; by default it may return the changes since the last full snapshot.
--element-frames adds each element's box in this screenshot's pixels, [x,y,width,height] (snapshot.elementFrames).
Add --capture-id to a coordinate click, scroll or drag: good once, within 60 s of the screenshot; if the window moved or a new window covers the point, nothing is sent and stale_capture is returned.
--match / --limit narrow the element output and keep the original indexes. --role keeps one kind of element (e.g. button, or 'text field,link');
--within reads one element and what is under it; --ancestors adds the parents of matched elements. --wait-for waits for element text to appear.
--wait-for-gone waits for element text to disappear; a truncated element tree never counts as gone.
--wait-for-enabled checks the accessibility enabled state of the matched element.
--wait-for-window waits for a matching window when reading; after an action, for a newly opened matching window.
--expect-path / --expect-missing-path check an absolute path; a timeout reports failure and the action is not repeated.
--foreground-fallback reads once briefly in the foreground just before a waiting read times out, then restores the previous app; skipped while the person is using the computer.
--background-only allows only reads and AXSetValue on text fields; refuses foreground restore, clicks, synthetic input and the clipboard.
Actions run in the background by default: no switching apps, no moving the mouse, no clipboard. --restore-window and paste-text take the foreground or the clipboard:
they run only once the person has not touched keyboard or mouse for 10 seconds: by default wait up to 90 seconds (--idle-wait-ms changes it, up to 600000; with only --timeout-ms, that is used), and return user_active if they are still busy; afterwards the previous app, window and mouse position are restored.
While the person is typing in the target app, any action waits for them to stop (same limit; --idle-wait-ms works for background actions too), and returns user_active if they keep typing.
A middle step of a multi-step foreground flow may add --keep-foreground to keep the foreground for now (the mouse is still restored).
SHIFU_COMPUTER_FOREGROUND=never or \"computer_foreground\": \"never\" in settings.json forbids the foreground entirely;
SHIFU_COMPUTER_IDLE_SECONDS / \"computer_idle_seconds\" sets the idle seconds.
Requests that change the screen, and every refusal, are recorded in ~/.shifu/computer/actions/ (never the text typed).
Password managers, system security and consent prompts, System Settings, Shifu's own windows and any password field take no agent input.
On first use run permissions, and the person grants Shifu Computer Use access in System Settings.";

/// What `shifu computer <subcommand> … --help` prints: `None` unless `--help` or `-h` stands as an option of its own
/// (not as the value of the option before it, such as `--text -h`). Then the lines of the help that describe the
/// subcommand, or the whole help when it has none there.
fn help_for(args: &[String]) -> Option<String> {
    let (command, rest) = args.split_first()?;
    let mut words = rest.iter();
    let mut asked = false;
    while let Some(word) = words.next() {
        if matches!(word.as_str(), "--help" | "-h") { asked = true; break; }
        if takes_value(command, word) { words.next(); }
    }
    if !asked { return None; }
    let help = crate::lang::tr(HELP, HELP_EN);
    // An entry is a line indented by two spaces that starts with the subcommand's names (`type-text / paste-text`);
    // the lines indented further under it continue it.
    let mut lines = Vec::new();
    let mut taking = false;
    for line in help.lines() {
        if let Some(entry) = line.strip_prefix("  ").filter(|entry| !entry.starts_with(' ')) {
            taking = entry_names(entry).contains(&command.as_str());
        } else if !line.starts_with("    ") {
            taking = false;
        }
        if taking { lines.push(line); }
    }
    if lines.is_empty() { return Some(help.to_string()); }
    Some(format!("shifu computer {command}\n{}\n\n{}", lines.join("\n"),
        crate::lang::tr("所有命令都可用的选项，以及要先申请的授权：shifu computer --help", "Options for every command, and the grant to ask for first: shifu computer --help")))
}

/// The subcommands a help entry names: its first word, and each word after a ` / `.
fn entry_names(entry: &str) -> Vec<&str> {
    let mut words = entry.split_whitespace();
    let mut names: Vec<&str> = words.next().into_iter().collect();
    while words.next() == Some("/") { names.extend(words.next()); }
    names
}

/// Whether `flag` takes the next word as its value in `command`, as the subcommand's own parser reads it.
fn takes_value(command: &str, flag: &str) -> bool {
    match command {
        "request" => matches!(flag, "--app" | "--for" | "--reason" | "--session" | "--timeout"),
        "revoke" => matches!(flag, "--conversation" | "--session"),
        _ if method_of(command).is_some() => option(command, flag).is_some_and(|(_, kind)| !matches!(kind, "bool" | "stdin")),
        // `doctor`, `install`, `permissions` and the rest take no option with a value.
        _ => false,
    }
}

pub fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        println!("{}", crate::lang::tr(HELP, HELP_EN));
        return Ok(());
    }
    // Before anything else: no grant, relay, helper or record is needed to read a subcommand's usage.
    if let Some(usage) = help_for(args) {
        println!("{usage}");
        return Ok(());
    }
    if args[0] == "guide" { return guide::run(&args[1..]); }
    #[cfg(target_os = "macos")]
    {
        if args[0] == "doctor" {
            if !args[1..].iter().all(|arg| arg == "--json") { return Err(crate::lang::tr("computer doctor 只接受 --json", "computer doctor only takes --json").into()); }
            let response = runtime::doctor()?;
            println!("{}", serde_json::to_string_pretty(&response).map_err(|e| e.to_string())?);
            if response["ok"] != true { return Err(crate::lang::tr("Computer Use 尚未就绪，下一步见上方 JSON", "Computer Use is not ready yet; see the next step in the JSON above").into()); }
            return Ok(());
        }
        if args[0] == "_serve" { return runtime::serve(); }
        if args[0] == "mcp" { return mcp::run(&args[1..]); }
        if args[0] == "install" {
            let response = runtime::install()?;
            println!("{}", serde_json::to_string_pretty(&response).map_err(|e| e.to_string())?);
            return Ok(());
        }
        if args[0] == "stop-all" || args[0] == "resume" {
            if !args[1..].iter().all(|arg| arg == "--json") { return Err(crate::trf!("computer {} 只接受 --json", "computer {} only takes --json", args[0])); }
            let dir = record::fixed_dir()?;
            let response = if args[0] == "stop-all" { record::stop_all(&dir, std::time::SystemTime::now())? }
                else { record::resume(&dir, std::time::SystemTime::now(), crate::sign::confirm_person)? };
            println!("{}", serde_json::to_string_pretty(&response).map_err(|e| e.to_string())?);
            return Ok(());
        }
        if args[0] == "request" {
            let wait = grants::parse_request(&args[1..])?.2;
            let token = grants::env_token();
            let since = std::time::SystemTime::now();
            // `--wait` while the person has stopped computer use: nothing could be approved, so nothing is asked.
            let stopped = if wait.is_some() { grants::stopped_wait(&record::fixed_dir()?, None) } else { None };
            let mut response = match stopped { Some(refusal) => refusal, None => ask_for_grant(&args[1..], token.clone())? };
            // `--wait`: the person's answer, read from the request and grant files; nothing else is started.
            let asked = response["result"]["requestId"].as_str().filter(|_| response["ok"] == true).map(str::to_string);
            if let (Some(timeout), Some(token), Some(id)) = (wait, token.as_deref(), asked.as_deref()) {
                let most = grants::human_duration(timeout);
                eprintln!("{}", crate::trf!("正在等本人在 Shifu 桌面应用里答复申请 {id}（最多 {most}）…", "Waiting up to {most} for the person to answer request {id} in the Shifu desktop app…"));
                response = grants::wait_for_answer(&record::fixed_dir()?, id, token, since, timeout, grants::WAIT_POLL);
            }
            println!("{}", serde_json::to_string_pretty(&response).map_err(|e| e.to_string())?);
            if response["ok"] == false {
                if asked.is_some() { return Err(crate::lang::tr("没有拿到授权，原因见上方 error", "No grant; see error above").into()); }
                return Err(crate::lang::tr("没有申请，原因见上方 error", "Nothing was asked; see error above").into());
            }
            return Ok(());
        }
        if args[0] == "revoke" {
            let response = revoke(&args[1..])?;
            println!("{}", serde_json::to_string_pretty(&response).map_err(|e| e.to_string())?);
            return Ok(());
        }
        if args[0] == "permissions" {
            if args.iter().any(|arg| arg == "--background-only") {
                return Err(crate::lang::tr("--background-only 不会打开权限窗口；请由本人单独处理权限", "--background-only does not open the permissions window; the person should handle permissions separately").into());
            }
            // The permission window is the way in to the screen: not while the person has stopped agents.
            let fixed = record::fixed_dir()?;
            let mut attempt = json!({"id":1,"method":"permissions","params":{}});
            let stopped_at_start = attribute(&mut attempt, std::env::var("SHIFU_ID").ok().as_deref(), grants::env_token().as_deref(), &fixed);
            // At the start (a Resume after it does not help), before setup and again just before the window opens.
            permissions_start(&fixed, attempt.clone(), stopped_at_start)?;
            // The permission window is the person's, as Resume is: macOS confirms the owner first (refused before any
            // dialog in a conversation). The readiness panel's button runs this too and gets the same dialog.
            crate::sign::confirm_owner(crate::lang::tr("打开 Shifu Computer Use 的权限窗口", "open the Shifu Computer Use permission window"))?;
            return runtime::permissions(|| permissions_allowed(&fixed, attempt));
        }
        let namespace = std::env::var("SHIFU_ID").unwrap_or_else(|_| "default".into());
        let fixed = record::fixed_dir()?;
        // Sampled before the request is parsed: --text-stdin and --value-stdin can block on a pipe across a Stop.
        let start = record::read_control(&fixed);
        let mut r = request(args, &namespace)?;
        let stopped_at_start = attribute_with(&mut r, std::env::var("SHIFU_ID").ok().as_deref(), grants::env_token().as_deref(), &fixed, start);
        // The launch secret Shifu gave this conversation's process; a name alone (SHIFU_ID, --session) holds nothing.
        if let Some(token) = grants::env_token() { r["grantTokens"] = json!([token]); }
        let stopped_refusal = stopped_at_start && record::guarded(r["method"].as_str().unwrap_or(""), &r["params"]);
        // Without a usable grant nothing is started: no relay, no helper, no idle wait. The relay checks again.
        if !stopped_refusal && let Some(refusal) = grant_precheck(&r, &fixed, std::time::SystemTime::now()) {
            let refusal = record::Relay::new(fixed.clone()).refuse_with(r, refusal);
            println!("{}", serde_json::to_string_pretty(&refusal).map_err(|e| e.to_string())?);
            return Err(crate::lang::tr("操作未完成，原因见上方 error", "The action did not complete; see error above").into());
        }
        let gate = foreground::Gate::from_environment(runtime::home()?)?;
        // A stopped guarded request, and any request but `capabilities` and `stop` on a locked screen, is refused in
        // this process: no relay is probed or replaced first.
        if !stopped_refusal && gate.screen_refusal(&r).is_none() {
            runtime::ensure_current_relay(&gate)?;
        }
        let mut response = dispatch(r, &gate, &fixed, stopped_at_start, runtime::call)?;
        hand_over(&mut response, runtime::persist_screenshot, &mut std::io::stdout().lock(), runtime::acknowledge)
            .map_err(|e| crate::trf!("无法输出结果：{e}", "Cannot write the result: {e}"))?;
        if response["ok"] == false { return Err(crate::lang::tr("操作未完成，原因见上方 error", "The action did not complete; see error above").into()); }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    Err(crate::lang::tr("computer use 目前只支持 macOS", "computer use only supports macOS for now").into())
}

/// `shifu computer request`: a request the person approves in the app, for the launch secret `token` this process
/// was given (`SHIFU_COMPUTER_TOKEN`). Without one there is nothing a grant could be bound to: refused as
/// `grant_needs_launch_token`.
#[cfg(target_os = "macos")]
fn ask_for_grant(args: &[String], token: Option<String>) -> Result<Value, String> {
    grants::parse_ask(args)?;
    let Some(token) = token else {
        let message = crate::lang::tr("这个进程没有 Shifu 给的启动令牌（SHIFU_COMPUTER_TOKEN），授权无从绑定，没有申请。由 Shifu 启动或重启这个 Agent（旧对话在下次启动时拿到令牌），或改用 MCP 服务器 shifu computer mcp 的 request_access 工具",
            "This process has no launch token from Shifu (SHIFU_COMPUTER_TOKEN), so a grant has nothing to bind to; nothing was asked. Start or restart the agent from Shifu (older conversations get one on their next start), or use the MCP server (shifu computer mcp) and its request_access tool");
        return Ok(json!({"ok":false,"error":{"code":"grant_needs_launch_token","message":message},
            "result":{"recovery":{"automaticRetry":false,"actionReported":false,"nextStep":"stop","message":message}}}));
    };
    file_request(&record::fixed_dir()?, args, &token, None)
}

/// Files a request (`shifu computer request`'s arguments) for `token`. Who asks, and the task the grant will hold
/// in, come from the token's launch record (the Shifu home and conversation Shifu launched it as), never from a
/// name or home the caller gives. `standalone` is an MCP connection's own token, which no launch stands behind: its
/// card says so (named by the connection's session, when it gave one) and its grant holds in no particular task.
/// The CLI and MCP's `request_access` both come here.
#[cfg(target_os = "macos")]
fn file_request(fixed: &std::path::Path, args: &[String], token: &str, standalone: Option<&str>) -> Result<Value, String> {
    let (ask, _) = grants::parse_ask(args)?;
    let now = std::time::SystemTime::now();
    if let Some(session) = standalone {
        let name = Some(session).filter(|n| crate::agent::is_safe_name(n) && n.len() <= 120).unwrap_or("mcp-client");
        let me = grants::Caller { name: name.to_string(), key: name.to_string() };
        return grants::request_with(fixed, &me, &grants::Card { launch: None, standalone: true }, token, None, &ask, now);
    }
    let Some(launch) = grants::launch_of(fixed, &grants::sha256_hex(token), now) else {
        return Ok(grants::launch_unknown_refusal());
    };
    // The task the grant will hold in. When it cannot be told (the task list unreadable, or the conversation in two
    // tasks), nothing is asked: a taskless grant would hold in any task.
    let task = crate::sign::task_membership(&launch.home, &launch.conversation)
        .map_err(|e| crate::trf!("看不出这个对话在哪个任务里（{e}），没有申请；稍后再试", "Cannot tell which task this conversation is in ({e}); nothing was asked. Try again shortly"))?;
    grants::request_with(fixed, &launch.caller(), &grants::Card { launch: Some(&launch), standalone: false }, token, task.as_deref(), &ask, now)
}

/// `shifu computer revoke [--conversation <name> | --all]`: anyone may take grants back; with neither, the grant of
/// this process's launch token.
#[cfg(target_os = "macos")]
fn revoke(args: &[String]) -> Result<Value, String> {
    let (mut all, mut conversation) = (false, None);
    let mut words = args.iter();
    while let Some(flag) = words.next() {
        match flag.as_str() {
            "--json" => {}
            "--all" => all = true,
            "--conversation" => conversation = Some(words.next().ok_or_else(|| crate::trf!("{flag} 缺少值", "{flag} needs a value"))?.clone()),
            // Accepted and ignored: the token, not the name, says whose grant it is.
            "--session" => { words.next(); }
            _ => return Err(crate::trf!("不认识的选项 {flag}", "Unknown option {flag}")),
        }
    }
    if all && conversation.is_some() { return Err(crate::lang::tr("--all 和 --conversation 只能选一个", "Use either --all or --conversation, not both").into()); }
    let own;
    let which = if all { grants::Which::All } else if let Some(name) = conversation.as_deref() { grants::Which::Conversation(name) } else {
        own = grants::env_token().map(|t| grants::sha256_hex(&t))
            .ok_or(crate::lang::tr("说明撤销谁的授权：--conversation <名字> 或 --all", "Say whose grants to revoke: --conversation <name> or --all"))?;
        grants::Which::Token(&own)
    };
    let revoked = grants::revoke(&record::fixed_dir()?, which, std::time::SystemTime::now())?;
    Ok(json!({"ok":true,"result":{"revoked":revoked}}))
}

/// The grant check, in this process before anything is started: a request with no usable grant (or a foreground
/// effect the grant does not cover) is refused here. The relay checks again just before dispatch.
#[cfg(target_os = "macos")]
fn grant_precheck(request: &Value, fixed: &std::path::Path, now: std::time::SystemTime) -> Option<Value> {
    let method = request["method"].as_str().unwrap_or("");
    // `capabilities` and `stop` (which ends this user's relay and helper) need no grant.
    if matches!(method, "handshake" | "stop") { return None; }
    // An unreadable switch is the relay's to refuse, as stopped.
    let generation = record::read_control(fixed).ok()?.generation;
    // A request accepted before a Stop that came since (an MCP call that waited, a read included): the Stop is why
    // it does not run, as the relay would say, not the grant the Stop took back.
    if request["stopGeneration"].as_u64().is_some_and(|g| g < generation) {
        return Some(record::stopped_refusal(None));
    }
    let tokens: Vec<String> = request["grantTokens"].as_array().map(|all| all.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let grant = match grants::find(fixed, &tokens, generation, now) {
        Err(denial) => return Some(grants::denial_refusal(&denial)),
        Ok(grant) => grant,
    };
    if let Err(refusal) = grants::check_task(fixed, &grant, now) { return Some(refusal); }
    if record::needs_foreground_grant(method, &request["params"]) && !grant.foreground { return Some(grants::foreground_refusal()); }
    (grants::wants_menubar(method, &request["params"]) && !grant.menubar).then(grants::menubar_refusal)
}

/// Saves the response's screenshot, writes and flushes the response, and only then tells the relay whether the
/// caller got both: a screenshot whose path never reached the caller (a closed output pipe) is not kept by the
/// relay either (no after image, no before image).
#[cfg(target_os = "macos")]
fn hand_over(response: &mut Value, persist: impl FnOnce(&mut Value) -> bool, out: &mut impl std::io::Write,
    acknowledge: impl FnOnce(bool)) -> std::io::Result<()> {
    let saved = persist(response);
    let printed = serde_json::to_string_pretty(response).map_err(std::io::Error::other)
        .and_then(|text| writeln!(out, "{text}")).and_then(|_| out.flush());
    acknowledge(saved && printed.is_ok());
    printed
}

/// Who is asking, for the action record, and the stop generation at the start of the request: noted before any idle
/// wait, so a Stop (even one followed by a Resume) during the wait cancels every later step. Every sub-request the
/// observation loop sends carries the same fields; the relay strips them before the helper.
#[cfg(target_os = "macos")]
/// Returns whether the switch was off (or unreadable) when the request started: such a request is only refused.
fn attribute(request: &mut Value, shifu_id: Option<&str>, token: Option<&str>, control: &std::path::Path) -> bool {
    attribute_with(request, shifu_id, token, control, record::read_control(control))
}

/// As `attribute`, with the switch as it was read when the command started. The conversation and its task come
/// from the launch record of `token` when Shifu launched it, else the name is `SHIFU_ID` (in no task): for the record
/// only, since the grant check reads the launch record itself.
#[cfg(target_os = "macos")]
fn attribute_with(request: &mut Value, shifu_id: Option<&str>, token: Option<&str>, fixed: &std::path::Path, start: Result<record::Control, String>) -> bool {
    let launch = token.and_then(|t| grants::launch_of(fixed, &grants::sha256_hex(t), std::time::SystemTime::now()));
    if let Some(launch) = launch {
        request["conversation"] = json!(launch.conversation);
        if let Ok(Some(task)) = crate::sign::task_membership(&launch.home, &launch.conversation) { request["task"] = json!(task); }
    } else if let Some(name) = shifu_id.filter(|n| crate::agent::is_safe_name(n)) {
        request["conversation"] = json!(name);
    }
    match start {
        Ok(state) => { request["stopGeneration"] = json!(state.generation); state.stopped }
        Err(_) => true,
    }
}

/// Sends a request through the foreground gate and the observation loop. A guarded request that started while the
/// switch was off (`stopped_at_start`) is refused here and recorded in this process: it never waits for the person,
/// never reaches a relay, and cannot run after a later Resume. Refusals by the foreground gate are recorded the
/// same way.
#[cfg(target_os = "macos")]
fn dispatch(request: Value, gate: &foreground::Gate, fixed: &std::path::Path, stopped_at_start: bool,
    mut call: impl FnMut(Value, &foreground::Gate) -> Result<Value, String>) -> Result<Value, String> {
    let guarded = record::guarded(request["method"].as_str().unwrap_or(""), &request["params"]);
    if stopped_at_start && guarded {
        return Ok(record::Relay::new(fixed.to_path_buf()).refuse(request, "computer_stopped"));
    }
    // What a refusal for a locked screen is recorded for: what changes the screen or takes the foreground, and a look
    // at the menu bar, as when they run.
    let audited = guarded || grants::wants_menubar(request["method"].as_str().unwrap_or(""), &request["params"]);
    // A locked screen: nothing on it can be read or acted on, so nothing is sent (the lock screen could even take the
    // keys). Only `capabilities` and `stop`, which do not touch the screen, go on.
    if let Some(refusal) = gate.screen_refusal(&request) {
        return Ok(if audited { record::Relay::new(fixed.to_path_buf()).refuse_with(request, refusal) } else { refusal });
    }
    let record_request = request.clone();
    let method = request["method"].as_str().unwrap_or("").to_string();
    let generation = request["stopGeneration"].as_u64();
    // Whether the relay may have recorded a refusal for this call: the request itself went out, or a relay from
    // before `preparing` refused a read that prepared it (a current relay echoes the mark, leaving that refusal to
    // this process; none records the typing question).
    let mut sent = false;
    let response = observation::execute_gated(request, gate, |r: Value, gate: &foreground::Gate| {
        let prepares = r["preparing"] == true;
        let question = r["method"] == "typingState";
        if !prepares { sent = true; }
        // Between the typing questions, the switch as the relay reads it for the action: a Stop since the action was
        // accepted (even one already lifted) ends the wait, as the action's own refusal.
        if r["method"] == "typingState" && let Some(accepted) = generation {
            match record::read_control(fixed) {
                Ok(control) if control.generation == accepted && !control.stopped => {}
                Ok(_) => return Ok(record::stopped_refusal(None)),
                Err(e) => return Ok(record::stopped_refusal(Some(e))),
            }
        }
        let mut response = call(r, gate);
        if prepares && let Ok(reply) = &mut response {
            let echoed = reply.as_object_mut().and_then(|o| o.remove("preparing")).is_some_and(|v| v == true);
            if !echoed && !question && reply["ok"] == false && reply["result"]["notSent"] != true { sent = true; }
        }
        response
    })?;
    let written = sent && response["result"]["notSent"] != true;
    let local = match response["error"]["code"].as_str() {
        // The gates' refusals before anything was written; the helper's own (typing just before dispatch) went
        // through the relay, which recorded it.
        Some(code @ ("user_active" | "foreground_disabled")) if guarded && !written => Some(code),
        // The typing question's answer that ended the wait (a Stop, a protected app), or a Stop met by a read marked
        // `preparing`: the action was never sent, and is recorded here as itself.
        Some(code) if guarded && !written && foreground::ENDS_TYPING_WAIT.contains(&code) => Some(code),
        // The screen locked during a wait: the request was not written, or the rest of a read that may take the
        // foreground (an action that ran has its own answer and record).
        Some(code @ "screen_locked") if audited => Some(code),
        // A helper without a capability the request needs: refused before the request is sent, and recorded here.
        Some(code @ ("feature_unsupported" | "background_only_unsupported")) if !sent && method != "handshake" => Some(code),
        // A Stop or a protection met by a read that prepared the request: recorded here as the request, which a
        // current relay leaves to this process (an older one recorded the read itself, and `sent` says so).
        Some(code) if !sent && method != "handshake"
            && (matches!(code, "computer_stopped" | "client_outdated") || record::PROTECTION_CODES.contains(&code)) => Some(code),
        _ => None,
    };
    if let Some(code) = local { record::Relay::new(fixed.to_path_buf()).refuse(record_request, code); }
    Ok(response)
}

/// A `permissions` that started while stopped is refused at once, even if the person resumed since: Resume keeps
/// the generation, so the later checks alone would let it through. Otherwise as `permissions_allowed`.
#[cfg(target_os = "macos")]
fn permissions_start(fixed: &std::path::Path, attempt: Value, stopped_at_start: bool) -> Result<(), String> {
    if !stopped_at_start { return permissions_allowed(fixed, attempt); }
    refuse_permissions(fixed, attempt, record::stopped_refusal(None))
}

#[cfg(target_os = "macos")]
fn refuse_permissions(fixed: &std::path::Path, attempt: Value, refusal: Value) -> Result<(), String> {
    record::Relay::new(fixed.to_path_buf()).refuse(attempt, "computer_stopped");
    println!("{}", serde_json::to_string_pretty(&refusal).map_err(|e| e.to_string())?);
    Err(crate::lang::tr("已停止（Stop），未打开权限窗口", "Stopped (Stop); the permissions window was not opened").into())
}

/// The generation read when `permissions` started (in `attempt`) must still be current, and running, just before
/// the window opens; otherwise the refusal is printed and recorded.
#[cfg(target_os = "macos")]
fn permissions_allowed(fixed: &std::path::Path, attempt: Value) -> Result<(), String> {
    let Err(refusal) = record::still_running(fixed, attempt["stopGeneration"].as_u64().or(Some(u64::MAX))) else { return Ok(()) };
    refuse_permissions(fixed, attempt, refusal)
}

pub fn request(args: &[String], namespace: &str) -> Result<Value, String> {
    let command = args.first().ok_or(crate::lang::tr("缺少 computer 子命令", "Missing computer subcommand"))?.as_str();
    let method = method_of(command).ok_or_else(|| crate::trf!("不认识的 computer 子命令 {command}", "Unknown computer subcommand {command}"))?;
    let mut params = json!({"session": namespace});
    let mut seen = HashSet::new();
    let mut words = args[1..].iter();
    while let Some(flag) = words.next() {
        if flag == "--json" { continue; }
        let Some((key, kind)) = option(command, flag) else { return Err(crate::trf!("不认识的选项 {flag}", "Unknown option {flag}")) };
        if !seen.insert(key) { return Err(crate::trf!("选项重复：{flag}", "Repeated option: {flag}")); }
        let value = match kind {
            "bool" => json!(true),
            "stdin" => {
                let mut text = String::new();
                std::io::stdin().take(1024 * 1024 + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
                if text.len() > 1024 * 1024 { return Err(crate::lang::tr("输入文字超过 1 MB", "Input text is over 1 MB").into()); }
                json!(text)
            }
            _ => {
                let text = words.next().ok_or_else(|| crate::trf!("{flag} 缺少值", "{flag} needs a value"))?;
                match kind {
                    "integer" => json!(text.parse::<u32>().map_err(|_| crate::trf!("{flag} 需要非负整数", "{flag} needs a non-negative integer"))?),
                    "signed" => {
                        let n = text.parse::<f64>().map_err(|_| crate::trf!("{flag} 需要数字", "{flag} needs a number"))?;
                        if !n.is_finite() { return Err(crate::trf!("{flag} 需要有限数字", "{flag} needs a finite number")); }
                        json!(n)
                    }
                    "number" => {
                        let n = text.parse::<f64>().map_err(|_| crate::trf!("{flag} 需要数字", "{flag} needs a number"))?;
                        if !n.is_finite() || n < 0.0 { return Err(crate::trf!("{flag} 需要非负有限数字", "{flag} needs a non-negative finite number")); }
                        json!(n)
                    }
                    _ => json!(text),
                }
            }
        };
        params[key] = value;
    }
    let display_zoom = command == "zoom" && (!params["display"].is_null() || params["menubar"] == true);
    if !matches!(command, "capabilities" | "list-apps" | "stop" | "get-desktop-state") && !display_zoom && params["app"].as_str().is_none_or(|s| s.trim().is_empty()) {
        return Err(crate::lang::tr("请用 --app 明确要操作的应用", "Name the app to operate with --app").into());
    }
    if seen.contains("windowId") && seen.contains("windowIndex") {
        return Err(crate::lang::tr("--window-id 和 --window-index 只能选一个", "Use either --window-id or --window-index, not both").into());
    }
    observation::validate(method, &params)?;
    Ok(json!({"id": 1, "method": method, "params": params}))
}

/// The helper method of a request subcommand (`request` reads its options); `None` for the other subcommands.
fn method_of(command: &str) -> Option<&'static str> {
    Some(match command {
        "capabilities" => "handshake", "list-apps" => "listApps", "list-windows" => "listWindows",
        "get-app-state" => "getAppState", "click" => "click", "set-value" => "setValue",
        "type-text" => "typeText", "paste-text" => "pasteText", "press-key" => "pressKey",
        "hotkey" => "hotkey", "scroll" => "scroll", "drag" => "drag",
        "perform-secondary-action" => "performSecondaryAction", "stop" => "stop",
        "get-desktop-state" => "getDesktopState", "zoom" => "zoom",
        _ => return None,
    })
}

/// An option of the request subcommands: the parameter it sets and how its value is read (`bool` and `stdin` take
/// no word after them). `None` for an option they do not have.
fn option(command: &str, flag: &str) -> Option<(&'static str, &'static str)> {
    Some(match flag {
        "--app" => ("app", "text"), "--session" => ("session", "text"),
        "--window-id" => ("windowId", "integer"), "--window-index" => ("windowIndex", "integer"),
        "--element-index" => ("elementIndex", "integer"),
        "--from-element-index" => ("fromElementIndex", "integer"), "--to-element-index" => ("toElementIndex", "integer"),
        // A zoom region may start left of or above the window; the helper clips it.
        "--x" if command == "zoom" => ("x", "signed"), "--y" if command == "zoom" => ("y", "signed"),
        "--x" => ("x", "number"), "--y" => ("y", "number"),
        "--width" => ("width", "number"), "--height" => ("height", "number"),
        "--display" => ("display", "integer"), "--capture-id" => ("captureId", "text"),
        "--menubar" if command == "zoom" => ("menubar", "bool"),
        "--element-frames" => ("elementFrames", "bool"),
        "--from-x" => ("fromX", "number"), "--from-y" => ("fromY", "number"),
        "--to-x" => ("toX", "number"), "--to-y" => ("toY", "number"),
        "--direction" => ("direction", "text"), "--pages" => ("pages", "number"),
        "--text" => ("text", "text"), "--value" => ("value", "text"), "--key" => ("key", "text"),
        "--action" => ("action", "text"), "--mouse-button" => ("mouseButton", "text"),
        "--modifiers" => ("modifiers", "text"), "--click-count" => ("clickCount", "integer"),
        "--no-screenshot" => ("noScreenshot", "bool"), "--restore-window" => ("restoreWindow", "bool"),
        "--keep-foreground" => ("keepForeground", "bool"),
        "--screenshot-format" => ("screenshotFormat", "text"),
        "--screenshot-scale" => ("screenshotScale", "number"),
        "--screenshot-max-edge" => ("screenshotMaxEdge", "integer"),
        "--full-tree" => ("fullTree", "bool"),
        "--background-only" => ("backgroundOnly", "bool"),
        "--match" => ("match", "text"), "--limit" => ("limit", "integer"),
        "--role" => ("role", "text"), "--within" => ("within", "integer"), "--ancestors" => ("ancestors", "bool"),
        "--wait-for" => ("waitFor", "text"), "--timeout-ms" => ("timeoutMs", "integer"),
        "--idle-wait-ms" => ("idleWaitMs", "integer"),
        "--wait-for-gone" => ("waitForGone", "text"),
        "--wait-for-enabled" => ("waitForEnabled", "text"),
        "--wait-for-window" => ("waitForWindow", "text"),
        "--expect-path" => ("expectPath", "text"), "--expect-missing-path" => ("expectMissingPath", "text"),
        "--foreground-fallback" => ("foregroundFallback", "bool"),
        "--snapshot-id" => ("snapshotId", "text"),
        "--text-stdin" => ("text", "stdin"), "--value-stdin" => ("value", "stdin"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    /// tmux gives a pane's command to the person's login shell, whichever that is. Codex gets the higher limit and the
    /// person's variables as they were.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_codex_pane_command_starts_under_every_login_shell() {
        use std::os::unix::process::CommandExt;
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: getrlimit writes one rlimit into the storage given.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
        let show = r#"/bin/sh -c 'echo "$soft $target"; ulimit -Sn'"#;
        for hard in [limit.rlim_max, 512] {
            if hard > limit.rlim_max || hard < 256 { continue; }
            for shell in ["/bin/zsh", "/bin/bash", "/bin/ksh", "/bin/dash", "/bin/csh", "/bin/tcsh"] {
                for with_token in [true, false] {
                    let mut pane = std::process::Command::new(shell);
                    pane.arg("-c").arg(codex_pane_command(show.into(), with_token))
                        // No startup file of the person running the test.
                        .env_clear().env("PATH", "/usr/bin:/bin").env("SHELL", shell).env("HOME", "/var/empty")
                        .env("soft", "mine").env("target", "arm64");
                    // SAFETY: only setrlimit, in the forked child.
                    unsafe {
                        pane.pre_exec(move || {
                            let low = libc::rlimit { rlim_cur: 256, rlim_max: hard };
                            if libc::setrlimit(libc::RLIMIT_NOFILE, &low) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
                        });
                    }
                    let out = pane.output().unwrap();
                    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("mine arm64\n{}\n", hard.min(4096)),
                        "{shell}, with a token: {with_token}: {}", String::from_utf8_lossy(&out.stderr));
                }
            }
        }
    }

    #[test]
    fn a_launch_token_is_taken_only_from_its_own_private_file() {
        use std::os::unix::fs::PermissionsExt;
        let home = crate::test_common::test_dir::root().join(format!("shifu-launch-ids-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        // Something of the person's that must never be touched.
        let victim = home.join("notes.txt");
        std::fs::write(&victim, "keep me").unwrap();
        let (id, file, _) = write_launch_token(&home).unwrap();
        assert!(launch_token_id(&id));
        let wrapped = with_launch_token_in(&home, None, "/bin/shifu", "codex", "claude-a", None);
        assert!(!wrapped.0.contains("launch-tokens"), "the command names an ID, not a path: {}", wrapped.0);
        assert!(wrapped.0.starts_with("'/bin/shifu' _with-token "), "{}", wrapped.0);
        let _ = std::fs::remove_file(wrapped.1.expect("a secret"));
        // A path, a relative name or any other word is refused before anything is opened.
        for bad in [victim.to_str().unwrap(), "../notes.txt", "notes.txt", "", "0123456789ABCDEF", "0123456789abcde", "0123456789abcdef0"] {
            assert!(take_launch_token(&home, bad).is_err(), "{bad:?}");
        }
        // A link with a valid ID to the person's file, a file that is too open, or one with other contents: refused,
        // and both stay.
        let dir = launch_token_dir(&home);
        std::os::unix::fs::symlink(&victim, dir.join("00000000000000aa")).unwrap();
        assert!(take_launch_token(&home, "00000000000000aa").is_err());
        std::fs::write(dir.join("00000000000000bb"), "a".repeat(64)).unwrap();
        std::fs::set_permissions(dir.join("00000000000000bb"), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(take_launch_token(&home, "00000000000000bb").is_err());
        std::fs::write(dir.join("00000000000000cc"), "not a token").unwrap();
        std::fs::set_permissions(dir.join("00000000000000cc"), std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(take_launch_token(&home, "00000000000000cc").is_err());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
        for kept in ["00000000000000aa", "00000000000000bb", "00000000000000cc"] { assert!(dir.join(kept).symlink_metadata().is_ok(), "{kept}"); }
        // The real one: read once and gone; a second take finds nothing.
        let token = take_launch_token(&home, &id).unwrap().expect("the secret");
        assert!(token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!file.exists());
        assert_eq!(take_launch_token(&home, &id), Ok(None));
        // A folder that is not private is not trusted.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (again, _, _) = write_launch_token(&home).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(take_launch_token(&home, &again).is_err());
        assert!(dir.join(&again).exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    use super::*;
    fn args(words: &[&str]) -> Vec<String> { words.iter().map(|s| s.to_string()).collect() }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_request_made_while_stopped_is_refused_at_once_and_not_run_after_a_resume() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-dispatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        record::stop_all(&control, std::time::SystemTime::now()).unwrap();
        let resume_dir = control.clone();
        let waited = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = waited.clone();
        let gate = foreground::Gate {
            mode: foreground::Mode::WhenIdle, idle_seconds: 10.0, sleep: Box::new(|_| {}), clock: None, stop: Box::new(|| false), typing_wait: false,
            screen_locked: Box::new(|| None), in_desktop_session: || true, admitted: Default::default(),
            person_idle: Box::new(move || {
                // Were the request to wait, the person resumes meanwhile.
                seen.set(true);
                record::resume(&resume_dir, std::time::SystemTime::now(), |_| Ok(())).unwrap();
                Some(100.0)
            }),
        };
        let mut r = request(&args(&["click", "--app", "x", "--element-index", "1", "--restore-window"]), "a").unwrap();
        let stopped_at_start = attribute(&mut r, None, None, &control);
        assert!(stopped_at_start);
        // The person resumes before the request is dispatched: it still started while stopped.
        record::resume(&control, std::time::SystemTime::now(), |_| Ok(())).unwrap();
        let response = dispatch(r, &gate, &control, stopped_at_start, |_, _| panic!("sent to a relay")).unwrap();
        assert_eq!(response["error"]["code"], "computer_stopped");
        assert!(!waited.get(), "it did not wait for the person");
        let day = std::fs::read_dir(control.join("actions")).unwrap().flatten().find(|e| e.path().extension().is_some_and(|x| x == "jsonl")).unwrap();
        assert!(std::fs::read_to_string(day.path()).unwrap().contains("computer_stopped"), "the refusal is recorded");
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn without_a_usable_grant_the_cli_refuses_before_starting_anything() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-precheck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        let now = std::time::SystemTime::now();
        let read = request(&args(&["list-apps"]), "a").unwrap();
        assert_eq!(grant_precheck(&read, &control, now).unwrap()["error"]["code"], "grant_required");
        assert!(grant_precheck(&request(&args(&["capabilities"]), "a").unwrap(), &control, now).is_none(), "capabilities needs no grant");
        assert!(grant_precheck(&request(&args(&["stop"]), "a").unwrap(), &control, now).is_none(), "stop needs no grant");
        let me = grants::Caller { name: "a".into(), key: "a".into() };
        let ask = grants::Ask { apps: vec!["com.apple.TextEdit".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "x".into() };
        let token = grants::sha256_hex("launch a");
        let home = control.join("shifu-home");
        grants::register_launch(&control, &token, &home, "a", None, now).unwrap();
        let asked = grants::request(&control, &me, &token, None, &ask, now).unwrap();
        grants::approve(&control, asked["result"]["requestId"].as_str().unwrap(), now).unwrap();
        let tokens = json!([token]);
        let mut read = read;
        // The name alone (a second process with the same SHIFU_ID or --session) holds nothing.
        read["conversation"] = json!("a");
        assert_eq!(grant_precheck(&read, &control, now).unwrap()["error"]["code"], "grant_required");
        read["grantTokens"] = tokens.clone();
        assert!(grant_precheck(&read, &control, now).is_none());
        // Its task, from the launch record, could not be told: refused, never taken for "in no task".
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("tasks.json"), "{ not json").unwrap();
        assert_eq!(grant_precheck(&read, &control, now).unwrap()["error"]["code"], "task_unknown");
        // Moved into a task the grant was not approved in.
        std::fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-1","name":"One","agents":["a"]}]}"#).unwrap();
        assert_eq!(grant_precheck(&read, &control, now).unwrap()["error"]["code"], "grant_scope");
        std::fs::remove_file(home.join("tasks.json")).unwrap();
        // A token Shifu no longer remembers launching stands for no one.
        grants::forget_launches(&control, &home, "a", now);
        assert_eq!(grant_precheck(&read, &control, now).unwrap()["error"]["code"], "grant_required");
        grants::register_launch(&control, &token, &home, "a", None, now).unwrap();
        assert!(grant_precheck(&read, &control, now).is_none());
        // A clipboard shortcut is a foreground step.
        let mut paste = request(&args(&["hotkey", "--app", "com.apple.TextEdit", "--key", "cmd+v"]), "a").unwrap();
        paste["grantTokens"] = tokens.clone();
        assert_eq!(grant_precheck(&paste, &control, now).unwrap()["error"]["code"], "grant_scope");
        // A foreground request the grant does not cover is refused before any idle wait.
        let mut fore = request(&args(&["click", "--app", "com.apple.TextEdit", "--element-index", "1", "--restore-window"]), "a").unwrap();
        fore["grantTokens"] = tokens;
        assert_eq!(grant_precheck(&fore, &control, now).unwrap()["error"]["code"], "grant_scope");
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_response_that_could_not_be_printed_is_not_confirmed_to_the_relay() {
        use std::os::unix::net::UnixStream;
        let response = json!({"ok":true,"result":{"screenshot":{"path":"/tmp/shot.png"}}});
        // The screenshot was saved, but the caller closed its end of the output pipe.
        let (mut out, reader) = UnixStream::pair().unwrap();
        drop(reader);
        let mut confirmed = None;
        let result = hand_over(&mut response.clone(), |_| true, &mut out, |ok| confirmed = Some(ok));
        assert!(result.is_err());
        assert_eq!(confirmed, Some(false), "the relay was told the caller had the screenshot");
        // Printed and saved: ok. Printed but not saved: failed.
        let mut printed = Vec::new();
        hand_over(&mut response.clone(), |_| true, &mut printed, |ok| confirmed = Some(ok)).unwrap();
        assert_eq!(confirmed, Some(true));
        assert!(String::from_utf8(printed).unwrap().contains("/tmp/shot.png"));
        hand_over(&mut response.clone(), |_| false, &mut Vec::new(), |ok| confirmed = Some(ok)).unwrap();
        assert_eq!(confirmed, Some(false));
    }

    /// A click with --wait-for-window that a Stop then Resume invalidated: one record for one refusal, whether the
    /// relay is current (it leaves the preparing read's refusal to the CLI) or from before `preparing` (it records it).
    #[cfg(target_os = "macos")]
    #[test]
    fn a_stopped_click_that_reads_windows_first_is_recorded_once_by_either_relay() {
        for current in [true, false] {
            let control = crate::test_common::test_dir::root().join(format!("shifu-prepared-{current}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&control);
            let mut r = request(&args(&["click", "--app", "x", "--x", "1", "--y", "1", "--wait-for-window", "Done", "--timeout-ms", "100"]), "a").unwrap();
            assert!(!attribute(&mut r, None, None, &control));
            record::stop_all(&control, std::time::SystemTime::now()).unwrap();
            record::resume(&control, std::time::SystemTime::now(), |_| Ok(())).unwrap();
            // With the typing question on, as outside tests (the person is not typing).
            let gate = foreground::Gate { typing_wait: true, ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
            let helper = |r: &Value| -> Result<Value, String> {
                Ok(match r["method"].as_str().unwrap() {
                    "handshake" => json!({"id":1,"ok":true,"result":{"supports":{"windows":{"offscreenDiscovery":true}}}}),
                    "typingState" => json!({"id":1,"ok":true,"result":{"pid":45,"typing":false}}),
                    other => panic!("{other} reached the helper"),
                })
            };
            let mut relay = record::Relay::new(control.clone());
            // The relay on main: knows no mark (it passes it on, and echoes nothing), refuses a request with a stale
            // generation and records it (one it has no kind for as get-app-state).
            let mut old_rows = Vec::new();
            let mut methods = Vec::new();
            let response = if current {
                dispatch(r, &gate, &control, false, |r, _| { methods.push(r["method"].as_str().unwrap().to_string()); relay.handle(r, helper) }).unwrap()
            } else {
                dispatch(r, &gate, &control, false, |r, _| {
                    methods.push(r["method"].as_str().unwrap().to_string());
                    if r["stopGeneration"].as_u64().is_some_and(|g| g != record::read_control(&control).unwrap().generation) {
                        old_rows.push(record::kind(r["method"].as_str().unwrap()).unwrap_or("get-app-state"));
                        return Ok(record::stopped_refusal(None));
                    }
                    helper(&r)
                }).unwrap()
            };
            // Either relay refuses the handshake, which carries the generation; only the current one leaves the row
            // to the CLI (it echoes the mark), and the CLI never shows the echo.
            assert_eq!(methods, ["handshake"], "current {current}");
            assert!(response.get("preparing").is_none(), "{response}");
            assert_eq!(response["error"]["code"], "computer_stopped", "{response}");
            let rows: Vec<Value> = std::fs::read_dir(control.join("actions")).map(|days| days.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
                .flat_map(|e| std::fs::read_to_string(e.path()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<Value>>())
                .collect()).unwrap_or_default();
            assert_eq!(rows.len() + old_rows.len(), 1, "current {current}: {rows:?} {old_rows:?}");
            if current { assert_eq!((rows[0]["kind"].as_str(), rows[0]["app"].as_str()), (Some("click"), Some("x"))); } else { assert!(rows.is_empty()); }
            let _ = std::fs::remove_dir_all(&control);
        }
    }

    /// An action whose grant is gone by the time the relay sees its first preparing read (the handshake): refused
    /// there, before the helper sees anything, and recorded once, by the CLI, as the action with its own app.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_grant_refusal_of_a_preparing_read_is_recorded_once_as_the_action() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-prepared-grant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        std::fs::create_dir_all(&control).unwrap();
        let mut r = request(&args(&["click", "--app", "com.apple.TextEdit", "--x", "1", "--y", "1", "--wait-for-window", "Done", "--timeout-ms", "100"]), "a").unwrap();
        assert!(!attribute(&mut r, Some("a"), None, &control));
        // A token whose grant was never approved (or was revoked after the CLI's own check).
        r["grantTokens"] = json!([grants::sha256_hex("launch a")]);
        let gate = foreground::Gate { typing_wait: true, ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
        let mut relay = record::Relay::new(control.clone());
        relay.test_grant = None;
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |f| panic!("{} reached the helper", f["method"]))).unwrap();
        assert_eq!(response["error"]["code"], "grant_required", "{response}");
        assert!(response.get("preparing").is_none());
        let rows: Vec<Value> = std::fs::read_dir(control.join("actions")).map(|days| days.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .flat_map(|e| std::fs::read_to_string(e.path()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<Value>>())
            .collect()).unwrap_or_default();
        assert_eq!(rows.iter().map(|l| (l["kind"].clone(), l["app"].clone(), l["error"]["code"].clone())).collect::<Vec<_>>(),
            [(json!("click"), json!("com.apple.TextEdit"), json!("grant_required"))]);
        let _ = std::fs::remove_dir_all(&control);
    }

    /// A foreground click on a protected app that first lists the app's windows: the relay refuses that read with
    /// the protection and leaves it to the CLI, which records the click once.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_protected_app_refusing_the_window_list_is_recorded_once_as_the_click() {
      for current in [true, false] {
        let control = crate::test_common::test_dir::root().join(format!("shifu-prepared-protected-{current}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        std::fs::create_dir_all(&control).unwrap();
        let mut r = request(&args(&["click", "--app", "com.1password.1password", "--x", "1", "--y", "1", "--restore-window",
            "--wait-for-window", "Done", "--timeout-ms", "100"]), "a").unwrap();
        assert!(!attribute(&mut r, None, None, &control));
        // Idle: admitted to the foreground, so no typing question.
        let gate = foreground::Gate { typing_wait: true, ..foreground::test_gate(foreground::Mode::WhenIdle, vec![100.0]) };
        let mut relay = record::Relay::new(control.clone());
        let mut forwarded = Vec::new();
        let mut helper = |f: &Value| {
            forwarded.push(f["method"].as_str().unwrap().to_string());
            Ok(match f["method"].as_str().unwrap() {
                "handshake" => json!({"id":1,"ok":true,"result":{"supports":{"windows":{"offscreenDiscovery":true},"input":{"foregroundRestore":true}}}}),
                "listWindows" => json!({"id":1,"ok":false,"error":{"code":"app_blocked","message":"blocked"}}),
                other => panic!("{other} was sent"),
            })
        };
        // The relay on main records a protection refusal of a read itself (as list-windows) and echoes no mark.
        let mut old_rows = 0;
        let response = if current {
            dispatch(r, &gate, &control, false, |r, _| relay.handle(r, &mut helper)).unwrap()
        } else {
            dispatch(r, &gate, &control, false, |r, _| {
                let reply = helper(&r);
                if reply.as_ref().is_ok_and(|v: &Value| v["error"]["code"] == "app_blocked") { old_rows += 1; }
                reply
            }).unwrap()
        };
        assert_eq!(forwarded, ["handshake", "listWindows"]);
        assert_eq!(response["error"]["code"], "app_blocked", "{response}");
        let rows: Vec<Value> = std::fs::read_dir(control.join("actions")).map(|days| days.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .flat_map(|e| std::fs::read_to_string(e.path()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<Value>>())
            .collect()).unwrap_or_default();
        assert_eq!(rows.len() + old_rows, 1, "current {current}: {rows:?}");
        if current {
            assert_eq!((rows[0]["kind"].as_str(), rows[0]["app"].as_str(), rows[0]["error"]["code"].as_str()),
                (Some("click"), Some("com.1password.1password"), Some("app_blocked")));
        }
        let _ = std::fs::remove_dir_all(&control);
      }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_stop_while_the_text_is_still_arriving_on_stdin_cancels_the_request() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-stdin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        // The switch is read when the command starts; the person stops and resumes while the pipe is still open.
        let start = record::read_control(&control);
        record::stop_all(&control, std::time::SystemTime::now()).unwrap();
        record::resume(&control, std::time::SystemTime::now(), |_| Ok(())).unwrap();
        let mut r = request(&args(&["type-text", "--app", "x", "--text", "late"]), "a").unwrap();
        assert!(!attribute_with(&mut r, None, None, &control, start));
        let gate = foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]);
        let mut relay = record::Relay::new(control.clone());
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |_| panic!("typed"))).unwrap();
        assert_eq!(response["error"]["code"], "computer_stopped", "{response}");
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn permissions_asked_while_stopped_is_refused_even_if_the_person_resumes_right_after() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-permissions-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        record::stop_all(&control, std::time::SystemTime::now()).unwrap();
        let mut attempt = json!({"id":1,"method":"permissions","params":{}});
        let stopped_at_start = attribute(&mut attempt, None, None, &control);
        assert!(stopped_at_start);
        // Resume between the first read and the next: it keeps the generation, so only the start state can tell.
        record::resume(&control, std::time::SystemTime::now(), |_| Ok(())).unwrap();
        assert!(permissions_allowed(&control, attempt.clone()).is_ok(), "the later check alone would pass");
        assert!(permissions_start(&control, attempt, stopped_at_start).is_err());
        let day = std::fs::read_dir(control.join("actions")).unwrap().flatten().find(|e| e.path().extension().is_some_and(|x| x == "jsonl")).unwrap();
        assert!(std::fs::read_to_string(day.path()).unwrap().contains("\"kind\":\"permissions\""), "the refusal is recorded");
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_stop_while_the_helper_is_set_up_keeps_the_permissions_window_closed() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-permissions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        let helper = control.join("Shifu Computer Use.app/Contents/MacOS/shifu-computer-use-macos");
        let open_with = |during_setup: &dyn Fn()| {
            let mut attempt = json!({"id":1,"method":"permissions","params":{}});
            attribute(&mut attempt, None, None, &control);
            permissions_allowed(&control, attempt.clone()).unwrap();
            let opened = std::cell::Cell::new(false);
            // A fake installer: copying and verifying the helper takes a while, and the person stops agents meanwhile.
            let result = runtime::open_permissions(|| { during_setup(); Ok(helper.clone()) },
                || permissions_allowed(&control, attempt), |_| { opened.set(true); Ok(()) });
            (result, opened.get())
        };
        let (result, opened) = open_with(&|| { record::stop_all(&control, std::time::SystemTime::now()).unwrap(); });
        assert!(result.is_err() && !opened, "the window opened after a Stop during setup");
        let day = std::fs::read_dir(control.join("actions")).unwrap().flatten().find(|e| e.path().extension().is_some_and(|x| x == "jsonl")).unwrap();
        assert!(std::fs::read_to_string(day.path()).unwrap().contains("\"kind\":\"permissions\""), "the refusal is recorded");
        // A Stop and a Resume during setup still count: the generation moved on.
        record::resume(&control, std::time::SystemTime::now(), |_| Ok(())).unwrap();
        let (result, opened) = open_with(&|| {
            record::stop_all(&control, std::time::SystemTime::now()).unwrap();
            record::resume(&control, std::time::SystemTime::now(), |_| Ok(())).unwrap();
        });
        assert!(result.is_err() && !opened);
        let (result, opened) = open_with(&|| {});
        assert!(result.is_ok() && opened, "{result:?}");
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_foreground_request_refused_by_the_gate_is_recorded_without_being_sent() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-gate-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        let gate = foreground::Gate { mode: foreground::Mode::Never, idle_seconds: 10.0, sleep: Box::new(|_| {}), clock: None, stop: Box::new(|| false), typing_wait: false,
            person_idle: Box::new(|| Some(0.0)), screen_locked: Box::new(|| None), in_desktop_session: || true, admitted: Default::default() };
        let r = request(&args(&["paste-text", "--app", "x", "--text", "hello"]), "a").unwrap();
        let mut relay = record::Relay::new(control.clone());
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |_| panic!("dispatched"))).unwrap();
        assert_eq!(response["error"]["code"], "foreground_disabled");
        let day = std::fs::read_dir(control.join("actions")).unwrap().flatten().find(|e| e.path().extension().is_some_and(|x| x == "jsonl")).unwrap();
        let line: Value = serde_json::from_str(std::fs::read_to_string(day.path()).unwrap().trim()).unwrap();
        assert_eq!((&line["kind"], &line["error"]), (&json!("paste-text"), &json!({"code":"foreground_disabled"})));
        assert!(!line.to_string().contains("hello"));
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_request_refused_here_for_a_missing_helper_capability_is_recorded_once() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-capability-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        let gate = foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]);
        let mut relay = record::Relay::new(control.clone());
        // The helper answers the handshake without `actions.typeTextElement`.
        let mut r = request(&args(&["type-text", "--app", "x", "--element-index", "3", "--text", "secret words"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |r| {
            assert_eq!(r["method"], "handshake", "the type-text request was sent");
            Ok(json!({"id":1,"ok":true,"result":{"supports":{"actions":{}}}}))
        })).unwrap();
        assert_eq!(response["error"]["code"], "feature_unsupported");
        let lines = || -> Vec<Value> {
            let day = std::fs::read_dir(control.join("actions")).unwrap().flatten().find(|e| e.path().extension().is_some_and(|x| x == "jsonl")).unwrap();
            std::fs::read_to_string(day.path()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        };
        let records = lines();
        assert_eq!(records.len(), 1, "{records:?}");
        assert_eq!((&records[0]["kind"], &records[0]["error"]), (&json!("type-text"), &json!({"code":"feature_unsupported"})));
        assert!(!records[0].to_string().contains("secret words"));
        // Refused by the relay instead (an outdated helper): the relay's record is the only one.
        relay.helper_current = false;
        let mut r = request(&args(&["click", "--app", "x", "--element-index", "1"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |_| panic!("dispatched"))).unwrap();
        assert_eq!(response["error"]["code"], "feature_unsupported");
        assert_eq!(lines().len(), 2);
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    fn typing_record_rows(control: &std::path::Path) -> Vec<Value> {
        let Ok(days) = std::fs::read_dir(control.join("actions")) else { return Vec::new() };
        days.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .flat_map(|e| std::fs::read_to_string(e.path()).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).collect::<Vec<_>>()).collect()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_action_held_back_while_the_person_types_is_recorded_once_and_never_sent() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-typing-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        let gate = foreground::Gate { typing_wait: true, ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
        let mut relay = record::Relay::new(control.clone());
        // The wait limit goes through the real parser and its checks, as a caller would give it.
        let mut r = request(&args(&["click", "--app", "x", "--x", "1", "--y", "1", "--idle-wait-ms", "1000"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let mut asked = 0;
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |f| {
            assert_eq!(f["method"], "typingState", "the click was sent");
            asked += 1;
            Ok(json!({"id":1,"ok":true,"result":{"pid":45,"typing":true,"secondsSinceKey":0.2,"typingWindowSeconds":3}}))
        })).unwrap();
        assert_eq!(response["error"]["code"], "user_active");
        assert_eq!(response["result"]["foregroundGate"]["reason"], "typing");
        assert!(asked > 1, "it did not wait");
        let rows = typing_record_rows(&control);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!((&rows[0]["kind"], &rows[0]["error"]), (&json!("click"), &json!({"code":"user_active"})));
        // Reads never wait and are never asked about.
        let mut read = request(&args(&["get-app-state", "--app", "x"]), "a").unwrap();
        read["stopGeneration"] = json!(0);
        let answer = dispatch(read, &gate, &control, false, |r, _| relay.handle(r, |f| { assert_eq!(f["method"], "getAppState"); Ok(json!({"id":1,"ok":true,"result":{}})) })).unwrap();
        assert_eq!(answer["ok"], true);
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_stop_during_the_typing_wait_ends_it_as_the_actions_one_refusal() {
        for resume in [false, true] {
            let control = crate::test_common::test_dir::root().join(format!("shifu-typing-stop-{}-{resume}", std::process::id()));
            let _ = std::fs::remove_dir_all(&control);
            std::fs::create_dir_all(&control).unwrap();
            let generation = record::read_control(&control).unwrap().generation;
            let switch = control.clone();
            // The person keeps typing throughout; during the first pause they press Stop (and, in the second run,
            // Resume right after).
            let once = std::cell::Cell::new(false);
            let gate = foreground::Gate { typing_wait: true, sleep: Box::new(move |_| {
                if !once.replace(true) {
                    record::stop_all(&switch, std::time::SystemTime::now()).unwrap();
                    if resume { record::resume(&switch, std::time::SystemTime::now(), |_| Ok(())).unwrap(); }
                }
            }), ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
            let mut relay = record::Relay::new(control.clone());
            let mut r = request(&args(&["click", "--app", "x", "--x", "1", "--y", "1"]), "a").unwrap();
            r["stopGeneration"] = json!(generation);
            let mut asked = 0;
            let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |f| {
                assert_eq!(f["method"], "typingState", "the click was sent");
                asked += 1;
                Ok(json!({"id":1,"ok":true,"result":{"pid":45,"typing":true,"secondsSinceKey":0.2}}))
            })).unwrap();
            assert_eq!((response["error"]["code"].as_str(), asked), (Some("computer_stopped"), 1), "resume {resume}");
            let rows = typing_record_rows(&control);
            assert_eq!(rows.len(), 1, "{rows:?}");
            assert_eq!((&rows[0]["kind"], &rows[0]["error"]), (&json!("click"), &json!({"code":"computer_stopped"})));
            let _ = std::fs::remove_dir_all(&control);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_protected_app_ends_the_typing_question_and_is_recorded_once_as_the_action() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-typing-protected-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        let gate = foreground::Gate { typing_wait: true, ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
        let mut relay = record::Relay::new(control.clone());
        let mut r = request(&args(&["click", "--app", "Passwords", "--x", "1", "--y", "1"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let mut sent = Vec::new();
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |f| {
            sent.push(f["method"].as_str().unwrap().to_string());
            Ok(json!({"id":1,"ok":false,"error":{"code":"app_blocked","message":"blocked"}}))
        })).unwrap();
        assert_eq!(sent, ["typingState"], "the click was sent");
        assert_eq!(response["error"]["code"], "app_blocked");
        let rows = typing_record_rows(&control);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!((&rows[0]["kind"], &rows[0]["error"]), (&json!("click"), &json!({"code":"app_blocked"})));
        // A helper that does not know the question: the click goes, and only it is recorded.
        let _ = std::fs::remove_dir_all(&control);
        let mut relay = record::Relay::new(control.clone());
        let mut r = request(&args(&["click", "--app", "x", "--x", "1", "--y", "1"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let mut sent = Vec::new();
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |f| {
            sent.push(f["method"].as_str().unwrap().to_string());
            Ok(if f["method"] == "typingState" { json!({"id":1,"ok":false,"error":{"code":"invalid_argument","message":"unknown method 'typingState'"}}) }
               else { json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":1}}}) })
        })).unwrap();
        assert_eq!((sent.as_slice(), response["ok"].as_bool()), (["typingState".to_string(), "click".to_string()].as_slice(), Some(true)));
        assert_eq!(typing_record_rows(&control).len(), 1);
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn typing_that_starts_just_before_dispatch_is_refused_once_and_recorded_once() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-typing-dispatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&control);
        let gate = foreground::Gate { typing_wait: true, ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
        let mut relay = record::Relay::new(control.clone());
        let mut r = request(&args(&["type-text", "--app", "x", "--text", "secret words"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let mut sent = Vec::new();
        let response = dispatch(r, &gate, &control, false, |r, _| relay.handle(r, |f| {
            sent.push(f["method"].as_str().unwrap().to_string());
            Ok(if f["method"] == "typingState" { json!({"id":1,"ok":true,"result":{"pid":45,"typing":false}}) }
               else { json!({"id":1,"ok":false,"error":{"code":"user_active","message":"typing","reason":"typing","secondsSinceKey":"0.20"}}) })
        })).unwrap();
        assert_eq!(sent, ["typingState", "typeText"], "not resent");
        assert_eq!(response["error"]["code"], "user_active");
        assert_eq!(response["result"]["recovery"]["nextStep"], "observe");
        let rows = typing_record_rows(&control);
        assert_eq!(rows.len(), 1, "recorded by the relay and again by the CLI: {rows:?}");
        assert_eq!((&rows[0]["kind"], &rows[0]["error"]), (&json!("type-text"), &json!({"code":"user_active"})));
        assert!(!rows[0].to_string().contains("secret words"));
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn requests_say_which_conversation_and_task_asked_and_the_stop_generation_they_started_under() {
        let root = crate::test_common::test_dir::root().join(format!("shifu-attribute-{}", std::process::id()));
        let (home, control) = (root.join("home"), root.join("computer"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"task-1","name":"One","agents":["claude-a"]},{"id":"task-2","name":"Two","agents":["codex-b"]}]}"#).unwrap();
        record::stop_all(&control, std::time::SystemTime::now()).unwrap();
        let token = grants::sha256_hex("launch claude-a");
        grants::register_launch(&control, &token, &home, "claude-a", None, std::time::SystemTime::now()).unwrap();
        // Who and which task come from the token's launch, whatever SHIFU_ID says.
        let mut r = request(&args(&["click", "--app", "x", "--element-index", "1"]), "claude-a").unwrap();
        attribute(&mut r, Some("codex-b"), Some(&token), &control);
        assert_eq!((&r["conversation"], &r["task"], &r["stopGeneration"]), (&json!("claude-a"), &json!("task-1"), &json!(1)));
        // Without a launch, only the name is noted, in no task.
        let mut named = request(&args(&["click", "--app", "x", "--element-index", "1"]), "codex-b").unwrap();
        attribute(&mut named, Some("codex-b"), None, &control);
        assert!(named["conversation"] == "codex-b" && named["task"].is_null());
        let mut outside = request(&args(&["click", "--app", "x", "--element-index", "1"]), "default").unwrap();
        attribute(&mut outside, None, None, &control);
        assert!(outside["conversation"].is_null() && outside["task"].is_null());
        let mut odd = request(&args(&["list-apps"]), "a").unwrap();
        attribute(&mut odd, Some("../x"), None, &control);
        assert!(odd["conversation"].is_null(), "an unsafe name is not recorded");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn window_observation_preserves_target_and_agent_namespace() {
        let r = request(&args(&["get-app-state", "--app", "pid:123", "--window-id", "42", "--no-screenshot"]), "agent-a").unwrap();
        assert_eq!(r["method"], "getAppState");
        assert_eq!(r["params"], json!({"app":"pid:123", "windowId":42, "noScreenshot":true, "session":"agent-a"}));
    }

    #[test]
    fn semantic_action_preserves_literal_text() {
        let r = request(&args(&["set-value", "--app", "TextEdit", "--element-index", "7", "--value", "中文\n$(not-a-shell)" ]), "a").unwrap();
        assert_eq!(r["params"]["value"], "中文\n$(not-a-shell)");
        assert_eq!(r["params"]["elementIndex"], 7);
        assert_eq!(r["method"], "setValue");
    }

    #[test]
    fn rejects_ambiguous_or_invalid_targets_before_starting_helper() {
        for words in [
            vec!["click", "--element-index", "3"],
            vec!["click", "--app", "x", "--element-index", "-1"],
            vec!["click", "--app", "x", "--window-id", "3", "--window-index", "0"],
            vec!["click", "--app", "x", "--x", "nan", "--y", "2"],
            vec!["click", "--app", "x", "--typo"],
            vec!["click", "--app", "x", "--app", "y"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
    }

    #[test]
    fn global_reads_do_not_need_a_target() {
        assert_eq!(request(&args(&["capabilities", "--json"]), "a").unwrap()["method"], "handshake");
        assert_eq!(request(&args(&["list-apps"]), "a").unwrap()["method"], "listApps");
    }

    #[test]
    fn disappearance_wait_is_passed_to_observation() {
        let r = request(&args(&["get-app-state", "--app", "test", "--wait-for-gone", "正在保存", "--timeout-ms", "2500"]), "a").unwrap();
        assert_eq!(r["params"]["waitForGone"], "正在保存");
        assert_eq!(r["params"]["timeoutMs"], 2500);
        assert!(request(&args(&["list-apps", "--wait-for-gone", "x"]), "a").is_err());
    }

    #[test]
    fn screenshot_options_use_positive_caps_and_cannot_be_silently_ignored() {
        let request_args = args(&["get-app-state", "--app", "test", "--screenshot-format", "jpeg",
            "--screenshot-scale", "0.5", "--screenshot-max-edge", "800"]);
        let r = request(&request_args, "a").unwrap();
        assert_eq!(r["params"]["screenshotFormat"], "jpeg");
        assert_eq!(r["params"]["screenshotScale"], 0.5);
        assert_eq!(r["params"]["screenshotMaxEdge"], 800);
        for options in [
            vec!["--screenshot-format", "webp"],
            vec!["--screenshot-max-edge", "0"],
            vec!["--screenshot-scale", "0"],
            vec!["--no-screenshot", "--screenshot-format", "jpeg"],
        ] {
            let all = [&["get-app-state", "--app", "test"][..], &options].concat();
            assert!(request(&args(&all), "a").is_err(), "{all:?}");
        }
    }

    #[test]
    fn full_tree_can_be_requested_for_window_actions() {
        let r = request(&args(&["click", "--app", "test", "--element-index", "7", "--full-tree"]), "a").unwrap();
        assert_eq!(r["params"]["fullTree"], true);
        assert!(request(&args(&["list-apps", "--full-tree"]), "a").is_err());
    }

    #[test]
    fn desktop_state_needs_no_app_and_takes_a_display() {
        let r = request(&args(&["get-desktop-state", "--display", "69733382", "--screenshot-format", "jpeg"]), "a").unwrap();
        assert_eq!(r["method"], "getDesktopState");
        assert_eq!(r["params"], json!({"display":69733382u32, "screenshotFormat":"jpeg", "session":"a"}));
        for words in [
            vec!["get-desktop-state", "--app", "x"],
            vec!["get-desktop-state", "--match", "x"],
            vec!["get-desktop-state", "--element-frames"],
            vec!["get-desktop-state", "--capture-id", "cap_1"],
            vec!["get-app-state", "--app", "x", "--display", "1"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
        assert_eq!(request(&args(&["get-desktop-state", "--background-only"]), "a").unwrap()["params"]["backgroundOnly"], true);
    }

    #[test]
    fn zoom_needs_a_window_and_a_region() {
        let r = request(&args(&["zoom", "--app", "TextEdit", "--window-id", "7", "--x", "10", "--y", "20", "--width", "100.5", "--height", "40"]), "a").unwrap();
        assert_eq!(r["method"], "zoom");
        assert_eq!(r["params"]["width"], 100.5);
        for words in [
            vec!["zoom", "--app", "x", "--x", "1", "--y", "1", "--width", "1", "--height", "1"],
            vec!["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "1"],
            vec!["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "0", "--height", "1"],
            vec!["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "1", "--height", "1", "--screenshot-scale", "0.5"],
            vec!["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "1", "--height", "1", "--no-screenshot"],
            vec!["click", "--app", "x", "--width", "1"],
            vec!["zoom", "--display", "1", "--app", "x", "--x", "1", "--y", "1", "--width", "1", "--height", "1"],
            vec!["zoom", "--display", "1", "--window-id", "7", "--x", "1", "--y", "1", "--width", "1", "--height", "1"],
            vec!["zoom", "--display", "1", "--x", "1", "--y", "1", "--width", "1"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
    }

    #[test]
    fn a_zoom_region_may_start_outside_the_window_but_a_click_may_not() {
        let r = request(&args(&["zoom", "--app", "x", "--window-id", "7", "--x", "-5", "--y", "-2.5", "--width", "10", "--height", "10"]), "a").unwrap();
        assert_eq!((r["params"]["x"].as_f64(), r["params"]["y"].as_f64()), (Some(-5.0), Some(-2.5)));
        assert!(request(&args(&["zoom", "--app", "x", "--window-id", "7", "--x", "1", "--y", "1", "--width", "-1", "--height", "1"]), "a").is_err());
        assert!(request(&args(&["click", "--app", "x", "--x", "-5", "--y", "1"]), "a").is_err());
    }

    #[test]
    fn display_zoom_needs_no_app_and_goes_to_the_helper() {
        // The helper answers needs_grants while display capture is off; the CLI only shapes the request.
        let r = request(&args(&["zoom", "--display", "69733382", "--x", "0", "--y", "0", "--width", "200", "--height", "100"]), "a").unwrap();
        assert_eq!(r["params"], json!({"display":69733382u32, "x":0.0, "y":0.0, "width":200.0, "height":100.0, "session":"a"}));
    }

    #[test]
    fn a_menu_bar_zoom_takes_a_display_or_none_and_no_region() {
        let r = request(&args(&["zoom", "--menubar"]), "a").unwrap();
        assert_eq!((r["method"].clone(), r["params"].clone()), (json!("zoom"), json!({"menubar":true, "session":"a"})));
        let r = request(&args(&["zoom", "--menubar", "--display", "5", "--screenshot-format", "jpeg"]), "a").unwrap();
        assert_eq!(r["params"], json!({"menubar":true, "display":5, "screenshotFormat":"jpeg", "session":"a"}));
        for words in [
            vec!["zoom", "--menubar", "--x", "1"],
            vec!["zoom", "--menubar", "--x", "0", "--y", "0", "--width", "10", "--height", "10"],
            vec!["zoom", "--menubar", "--app", "com.apple.TextEdit"],
            vec!["zoom", "--menubar", "--app", "com.apple.TextEdit", "--window-id", "7"],
            vec!["zoom", "--menubar", "--no-screenshot"],
            vec!["zoom", "--menubar", "--screenshot-scale", "0.5"],
            vec!["zoom", "--menubar", "--menubar"],
            // Only zoom takes it: no other command captures the strip.
            vec!["get-desktop-state", "--menubar"],
            vec!["get-app-state", "--app", "x", "--menubar"],
            vec!["click", "--app", "x", "--x", "1", "--y", "1", "--menubar"],
            vec!["zoom"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_cli_refuses_a_menu_bar_zoom_unless_the_grant_includes_it() {
        let control = crate::test_common::test_dir::root().join(format!("shifu-precheck-menubar-{}", std::process::id()));
        std::fs::create_dir_all(crate::test_common::test_dir::root()).unwrap();
        std::fs::create_dir(&control).unwrap();
        let now = std::time::SystemTime::now();
        let granted = |name: &str, apps: &[&str], menubar: bool| -> Value {
            let token = grants::sha256_hex(&format!("launch {name}"));
            grants::register_launch(&control, &token, &control.join("shifu-home"), name, None, now).unwrap();
            let ask = grants::Ask { apps: apps.iter().map(|a| a.to_string()).collect(), foreground: false, menubar,
                duration: grants::DEFAULT_DURATION, reason: "x".into() };
            let asked = grants::request(&control, &grants::Caller { name: name.into(), key: name.into() }, &token, None, &ask, now).unwrap();
            grants::approve(&control, asked["result"]["requestId"].as_str().unwrap(), now).unwrap();
            json!([token])
        };
        let with = |words: &[&str], tokens: &Value| { let mut r = request(&args(words), "a").unwrap(); r["grantTokens"] = tokens.clone(); r };
        let apps_only = granted("a", &["com.apple.TextEdit"], false);
        let refused = grant_precheck(&with(&["zoom", "--menubar"], &apps_only), &control, now).expect("refused");
        assert_eq!((&refused["error"]["code"], &refused["result"]["recovery"]["nextStep"]), (&json!("grant_scope"), &json!("request_grant")));
        assert!(refused["error"]["message"].as_str().unwrap().contains("--menubar"), "{refused}");
        // The same grant's display zoom is not the menu bar.
        assert!(grant_precheck(&with(&["zoom", "--display", "1", "--x", "0", "--y", "0", "--width", "5", "--height", "5"], &apps_only), &control, now).is_none());
        // A grant that includes it, with apps or alone.
        assert!(grant_precheck(&with(&["zoom", "--menubar"], &granted("b", &["com.apple.TextEdit"], true)), &control, now).is_none());
        assert!(grant_precheck(&with(&["zoom", "--menubar", "--display", "3"], &granted("c", &[], true)), &control, now).is_none());
        let _ = std::fs::remove_dir_all(&control);
    }

    #[test]
    fn capture_ids_go_only_with_coordinate_actions() {
        for words in [
            vec!["click", "--app", "x", "--x", "1", "--y", "2", "--capture-id", "cap_1"],
            vec!["scroll", "--app", "x", "--x", "1", "--y", "2", "--direction", "down", "--capture-id", "cap_1"],
            vec!["drag", "--app", "x", "--from-x", "1", "--from-y", "2", "--to-x", "3", "--to-y", "4", "--capture-id", "cap_1"],
        ] { assert_eq!(request(&args(&words), "a").unwrap()["params"]["captureId"], "cap_1", "{words:?}"); }
        for words in [
            vec!["click", "--app", "x", "--element-index", "3", "--capture-id", "cap_1"],
            vec!["click", "--app", "x", "--x", "1", "--y", "2", "--capture-id", " "],
            vec!["click", "--app", "x", "--capture-id", "cap_1"],
            vec!["drag", "--app", "x", "--from-element-index", "1", "--to-element-index", "2", "--capture-id", "cap_1"],
            vec!["type-text", "--app", "x", "--text", "a", "--capture-id", "cap_1"],
            vec!["get-app-state", "--app", "x", "--capture-id", "cap_1"],
            // Guarded coordinate actions run in the background only.
            vec!["click", "--app", "x", "--x", "1", "--y", "2", "--capture-id", "cap_1", "--restore-window"],
            vec!["drag", "--app", "x", "--from-x", "1", "--from-y", "2", "--to-x", "3", "--to-y", "4", "--capture-id", "cap_1", "--restore-window"],
        ] { assert!(request(&args(&words), "a").is_err(), "{words:?}"); }
    }

    #[test]
    fn element_frames_go_with_window_snapshots() {
        assert_eq!(request(&args(&["get-app-state", "--app", "x", "--element-frames"]), "a").unwrap()["params"]["elementFrames"], true);
        assert_eq!(request(&args(&["click", "--app", "x", "--element-index", "1", "--element-frames"]), "a").unwrap()["params"]["elementFrames"], true);
        assert!(request(&args(&["list-windows", "--app", "x", "--element-frames"]), "a").is_err());
        assert!(request(&args(&["zoom", "--app", "x", "--window-id", "1", "--x", "0", "--y", "0", "--width", "1", "--height", "1", "--element-frames"]), "a").is_err());
    }

    #[test]
    fn background_only_rejects_intrusive_requests_before_starting_helper() {
        for command in ["click", "type-text", "paste-text", "press-key", "hotkey", "scroll", "drag", "perform-secondary-action", "stop"] {
            assert!(request(&args(&[command, "--app", "test", "--background-only"]), "a").is_err(), "{command}");
        }
        for option in ["--restore-window", "--foreground-fallback"] {
            assert!(request(&args(&["get-app-state", "--app", "test", "--background-only", option]), "a").is_err());
        }
        let r = request(&args(&["set-value", "--app", "test", "--element-index", "7", "--value", "hello", "--background-only"]), "a").unwrap();
        assert_eq!(r["params"]["backgroundOnly"], true);
    }

    #[test]
    fn help_on_a_subcommand_prints_its_usage_and_not_as_an_options_value() {
        let help = |words: &[&str]| help_for(&args(words));
        // Every subcommand answers, whichever language the help is in.
        for command in ["doctor", "guide", "mcp", "install", "capabilities", "list-apps", "permissions", "stop", "stop-all", "resume",
            "request", "revoke", "list-windows", "get-app-state", "get-desktop-state", "zoom", "click", "set-value", "type-text",
            "paste-text", "press-key", "hotkey", "scroll", "drag", "perform-secondary-action", "_serve"] {
            for flag in ["--help", "-h"] {
                let usage = help(&[command, flag]).unwrap_or_else(|| panic!("{command} {flag}"));
                assert!(usage.contains(command) || usage == crate::lang::tr(HELP, HELP_EN), "{command}: {usage}");
            }
        }
        // Its own lines, continuation lines included, and no other subcommand's.
        let click = help(&["click", "--help"]).unwrap();
        assert!(click.contains("--element-index N") && click.contains("--capture-id"), "{click}");
        assert!(!click.contains("drag") && !click.contains("scroll"), "{click}");
        let read = help(&["get-app-state", "-h"]).unwrap();
        assert!(read.contains("--wait-for-window") && read.contains("--foreground-fallback") && !read.contains("list-windows"), "{read}");
        assert_eq!(help(&["paste-text", "--help"]), help(&["type-text", "--help"]).map(|u| u.replacen("type-text\n", "paste-text\n", 1)));
        let ask = help(&["request", "--wait", "--help"]).unwrap();
        assert!(ask.contains("--wait") && ask.contains("SHIFU_COMPUTER_TOKEN") && !ask.contains("revoke"), "{ask}");
        let stop = help(&["stop", "--help"]).unwrap();
        assert!(stop.contains("capabilities / list-apps / permissions / stop") && !stop.contains("stop-all"), "{stop}");
        assert_eq!(help(&["zoom", "--help"]).unwrap().matches("\n  zoom ").count(), 3);
        // Anywhere among the options, but never as an option's value: that is text to type, set or match.
        assert!(help(&["click", "--app", "com.apple.TextEdit", "--element-index", "3", "--help"]).is_some());
        assert!(help(&["get-app-state", "--no-screenshot", "-h"]).is_some());
        for words in [&["type-text", "--app", "x", "--text", "--help"][..], &["set-value", "--app", "x", "--element-index", "1", "--value", "-h"],
            &["get-app-state", "--app", "x", "--match", "-h"], &["request", "--app", "x", "--reason", "--help"],
            &["request", "--wait", "--timeout", "-h"],
            &["revoke", "--conversation", "-h"], &["click", "--app", "x"], &["doctor"]] {
            assert_eq!(help(words), None, "{words:?}");
        }
        // A command whose parser has no such option: the word after it is no value, and help is still help.
        for words in [&["install", "--app", "--help"][..], &["permissions", "--text", "-h"], &["doctor", "--json", "--help"]] {
            assert!(help(words).is_some_and(|usage| usage.contains(&format!("  {} ", words[0])) || usage.contains("capabilities / list-apps / permissions")), "{words:?}");
        }
        // The text is still the option's value.
        assert_eq!(request(&args(&["type-text", "--app", "x", "--text", "--help"]), "a").unwrap()["params"]["text"], "--help");
    }

    #[test]
    fn help_on_a_subcommand_needs_no_grant_and_starts_nothing() {
        // Without the check these are refused: an unknown option, and arguments `mcp` does not take.
        for words in [&["click", "--app", "com.apple.TextEdit", "--help"][..], &["mcp", "-h"], &["list-windows", "--help"]] {
            assert_eq!(run(&args(words)), Ok(()), "{words:?}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_locked_screen_refuses_reads_and_actions_before_anything_is_sent() {
        let control = crate::test_common::test_dir::TestDir::new("shifu-screen-locked");
        let locked = foreground::Gate { screen_locked: Box::new(|| Some(true)), ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
        let mut relay = record::Relay::new(control.to_path_buf());
        let send = |words: &[&str], gate: &foreground::Gate, relay: &mut record::Relay, sent: &mut Vec<String>| {
            let mut r = request(&args(words), "a").unwrap();
            r["stopGeneration"] = json!(0);
            dispatch(r, gate, &control, false, |r, _| { sent.push(r["method"].as_str().unwrap().to_string()); relay.handle(r, |r| Ok(json!({"id":r["id"],"ok":true,"result":{}}))) }).unwrap()
        };
        let mut sent = Vec::new();
        for words in [&["get-app-state", "--app", "x"][..], &["list-windows", "--app", "x"], &["list-apps"], &["get-desktop-state"],
            &["zoom", "--menubar"], &["click", "--app", "x", "--element-index", "1"], &["type-text", "--app", "x", "--text", "secret words"],
            &["get-app-state", "--app", "x", "--foreground-fallback", "--wait-for", "Ready"]] {
            let response = send(words, &locked, &mut relay, &mut sent);
            assert_eq!(response["error"]["code"], "screen_locked", "{words:?}: {response}");
            assert_eq!((response["result"]["notSent"].as_bool(), response["result"]["recovery"]["nextStep"].as_str()), (Some(true), Some("wait")));
        }
        assert!(sent.is_empty(), "nothing reached the relay: {sent:?}");
        // The look at the menu bar, the two actions and the foreground read are recorded once each; plain reads are not,
        // as when unlocked.
        let rows = typing_record_rows(&control);
        let kinds: Vec<&str> = rows.iter().map(|r| r["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["zoom", "click", "type-text", "get-app-state"], "{rows:?}");
        assert_eq!(rows[0]["app"], "Menu bar");
        assert!(rows.iter().all(|r| r["error"] == json!({"code":"screen_locked"}) && r["before"].is_null()));
        assert!(!serde_json::to_string(&rows).unwrap().contains("secret words"));
        // `capabilities` and `stop` touch no screen and still go.
        for words in [&["capabilities"][..], &["stop"]] {
            assert_eq!(send(words, &locked, &mut relay, &mut sent)["ok"], true, "{words:?}");
        }
        assert_eq!(sent, ["handshake", "stop"]);
        // Unlocked, or when macOS cannot be asked, a read goes as before.
        for state in [Some(false), None] {
            let gate = foreground::Gate { screen_locked: Box::new(move || state), ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
            sent.clear();
            assert_eq!(send(&["get-app-state", "--app", "x", "--no-screenshot"], &gate, &mut relay, &mut sent)["ok"], true);
            assert_eq!(sent, ["getAppState"], "{state:?}");
        }
        // Stopped wins: the person's Stop is the reason given, not the lock.
        let mut r = request(&args(&["click", "--app", "x", "--element-index", "1"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        assert_eq!(dispatch(r, &locked, &control, true, |_, _| panic!("sent")).unwrap()["error"]["code"], "computer_stopped");
    }

    /// The screen locks while an action waits for the person to stop typing: the action is refused just before it is
    /// written, and recorded once. One that was sent before the lock keeps its receipt, and is not read back.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_screen_that_locks_during_a_wait_stops_the_action_before_it_is_written() {
        use std::{cell::Cell, rc::Rc};
        let control = crate::test_common::test_dir::TestDir::new("shifu-locks-during-wait");
        let locked = Rc::new(Cell::new(false));
        let probe = locked.clone();
        let gate = foreground::Gate { typing_wait: true, screen_locked: Box::new(move || Some(probe.get())),
            ..foreground::test_gate(foreground::Mode::WhenIdle, vec![f64::MAX]) };
        let mut relay = record::Relay::new(control.to_path_buf());
        let mut written = Vec::new();
        let mut r = request(&args(&["click", "--app", "x", "--element-index", "1", "--wait-for", "Done", "--timeout-ms", "50"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let response = dispatch(r, &gate, &control, false, |r, gate| {
            // A relay connection, as `runtime::call` makes it: the check runs just before the write.
            if let Some(refusal) = gate.refusal(&r) { return Ok(refusal); }
            let method = r["method"].as_str().unwrap().to_string();
            written.push(method.clone());
            relay.handle(r, |_| Ok(match method.as_str() {
                // The person stops typing, and the Mac locks before the click goes.
                "typingState" => { locked.set(true); json!({"ok":true,"result":{"pid":45,"typing":false}}) }
                other => panic!("{other} was written on a locked screen"),
            }))
        }).unwrap();
        assert_eq!(response["error"]["code"], "screen_locked", "{response}");
        assert_eq!((response["result"]["notSent"].as_bool(), response["result"]["recovery"]["nextStep"].as_str()), (Some(true), Some("wait")), "{response}");
        assert_eq!(written, ["typingState"]);
        let rows = typing_record_rows(&control);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!((&rows[0]["kind"], &rows[0]["error"]), (&json!("click"), &json!({"code":"screen_locked"})));

        // The click went out before the lock: nothing after it is, and the answer is about that alone.
        written.clear();
        locked.set(false);
        let mut r = request(&args(&["click", "--app", "x", "--element-index", "1", "--wait-for", "Done", "--timeout-ms", "50"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let response = dispatch(r, &gate, &control, false, |r, gate| {
            if let Some(refusal) = gate.refusal(&r) { return Ok(refusal); }
            written.push(r["method"].as_str().unwrap().into());
            Ok(match r["method"].as_str().unwrap() {
                "typingState" => json!({"ok":true,"result":{"pid":45,"typing":false}}),
                "click" => { locked.set(true); json!({"ok":true,"result":{"action":{"targetWindowId":7,"verification":{"state":"unverified","reason":"suspected_noop"}},
                    "snapshot":{"window":{"id":7},"treeText":"1 button Busy"}}}) }
                other => panic!("{other} was written on a locked screen"),
            })
        }).unwrap();
        assert_eq!(written, ["typingState", "click"]);
        assert_eq!((&response["error"]["code"], &response["error"]["reason"]), (&json!("observation_failed"), &json!("screen_locked")), "{response}");
        assert!(response["result"]["notSent"].is_null() && !response.to_string().contains("什么都没有"), "{response}");
        assert_eq!(typing_record_rows(&control).len(), 1, "no refusal is recorded for the click that ran");
        assert_eq!(response["result"]["action"]["targetWindowId"], 7, "the receipt stays: {response}");

        // A read that may take the foreground, locked out after its first look: recorded once, as at its start.
        locked.set(false);
        let mut r = request(&args(&["get-app-state", "--app", "x", "--wait-for", "Done", "--foreground-fallback", "--timeout-ms", "50"]), "a").unwrap();
        r["stopGeneration"] = json!(0);
        let response = dispatch(r, &gate, &control, false, |r, gate| {
            if let Some(refusal) = gate.refusal(&r) { return Ok(refusal); }
            Ok(match r["method"].as_str().unwrap() {
                "handshake" => json!({"ok":true,"result":{"supports":{"input":{"foregroundRestore":true}}}}),
                _ => { locked.set(true); json!({"ok":true,"result":{"snapshot":{"window":{"id":7},"treeText":"1 button Busy"}}}) }
            })
        }).unwrap();
        assert_eq!((&response["error"]["code"], &response["result"]["notSent"]), (&json!("screen_locked"), &Value::Null), "{response}");
        let rows = typing_record_rows(&control);
        assert_eq!((rows.len(), &rows[1]["error"]), (2, &json!({"code":"screen_locked"})), "{rows:?}");
    }
}
