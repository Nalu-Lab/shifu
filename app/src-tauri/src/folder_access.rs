//! User-initiated only. A tmux job shares the server's launch context without sending
//! keystrokes to a pane. It cannot attest to a particular agent's sandbox.
use shifu::subprocess::{Limits, run};
use std::{
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::{
    AppHandle, Manager, Wry,
    menu::{MenuItemBuilder, Submenu, SubmenuBuilder},
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

const FOLDERS: [(&str, &str, &str); 3] = [
    ("check-desktop", "桌面", "Desktop"),
    ("check-documents", "文稿", "Documents"),
    ("check-downloads", "下载", "Downloads"),
];

pub fn submenu(app: &AppHandle, zh: bool) -> tauri::Result<Submenu<Wry>> {
    let mut menu = SubmenuBuilder::new(
        app,
        if zh {
            "检查文件夹权限"
        } else {
            "Check Folder Access"
        },
    );
    for (id, cn, en) in FOLDERS {
        let label = if zh { cn } else { en };
        menu = menu.item(&MenuItemBuilder::with_id(id, format!("{label}…")).build(app)?);
    }
    menu.build()
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Access {
    Ok,
    List,
    Create,
    Read,
    Cleanup,
    Unknown,
}

impl Access {
    fn label(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            Self::Ok => (
                "可列出目录、写入并读取测试文件",
                "Listed folder, wrote and read the test file",
            ),
            Self::List => (
                "无法列出目录，请确认文件夹存在且可访问",
                "Cannot list folder. Check its location and permissions",
            ),
            Self::Create => (
                "可列出目录，写入失败，未验证读取",
                "Listed folder. Write failed, read untested",
            ),
            Self::Read => ("无法读回测试文件", "Could not read back the test file"),
            Self::Cleanup => (
                "未能清理 .shifu-check 临时文件",
                "Could not clean up the .shifu-check file",
            ),
            Self::Unknown => ("未取得检测结果", "No result"),
        };
        if zh { cn } else { en }
    }
}

#[derive(Debug, PartialEq)]
struct Server {
    started: u64,
    sessions: usize,
    version: Option<String>,
}

fn server(line: &str) -> Option<Server> {
    let mut fields = line.split_whitespace();
    let started = fields.next()?.parse().ok()?;
    let sessions = fields.next()?.parse().ok()?;
    let version = fields
        .next()
        .filter(|v| v.len() <= 32 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        .map(str::to_owned);
    Some(Server {
        started,
        sessions,
        version,
    })
}

fn probe(dir: &str, socket: Option<&str>) -> (Access, Option<Server>) {
    let script = format!(
        "dir={}\n{}",
        shifu::launch::sh_quote(dir),
        include_str!("folder_probe.sh")
    );
    let mut cmd = if let Some(socket) = socket {
        let mut cmd = Command::new(shifu::tmux::tmux_bin_for(socket));
        // run-shell expands tmux formats before invoking the shell. Keep literal # in paths.
        cmd.args([
            "-N",
            "-L",
            socket,
            "run-shell",
            &script.replace('#', "##"),
            ";",
            "display-message",
            "-p",
            "#{start_time} #{server_sessions} #{@shifu_start_version}",
        ]);
        cmd
    } else {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", &script]);
        cmd
    };
    let limits = Limits {
        timeout: Duration::from_secs(30),
        max_bytes: 512,
        own_group: true,
    };
    let Ok(out) = run(&mut cmd, &limits) else {
        return (Access::Unknown, None);
    };
    if !out.status.is_some_and(|s| s.success()) || out.stdout_truncated {
        return (Access::Unknown, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let access = match lines.next() {
        Some("ok") => Access::Ok,
        Some("list-failed") => Access::List,
        Some("create-failed") => Access::Create,
        Some("read-failed") => Access::Read,
        Some("cleanup-failed") => Access::Cleanup,
        _ => Access::Unknown,
    };
    (access, lines.next().and_then(server))
}

fn advice(app: Access, terminal: Access, zh: bool) -> &'static str {
    let (cn, en) = if [app, terminal].contains(&Access::Cleanup) {
        (
            "请检查所选文件夹内遗留的 .shifu-check 临时文件。",
            "Check the selected folder for a leftover .shifu-check file.",
        )
    } else if app == Access::Unknown {
        (
            "应用检测未完成。请处理系统提示后重试。",
            "The app check did not finish. Respond to any system prompt and retry.",
        )
    } else if terminal == Access::Unknown {
        (
            "请确认 Shifu 有正在运行的本地对话，再重试。",
            "Check that a local Shifu chat is running and try again.",
        )
    } else if app == Access::Ok && terminal == Access::Ok {
        (
            "若原文件仍打不开，请检查该文件和 Agent 的访问限制。",
            "If the original file still fails, check its permissions and the agent’s restrictions.",
        )
    } else if app == Access::Ok {
        (
            "请保存工作，等任务完成后关闭所有本地对话，再打开一个对话复查。",
            "Save your work. Once tasks finish, close all local chats, reopen one and check again.",
        )
    } else {
        (
            "请核对文件夹位置和系统设置中的“隐私与安全性 → 文件与文件夹 → Shifu”。",
            "Check the folder location and System Settings → Privacy & Security → Files and Folders → Shifu.",
        )
    };
    if zh { cn } else { en }
}

pub fn handle(app: &AppHandle, id: &str) -> bool {
    let Some((_, cn, en)) = FOLDERS.into_iter().find(|f| f.0 == id) else {
        return false;
    };
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return true;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let zh = crate::ui_chinese();
        let tr = |cn, en| if zh { cn } else { en };
        let title = format!(
            "{} · {}",
            tr("检查文件夹权限", "Check Folder Access"),
            tr(cn, en)
        );
        let ask = |body: &str, yes: &str, no: &str| {
            app.dialog()
                .message(body.to_owned())
                .title(&title)
                .buttons(MessageDialogButtons::OkCancelCustom(yes.into(), no.into()))
                .blocking_show()
        };
        let socket = app.state::<crate::Config>().socket.clone();
        let mut check = ask(
            tr(
                "Shifu 和后台终端将分别列出目录并读写临时文件，随后删除。不会读取已有文件的内容。macOS 可能询问授权。",
                "Shifu and its terminal server will each list the folder and write, read and remove a temporary file. Existing file contents are left alone. macOS may request access.",
            ),
            tr("检查", "Check"),
            tr("取消", "Cancel"),
        );
        while check {
            let Some(dir) = std::env::home_dir().map(|p| p.join(en)) else {
                break;
            };
            let Some(path) = dir.to_str() else { break };
            let (local, _) = probe(path, None);
            let (term, started) = probe(path, Some(&socket));
            let mut body = format!(
                "Shifu     {}\n{}     {}\n\n",
                local.label(zh),
                tr("后台终端", "Terminal server"),
                term.label(zh)
            );
            if let Some(server) = started {
                let n = server.sessions;
                body.push_str(&if zh {
                    format!("后台有 {n} 个会话。")
                } else {
                    format!("Server sessions: {n}. ")
                });
                if let Some(version) = server.version {
                    let current = env!("CARGO_PKG_VERSION");
                    body.push_str(&if zh {
                        format!("启动版本 {version}，当前版本 {current}。")
                    } else {
                        format!("Started by {version}, current version {current}.")
                    });
                } else if crate::stale::install_epoch().is_some_and(|i| server.started < i) {
                    body.push_str(tr(
                        "后台可能早于本次安装。",
                        "The server may predate this installation.",
                    ));
                }
                body.push_str("\n\n");
            }
            body.push_str(advice(local, term, zh));
            let retry = tr("重新检查", "Check Again");
            let done = tr("完成", "Done");
            if local == Access::Ok && term == Access::Ok {
                check = ask(&body, retry, done);
                continue;
            }
            let settings = tr("打开系统设置", "Open System Settings");
            loop {
                let choice = app
                    .dialog()
                    .message(body.clone())
                    .title(&title)
                    .buttons(MessageDialogButtons::YesNoCancelCustom(
                        retry.into(),
                        settings.into(),
                        done.into(),
                    ))
                    .blocking_show_with_result();
                match choice {
                    MessageDialogResult::Custom(s) if s == settings => {
                        if !Command::new("/usr/bin/open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders")
                            .status().is_ok_and(|s|s.success()) {
                            app.dialog().message(tr("请手动打开系统设置中的隐私与安全性。","Open Privacy & Security in System Settings manually.")).blocking_show();
                        }
                    }
                    MessageDialogResult::Custom(s) if s == retry => break,
                    _ => {check = false; break;}
                }
            }
        }
        BUSY.store(false, Ordering::Release);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TmuxServer;
    use std::fs;

    const CHILD: &str = "SHIFU_FOLDER_ACCESS_TEST_CHILD";

    /// Runs `test` (its name as the test binary lists it) again, in a child test process given the folder of a server
    /// guard made here (`TMUX_TMPDIR`) and a home issued for it: `probe` reaches tmux with its process's own
    /// environment. Here, `None` once the child has passed; the guard then ends the servers the child started there.
    /// In that child, the name of the server, once the child has checked that the name carries its parent's id and
    /// that its parent issued it the server and home (`test_dir::issued`).
    fn on_own_server(prefix: &str, test: &str) -> Option<String> {
        let Some(name) = std::env::var_os(CHILD) else {
            // Stopped, and its folder removed, when the test ends, passed or not.
            let server = TmuxServer::new(shifu::tmux::find_tmux_bin(), format!("{prefix}-{}", std::process::id()));
            let home = crate::test_dir::issue(&format!("{prefix}-{}", std::process::id()), &server).unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap());
            let out = server
                .env(&mut child)
                .args(["--exact", test, "--nocapture"])
                .env(CHILD, server.name())
                .env("SHIFU_HOME", home.path())
                .env("SHIFU_SOCKET", server.name())
                .output()
                .unwrap();
            let report = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && report.contains("1 passed"), "{report}");
            return None;
        };
        let name = name.to_string_lossy().into_owned();
        // SAFETY: getppid has no preconditions.
        let parent = unsafe { libc::getppid() };
        assert_eq!(name, format!("{prefix}-{parent}"), "refusing to run {test}: it runs only as a child its own test starts");
        let (socket, _) = crate::test_dir::issued(parent).unwrap_or_else(|why| panic!("refusing to run {test}: {why}"));
        assert_eq!(socket, name, "refusing to run {test}: its server is not the one its parent issued");
        Some(name)
    }

    #[test]
    fn missing_directory_and_unavailable_server_are_distinct() {
        let Some(socket) = on_own_server("shifu-check-missing", "folder_access::tests::missing_directory_and_unavailable_server_are_distinct") else {
            return;
        };
        assert_eq!(probe("/dev/null/missing", None).0, Access::List);
        assert_eq!(
            probe("/dev/null/missing", Some(&socket)),
            (Access::Unknown, None)
        );
        assert_ne!(
            advice(Access::Ok, Access::Unknown, false),
            advice(Access::Ok, Access::Read, false)
        );
        assert_ne!(
            advice(Access::Ok, Access::Read, true),
            advice(Access::Ok, Access::Ok, true)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn directory_listing_write_and_read_fail_independently() {
        let dir = crate::test_dir::root()
            .canonicalize()
            .unwrap()
            .join(format!("shifu-denied-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let script = format!(
            "dir={}\n{}",
            shifu::launch::sh_quote(dir.to_str().unwrap()),
            include_str!("folder_probe.sh")
        );
        for (rule, expected) in [
            (
                r#"(deny file-read-data (literal (param "DIR")))"#,
                "list-failed",
            ),
            (
                r#"(deny file-write-create (subpath (param "DIR")))"#,
                "create-failed",
            ),
            (
                r##"(deny file-read-data (regex #"/[.]shifu-check[.][^/]+$"))"##,
                "read-failed",
            ),
        ] {
            let out = Command::new("/usr/bin/sandbox-exec")
                .arg(format!("-DDIR={}", dir.display()))
                .args([
                    "-p",
                    &format!("(version 1)(allow default){rule}"),
                    "/bin/sh",
                    "-c",
                    &script,
                ])
                .output()
                .unwrap();
            assert!(out.status.success(), "{:?}", out.stderr);
            assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), expected);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        }
        fs::remove_dir(dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn isolated_server_preserves_both_panes_and_files() {
        let Some(socket) = on_own_server("shifu-check", "folder_access::tests::isolated_server_preserves_both_panes_and_files") else {
            return;
        };
        let tmux = shifu::tmux::tmux_bin_for(&socket);

        let dir = crate::test_dir::root().join(format!("{} '#{{pid}} $(false)", socket));
        fs::create_dir(&dir).unwrap();
        let conf = dir.join("tmux.conf");
        fs::write(&conf, "set -g @shifu_start_version 0.0.1\n").unwrap();
        let run_tmux = |args: &[&str]| {
            let out = Command::new(&tmux)
                .env_remove("TMUX")
                .args(["-L", &socket, "-f"])
                .arg(&conf)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{:?}", out.stderr);
            out.stdout
        };
        let saved = dir.join("existing");
        fs::write(&saved, "preserve").unwrap();
        // Only the old server is unable to read the probe. This models the observed
        // access split without changing the test machine's privacy settings.
        let old_server = Command::new("/usr/bin/sandbox-exec")
            .args(["-p",r##"(version 1)(allow default)(deny file-read-data (regex #"/[.]shifu-check[.][^/]+$"))"##])
            .arg(&tmux).env_remove("TMUX").args(["-L",&socket,"-f"]).arg(&conf)
            .args(["new-session","-d","-s","one","sleep 60"]).output().unwrap();
        assert!(old_server.status.success(), "{:?}", old_server.stderr);
        fs::write(&conf, shifu::app_session::conf_text()).unwrap();
        run_tmux(&["new-session", "-d", "-s", "two", "sleep 60"]);
        let panes = || run_tmux(&["list-panes", "-a", "-F", "#{session_name} #{pane_pid}"]);
        let before = panes();
        let local = probe(dir.to_str().unwrap(), None);
        let terminal = probe(dir.to_str().unwrap(), Some(&socket));
        let after = panes();
        run_tmux(&["kill-session", "-t", "one"]);
        assert_eq!(
            probe(dir.to_str().unwrap(), Some(&socket))
                .1
                .unwrap()
                .sessions,
            1
        );
        run_tmux(&["kill-session", "-t", "two"]);
        assert_eq!(
            probe(dir.to_str().unwrap(), Some(&socket)).0,
            Access::Unknown
        );
        run_tmux(&["new-session", "-d", "-s", "fresh", "sleep 60"]);
        let fresh = probe(dir.to_str().unwrap(), Some(&socket));
        run_tmux(&["kill-server"]);
        assert_eq!(fresh.0, Access::Ok);
        assert_eq!(
            fresh.1.unwrap().version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        fs::remove_file(&conf).unwrap();
        assert_eq!(before, after);
        assert_eq!(String::from_utf8(before).unwrap().lines().count(), 2);
        assert_eq!(local.0, Access::Ok);
        assert_eq!(terminal.0, Access::Read);
        let old = terminal.1.unwrap();
        assert_eq!(old.sessions, 2);
        assert_eq!(old.version.as_deref(), Some("0.0.1"));
        assert_eq!(fs::read_to_string(&saved).unwrap(), "preserve");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_file(saved).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
