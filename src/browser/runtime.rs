use super::Request;
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CLI: &str = "node_modules/@playwright/cli/playwright-cli.js";
const MAX_OUTPUT: u64 = 16 * 1024 * 1024;

fn home() -> Result<PathBuf, String> {
    let path = if let Some(path) = std::env::var_os("SHIFU_BROWSER_HOME") {
        PathBuf::from(path)
    } else {
        PathBuf::from(std::env::var_os("HOME").ok_or(crate::lang::tr("找不到用户目录", "Cannot find the home folder"))?).join(".shifu/browser")
    };
    if !path.is_absolute() {
        return Err(crate::lang::tr("SHIFU_BROWSER_HOME 必须是绝对路径", "SHIFU_BROWSER_HOME must be an absolute path").into());
    }
    Ok(path)
}

fn runtime(home: &Path) -> PathBuf {
    std::env::var_os("SHIFU_BROWSER_RUNTIME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("runtime"))
}

fn node(runtime: &Path) -> PathBuf {
    std::env::var_os("SHIFU_BROWSER_NODE")
        .map(PathBuf::from)
        .unwrap_or_else(|| runtime.join("bin/node"))
}

fn private_dir(path: &Path) -> Result<(), String> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|e| e.to_string())?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())
}

/// The pinned runtime, carried inside the CLI so that `shifu browser install` works without the Shifu repo.
const PACKAGE_JSON: &str = include_str!("../../browser/package.json");
const PACKAGE_LOCK: &str = include_str!("../../browser/package-lock.json");
const INSTALL: &str = "shifu browser install";
const NEEDS_NODE: &str = "浏览器功能需要 Node.js 20+（https://nodejs.org）；装好后运行 shifu browser install";
const NEEDS_NODE_EN: &str = "The browser needs Node.js 20+ (https://nodejs.org); once it is installed, run shifu browser install";

fn needs_node() -> &'static str { crate::lang::tr(NEEDS_NODE, NEEDS_NODE_EN) }

/// `node` and `npm` (Node 20+) on PATH or in the usual install folders; `None` when either is missing or too old.
fn system_node() -> Option<(PathBuf, PathBuf)> {
    let home = std::env::var("HOME").unwrap_or_default();
    let path = crate::clis::merge_paths(&[&std::env::var("PATH").unwrap_or_default(), &crate::clis::fallback_dirs(&home).join(":")]);
    let node = crate::clis::find_program(&path, &["node"])?;
    let npm = crate::clis::find_program(&path, &["npm"])?;
    let out = Command::new(&node).arg("--version").stdin(Stdio::null()).output().ok()?;
    let major = String::from_utf8_lossy(&out.stdout).trim().trim_start_matches('v').split('.').next()?.parse::<u32>().ok()?;
    (major >= 20).then_some((node, npm))
}

/// Node's distribution LICENSE for the node at `bin` (official package or Homebrew layout).
fn node_license(bin: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(bin).ok()?;
    let up = |n: usize| real.ancestors().nth(n).map(|d| d.join("LICENSE"));
    [up(2), up(3)].into_iter().flatten().find(|p| p.is_file())
}

