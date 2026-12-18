//! Conversations started on the desktop app's tmux server live in sessions of their own name, which is how the app
//! opens them. `shifu new` run inside the app used to put them in the terminal workbench's `shifu` session instead,
//! where the app failed with "can't find session". Runs against an isolated `shifu-app-…` server.
mod common;

use common::child::{self, entries, issue, issue_server, issued, run_fake_agent};
use common::test_dir::{self, TestDir, TmuxServer};
use shifu::{agent, app_session, tmux::Tmux};
use std::ffi::OsStr;
use std::fs;
use std::process::Command;

/// How this file names the sockets it makes for its child (`common::child::issue`).
const SOCKET: &str = "shifu-app-test";

/// A tmux command on `socket`, in the child: its `TMUX_TMPDIR` is the folder of that socket's server.
fn tmux(socket: &str, args: &[&str]) -> String {
    text(Command::new(shifu::tmux::find_tmux_bin()).arg("-L").arg(socket).args(args))
}

/// What `command` printed, trimmed.
fn text(command: &mut Command) -> String {
    String::from_utf8_lossy(&command.output().unwrap().stdout).trim().to_string()
}

fn has_session(socket: &str, name: &str) -> bool {
    Command::new(shifu::tmux::find_tmux_bin())
        .args(["-L", socket, "has-session", "-t", &format!("={name}")])
        .status()
        .unwrap()
        .success()
}

/// A pane's process in the test below; does nothing in a normal run. `SHIFU_TEST_SLEEPER` is its label: it writes
/// `ready-<label>` once it runs, so the pane's process shows this environment (SHIFU_ID), not the one before exec. It
/// writes it only in the home the test made for its child, which it finds in its environment as the child does
/// (`common::child::fake_agent_home`), and only as a new file: it refuses, before it writes anything, in any other
/// home (run by hand, say), or when the file is already there. No variable names a file for it to write.
#[test]
fn sleeper() {
    let Some(label) = std::env::var_os("SHIFU_TEST_SLEEPER") else { return };
    let (home, label) = child::fake_agent_home(SOCKET, "the sleeper", &label);
    child::write_new(&home.join(format!("ready-{label}")), "");
    std::thread::sleep(std::time::Duration::from_secs(600));
}

