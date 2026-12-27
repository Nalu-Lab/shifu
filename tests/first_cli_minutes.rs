//! A newcomer's first CLI minutes (#282): starting an agent that is not installed, and `status` right after `new`.
mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// `shifu new <agent>` with the agent's CLI not installed: it used to create the conversation, fail with "The agent
/// window was not set up … no such pane" and leave an exited entry in `shifu ls`. Now it stops first, names the
/// command and how to install it, and leaves nothing behind. Real binary; PATH lacks the agent; tmux is a stub that
/// records any call, so nothing reaches a real tmux server.
#[test]
fn new_with_an_uninstalled_agent_says_how_to_install_it_and_creates_nothing() {
    let root = common::test_dir::root().join(format!("shifu-missing-agent-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, bin, project) = (root.join("home"), root.join("bin"), root.join("project"));
    for dir in [&home, &bin, &project] {
        fs::create_dir_all(dir).unwrap();
    }
    let tmux = root.join("tmux");
    common::write_script(&tmux, "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$SHIFU_HOME/../tmux-calls\"\nexit 1\n");
    let new = |agent: &str| {
        Command::new(env!("CARGO_BIN_EXE_shifu")).args(["new", agent, project.to_str().unwrap()])
            .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "isolated-missing-agent").env("SHIFU_TMUX", &tmux)
            .env("HOME", &root).env("PATH", &bin).env_remove("TMUX").env_remove("TMUX_PANE").env_remove("SHIFU_INSTALL_CODEX")
            .output().unwrap()
    };

    let out = new("codex");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(err.contains("codex") && err.contains("npm install -g") && err.contains("@openai/codex"), "{err}");
    let out = new("no-such-agent-xyz");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("no-such-agent-xyz"), "{err}");

    // Only looked at (whether this is the app's tmux server, the PATH a running server would give), never asked to start anything.
    let calls = fs::read_to_string(root.join("tmux-calls")).unwrap_or_default();
    assert!(calls.lines().all(|l| l.contains("show-options") || l.contains("show-environment")), "{calls}");
    let left: Vec<_> = fs::read_dir(&home).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
    assert!(left.is_empty(), "something was written into the home: {left:?}");
    let ls = Command::new(env!("CARGO_BIN_EXE_shifu")).arg("ls").env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "isolated-missing-agent")
        .env("SHIFU_TMUX", &tmux).env("HOME", &root).env("PATH", &bin).output().unwrap();
    let listed = String::from_utf8_lossy(&ls.stdout);
    assert!(!listed.contains("codex") && !listed.contains("no-such-agent"), "{listed}");
    fs::remove_dir_all(&root).unwrap();
}