/// Sets up the runtime under `<SHIFU_BROWSER_HOME>/runtime`, as scripts/install-browser.sh does: the pinned
/// Playwright CLI (`npm ci` of the lock file carried in this binary), a copy of the Node it was installed with and
/// Node's LICENSE. An existing runtime is kept in `backups/` until the new one is in place. npm's output goes to
/// stderr, so stdout stays one JSON answer.
pub(super) fn install() -> Result<Value, String> {
    let Some((node_src, npm)) = system_node() else {
        return Ok(json!({"ok":false,"error":{"code":"node_missing","message":needs_node()}}));
    };
    let license = node_license(&node_src).ok_or(crate::lang::tr("找不到 Node 的 LICENSE；请使用官方 Node.js 安装包或 Homebrew 的 node", "Cannot find Node's LICENSE; use the official Node.js installer or Homebrew's node"))?;
    let home = home()?;
    let target = runtime(&home);
    private_dir(&home)?;
    private_dir(&home.join("backups"))?;
    let stage = home.join(format!("runtime.install.{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    let staged = (|| -> Result<(), String> {
        fs::create_dir_all(stage.join("bin")).map_err(|e| e.to_string())?;
        fs::create_dir_all(stage.join("licenses")).map_err(|e| e.to_string())?;
        fs::write(stage.join("package.json"), PACKAGE_JSON).map_err(|e| e.to_string())?;
        fs::write(stage.join("package-lock.json"), PACKAGE_LOCK).map_err(|e| e.to_string())?;
        eprintln!("{}", crate::lang::tr("正在安装浏览器运行时（首次使用，约需一分钟）…", "Installing the browser runtime (first use, about a minute)..."));
        let node_dir = node_src.parent().unwrap_or(Path::new("/"));
        let status = Command::new(&npm)
            .args(["ci", "--ignore-scripts", "--omit=dev", "--no-audit", "--no-fund"])
            .current_dir(&stage)
            .env("PATH", format!("{}:{}", node_dir.display(), std::env::var("PATH").unwrap_or_default()))
            .env("NO_UPDATE_NOTIFIER", "1")
            .stdin(Stdio::null())
            .stdout(std::io::stderr())
            .status()
            .map_err(|e| crate::trf!("无法运行 npm：{e}", "Cannot run npm: {e}"))?;
        if !status.success() {
            return Err(crate::lang::tr("npm ci 没有完成（见上方输出）；联网后再运行 shifu browser install", "npm ci did not finish (see the output above); run shifu browser install again once online").into());
        }
        fs::copy(&node_src, stage.join("bin/node")).map_err(|e| crate::trf!("复制 node 失败：{e}", "Copying node failed: {e}"))?;
        // Homebrew's node keeps its code in ../lib/libnode.*.dylib (found through @loader_path/../lib).
        if let Some(lib) = fs::canonicalize(&node_src).ok().and_then(|n| n.parent()?.parent().map(|d| d.join("lib"))) {
            for entry in fs::read_dir(&lib).into_iter().flatten().flatten() {
                if entry.file_name().to_string_lossy().starts_with("libnode") {
                    fs::create_dir_all(stage.join("lib")).map_err(|e| e.to_string())?;
                    fs::copy(entry.path(), stage.join("lib").join(entry.file_name())).map_err(|e| crate::trf!("复制 libnode 失败：{e}", "Copying libnode failed: {e}"))?;
                }
            }
        }
        fs::set_permissions(stage.join("bin/node"), fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        fs::copy(&license, stage.join("licenses/Node-LICENSE")).map_err(|e| e.to_string())?;
        let check = Command::new(stage.join("bin/node"))
            .arg(stage.join(CLI))
            .args(["--version", "--json"])
            .env("NO_UPDATE_NOTIFIER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if !check.success() {
            return Err(crate::lang::tr("装好的浏览器运行时无法启动", "The installed browser runtime does not start").into());
        }
        Ok(())
    })();
    if let Err(e) = staged {
        let _ = fs::remove_dir_all(&stage);
        return Err(e);
    }
    let mut backup = None;
    if target.exists() {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let dir = home.join("backups").join(format!("update-{secs}"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        fs::rename(&target, dir.join("runtime")).map_err(|e| e.to_string())?;
        backup = Some(dir);
    }
    if let Err(e) = fs::rename(&stage, &target) {
        if let Some(dir) = &backup {
            let _ = fs::rename(dir.join("runtime"), &target);
        }
        let _ = fs::remove_dir_all(&stage);
        return Err(crate::trf!("放置浏览器运行时失败：{e}", "Putting the browser runtime in place failed: {e}"));
    }
    Ok(json!({"ok":true,"result":{"runtime":target,"node":target.join("bin/node"),"previous":backup,
        "nextStep":"shifu browser doctor；shifu browser open https://example.com"}}))
}

pub(super) fn doctor() -> Result<Value, String> {
    let home = home()?;
    let runtime = runtime(&home);
    let node = node(&runtime);
    if !runtime.is_absolute() || !node.is_absolute() {
        return Err(crate::lang::tr("浏览器运行时和 Node 必须是绝对路径", "The browser runtime and Node must be absolute paths").into());
    }
    let cli = runtime.join(CLI);
    let version = if node.is_file() {
        Command::new(&node)
            .arg("--version")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        None
    };
    let compatible = version
        .as_deref()
        .and_then(|s| {
            s.trim_start_matches('v')
                .split('.')
                .next()?
                .parse::<u32>()
                .ok()
        })
        .is_some_and(|v| v >= 20);
    let ready = compatible && cli.is_file();
    Ok(
        json!({"ok":ready,"result":{"runtime":runtime,"node":node,"nodeVersion":version,"installed":node.is_file() && cli.is_file(),
        "install":if system_node().is_some() { INSTALL } else { needs_node() },
        "browser":crate::lang::tr("默认使用本机 Chrome；本检查不启动浏览器、不读取登录信息", "Uses this Mac's Chrome by default; this check does not start a browser or read logins")}}),
    )
}

pub(super) fn call(request: &Request) -> Result<Value, String> {
    let home = home()?;
    let runtime = runtime(&home);
    let node = node(&runtime);
    let cli = runtime.join(CLI);
    // First use: set the runtime up now when Node is there (the runtime keeps its own copy of Node afterwards).
    if !node.is_file() || !cli.is_file() {
        if std::env::var_os("SHIFU_BROWSER_RUNTIME").is_some() || std::env::var_os("SHIFU_BROWSER_NODE").is_some() {
            return Ok(json!({"ok":false,"error":{"code":"runtime_missing","message":crate::lang::tr("SHIFU_BROWSER_RUNTIME / SHIFU_BROWSER_NODE 指向的运行时不存在", "The runtime SHIFU_BROWSER_RUNTIME / SHIFU_BROWSER_NODE points to does not exist")}}));
        }
        let installed = install()?;
        if installed["ok"] != true {
            return Ok(json!({"ok":false,"error":{"code":"runtime_missing","message":installed["error"]["message"]}}));
        }
    }
    if !runtime.is_absolute() || !node.is_absolute() {
        return Err(crate::lang::tr("浏览器运行时和 Node 必须是绝对路径", "The browser runtime and Node must be absolute paths").into());
    }
    private_dir(&home)?;
    let workspace = home.join("sessions").join(&request.session);
    private_dir(&workspace)?;
    private_dir(&workspace.join(".playwright"))?;
    private_dir(&workspace.join(".playwright-cli"))?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(workspace.join("command.lock"))
        .map_err(|e| e.to_string())?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Ok(
                json!({"ok":false,"error":{"code":"session_busy","message":crate::lang::tr("该浏览器会话正在执行另一个命令", "This browser session is running another command")},"result":{"recovery":{"automaticRetry":false}}}),
            );
        }
        Err(e) => return Err(e.to_string()),
    }
    let caller = std::env::current_dir().map_err(|e| e.to_string())?;
    let args = prepare_args(&request.args, &caller)?;
    // A visible session is remembered so that its later commands (tab-new, clicks that open windows) are watched too.
    let visible_marker = workspace.join("visible");
    if args[0] == "open" {
        if args.iter().any(|s| s == "--headed") {
            fs::write(&visible_marker, b"").map_err(|e| e.to_string())?;
        } else {
            let _ = fs::remove_file(&visible_marker);
        }
    }
    #[cfg(target_os = "macos")]
    let mut focus_guard = visible_marker.exists().then(super::focus::Guard::start);
    let mut child = Command::new(&node)
        .arg(&cli)
        .arg(format!("-s={}", request.session))
        .arg("--json")
        .args(&args)
        .current_dir(&workspace)
        .env("NO_UPDATE_NOTIFIER", "1")
        .env_remove("PLAYWRIGHT_CLI_SESSION")
        .env_remove("PLAYWRIGHT_CLI_SESSION_NAME")
        .env_remove("PLAYWRIGHT_CLI_SESSION_DIR")
        // Inherit Node on PATH for any provider-owned child process; no shell is used.
        .env(
            "PATH",
            format!(
                "{}:{}",
                node.parent().unwrap_or(Path::new("/")).display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| crate::trf!("无法启动浏览器运行时：{e}", "Cannot start the browser runtime: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || capture(stdout));
    let err = std::thread::spawn(move || capture(stderr));
    let deadline = Instant::now() + Duration::from_millis(request.timeout_ms);
    #[cfg(target_os = "macos")]
    let mut ticks = 0u32;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break Some(status),
            None if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
                #[cfg(target_os = "macos")]
                {
                    ticks += 1;
                    if ticks.is_multiple_of(4) && let Some(guard) = focus_guard.as_mut() { guard.poll(); }
                }
            }
            None => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    #[cfg(target_os = "macos")]
    let focus = focus_guard.as_mut().map(|guard| {
        // Chrome may activate just after the command returns (a window finishing its launch).
        for _ in 0..3 {
            guard.poll();
            std::thread::sleep(Duration::from_millis(100));
        }
        guard.report()
    });
    if request.args[0] == "close" {
        let _ = fs::remove_file(&visible_marker);
    }
    let stdout = out.join().map_err(|_| crate::lang::tr("读取浏览器结果失败", "Reading the browser result failed"))??;
    let stderr = err.join().map_err(|_| crate::lang::tr("读取浏览器错误失败", "Reading the browser errors failed"))??;
    let Some(status) = status else {
        return Ok(
            json!({"ok":false,"session":request.session,"error":{"code":"result_unknown","message":crate::lang::tr("等待超时；页面动作可能已经发生，请先 snapshot/tab-list 观察，不能盲目重试", "Timed out; the page action may have happened. Observe with snapshot/tab-list first and do not retry blindly")},"result":{"recovery":{"automaticRetry":false}}}),
        );
    };
    let mut raw: Value = match serde_json::from_slice::<Value>(&stdout) {
        Ok(value) if value.is_object() => value,
        _ => {
            return Ok(
                json!({"ok":false,"error":{"code":"invalid_response","message":crate::lang::tr("浏览器返回的结果无法解析；动作结果未知，请先重新观察", "The browser's result cannot be parsed; the action's result is unknown, observe again first")},"result":{"stderr":String::from_utf8_lossy(&stderr),"recovery":{"automaticRetry":false}}}),
            );
        }
    };
    let ok = status.success() && raw["isError"] != true && raw["result"]["isError"] != true;
    normalize_files(&mut raw, &workspace);
    if request.args[0] == "screenshot"
        && let Some(path) = screenshot_path(&raw, &workspace)
    {
        raw["screenshot"] = json!({"path":path});
    }
    let mut response =
        json!({"ok":ok,"session":request.session,"backend":"playwright-cli","result":raw});
    #[cfg(target_os = "macos")]
    if let Some(focus) = focus {
        response["focus"] = focus;
    }
    if !ok {
        response["error"] = json!({"code":"browser_error","message":raw["error"].as_str().unwrap_or(crate::lang::tr("浏览器命令未完成；查看 result，先重新观察", "The browser command did not complete; see result and observe again first"))});
        response["recovery"] = json!({"automaticRetry":false,"nextStep":"observe"});
    }
    Ok(response)
}

fn capture(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_OUTPUT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_OUTPUT {
        return Err(crate::lang::tr("浏览器结果超过 16 MiB；不要重试动作，请缩小 snapshot 范围后重新观察", "The browser result is over 16 MiB; do not retry the action, narrow the snapshot and observe again").into());
    }
    Ok(bytes)
}

fn prepare_args(args: &[String], caller: &Path) -> Result<Vec<String>, String> {
    let mut args = args.to_vec();
    if let Some(index) = args.iter().position(|arg| arg == "--text-stdin") {
        if !matches!(args[0].as_str(), "fill" | "type" | "eval" | "run-code")
            || index != args.len() - 1
        {
            return Err(
                crate::lang::tr("--text-stdin 用于 fill <引用> / type / eval / run-code，且放在最后", "--text-stdin is for fill <ref> / type / eval / run-code, and goes last").into(),
            );
        }
        let expected = if args[0] == "fill" { 3 } else { 2 };
        if args.len() != expected {
            return Err(crate::lang::tr("--text-stdin 不能与已有文字同时使用", "--text-stdin cannot be used together with text already given").into());
        }
        let mut text = String::new();
        std::io::stdin()
            .take(1024 * 1024 + 1)
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        if text.len() > 1024 * 1024 {
            return Err(crate::lang::tr("标准输入文字超过 1 MiB，未执行任何操作", "Standard input text is over 1 MiB; nothing was done").into());
        }
        args[index] = text;
    }
    // The provider runs in a private workspace; caller-supplied paths still refer to the caller's directory.
    let command = args[0].clone();
    // Positional text is data, even when it starts with a flag such as --session=other.
    // Protect it before resolving any provider option paths.
    if matches!(command.as_str(), "fill" | "type" | "eval" | "run-code") {
        let literal = if command == "fill" { 2 } else { 1 };
        if args.len() == literal + 1 {
            args.insert(literal, "--".into());
        }
    }
    let mut path_value = false;
    for arg in args.iter_mut().skip(1) {
        if arg == "--" {
            break;
        }
        if path_value {
            *arg = absolute(caller, arg).to_string_lossy().into_owned();
            path_value = false;
        } else if matches!(arg.as_str(), "--filename" | "--config" | "--profile") {
            path_value = true;
        } else if ["--filename=", "--config=", "--profile="]
            .iter()
            .any(|flag| arg.starts_with(flag))
        {
            let (flag, value) = arg.split_once('=').unwrap();
            *arg = format!("{flag}={}", absolute(caller, value).display());
        } else if matches!(command.as_str(), "upload" | "state-load" | "state-save")
            && !arg.starts_with('-')
        {
            *arg = absolute(caller, arg).to_string_lossy().into_owned();
        }
    }
    if command == "open" {
        // Quiet by default: no window, so nothing takes the person's focus. --show (or the official --headed)
        // opens a visible window for a person to log in or watch; --headless is still accepted and changes nothing.
        let headless = args.iter().any(|s| s == "--headless");
        let ephemeral = args.iter().any(|s| s == "--ephemeral");
        let headed = args.iter().any(|s| s == "--headed" || s == "--show");
        let profile = args
            .iter()
            .any(|s| s == "--persistent" || s == "--profile" || s.starts_with("--profile="));
        if (headless && headed) || (ephemeral && profile) {
            return Err(crate::lang::tr("--headless 不能与 --show/--headed 同用，--ephemeral 不能与持久化配置同用", "--headless cannot be used with --show/--headed, and --ephemeral cannot be used with a persistent profile").into());
        }
        args.retain(|s| !matches!(s.as_str(), "--headless" | "--ephemeral" | "--show" | "--headed"));
        if !args
            .iter()
            .any(|s| s == "--browser" || s.starts_with("--browser="))
        {
            args.push("--browser=chrome".into());
        }
        if headed {
            args.push("--headed".into());
        }
        if !ephemeral && !profile {
            args.push("--persistent".into());
        }
    }
    Ok(args)
}

fn absolute(base: &Path, value: &str) -> PathBuf {
    let path = Path::new(value);
    if path.is_absolute() {
        path.into()
    } else {
        base.join(path)
    }
}

fn normalize_files(value: &mut Value, base: &Path) {
    match value {
        Value::Object(map) => {
            if let Some(file) = map.get("file").and_then(Value::as_str)
                && file.starts_with(".playwright-cli/")
                && !Path::new(file)
                    .components()
                    .any(|c| c == Component::ParentDir)
            {
                map.insert("path".into(), json!(base.join(file)));
            }
            for child in map.values_mut() {
                normalize_files(child, base);
            }
        }
        Value::Array(list) => {
            for child in list {
                normalize_files(child, base);
            }
        }
        _ => {}
    }
}

fn screenshot_path(raw: &Value, base: &Path) -> Option<PathBuf> {
    let result = raw["result"].as_str()?;
    let (_, link) = result.rsplit_once("](")?;
    let (file, _) = link.rsplit_once(')')?;
    let path = absolute(base, file);
    path.is_file().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn artifact_paths_are_absolute_without_interpreting_page_text_as_files() {
        let mut value =
            json!({"snapshot":{"file":".playwright-cli/page.yml"},"page":{"file":"/etc/passwd"}});
        normalize_files(&mut value, Path::new("/private/session"));
        assert_eq!(
            value["snapshot"]["path"],
            "/private/session/.playwright-cli/page.yml"
        );
        assert!(value["page"]["path"].is_null());
        let mut traversal = json!({"file":".playwright-cli/../../private"});
        normalize_files(&mut traversal, Path::new("/private/session"));
        assert!(traversal["path"].is_null());
    }

    #[test]
    fn private_workspace_does_not_change_upload_or_output_path_meaning() {
        let args = ["upload", "my=report.pdf", "image.png"].map(String::from);
        assert_eq!(
            prepare_args(&args, Path::new("/work")).unwrap(),
            ["upload", "/work/my=report.pdf", "/work/image.png"]
        );
        let args = ["screenshot", "--filename=shot.png"].map(String::from);
        assert_eq!(
            prepare_args(&args, Path::new("/work")).unwrap()[1],
            "--filename=/work/shot.png"
        );
        let args = ["fill", "e1", "--config=literal-text"].map(String::from);
        assert_eq!(
            prepare_args(&args, Path::new("/work")).unwrap(),
            ["fill", "e1", "--", "--config=literal-text"]
        );
    }

    #[test]
    fn dedicated_browser_is_windowless_and_persistent_unless_asked_to_show() {
        let args = ["open", "about:blank"].map(String::from);
        let defaults = prepare_args(&args, Path::new("/work")).unwrap();
        assert_eq!(defaults, ["open", "about:blank", "--browser=chrome", "--persistent"]);
        // Old scripts that still say --headless get the same quiet browser.
        let args = ["open", "about:blank", "--headless"].map(String::from);
        assert_eq!(prepare_args(&args, Path::new("/work")).unwrap(), defaults);
        let args = ["open", "about:blank", "--headless", "--ephemeral"].map(String::from);
        let temporary = prepare_args(&args, Path::new("/work")).unwrap();
        assert_eq!(temporary, ["open", "about:blank", "--browser=chrome"]);
        for flag in ["--show", "--headed"] {
            let args = ["open", "https://dip.example", "--profile", "/p/dip", flag].map(String::from);
            assert_eq!(prepare_args(&args, Path::new("/work")).unwrap(),
                ["open", "https://dip.example", "--profile", "/p/dip", "--browser=chrome", "--headed"]);
        }
        for args in [["open", "--headless", "--headed"], ["open", "--headless", "--show"]] {
            assert!(prepare_args(&args.map(String::from), Path::new("/work")).is_err());
        }
    }
}