/// Runs in a child with a home and a tmux socket of its own. The child runs only with the socket and in the home its
/// parent made for it (`common::child::issued`), and otherwise stops before it does anything: one started by hand in a
/// Shifu terminal would find the running Shifu's server and home in its environment, and act on them.
#[test]
fn app_conversations_get_their_own_session() {
    if std::env::var_os("SHIFU_APP_NEW_TEST_CHILD").is_none() {
        // One tmux for the child and its parent (`SHIFU_TMUX`): another version could not stop the child's server.
        let tmux = shifu::tmux::find_tmux_bin();
        let (dir, socket, _) = issue(SOCKET, "app_conversations_get_their_own_session");
        fs::create_dir_all(dir.join("project")).unwrap();
        // Nothing inherited reaches the child, its tmux server or the panes: only the settings given here.
        let user = dir.join("user");
        fs::create_dir(&user).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap());
        common::clean_env(&mut child, &user);
        let base = test_dir::base_env(&mut child, &socket);
        let output = child
            .args(["--exact", "app_conversations_get_their_own_session", "--nocapture"])
            .env("SHIFU_APP_NEW_TEST_CHILD", "1")
            .env("SHIFU_HOME", &dir)
            .env("SHIFU_SOCKET", &socket)
            .env("SHIFU_APP_SHIFU", env!("CARGO_BIN_EXE_shifu"))
            .env("SHIFU_TMUX", &tmux)
            // The shell of the terminal `shifu new terminal` opens: without one it would be `/bin/zsh`, which Linux
            // runners lack, and the terminal's session would end at once.
            .env("SHELL", "/bin/sh")
            .output()
            .unwrap();
        // What a child that was killed left: the server it reported in its home.
        let refused = test_dir::end_reported(&tmux, &base, &dir);
        fs::remove_dir_all(&dir).unwrap();
        assert!(refused.is_empty(), "{refused:?}");
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        return;
    }

    // SAFETY: getppid cannot fail.
    let (socket, home) = issued(SOCKET, Some(unsafe { libc::getppid() })).unwrap_or_else(|why| {
        panic!("refusing to run app_conversations_get_their_own_session: {why}. It runs only as a child its own test starts; run the test without SHIFU_APP_NEW_TEST_CHILD")
    });
    // Its server's guard, in a folder of its own, which it reports in its home and makes its `TMUX_TMPDIR`; the
    // server is ended when the test ends, passed or not.
    let _server = TmuxServer::for_child(shifu::tmux::find_tmux_bin(), socket.clone(), &home)
        .unwrap_or_else(|why| panic!("refusing to run app_conversations_get_their_own_session: {why}"));
    let project = home.join("project").canonicalize().unwrap();
    let project = project.to_str().unwrap();
    // The workbench's session is already on this server, as it was on the Mac where this went wrong.
    tmux(&socket, &["-f", "/dev/null", "new-session", "-d", "-s", "shifu", "-n", "home", "sleep 600"]);

    // 1. `shifu new` from inside the app: its own session, not a window in `shifu`.
    let out = Command::new(env!("CARGO_BIN_EXE_shifu")).args(["new", "terminal", project]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let started = agent::list().0.into_iter().find(|a| a.command == "terminal").expect("a record for the new conversation");
    assert!(has_session(&socket, &started.name), "no session named {}", started.name);
    assert_eq!(tmux(&socket, &["list-windows", "-t", "=shifu", "-F", "#{window_name}"]), "home");
    let tmux_here = Tmux::from_env();
    let (_, pane) = app_session::attachment_target(&tmux_here, &started).unwrap();
    assert_eq!(Some(&pane), started.pane_id.as_ref());

    // 2. One already in the workbench's session (made by an older `shifu new`), with its sidebar beside it.
    let fake_shifu = home.join("bin/shifu");
    fs::create_dir_all(fake_shifu.parent().unwrap()).unwrap();
    common::write_script(&fake_shifu, "#!/bin/sh\nexec sleep 600\n");
    let sidebar = format!("'{}' sidebar", fake_shifu.display());
    let workbench_window = |name: &str| {
        // As `open_agent_window` starts one: named after the conversation, SHIFU_ID in its environment.
        let id = format!("SHIFU_ID={name}");
        // The pane runs this test program as a sleeper (`sleeper`): macOS does not show the environment of its own
        // system binaries such as /bin/sleep, while an agent's process (node, codex) shows it like this one.
        let sleeper = format!("'{}' --exact sleeper --nocapture", std::env::current_exe().unwrap().display());
        let ready = home.join(format!("ready-{name}"));
        let label = format!("SHIFU_TEST_SLEEPER={name}");
        let created = tmux(&socket, &["new-window", "-d", "-P", "-F", "#{window_id} #{pane_id}", "-t", "=shifu:", "-n", name, "-e", &id, "-e", &label, &sleeper]);
        // Until the sleeper runs, the pane's process can still be tmux's fork without SHIFU_ID (seen on Linux).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !ready.exists() {
            assert!(std::time::Instant::now() < deadline, "the sleeper in {name} did not start");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let (window, pane) = created.split_once(' ').unwrap();
        (window.to_string(), pane.to_string())
    };
    let (old_window, moved_pane) = workbench_window("moved");
    let (old_window, moved_pane) = (old_window.as_str(), moved_pane.as_str());
    tmux(&socket, &["split-window", "-h", "-b", "-t", moved_pane, &sidebar]);
    let mut moved = started.clone();
    moved.name = "moved".into();
    moved.pane_id = Some(moved_pane.to_string());
    moved.window_id = Some(old_window.to_string());
    agent::save(&moved).unwrap();
    let (_, pane) = app_session::attachment_target(&tmux_here, &moved).unwrap();
    assert_eq!(pane, moved_pane);
    assert!(has_session(&socket, "moved"));
    assert_eq!(tmux(&socket, &["list-windows", "-t", "=moved", "-F", "#{window_id}"]).lines().count(), 1, "placeholder window left");
    assert_eq!(tmux(&socket, &["list-windows", "-t", "=shifu", "-F", "#{window_name}"]), "home", "sidebar-only window left behind");
    let saved = agent::load("moved").unwrap().unwrap();
    assert_eq!(saved.window_id.unwrap(), tmux(&socket, &["display-message", "-p", "-t", moved_pane, "#{window_id}"]));

    // 4. Only the workbench's own sidebar is cleared away: any other pane left in the old window stays.
    let (_, kept_pane) = workbench_window("kept");
    let neighbour = tmux(&socket, &["split-window", "-h", "-P", "-F", "#{pane_id}", "-t", &kept_pane, "sh -c 'sleep 603' notes sidebar"]);
    let mut kept = started.clone();
    kept.name = "kept".into();
    kept.pane_id = Some(kept_pane.clone());
    agent::save(&kept).unwrap();
    app_session::attachment_target(&tmux_here, &kept).unwrap();
    assert_eq!(tmux(&socket, &["display-message", "-p", "-t", &neighbour, "#{session_name}"]), "shifu", "a non-sidebar pane was killed");

    // 5. The record changed before the lock (a launch after a tmux restart cleared its pane): nothing moves.
    let (_, stale_pane) = workbench_window("cleared");
    let mut cleared = started.clone();
    cleared.name = "cleared".into();
    cleared.pane_id = None;
    agent::save(&cleared).unwrap();
    let snapshot = agent::Agent { pane_id: Some(stale_pane.clone()), ..cleared.clone() };
    assert!(!app_session::reclaim_moved(&tmux_here, &snapshot).unwrap());
    assert_eq!(tmux(&socket, &["display-message", "-p", "-t", &stale_pane, "#{session_name}"]), "shifu");

    // 6. A pane two records claim (left from an earlier restart) is not taken by either.
    let (_, shared_pane) = workbench_window("shared");
    for claimant in ["claim-one", "claim-two"] {
        let mut claim = started.clone();
        claim.name = claimant.into();
        claim.pane_id = Some(shared_pane.clone());
        agent::save(&claim).unwrap();
    }
    assert!(!app_session::reclaim_moved(&tmux_here, &agent::load("claim-one").unwrap().unwrap()).unwrap());
    assert!(!has_session(&socket, "claim-one"));
    for claimant in ["claim-one", "claim-two"] {
        agent::remove(claimant).unwrap();
    }

    // 6b. A name with a period, in a window the workbench's split renamed: still its own pane, so it moves.
    let (split_window, split_pane) = workbench_window("terminal-demo.repo");
    tmux(&socket, &["rename-window", "-t", &split_window, "peer + moved"]);
    let mut dotted = started.clone();
    dotted.name = "terminal-demo.repo".into();
    dotted.pane_id = Some(split_pane.clone());
    agent::save(&dotted).unwrap();
    app_session::attachment_target(&tmux_here, &dotted).unwrap();
    assert!(has_session(&socket, "terminal-demo_repo"));

    // 7. Close of a conversation still in the workbench ends its own pane, not just its record.
    let (_, closing_pane) = workbench_window("closing");
    let mut closing = started.clone();
    closing.name = "closing".into();
    closing.pane_id = Some(closing_pane.clone());
    agent::save(&closing).unwrap();
    app_session::kill_agent("closing").unwrap();
    assert!(agent::load("closing").unwrap().is_none());
    assert_eq!(tmux(&socket, &["display-message", "-p", "-t", &closing_pane, "#{pane_id}"]), "", "the closed conversation's pane still runs");

    // 6c. A stale record whose id a restarted server gave to the workbench's home pane: no SHIFU_ID of its own, so
    //     it is not taken.
    let home_pane = tmux(&socket, &["list-panes", "-t", "=shifu:home", "-F", "#{pane_id}"]);
    let mut legacy = started.clone();
    legacy.name = "legacy".into();
    legacy.pane_id = Some(home_pane.clone());
    agent::save(&legacy).unwrap();
    assert!(!app_session::reclaim_moved(&tmux_here, &legacy).unwrap());
    assert_eq!(tmux(&socket, &["display-message", "-p", "-t", &home_pane, "#{session_name}"]), "shifu");
    agent::remove("legacy").unwrap();

    // 7c. `x.y` and `x_y` share the session name `x_y`. Closing `x_y` while that session holds `x.y` ends nothing.
    let (_, dotted_pane) = workbench_window("x.y");
    let mut xy_dot = started.clone();
    xy_dot.name = "x.y".into();
    xy_dot.pane_id = Some(dotted_pane.clone());
    agent::save(&xy_dot).unwrap();
    app_session::attachment_target(&tmux_here, &xy_dot).unwrap();
    let (_, under_pane) = workbench_window("x_y");
    let mut xy_under = started.clone();
    xy_under.name = "x_y".into();
    xy_under.pane_id = Some(under_pane.clone());
    agent::save(&xy_under).unwrap();
    assert!(app_session::kill_agent("x_y").is_err());
    assert!(agent::load("x_y").unwrap().is_some() && agent::load("x.y").unwrap().is_some());
    assert_eq!(tmux(&socket, &["display-message", "-p", "-t", &dotted_pane, "#{session_name}"]), "x_y", "x.y's session was ended");
    assert_eq!(tmux(&socket, &["display-message", "-p", "-t", &under_pane, "#{pane_id}"]), under_pane);

    // A stale alias must not end the live pane even when both names normalize to its session name.
    xy_under.pane_id = Some(dotted_pane.clone());
    agent::save(&xy_under).unwrap();
    let alias_close = app_session::kill_agent("x_y");
    let alias_kept = agent::load("x_y").unwrap().is_some() && agent::load("x.y").unwrap().is_some()
        && has_session(&socket, "x_y");

    // An exited legacy pane has no process identity left to inspect. Dismiss its record without taking the pane.
    let dead_pane = tmux(&socket, &["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "=shifu:", "sleep 600"]);
    tmux(&socket, &["set-option", "-p", "-t", &dead_pane, "remain-on-exit", "on"]);
    tmux(&socket, &["respawn-pane", "-k", "-t", &dead_pane, "exit 0"]);
    for _ in 0..100 {
        if tmux(&socket, &["display-message", "-p", "-t", &dead_pane, "#{pane_dead}"]) == "1" { break; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(tmux(&socket, &["display-message", "-p", "-t", &dead_pane, "#{pane_dead}"]), "1");
    let mut dead = started.clone();
    dead.name = "exited-legacy".into();
    dead.pane_id = Some(dead_pane.clone());
    agent::save(&dead).unwrap();
    let dead_close = app_session::kill_agent(&dead.name);
    let dead_removed = agent::load(&dead.name).unwrap().is_none();
    let dead_preserved = tmux(&socket, &["display-message", "-p", "-t", &dead_pane, "#{pane_dead} #{session_name}"]) == "1 shifu";
    assert!(alias_close.is_err() && alias_kept && dead_close.is_ok() && dead_removed && dead_preserved,
        "alias close={alias_close:?}, alias kept={alias_kept}; dead close={dead_close:?}, record removed={dead_removed}, pane preserved={dead_preserved}");

    // 7d. Stock shells (an older terminal conversation runs the system's own /bin/sh or /bin/zsh, whose environment
    //     macOS hides) carry no identity Shifu can read. Whether fresh, in a Split Right ("a + b"), or a newer shell
    //     that took over a stale record's pane id in the same second, the app neither moves nor ends one: Open and
    //     Close say where to keep using or close it, and the record stays.
    let shell_in = |window: &str, first: bool| -> String {
        let pane = if first {
            tmux(&socket, &["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "=shifu:", "-n", window, "/bin/sh"])
        } else {
            let target = tmux(&socket, &["list-panes", "-t", &format!("=shifu:{window}"), "-F", "#{pane_id}"]);
            tmux(&socket, &["split-window", "-d", "-P", "-F", "#{pane_id}", "-t", target.lines().next().unwrap(), "/bin/sh"])
        };
        tmux(&socket, &["set-option", "-p", "-t", &pane, "@shifu_status", "running"]);
        pane
    };
    let record_for = |name: &str, pane: &str, created_at: u64| {
        let mut r = started.clone();
        r.name = name.into();
        r.pane_id = Some(pane.into());
        r.created_at = created_at;
        agent::save(&r).unwrap();
        r
    };
    let now = agent::now_secs();
    let fresh = shell_in("legacy-term", true);
    let peer = shell_in("sh-peer + sh-proj", true);
    let split = shell_in("sh-peer + sh-proj", false);
    let taken_over = shell_in("old-term", true);
    record_for("sh-peer", &peer, now);
    for (name, pane) in [("legacy-term", &fresh), ("sh-proj", &split), ("old-term", &taken_over)] {
        let record = record_for(name, pane, now);
        let err = app_session::attachment_target(&tmux_here, &record).unwrap_err();
        let detail: serde_json::Value = serde_json::from_str(err.strip_prefix("workbench-only:").unwrap()).unwrap();
        assert_eq!((detail["name"].as_str(), detail["socket"].as_str()), (Some(name), Some(socket.as_str())));
        assert_eq!(detail["tmux"].as_str().map(std::path::PathBuf::from), Some(Tmux::from_env().bin().to_path_buf()));
        assert!(app_session::kill_agent(name).unwrap_err().starts_with("workbench-only:"), "{name}");
        assert!(agent::load(name).unwrap().is_some(), "{name}: Close kept the record");
        assert!(!has_session(&socket, name), "{name} was moved");
        assert_eq!(tmux(&socket, &["display-message", "-p", "-t", pane, "#{session_name}"]), "shifu", "{name} was moved or ended");
    }

    // 7g. A pane whose environment names another conversation is not taken, whatever its window says.
    let (_, someone_else) = workbench_window("not-mine");
    tmux(&socket, &["rename-window", "-t", &someone_else, "mine"]);
    let mine = record_for("mine", &someone_else, now);
    assert!(!app_session::reclaim_moved(&tmux_here, &mine).unwrap());

    // 7b. Close of a stale record naming another live conversation's pane ends nothing and keeps the record.
    let mut impostor = started.clone();
    impostor.name = "impostor".into();
    agent::save(&impostor).unwrap();
    assert!(app_session::kill_agent("impostor").is_err());
    assert!(agent::load("impostor").unwrap().is_some());
    assert!(has_session(&socket, &started.name), "Close ended another conversation");
    agent::remove("impostor").unwrap();

    // 8. The app's server under a name of its own (`SHIFU_APP_SOCKET`): its mark says it is the app's.
    let custom = format!("review-custom-desktop-{}", std::process::id());
    // Stopped, and its folder removed, when the test ends, passed or not; everything that reaches it is given that
    // folder.
    let custom_server = TmuxServer::new(shifu::tmux::find_tmux_bin(), custom.clone());
    let on_custom = |args: &[&str]| text(custom_server.tmux().args(args));
    on_custom(&["-f", "/dev/null", "new-session", "-d", "-s", "shifu", "-n", "home", "sleep 600"]);
    on_custom(&["set-option", "-g", "@shifu_app", "1"]);
    let mut new = Command::new(env!("CARGO_BIN_EXE_shifu"));
    let out = custom_server.env(&mut new).args(["new", "terminal", project]).env("SHIFU_SOCKET", &custom).output().unwrap();
    let custom_windows = on_custom(&["list-windows", "-t", "=shifu", "-F", "#{window_name}"]);
    let custom_sessions = on_custom(&["list-sessions", "-F", "#{session_name}"]);
    drop(custom_server);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(custom_windows, "home", "workbench window made on the app's server");
    assert_eq!(custom_sessions.lines().count(), 2, "{custom_sessions}");

    // 3. A record naming another conversation's pane does not take it.
    let mut stale = started.clone();
    stale.name = "stale".into();
    assert!(app_session::attachment_target(&tmux_here, &stale).is_err());
    assert!(!has_session(&socket, "stale"));
    assert!(has_session(&socket, &started.name));
}

/// A child started by hand, not by its parent (reviews of #478): in a Shifu terminal its environment names the running
/// Shifu's tmux server (`SHIFU_SOCKET`) and could name its home. It refuses to run there and does nothing: the server,
/// its sessions and the process in its pane are untouched, and nothing is written in the home. Here a disposable
/// server of this test's own, and a home with a project in it, stand in for those.
#[test]
fn a_child_started_by_hand_leaves_the_server_and_home_it_was_given_alone() {
    let socket = format!("shifu-app-bystander-{}", std::process::id());
    let bystander = TmuxServer::new(shifu::tmux::find_tmux_bin(), socket.clone());
    let home = TestDir::new("app-new-by-hand");
    fs::create_dir(home.join("project")).unwrap();
    fs::create_dir(home.join("user")).unwrap();
    let mut start = Command::new(shifu::tmux::find_tmux_bin());
    common::clean_env(&mut start, &home);
    let started = bystander.env(&mut start).args(["-L", &socket, "-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_pid}", "-s", "keep", "sleep 600"]);
    let pane_pid: i32 = text(started).parse().unwrap();
    let server_pid: i32 = text(bystander.tmux().args(["display-message", "-p", "#{pid}"])).parse().unwrap();
    let before = entries(&home);
    // Its environment leads it to that server, as a Shifu terminal's leads it to the running Shifu's.
    let mut run = Command::new(std::env::current_exe().unwrap());
    common::clean_env(&mut run, &home.join("user"));
    let out = bystander
        .env(&mut run)
        .args(["--exact", "app_conversations_get_their_own_session", "--nocapture"])
        .env("SHIFU_APP_NEW_TEST_CHILD", "1")
        .env("SHIFU_SOCKET", &socket)
        .env("SHIFU_HOME", home.path())
        .env("SHIFU_APP_SHIFU", env!("CARGO_BIN_EXE_shifu"))
        .output()
        .unwrap();
    let report = child::report(&out);
    let sessions = text(bystander.tmux().args(["list-sessions", "-F", "#{session_name}"]));
    // SAFETY: signal 0 only checks that the process exists.
    let alive = |pid: i32| unsafe { libc::kill(pid, 0) == 0 };
    assert!(alive(server_pid) && alive(pane_pid), "the server or its pane was ended: {report}");
    assert_eq!(sessions, "keep", "it ran on the server: {report}");
    assert_eq!(entries(&home), before, "it wrote in the home: {report}");
    assert!(!out.status.success() && report.contains("refusing"), "{report}");
    drop(bystander);
}

/// The sleeper run with a path to someone else's file in its environment (`SHIFU_TEST_SLEEPER_READY`, which it once
/// wrote to), as anyone may run one test (review of #478): it writes to no path from its environment, and refuses in a
/// home no test made for a child (here a folder in this process's test folder, with a socket named as this file
/// names them, but no note from a parent). In a home a test did make, it writes over no file already there.
#[test]
fn a_sleeper_writes_to_no_path_from_its_environment_nor_over_a_file() {
    let dir = TestDir::new("app-new-sentinels");
    let user = dir.join("user");
    fs::create_dir(&user).unwrap();
    let sentinel = dir.join("SHIFU_TEST_SLEEPER_READY");
    fs::write(&sentinel, "not the test's").unwrap();
    let before = entries(&dir);
    let socket = format!("{SOCKET}-{}-{}", std::process::id(), usize::MAX);
    let env = [("SHIFU_TEST_SLEEPER", OsStr::new("1")), ("SHIFU_TEST_SLEEPER_READY", sentinel.as_os_str()), ("SHIFU_HOME", dir.as_os_str()), ("SHIFU_SOCKET", OsStr::new(&socket))];
    let (ended, report) = run_fake_agent("sleeper", &user, &env);
    assert_eq!(fs::read_to_string(&sentinel).unwrap(), "not the test's", "it wrote to the file named: {report}");
    assert_eq!(entries(&dir), before, "it wrote beside it: {report}");
    assert!(ended.is_some_and(|s| !s.success()) && report.contains("refusing"), "it ran: {report}");

    let (home, server) = issue_server(SOCKET, "sleeper", shifu::tmux::find_tmux_bin());
    let home = TestDir::adopt(home);
    let user = home.join("user");
    fs::create_dir(&user).unwrap();
    let taken = home.join("ready-taken");
    fs::write(&taken, "not the test's").unwrap();
    let before = entries(&home);
    let env = [("SHIFU_TEST_SLEEPER", OsStr::new("taken")), ("SHIFU_HOME", home.as_os_str()), ("SHIFU_SOCKET", OsStr::new(server.name())), ("TMUX_TMPDIR", server.tmpdir().as_os_str())];
    let (ended, report) = run_fake_agent("sleeper", &user, &env);
    assert_eq!(fs::read_to_string(&taken).unwrap(), "not the test's", "it wrote over {}: {report}", taken.display());
    assert_eq!(entries(&home), before, "it wrote beside it: {report}");
    assert!(ended.is_some_and(|s| !s.success()) && report.contains("refusing"), "it ran: {report}");
}