/// #282: `shifu status` reads the app's home when SHIFU_HOME is unset, while `shifu new` outside the app starts
/// conversations in the terminal workbench's (`~/.shifu`). Right after `shifu new` it said "No conversations in
/// Shifu"; now the terminal's conversations follow under their own heading. HOME is a temporary folder.
#[test]
fn status_right_after_new_shows_the_terminal_workbench_s_conversation() {
    let root = common::test_dir::root().join(format!("shifu-status-terminal-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (terminal, app) = (root.join(".shifu"), root.join(".shifu/app"));
    fs::create_dir_all(terminal.join("agents")).unwrap();
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("settings.json"), r#"{"language":"en"}"#).unwrap();
    fs::write(terminal.join("agents/codex-project.json"), serde_json::json!({
        "name":"codex-project", "kind":"codex", "command":"codex", "cwd":"/tmp/project", "created_at":100,
        "status":"starting", "status_since":100, "window_id":null, "pane_id":null, "session_id":null, "last_message":null
    }).to_string()).unwrap();
    let tmux = root.join("tmux");
    common::write_script(&tmux, "#!/bin/sh\nexit 1\n");
    let status = |shifu_home: Option<&std::path::Path>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        cmd.arg("status").env("HOME", &root).env("SHIFU_TMUX", &tmux).env_remove("SHIFU_HOME").env_remove("SHIFU_SOCKET")
            .env_remove("TMUX").env_remove("TMUX_PANE");
        if let Some(home) = shifu_home { cmd.env("SHIFU_HOME", home); }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let text = status(None);
    assert!(text.starts_with("In the terminal workbench") && text.contains("[codex-project]"), "{text}");
    assert!(!text.contains("No conversations"), "{text}");
    // A home set on purpose (an agent inside the app) answers for itself.
    let text = status(Some(&app));
    assert!(text.contains("No conversations") && !text.contains("codex-project"), "{text}");
    fs::remove_dir_all(&root).unwrap();
}

fn executable(path: &std::path::Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    common::write_script(path, body);
}

/// What 0.4.14 launched must still launch, and what cannot start must still say so first (review of #287): relative
/// PATH entries are the project's, Qwen's `SHIFU_QWEN_BIN` may be a command name, StepFun needs its runtime, and an
/// npm install into the user prefix needs that prefix on PATH. tmux is a stub that fails to start anything, so a
/// launch that went ahead ends in a tmux error, not in "not found".
#[test]
fn the_preflight_follows_what_the_launch_would_run() {
    let root = common::test_dir::root().join(format!("shifu-preflight-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, bin, project) = (root.join("home"), root.join("bin"), root.join("project"));
    fs::create_dir_all(&home).unwrap();
    executable(&project.join("bin/review-agent"), "#!/bin/sh\n");
    executable(&bin.join("qwen-private"), "#!/bin/sh\n");
    executable(&bin.join("node"), "#!/bin/sh\n");
    executable(&bin.join("npm"), "#!/bin/sh\n");
    let tmux = root.join("tmux");
    executable(&tmux, "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$SHIFU_HOME/../tmux-calls\"\nexit 1\n");
    let new = |agent: &str, path: &str, extra: &[(&str, &str)]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
        cmd.args(["new", agent, project.to_str().unwrap()])
            .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "isolated-preflight").env("SHIFU_TMUX", &tmux)
            .env("HOME", &root).env("PATH", path).env_remove("TMUX").env_remove("TMUX_PANE")
            .env_remove("SHIFU_QWEN_BIN").env_remove("SHIFU_INSTALL_CODEX").env_remove("NPM_CONFIG_PREFIX").env_remove("npm_config_prefix");
        for (k, v) in extra { cmd.env(k, v); }
        let out = cmd.output().unwrap();
        assert!(!out.status.success(), "the stub tmux starts nothing");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    // Past the preflight, the launch takes the start lock and looks at the server's panes.
    let started = || fs::read_to_string(root.join("tmux-calls")).unwrap_or_default().lines().any(|l| !l.contains("show-"));
    let bin_path = bin.to_str().unwrap();

    let err = new("review-agent", "bin", &[]);
    assert!(!err.contains("没找到") && started(), "a relative PATH entry is the project's: {err}");
    let _ = fs::remove_file(root.join("tmux-calls"));
    let err = new("qwen", bin_path, &[("SHIFU_QWEN_BIN", "qwen-private")]);
    assert!(!err.contains("没找到") && started(), "SHIFU_QWEN_BIN as a command name: {err}");
    let _ = fs::remove_file(root.join("tmux-calls"));

    // An explicit override wins outright: missing, it is not replaced by the plain `qwen` the launcher would not run.
    executable(&bin.join("qwen"), "#!/bin/sh\n");
    let err = new("qwen", bin_path, &[("SHIFU_QWEN_BIN", "qwen-gone")]);
    assert!(err.contains("qwen-gone") && err.contains("没有开新对话"), "{err}");
    assert!(!started(), "a missing SHIFU_QWEN_BIN started something");

    let err = new("stepfun", bin_path, &[("SHIFU_STEPFUN_RUNTIME", root.join("no-runtime/cli.js").to_str().unwrap())]);
    assert!(err.contains("StepFun") && err.contains("integrations/stepfun/README.md") && err.contains("没有开新对话"), "{err}");
    assert!(!started(), "StepFun without its runtime started something");
    let err = new("codex", bin_path, &[("NPM_CONFIG_PREFIX", "/usr/shifu-no-such-prefix")]);
    assert!(err.contains("npm install -g --prefix ~/.npm-global @openai/codex"), "{err}");
    assert!(err.contains("export PATH=\"$HOME/.npm-global/bin:$PATH\""), "the user prefix's bin goes on PATH: {err}");
    assert!(!started());
    let left: Vec<_> = fs::read_dir(home.join("agents")).map(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name())
        .filter(|n| !n.to_string_lossy().starts_with('.')).collect()).unwrap_or_default();
    assert!(left.is_empty(), "a record was left behind: {left:?}");
    fs::remove_dir_all(&root).unwrap();
}

/// The terminal workbench's list is extra: a stuck one never holds back the app's, and one that cannot be read is
/// said so (exit 0, as when the app part works), never shown as "No conversations in Shifu" alone.
#[test]
fn status_bounds_and_names_an_unavailable_terminal_list() {
    let root = common::test_dir::root().join(format!("shifu-status-bounded-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (terminal, app) = (root.join(".shifu"), root.join(".shifu/app"));
    fs::create_dir_all(terminal.join("agents")).unwrap();
    fs::create_dir_all(app.join("agents")).unwrap();
    fs::write(app.join("settings.json"), r#"{"language":"en"}"#).unwrap();
    let record = |name: &str, pane: Option<&str>| serde_json::json!({
        "name":name, "kind":"codex", "command":"codex", "cwd":"/tmp/project", "created_at":100,
        "status":"idle", "status_since":100, "window_id":pane.map(|_| "@1"), "pane_id":pane, "session_id":null, "last_message":null
    }).to_string();
    fs::write(app.join("agents/codex-app.json"), record("codex-app", None)).unwrap();
    // The terminal's server answers only after 20 s; the app's at once.
    fs::write(terminal.join("agents/codex-term.json"), record("codex-term", Some("%9"))).unwrap();
    let tmux = root.join("tmux");
    executable(&tmux, "#!/bin/sh\ncase \" $* \" in *\" -L shifu \"*) sleep 20 ;; esac\nexit 1\n");
    let status = || {
        let started = std::time::Instant::now();
        let out = Command::new(env!("CARGO_BIN_EXE_shifu")).arg("status").env("HOME", &root).env("SHIFU_TMUX", &tmux)
            .env_remove("SHIFU_HOME").env_remove("SHIFU_SOCKET").env_remove("TMUX").env_remove("TMUX_PANE").output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        (String::from_utf8(out.stdout).unwrap(), started.elapsed())
    };
    let (text, took) = status();
    assert!(took < std::time::Duration::from_secs(5), "status waited {took:?} for the terminal workbench");
    assert!(text.contains("[codex-app]") && text.contains("could not be listed") && !text.contains("codex-term"), "{text}");

    fs::remove_dir_all(app.join("agents")).unwrap();
    fs::write(terminal.join("agents/codex-term.json"), "{not json").unwrap();
    let (text, _) = status();
    assert!(text.contains("In the terminal workbench") && text.contains("could not be read"), "{text}");

    // A records folder that cannot be read is said so; a missing one is simply empty.
    fs::set_permissions(terminal.join("agents"), fs::Permissions::from_mode(0o000)).unwrap();
    let (text, _) = status();
    fs::set_permissions(terminal.join("agents"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(text.starts_with("In the terminal workbench") && text.contains("could not be listed"), "{text}");
    assert!(!text.contains("No conversations"), "an unread list is not \"no conversations\": {text}");
    fs::remove_dir_all(terminal.join("agents")).unwrap();
    let (text, _) = status();
    // Under memory pressure the Mac appends a separate, one-line host summary.
    let text = text.trim_end();
    let listing = text.rsplit_once("\n\n")
        .filter(|(_, last)| last.starts_with("Mac memory ") && !last.contains('\n'))
        .map_or(text, |(listing, _)| listing);
    assert_eq!(listing, "No conversations in Shifu.", "{text}");
    fs::remove_dir_all(&root).unwrap();
}

/// The pane runs with the PATH `shifu new` checked, not whatever an older tmux server was started with: a command
/// only on the server's PATH is refused, and a new pane gets the caller's PATH. Real tmux on a private socket.
#[test]
fn the_pane_gets_the_path_that_was_checked() {
    let root = common::test_dir::root().join(format!("shifu-pane-path-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, project, old_bin, new_bin) = (root.join("home"), root.join("project"), root.join("old-bin"), root.join("new-bin"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let seen = root.join("seen");
    let agent = format!("#!/bin/sh\nprintf '%s\\n' \"$PATH\" > '{}/'\"$(basename \"$0\")\"\nexec sleep 30\n", seen.display());
    fs::create_dir_all(&seen).unwrap();
    executable(&old_bin.join("old-agent"), &agent);
    executable(&new_bin.join("new-agent"), &agent);
    let socket = format!("shifu-pane-path-{}", std::process::id());
    // Stopped, and its folder removed, when the test ends, passed or not. Everything that reaches the server is given
    // that folder (`TMUX_TMPDIR`).
    let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), socket.clone());
    let new = |name: &str, bin: &std::path::Path| {
        server.env(&mut Command::new(env!("CARGO_BIN_EXE_shifu"))).args(["new", name, project.to_str().unwrap()])
            .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", &socket).env("HOME", &root)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display())).env("SHELL", "/bin/sh")
            .env_remove("SHIFU_TMUX").output().unwrap()
    };
    let wait_for = |file: &std::path::Path| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !file.exists() {
            assert!(std::time::Instant::now() < end, "{} never ran", file.display());
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        fs::read_to_string(file).unwrap()
    };
    let run = || -> Result<(), String> {
        // The server starts with old-bin on its PATH.
        let out = new("old-agent", &old_bin);
        if !out.status.success() { return Err(format!("first new: {}", String::from_utf8_lossy(&out.stderr))); }
        wait_for(&seen.join("old-agent"));
        // From a shell without old-bin, old-agent is not there for the new pane: refused before anything is made.
        let out = new("old-agent", &new_bin);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        if out.status.success() || !err.contains("old-agent") || !err.contains("没有开新对话") {
            return Err(format!("only on the server's PATH, yet: {err}"));
        }
        // A command on the caller's PATH runs with exactly that PATH.
        let out = new("new-agent", &new_bin);
        if !out.status.success() { return Err(format!("new-agent: {}", String::from_utf8_lossy(&out.stderr))); }
        let path = wait_for(&seen.join("new-agent"));
        if !path.starts_with(&format!("{}:", new_bin.display())) || path.contains("old-bin") {
            return Err(format!("the pane's PATH was {path}"));
        }
        Ok(())
    };
    let result = run();
    let records = fs::read_dir(home.join("agents")).map(|d| d.filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("old-agent")).count()).unwrap_or(0);
    let _ = server.tmux().arg("kill-server").output();
    fs::remove_dir_all(&root).unwrap();
    result.unwrap();
    assert_eq!(records, 1, "only the first old-agent has a record");
}

/// Claude is started with the hooks its own version knows (#561): `StopFailure` from 2.1.78 on, and not before, where
/// a name it does not know stops every start on a settings window. The version is that of the `claude` the pane runs,
/// installed here as the native installer does it. Real tmux on a private socket; `claude` is a stand-in that keeps a
/// copy of the settings it was given.
#[test]
fn claude_gets_only_the_hooks_its_version_knows() {
    let root = common::test_dir::root().join(format!("shifu-claude-hooks-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, project, seen) = (root.join("home"), root.join("project"), root.join("seen"));
    for dir in [&home, &project, &seen] {
        fs::create_dir_all(dir).unwrap();
    }
    let socket = format!("shifu-claude-hooks-{}", std::process::id());
    let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), socket.clone());
    let events = |version: &str| {
        let (installed, bin, copy) = (root.join("share/claude/versions").join(version), root.join(format!("bin-{version}")), seen.join(version));
        // Named whole at once, so the test never reads half a copy.
        executable(&installed, &format!("#!/bin/sh\n[ \"$1\" = --settings ] && cp \"$2\" '{0}.new' && mv '{0}.new' '{0}'\nexec sleep 30\n", copy.display()));
        fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(&installed, bin.join("claude")).unwrap();
        let out = server.env(&mut Command::new(env!("CARGO_BIN_EXE_shifu"))).args(["new", "claude", project.to_str().unwrap()])
            .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", &socket).env("HOME", &root)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display())).env("SHELL", "/bin/sh")
            .env_remove("SHIFU_TMUX").output().unwrap();
        assert!(out.status.success(), "{version}: {}", String::from_utf8_lossy(&out.stderr));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !copy.exists() {
            assert!(std::time::Instant::now() < end, "claude {version} never ran with settings");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let settings: serde_json::Value = serde_json::from_str(&fs::read_to_string(&copy).unwrap()).unwrap();
        settings["hooks"].as_object().unwrap().keys().cloned().collect::<Vec<_>>()
    };
    let older = events("2.1.77");
    assert!(older.contains(&"Stop".to_string()) && !older.contains(&"StopFailure".to_string()), "{older:?}");
    let mut newer = events("2.1.78");
    assert!(newer.contains(&"StopFailure".to_string()), "{newer:?}");
    newer.retain(|event| event != "StopFailure");
    assert_eq!(newer, older);
    fs::remove_dir_all(&root).unwrap();
}

/// A relative `SHIFU_STEPFUN_RUNTIME` is the project's, as the pane starts there: checked and passed on as that one
/// absolute path. Only in the project: launched with it. Only where `shifu new` was typed: refused, no record.
/// Real tmux on a private socket; `node` is a stand-in that records what it was given.
#[test]
fn a_relative_runtime_override_is_the_project_s() {
    let root = common::test_dir::root().join(format!("shifu-relative-runtime-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, project, caller, bin) = (root.join("home"), root.join("project"), root.join("caller"), root.join("bin"));
    for dir in [&home, &project, &caller] {
        fs::create_dir_all(dir).unwrap();
    }
    let given = root.join("node-was-given");
    executable(&bin.join("node"), &format!("#!/bin/sh\nprintf '%s\\n' \"$1\" > '{}'\nexec sleep 30\n", given.display()));
    fs::write(project.join("runtime.js"), "").unwrap();
    let socket = format!("shifu-relative-runtime-{}", std::process::id());
    // Stopped, and its folder removed, when the test ends, passed or not. Everything that reaches the server is given
    // that folder (`TMUX_TMPDIR`).
    let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), socket.clone());
    let new = |target: &std::path::Path| {
        server.env(&mut Command::new(env!("CARGO_BIN_EXE_shifu"))).args(["new", "stepfun", target.to_str().unwrap()]).current_dir(&caller)
            .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", &socket).env("HOME", &root).env("SHELL", "/bin/sh")
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display())).env("SHIFU_STEPFUN_RUNTIME", "runtime.js").env("STEP_API_KEY", "test-only")
            .env_remove("SHIFU_TMUX").output().unwrap()
    };
    let run = || -> Result<(), String> {
        let out = new(&project);
        if !out.status.success() { return Err(format!("only in the project, refused: {}", String::from_utf8_lossy(&out.stderr))); }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !given.exists() {
            if std::time::Instant::now() > end { return Err("node never ran".into()); }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let runtime = fs::read_to_string(&given).unwrap();
        if runtime.trim() != project.canonicalize().unwrap().join("runtime.js").to_string_lossy() { return Err(format!("node was given {runtime}")); }
        // Only in the folder `shifu new` runs from: the pane, in the project, would not find it.
        fs::rename(project.join("runtime.js"), caller.join("runtime.js")).unwrap();
        let other = root.join("other-project");
        fs::create_dir_all(&other).unwrap();
        let out = new(&other);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        if out.status.success() || !err.contains("StepFun") { return Err(format!("only in the caller's folder, yet: {err}")); }
        Ok(())
    };
    let result = run();
    let records = fs::read_dir(home.join("agents")).map(|d| d.filter_map(|e| e.ok()).filter(|e| !e.file_name().to_string_lossy().starts_with('.')).count()).unwrap_or(0);
    let _ = server.tmux().arg("kill-server").output();
    fs::remove_dir_all(&root).unwrap();
    result.unwrap();
    assert_eq!(records, 1, "only the launched StepFun has a record");
}

/// An empty PATH entry is the current folder, which for the pane is the project: `PATH=''` (one empty entry) and
/// `PATH=:/usr/bin:/bin` both start an agent that sits in the project. Shifu's own Node folders are appended without
/// losing that entry (review of #293). Real tmux on a private socket.
#[test]
fn an_empty_path_entry_still_finds_the_projects_own_agent() {
    let root = common::test_dir::root().join(format!("shifu-empty-path-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let ran = root.join("ran");
    fs::create_dir_all(&ran).unwrap();
    // Each case has its own project; the agent marks which one it ran in (no PATH needed for that).
    for case in ["leading", "empty"] {
        executable(&root.join(case).join("local-agent"), &format!("#!/bin/sh\n: > '{}/'\"${{PWD##*/}}\"\nexec /bin/sleep 30\n", ran.display()));
    }
    let socket = format!("shifu-empty-path-{}", std::process::id());
    // Stopped, and its folder removed, when the test ends, passed or not. Everything that reaches the server is given
    // that folder (`TMUX_TMPDIR`).
    let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), socket.clone());
    let new = |path: &str, case: &str| {
        server.env(&mut Command::new(env!("CARGO_BIN_EXE_shifu"))).args(["new", "local-agent", root.join(case).to_str().unwrap()])
            .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", &socket).env("HOME", &root).env("SHELL", "/bin/sh")
            .env("PATH", path)
            .env_remove("SHIFU_TMUX").output().unwrap()
    };
    let run = || -> Result<(), String> {
        for (path, case) in [(":/usr/bin:/bin", "leading"), ("", "empty")] {
            let out = new(path, case);
            if !out.status.success() {
                return Err(format!("PATH={path:?}: {}", String::from_utf8_lossy(&out.stderr)));
            }
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !ran.join(case).exists() {
                if std::time::Instant::now() > end { return Err(format!("PATH={path:?}: local-agent never ran")); }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        Ok(())
    };
    let result = run();
    let _ = server.tmux().arg("kill-server").output();
    fs::remove_dir_all(&root).unwrap();
    result.unwrap();
}

/// Opening the workbench writes into `~/.shifu` before there is any conversation. That is no earlier version's use: the
/// first agent started from it asks, as on any fresh install (#621). tmux is a stub with no session yet
/// that agrees to everything else.
#[test]
fn opening_the_workbench_first_does_not_make_agents_skip_approvals() {
    let root = common::test_dir::root().join(format!("shifu-open-first-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, bin) = (root.join(".shifu"), root.join("bin"));
    fs::create_dir_all(&bin).unwrap();
    let tmux = root.join("tmux");
    common::write_script(&tmux, "#!/bin/sh\ncase \"$*\" in *has-session*) exit 1;; esac\n");
    common::write_script(&bin.join("qwen"), "#!/bin/sh\necho \"started: $*\"\n");
    let shifu = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_shifu")).args(args).current_dir(&root)
        .env("HOME", &root).env("SHIFU_SOCKET", "isolated-open-first").env("SHIFU_TMUX", &tmux)
        .env("SHIFU_QWEN_BIN", bin.join("qwen")).env("DASHSCOPE_API_KEY", "synthetic")
        .env_remove("SHIFU_HOME").env_remove("TMUX").env_remove("TMUX_PANE").output().unwrap();
    shifu(&[]);
    assert!(home.join("agents/.lock").is_file(), "opening no longer writes there: {:?}", fs::read_dir(&home).map(|d| d.count()));
    let settings: serde_json::Value = serde_json::from_str(&fs::read_to_string(home.join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings, serde_json::json!({"permissions_ask": true}));
    // Also where a version that did not settle first has opened it.
    fs::remove_file(home.join("settings.json")).unwrap();
    let out = shifu(&["qwen"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "started: --model auto", "{}", String::from_utf8_lossy(&out.stderr));
    fs::remove_dir_all(&root).unwrap();
}
