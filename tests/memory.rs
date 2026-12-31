//! Memory per conversation and closing idle ones to free it (#285), against a private tmux server: a pane whose
//! process starts children, measured the way `shifu status` and the app measure it, then closed and left resumable.
mod common;

use common::child::{self, entries, issue, issued, report, run_fake_agent, write_new};
use common::test_dir::{ProcessGroups, TestDir, TmuxServer};
use shifu::{agent::{self, Agent, Kind}, app_session, memory, status::Status, tmux::Tmux};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

/// A tmux command on `socket`, in a child: its `TMUX_TMPDIR` is the folder of that socket's server.
fn tmux(socket: &str, args: &[&str]) -> String {
    text(Command::new(shifu::tmux::find_tmux_bin()).arg("-L").arg(socket).args(args))
}

/// What `command` printed, trimmed.
fn text(command: &mut Command) -> String {
    String::from_utf8_lossy(&command.output().unwrap().stdout).trim().to_string()
}

/// A pane's process in the tests below; does nothing in a normal run. Starts two children, as an agent starts MCP
/// servers, then sleeps. Runs as this test program because macOS does not show the environment (SHIFU_ID) of its
/// own binaries such as /bin/sleep.
///
/// `SHIFU_TEST_SLEEPER` is its label, which names the files it writes (`ready-<label>`, and `job-<label>` and so on
/// for the variables below that start one). It writes them only in the home a test made for its child, which the
/// pane's process finds in its environment as the child does (`common::child::fake_agent_home`), and only as new files: it
/// refuses, before it starts or writes anything, in any other home (run by hand, say), or when one of them is
/// already there. No variable names a file for it to write.
#[test]
fn sleeper() {
    let Some(label) = std::env::var_os("SHIFU_TEST_SLEEPER") else { return };
    let (home, label) = child::fake_agent_home(SOCKET, "the sleeper", &label);
    let file = |what: &str| home.join(format!("{what}-{label}"));
    let (ready, job, helper, listening) = (file("ready"), file("job"), file("helper-job"), file("listening"));
    for path in [&ready, &job, &done(&job), &helper, &done(&helper), &listening] {
        if fs::symlink_metadata(path).is_ok() {
            child::refuse("the sleeper", format!("{} is already there", path.display()));
        }
    }
    if std::env::var_os("SHIFU_TEST_IGNORE_HUP").is_some() {
        // SAFETY: sets this process's own SIGHUP disposition, as an agent busy shutting down slowly would.
        unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
    }
    // Children to measure and to end with it; the sleep tests start only the ones they name.
    let alone = std::env::var_os("SHIFU_TEST_ALONE").is_some();
    let _kids: Vec<_> = (0..if alone { 0 } else { 2 }).map(|_| Command::new("/bin/sleep").arg("600").spawn().unwrap()).collect();
    // As Claude keeps the Mac awake: the system's caffeinate, the one helper a sleep may stop.
    let _awake = std::env::var_os("SHIFU_TEST_CAFFEINATE")
        .filter(|_| Path::new("/usr/bin/caffeinate").exists())
        .map(|_| Command::new("/usr/bin/caffeinate").args(["-i", "-t", "600"]).spawn().unwrap());
    // A finite job, started with the agent through a shell that becomes the job's own program (no shell is left).
    // Its pid goes to `job-<label>`, and its exit code to that name with ".done" once it ends by itself.
    let _job = std::env::var_os("SHIFU_TEST_JOB").map(|_| {
        let mut started = Command::new("/bin/sh").args(["-c", "exec /bin/sleep 10"]).spawn().unwrap();
        write_new(&job, &started.id().to_string());
        let done = done(&job);
        std::thread::spawn(move || {
            let code = started.wait().unwrap().code().map_or("signal".to_string(), |c| c.to_string());
            write_new(&done, &code);
        })
    });
    // A helper started with the agent that starts the same job a few seconds later, as the agent's grandchild, and
    // writes the same to `helper-job-<label>`; its shell, told `set -C`, writes over no file.
    let _helper = std::env::var_os("SHIFU_TEST_HELPER_JOB").map(|_| {
        Command::new("/bin/sh")
            .args(["-c", "set -C; sleep 3; /bin/sleep 10 & job=$!; echo $job > \"$0\"; wait $job; echo $? > \"$0.done\"", &helper.to_string_lossy()])
            .spawn()
            .unwrap()
    });
    // As an agent's dev server: a child of its own that listens on a port, and then writes `listening-<label>`.
    let _server = std::env::var_os("SHIFU_TEST_LISTEN").map(|_| {
        Command::new(std::env::current_exe().unwrap()).args(["--exact", "listener", "--nocapture"]).env_remove("SHIFU_TEST_SLEEPER").env("SHIFU_TEST_LISTENER", &label).spawn().unwrap()
    });
    // Claude's input box, as the queue reads it: empty, or holding a reply being typed.
    if let Ok(box_text) = std::env::var("SHIFU_TEST_COMPOSER") {
        let rule = "─".repeat(40);
        print!("\n{rule}\n❯ {box_text}\n{rule}\n  ⏵⏵ bypass permissions on");
        use std::io::Write;
        std::io::stdout().flush().unwrap();
    }
    if let Ok(text) = std::env::var("SHIFU_TEST_CODEX_COMPOSER") {
        use std::io::Write;
        let rule = "─".repeat(67);
        print!("\n{rule}\n\x1b[1m›\x1b[0m {text}\n{rule}\n  ? for shortcuts");
        std::io::stdout().flush().unwrap();
    }
    // Any other screen, word for word.
    if let Ok(screen) = std::env::var("SHIFU_TEST_SCREEN") {
        use std::io::Write;
        print!("\n{screen}");
        std::io::stdout().flush().unwrap();
    }
    write_new(&ready, "");
    std::thread::sleep(Duration::from_secs(600));
}

/// The listening child above; does nothing in a normal run. `SHIFU_TEST_LISTENER` is its label: it writes
/// `listening-<label>`, a new file in the home the sleeper's is, checked the same way.
#[test]
fn listener() {
    let Some(label) = std::env::var_os("SHIFU_TEST_LISTENER") else { return };
    let (home, label) = child::fake_agent_home(SOCKET, "the listener", &label);
    let listening = home.join(format!("listening-{label}"));
    if fs::symlink_metadata(&listening).is_ok() {
        child::refuse("the listener", format!("{} is already there", listening.display()));
    }
    let _port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    write_new(&listening, "");
    std::thread::sleep(Duration::from_secs(600));
}

/// Where a fake agent writes how a job of its ended: beside the file it wrote the job's id to.
fn done(path: &Path) -> PathBuf {
    let mut done = path.as_os_str().to_owned();
    done.push(".done");
    PathBuf::from(done)
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Starts conversation `name` in its own session on `socket`, as the app does, with the sleeper in its pane.
fn conversation(socket: &str, home: &Path, name: &str, status: Status, session: Option<&str>) -> (Agent, i32) {
    conversation_with(socket, home, name, status, session, false)
}

/// Its input box is empty. `stubborn`: its process ignores SIGHUP, so closing it has to wait and escalate.
fn conversation_with(socket: &str, home: &Path, name: &str, status: Status, session: Option<&str>, stubborn: bool) -> (Agent, i32) {
    conversation_env(socket, home, name, status, session, &["SHIFU_TEST_COMPOSER=", if stubborn { "SHIFU_TEST_IGNORE_HUP=1" } else { "SHIFU_TEST_QUIET=1" }])
}

/// `env`: more variables for the pane's process (`NAME=value`). The sleeper is labelled `name`: it writes
/// `ready-<name>` in `home` (the child's, which it finds in its environment) once it runs.
fn conversation_env(socket: &str, home: &Path, name: &str, status: Status, session: Option<&str>, env: &[&str]) -> (Agent, i32) {
    let ready = home.join(format!("ready-{name}"));
    let sleeper = format!("'{}' --exact sleeper --nocapture", std::env::current_exe().unwrap().display());
    let id = format!("SHIFU_ID={name}");
    let label = format!("SHIFU_TEST_SLEEPER={name}");
    let name_of_session = app_session::session_name(name);
    let mut args = vec!["new-session", "-d", "-P", "-F", "#{window_id} #{pane_id} #{pane_pid}", "-s", name_of_session.as_str(),
        "-e", id.as_str(), "-e", label.as_str()];
    for e in env { args.extend(["-e", e]); }
    args.push(&sleeper);
    let created = tmux(socket, &args);
    let mut words = created.split(' ');
    let (window, pane, pid) = (words.next().unwrap(), words.next().unwrap(), words.next().unwrap().parse().unwrap());
    // It leads the pane's process group, which what it starts stays in. Written down too, for the parent to end
    // should this child be killed before its `Ending` can.
    let group = PANES.add(pid);
    let mut groups = fs::OpenOptions::new().create(true).append(true).open(home.join(PANE_GROUPS)).unwrap();
    std::io::Write::write_all(&mut groups, format!("{group}\n").as_bytes()).unwrap();
    wait_for(&format!("the sleeper in {name} did not start"), || ready.exists());
    let record = Agent {
        name: name.into(), kind: Kind::Claude, command: "claude".into(), cwd: home.to_string_lossy().into(), created_at: 1,
        status, status_since: 1, window_id: Some(window.into()), pane_id: Some(pane.into()), session_id: session.map(Into::into),
        last_message: Some("done".into()), waiting_for: None, approval: None, model: None, effort: None, label: None,
        // As the new hook writes a finished turn.
        turn_done: status == Status::NeedsReply, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
    };
    agent::save(&record).unwrap();
    (agent::load(name).unwrap().unwrap(), pid)
}

fn wait_for_long(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the pid exists; it is one this test started.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// The process group of every pane `conversation_env` started in this child, ended by its `Ending`. Statics are never
/// dropped; each child runs one test, so the list is that test's alone.
static PANES: ProcessGroups = ProcessGroups::new();

/// The same groups, one a line in the child's home, where its parent finds them if the child was killed.
const PANE_GROUPS: &str = "pane-groups";

/// How this file names the sockets it makes for its children (`common::child::issue`).
const SOCKET: &str = "shifu-memory-test";

/// Held by a test running in its child: when the test ends, passed or panicked, the panes it started end with all
/// they started, even ones whose own process has ended, which no pane names any more (#477). The server, and the
/// processes still in its panes, are its parent's guard's to end, once the child has ended.
struct Ending;

impl Drop for Ending {
    fn drop(&mut self) {
        PANES.end_all();
    }
}

/// Runs `test` again in a child with its own home and tmux socket: `None` in the parent, which then has nothing left
/// to do; in the child, the guard to hold until the test ends. The child's processes, tmux server, socket file and
/// home are removed afterwards, by the parent, whether the child passed, panicked or was killed.
///
/// The child runs only on the socket and home its parent issued it (`common::child::issued`), and otherwise stops
/// before it does anything: one started by hand in a Shifu terminal finds the running Shifu's server and home in its
/// environment.
fn in_private_tmux(test: &str) -> Option<Ending> {
    if std::env::var_os("SHIFU_MEMORY_TEST_CHILD").is_some() {
        // SAFETY: getppid cannot fail.
        issued(SOCKET, Some(unsafe { libc::getppid() })).unwrap_or_else(|why| {
            panic!("refusing to run {test}: {why}. It runs only as a child its own test starts; run the test without SHIFU_MEMORY_TEST_CHILD")
        });
        return Some(Ending);
    }
    let output = run_in_private_tmux(test, &[], |_| {});
    assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    None
}

fn run_in_private_tmux(test: &str, env: &[(&str, &OsStr)], then: impl FnOnce(&Path)) -> Output {
    // What the child leaves (all of it, when it was killed): the groups it wrote down, then its server and the
    // processes in its panes, which this guard ends; then its home.
    // One tmux for this guard and everything in the child (`SHIFU_TMUX`): another version could not stop its server.
    let tmux = shifu::tmux::find_tmux_bin();
    let (home, socket_server) = issue(SOCKET, test, tmux.clone());
    // Nothing inherited reaches the child, its tmux server or the panes: only the settings given here.
    let user = home.join("user");
    fs::create_dir(&user).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap());
    common::clean_env(&mut child, &user);
    let output = socket_server
        .env(&mut child)
        .args(["--exact", test, "--nocapture"])
        .env("SHIFU_MEMORY_TEST_CHILD", "1")
        .env("SHIFU_HOME", home.path())
        .env("SHIFU_SOCKET", socket_server.name())
        .env("SHIFU_TMUX", &tmux)
        .envs(env.iter().copied())
        .output()
        .unwrap();
    then(&home);
    let left = ProcessGroups::new();
    left.add_lines(&fs::read_to_string(home.join(PANE_GROUPS)).unwrap_or_default());
    drop(left);
    drop(socket_server);
    output
}

const RECORDED: &str = "recorded-pids";

/// Run as a child of `no_process_a_test_starts_outlives_it` only (anywhere else it does nothing): starts
/// conversations the way the tests above do, ones whose processes a hangup does not end, writes the ids of all their
/// processes to [`RECORDED`] in its home, and then passes, panics, or is killed, as `SHIFU_MEMORY_END` says.
#[test]
fn child_starts_agents_a_hangup_does_not_end() {
    if std::env::var_os("SHIFU_MEMORY_TEST_CHILD").is_none() {
        return;
    }
    let Some(_ending) = in_private_tmux("child_starts_agents_a_hangup_does_not_end") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    server(&socket);
    // Each ignores SIGHUP, and so do the two children it starts, which inherit that.
    let (_, running) = conversation_with(&socket, &home, "claude-running", Status::NeedsReply, Some("saved-r"), true);
    let (_, ended) = conversation_with(&socket, &home, "claude-ended", Status::NeedsReply, Some("saved-e"), true);
    let (moved, moved_pid) = conversation_with(&socket, &home, "claude-moved", Status::NeedsReply, Some("saved-m"), true);
    let procs = memory::Procs::snapshot();
    let mut pids: Vec<i32> = [running, ended, moved_pid].iter().flat_map(|pid| procs.tree(*pid)).collect();
    assert_eq!(pids.len(), 9, "three agents with two children each: {pids:?}");
    // Its own process ended alone, as the tests above end one: its pane is dead, and its children run on.
    // SAFETY: a pid this test started.
    unsafe { libc::kill(ended, libc::SIGKILL) };
    // Its pane given another process, as a Restart gives one: the first one, untouched by that hangup, is in no pane
    // any more, and the new one, which ignores SIGHUP too, was not started by `conversation_env`.
    let pane = moved.pane_id.unwrap();
    let ready = home.join("ready-replacement");
    let sleeper = format!("{} --exact sleeper --nocapture", shifu::launch::sh_quote(&std::env::current_exe().unwrap().to_string_lossy()));
    tmux(&socket, &["respawn-pane", "-k", "-t", &pane, "-e", "SHIFU_ID=claude-moved", "-e", "SHIFU_TEST_SLEEPER=replacement", "-e", "SHIFU_TEST_IGNORE_HUP=1",
        "-e", "SHIFU_TEST_ALONE=1", &sleeper]);
    wait_for("the replacement did not start", || ready.exists());
    let pane_pids = tmux(&socket, &["list-panes", "-a", "-F", "#{pane_pid}"]);
    pids.extend(pane_pids.split_whitespace().map(|p| p.parse::<i32>().unwrap()));
    pids.sort();
    pids.dedup();
    // Only into the home its parent made, and only as a new file: one already there is not this child's.
    write_new(&home.join(RECORDED), &pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(" "));
    match std::env::var("SHIFU_MEMORY_END").as_deref() {
        Ok("panic") => panic!("this child fails on purpose"),
        // As an interrupted run is: no guard runs.
        // SAFETY: ends this process, a child of the test run for this.
        Ok("kill") => unsafe { libc::kill(libc::getpid(), libc::SIGKILL); },
        _ => {}
    }
}

/// No process a test starts outlives it, whether it passed, panicked or was killed (#477): not an agent that ignores
/// SIGHUP, the signal its tmux server's end sends; not what that agent started, which ignores it too; not the children
/// of one whose own process was ended alone; not those of one whose pane was given another process; and not that new
/// process either, started in a pane of the test's server by something else than `conversation_env` (as a Restart
/// starts one).
#[test]
fn no_process_a_test_starts_outlives_it() {
    for end in ["pass", "panic", "kill"] {
        let env = [("SHIFU_MEMORY_END", OsStr::new(end))];
        let mut pids = Vec::<i32>::new();
        let out = run_in_private_tmux("child_starts_agents_a_hangup_does_not_end", &env, |home| {
            let recorded = fs::read_to_string(home.join(RECORDED)).unwrap_or_default();
            pids = recorded.split_whitespace().map(|p| p.parse().unwrap()).collect();
        });
        let report = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.status.success(), end == "pass", "{end}: {report}");
        // Killed, not panicked: a panic would run the child's own guard, which ends the groups it recorded.
        if end == "kill" {
            assert_eq!(out.status.signal(), Some(libc::SIGKILL), "{report}");
        }
        // The three agents with their children, and the other processes in the server's panes (the first pane's,
        // and the one the moved agent's pane was given).
        assert_eq!(pids.len(), 11, "{pids:?}");
        let left: Vec<i32> = pids.into_iter().filter(|pid| still_running(*pid)).collect();
        // Ended here too, so that a failure leaves nothing behind either: they are this test's own.
        for pid in &left {
            // SAFETY: a pid this test started.
            unsafe { libc::kill(*pid, libc::SIGKILL) };
        }
        assert!(left.is_empty(), "{end}: still running after the test: {left:?}");
    }
}

/// A child test started by hand, not by its parent (review of #478): in a Shifu terminal its environment names the
/// running Shifu's tmux server (`SHIFU_SOCKET`). It refuses to run there and does nothing: the server, its sessions
/// and the processes in its panes are untouched. Here a disposable server of this test's own stands in for that one.
#[test]
fn a_child_started_by_hand_leaves_the_server_it_was_given_alone() {
    let socket = format!("shifu-memory-bystander-{}", std::process::id());
    let bystander = TmuxServer::new(shifu::tmux::find_tmux_bin(), socket.clone());
    let home = TestDir::new("memory-by-hand");
    let mut start = Command::new(shifu::tmux::find_tmux_bin());
    common::clean_env(&mut start, home.path());
    let started = bystander.env(&mut start).args(["-L", &socket, "-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_pid}", "-s", "keep", "sleep 600"]);
    let pane_pid: i32 = text(started).parse().unwrap();
    let server_pid: i32 = text(bystander.tmux().args(["display-message", "-p", "#{pid}"])).parse().unwrap();
    // A file of someone else's where the child would write its own.
    let sentinel = home.join(RECORDED);
    fs::write(&sentinel, "not the test's").unwrap();
    for test in ["child_starts_agents_a_hangup_does_not_end", "conversations_are_measured_and_idle_ones_close_resumably"] {
        // Its environment leads it to that server, as a Shifu terminal's leads it to the running Shifu's.
        let mut child = Command::new(std::env::current_exe().unwrap());
        common::clean_env(&mut child, home.path());
        let out = bystander
            .env(&mut child)
            .args(["--exact", test, "--nocapture"])
            .env("SHIFU_MEMORY_TEST_CHILD", "1")
            .env("SHIFU_SOCKET", &socket)
            .env("SHIFU_HOME", home.path())
            .env("SHIFU_MEMORY_END", "panic")
            .output()
            .unwrap();
        let report = report(&out);
        assert!(alive(server_pid) && alive(pane_pid), "{test}: the server or its pane was ended: {report}");
        assert_eq!(text(bystander.tmux().args(["list-sessions", "-F", "#{session_name}"])), "keep", "{test}: it ran on the server: {report}");
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "not the test's", "{test}: it wrote over a file: {report}");
        assert!(!home.join(PANE_GROUPS).exists(), "{test}: it ran: {report}");
        assert!(!out.status.success() && report.contains("refusing"), "{test}: {report}");
    }
    drop(bystander);
}

/// A test run with paths to someone else's files in its environment (reviews of #478): the variables that name a file
/// for the tests or their fake agents to write, as one person's shell may hold them. Run directly, as anyone may run
/// one test, and through a parent that starts a child, its tmux server and real fake agents in panes, it writes to
/// none of them: each file is left as it was, and nothing is written beside it. The fake agents run straight (the
/// sleeper, told to start a job, a helper's job and a listener, and the listener) refuse too, in a home that is in
/// this process's test folder and goes with a socket named as this process names them, but that no test made for a
/// child: it has no note naming that socket.
#[test]
fn a_test_run_with_paths_in_its_environment_writes_to_none_of_them() {
    let dir = TestDir::new("memory-sentinels");
    let user = dir.join("user");
    fs::create_dir(&user).unwrap();
    let names = ["SHIFU_MEMORY_PIDS", "SHIFU_TEST_JOB", "SHIFU_TEST_HELPER_JOB", "SHIFU_TEST_SLEEPER_READY", "SHIFU_TEST_LISTENER_READY"];
    let sentinels: Vec<PathBuf> = names.iter().map(|name| dir.join(name)).collect();
    for sentinel in &sentinels {
        fs::write(sentinel, "not the test's").unwrap();
    }
    let before = entries(&dir);
    let left_alone = |run: &str, report: &str| {
        for sentinel in &sentinels {
            assert_eq!(fs::read_to_string(sentinel).unwrap(), "not the test's", "{run} wrote to {}: {report}", sentinel.display());
        }
        assert_eq!(entries(&dir), before, "{run} wrote beside them: {report}");
    };
    let paths: Vec<(&str, &OsStr)> = names.iter().copied().zip(sentinels.iter().map(|s| s.as_os_str())).collect();
    for test in ["child_starts_agents_a_hangup_does_not_end", "conversations_are_measured_and_idle_ones_close_resumably"] {
        let mut run = Command::new(std::env::current_exe().unwrap());
        let out = common::clean_env(&mut run, &user).args(["--exact", test, "--nocapture"]).env("SHIFU_MEMORY_END", "pass").envs(paths.iter().copied()).output().unwrap();
        let report = report(&out);
        left_alone(test, &report);
        assert!(out.status.success(), "{test}: {report}");
    }
    let socket = format!("{SOCKET}-{}-{}", std::process::id(), usize::MAX);
    let not_issued = [("SHIFU_HOME", dir.as_os_str()), ("SHIFU_SOCKET", OsStr::new(&socket))];
    let one = OsStr::new("1");
    let sleeper = [("SHIFU_TEST_SLEEPER", one), ("SHIFU_TEST_LISTEN", one), ("SHIFU_TEST_ALONE", one)];
    for (test, settings) in [("sleeper", &sleeper[..]), ("listener", &[("SHIFU_TEST_LISTENER", one)][..])] {
        let env: Vec<(&str, &OsStr)> = paths.iter().chain(&not_issued).chain(settings).copied().collect();
        let (ended, report) = run_fake_agent(test, &user, &env);
        left_alone(test, &report);
        assert!(ended.is_some_and(|s| !s.success()) && report.contains("refusing"), "{test} ran: {report}");
    }
}

/// A fake agent in a home a test made for its child writes only new files there (review of #478): one of the files it
/// would write that is already there stops it before it starts anything, and is left as it was.
#[test]
fn a_fake_agent_writes_over_no_file() {
    let (home, server) = issue(SOCKET, "fake-agents", shifu::tmux::find_tmux_bin());
    let user = home.join("user");
    fs::create_dir(&user).unwrap();
    let one = OsStr::new("1");
    let issued = [("SHIFU_HOME", home.as_os_str()), ("SHIFU_SOCKET", OsStr::new(server.name())), ("TMUX_TMPDIR", server.tmpdir().as_os_str()), ("SHIFU_TEST_ALONE", one)];
    let sleeper = [("SHIFU_TEST_SLEEPER", OsStr::new("taken")), ("SHIFU_TEST_JOB", one), ("SHIFU_TEST_HELPER_JOB", one), ("SHIFU_TEST_LISTEN", one)];
    let listener = [("SHIFU_TEST_LISTENER", OsStr::new("taken"))];
    for (test, settings, taken) in [
        ("sleeper", &sleeper[..], "ready-taken"),
        ("sleeper", &sleeper[..], "job-taken"),
        ("sleeper", &sleeper[..], "helper-job-taken.done"),
        ("sleeper", &sleeper[..], "listening-taken"),
        ("listener", &listener[..], "listening-taken"),
    ] {
        let taken = home.join(taken);
        fs::write(&taken, "not the test's").unwrap();
        let before = entries(&home);
        let env: Vec<(&str, &OsStr)> = issued.iter().chain(settings).copied().collect();
        let (ended, report) = run_fake_agent(test, &user, &env);
        assert_eq!(fs::read_to_string(&taken).unwrap(), "not the test's", "{test} wrote over {}: {report}", taken.display());
        assert_eq!(entries(&home), before, "{test} wrote beside it: {report}");
        assert!(ended.is_some_and(|s| !s.success()) && report.contains("refusing"), "{test} ran: {report}");
        fs::remove_file(&taken).unwrap();
    }
}

/// Whether the process runs, waiting up to two seconds for it to end (and to be reaped: a zombie still has its pid).
fn still_running(pid: i32) -> bool {
    !(0..100).any(|_| !alive(pid) || {
        std::thread::sleep(Duration::from_millis(20));
        false
    })
}

/// A server like the app's: a pane whose agent ended stays, dead, so it can be resumed in place.
fn server(socket: &str) {
    tmux(socket, &["-f", "/dev/null", "new-session", "-d", "-s", "keep", "sleep 600"]);
    tmux(socket, &["set", "-g", "remain-on-exit", "on"]);
}

/// A background caller can have only the system PATH. Test both kinds of pane, including a
/// successful tmux command followed by a failed agent, then retry the same saved conversation.
#[test]
fn waking_a_saved_conversation_checks_the_program_in_both_pane_paths() {
    let test = "waking_a_saved_conversation_checks_the_program_in_both_pane_paths";
    if std::env::var_os("SHIFU_MEMORY_TEST_CHILD").is_none() {
        let output = run_in_private_tmux(test, &[("PATH", OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")), ("SHELL", OsStr::new("/bin/sh"))], |_| {});
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        return;
    }
    let _ending = in_private_tmux(test).unwrap();
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    let cfg = app_session::Config { home: home.clone(), socket: socket.clone(), shifu_bin: env!("CARGO_BIN_EXE_shifu").into(), user_statusline: None };
    let bin = home.join("tools with spaces");
    fs::create_dir(&bin).unwrap();
    fs::create_dir_all(home.join("agents")).unwrap();
    let command = "shifu-fixture-resume-codex";
    assert!(shifu::clis::find_program(&std::env::var("PATH").unwrap(), &[command]).is_none());
    fs::write(home.join("shell-path"), format!("{}:/usr/bin:/bin\n", bin.display())).unwrap();
    common::write_script(&bin.join(command), format!(r#"#!/bin/sh
set -Ce
for id do :; done
test "$1" = resume && test "$id" = "saved-$SHIFU_ID" || exit 2
if test ! -e "$SHIFU_HOME/failed-$SHIFU_ID"; then
    : > "$SHIFU_HOME/failed-$SHIFU_ID"
    exit 127
fi
printf '%s' "$id" > "$SHIFU_HOME/ready-$SHIFU_ID"
printf '{{"session_id":"%s","source":"resume"}}' "$id" | {} hook codex SessionStart
printf '\n› \033[2mAsk a question\033[0m\n\n'
exec /bin/sleep 30
"#, shifu::launch::sh_quote(&cfg.shifu_bin)));
    server(&socket);
    for old in [false, true] {
        let name = if old { "codex-dead" } else { "codex-missing" };
        let pane = old.then(|| {
            let session = app_session::session_name(name);
            let id = tmux(&socket, &["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", &session, "exit 0"]);
            wait_for("the existing pane never exited", || tmux(&socket, &["display-message", "-p", "-t", &id, "#{pane_dead}"]) == "1");
            id
        });
        let record = Agent {
            name: name.into(), kind: Kind::Codex, command: command.into(), cwd: home.to_string_lossy().into(), created_at: 1,
            status: Status::Exited, status_since: 1, window_id: None, pane_id: pane, session_id: Some(format!("saved-{name}")),
            last_message: Some("Done".into()), waiting_for: None, approval: None, model: None, effort: None, label: None,
            turn_done: false, silent: false, prompted: Some(true), asleep: true, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
        };
        // An input parked for this session should survive both failures even if the
        // old server is gone and a failed attempt gets a different pane number.
        let sending = Agent { pane_id: Some(record.pane_id.clone().unwrap_or("%lost".into())), status: Status::Idle, asleep: false, ..record.clone() };
        for id in ["first", "second", "cancelled"] {
            shifu::inbox::enqueue(&home, &sending, id, "identical text", None, None).unwrap();
        }
        shifu::inbox::cancel(&home, name, "cancelled").unwrap();
        agent::save(&Agent { command: "shifu-fixture-program-that-is-missing".into(), ..record.clone() }).unwrap();
        assert!(app_session::resume_agent(&cfg, name).is_err());
        let missing = agent::load(name).unwrap().unwrap();
        assert_eq!((missing.status, missing.asleep, &missing.session_id), (Status::Exited, true, &record.session_id));
        assert!(!home.join(format!("failed-{name}")).exists());
        agent::save(&Agent { command: command.into(), ..missing }).unwrap();
        let first = app_session::resume_agent(&cfg, name);
        assert!(first.is_err(), "the program did not start, despite a pane: {first:?}");
        assert!(home.join(format!("failed-{name}")).is_file(), "the program on the saved PATH did not run");
        let failed = agent::load(name).unwrap().unwrap();
        assert_eq!((failed.status, failed.asleep, &failed.session_id), (Status::Exited, true, &record.session_id));
        assert_eq!(failed.last_message, record.last_message);
        let receipt = |id| shifu::inbox::receipt(&home, name, id).unwrap();
        let stale = Agent { status: Status::Starting, asleep: false, ..failed.clone() };
        shifu::inbox::pump_one(&home, &[stale], &Tmux::from_env()).unwrap();
        let mut pump = shifu::inbox::InboxPump::default();
        pump.tick(&home, std::slice::from_ref(&failed), &Tmux::from_env(), |_, send| send()).unwrap();
        assert_eq!(pump.held().get(name).unwrap().count, 2);
        assert_eq!(receipt("first").phase, shifu::inbox::Phase::Queued);
        assert_eq!(receipt("second").phase, shifu::inbox::Phase::Queued);
        app_session::resume_agent(&cfg, name).unwrap();
        let resumed = agent::load(name).unwrap().unwrap();
        // Only the head is rebound, during the normal queue scan, and a pending
        // approval continues to protect the input box.
        let waiting = Agent { status: Status::NeedsApproval, ..resumed.clone() };
        shifu::inbox::pump_one(&home, &[waiting], &Tmux::from_env()).unwrap();
        assert!(!resumed.asleep);
        assert_eq!(resumed.session_id, record.session_id);
        assert_eq!(fs::read_to_string(home.join(format!("ready-{name}"))).unwrap(), format!("saved-{name}"));
        let events = shifu::sleep_log::entries(&home).into_iter().filter(|e| e.name == name).map(|e| e.event).collect::<Vec<_>>();
        assert_eq!(events, [shifu::sleep_log::Event::WakeFailed, shifu::sleep_log::Event::WakeFailed, shifu::sleep_log::Event::Woke]);
        for id in ["first", "second"] {
            let item = receipt(id);
            assert_eq!(item.phase, shifu::inbox::Phase::Queued);
            if id == "first" { assert_eq!(Some(item.pane), resumed.pane_id); }
        }
        assert_eq!(receipt("cancelled").phase, shifu::inbox::Phase::Cancelled);
        assert!(!home.join("agents").join(format!(".wake-{name}")).exists());
    }
}

#[test]
fn only_the_selected_member_and_current_launch_can_confirm_a_resume() {
    let Some(_ending) = in_private_tmux("only_the_selected_member_and_current_launch_can_confirm_a_resume") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    let cfg = app_session::Config { home: home.clone(), socket: socket.clone(), shifu_bin: env!("CARGO_BIN_EXE_shifu").into(), user_statusline: None };
    server(&socket);
    let name = "codex-analyst";
    let program = home.join("check-resume");
    // The background caller has its own copy with the same ID. Only the launched
    // session's file can acknowledge anything this wake submits.
    let provider = home.join("tmux provider");
    let transcript = |dir: &Path| {
        let dir = dir.join("sessions");
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("rollout-saved-id.jsonl");
        fs::write(&log, "{}\n").unwrap();
        log
    };
    let actual = transcript(&provider);
    transcript(&PathBuf::from(std::env::var_os("HOME").unwrap()).join(".codex"));
    tmux(&socket, &["set-environment", "-g", "CODEX_HOME", provider.to_str().unwrap()]);
    let cwd = home.to_str().unwrap();
    let members = ["lead", "records", name, "review", "finance"];
    let task = serde_json::json!({"id":"t","project":cwd,"name":"Five","created_at":1,"agents":members});
    let tasks = home.join("tasks.json");
    let one = serde_json::json!({"tasks":[task]});
    fs::write(&tasks, one.to_string()).unwrap();
    let record = Agent {
        name: name.into(), kind: Kind::Codex, command: program.display().to_string(), cwd: cwd.into(), created_at: 100,
        status: Status::Exited, status_since: 100, window_id: None, pane_id: None, session_id: Some("saved-id".into()),
        last_message: Some("Done".into()), waiting_for: None, approval: None, model: None, effort: None, label: None,
        turn_done: false, silent: false, prompted: Some(true), asleep: true, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
    };
    for member in members {
        agent::save(&Agent { name: member.into(), ..record.clone() }).unwrap();
    }
    let others = || members.into_iter().filter(|m| *m != name).map(|m| agent::load(m).unwrap().unwrap()).collect::<Vec<_>>();
    let before = others();
    let original = app_session::Original { task_id: "t", session_id: "saved-id", cwd, kind: "codex" };
    let launch = |want| app_session::resume_original(&cfg, name, want);
    for wrong in [
        app_session::Original { task_id: "different", ..original },
        app_session::Original { session_id: "another", ..original },
        app_session::Original { kind: "claude", ..original },
        app_session::Original { cwd: "/", ..original },
    ] { assert!(app_session::resume_original(&cfg, name, &wrong).is_err()); }
    fs::write(&tasks, serde_json::json!({"tasks":[task,task]}).to_string()).unwrap();
    assert!(launch(&original).is_err());
    fs::write(&tasks, one.to_string()).unwrap();
    for invalid in [Agent { prompted: Some(false), ..record.clone() }, Agent { session_id: None, ..record.clone() }] {
        agent::save(&invalid).unwrap();
        assert!(launch(&original).is_err());
        assert_eq!(agent::load(name).unwrap().unwrap().status, Status::Exited);
    }
    assert!(shifu::sleep_log::entries(&home).is_empty());
    agent::save(&record).unwrap();
    let shifu = shifu::launch::sh_quote(&cfg.shifu_bin);
    let runner = shifu::launch::sh_quote(std::env::current_exe().unwrap().to_str().unwrap());
    common::write_script(&program, format!(r#"#!/bin/sh
set -eu
echo run >> "$SHIFU_HOME/launch-count"
for id do :; done
test "$1" = resume && test "$id" = saved-id
printf '{{"session_id":"saved-id","source":"resume"}}' | SHIFU_WAKE_ID=stale {shifu} hook codex SessionStart
printf '{{"session_id":"unrelated","source":"resume"}}' | {shifu} hook codex SessionStart
printf '› \033[2mAsk Codex to do anything\033[0m\n\n'
: > "$SHIFU_HOME/wrong-signal"
while [ ! -e "$SHIFU_HOME/allow-signal" ]; do sleep 0.05; done
printf '{{"session_id":"saved-id","source":"resume"}}' | {shifu} hook codex SessionStart
export SHIFU_TEST_ALONE=1 SHIFU_TEST_SLEEPER="$SHIFU_ID"
exec {runner} --exact sleeper --nocapture
"#));
    std::thread::scope(|scope| {
        let first = scope.spawn(|| launch(&original));
        wait_for("the program never ran", || home.join("wrong-signal").exists());
        let second = scope.spawn(|| launch(&original));
        let replying = scope.spawn(|| Command::new(env!("CARGO_BIN_EXE_shifu"))
            .args(["tell", name, "--queue", "--id", "fixed", "only once"]).output().unwrap());
        std::thread::sleep(Duration::from_millis(240));
        assert!(!first.is_finished(), "a previous launch or another conversation was accepted");
        assert!(shifu::sleep_log::entries(&home).is_empty());
        assert_eq!(agent::load(name).unwrap().unwrap().session_id, record.session_id);
        assert!(!shifu::inbox::has_receipt(&home, name, "fixed"));
        fs::write(home.join("allow-signal"), "").unwrap();
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
        let out = replying.join().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    });
    launch(&original).unwrap();
    let current = agent::load(name).unwrap().unwrap();
    assert_eq!(current.session_id, record.session_id);
    assert_eq!(fs::read_to_string(home.join("launch-count")).unwrap(), "run\n");
    assert_eq!(others(), before);
    assert_eq!(shifu::inbox::queued(&home, &current, None).unwrap().unwrap().count, 1);
    assert_eq!(shifu::inbox::receipt(&home, name, "fixed").unwrap().session_id, record.session_id);
    assert_eq!(shifu::inbox::receipt(&home, name, "fixed").unwrap().transcript, Some(actual));
    assert_eq!(shifu::sleep_log::entries(&home).len(), 1);

    // Recreate the instant after a hook confirmed the session but before verification
    // committed. The program switches sessions and the member moves to another task.
    let verified = home.join("agents").join(format!(".resumed-{name}"));
    let pending = home.join("agents").join(format!(".wake-{name}"));
    let mut attempt: serde_json::Value = serde_json::from_slice(&fs::read(&verified).unwrap()).unwrap();
    attempt["was_asleep"] = false.into();
    fs::remove_file(&verified).unwrap();
    fs::write(&pending, attempt.to_string()).unwrap();
    let hook = |id| {
        use std::io::Write;
        let mut child = Command::new(env!("CARGO_BIN_EXE_shifu"))
            .args(["hook", "codex", "SessionStart"]).env("SHIFU_ID", name)
            .env("SHIFU_WAKE_ID", attempt["nonce"].as_str().unwrap()).env("TMUX_PANE", current.pane_id.as_ref().unwrap())
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        writeln!(child.stdin.take().unwrap(), "{}", serde_json::json!({"session_id":id,"source":"resume"})).unwrap();
        assert!(child.wait().unwrap().success());
    };
    hook("wrong-id");
    let changed: serde_json::Value = serde_json::from_slice(&fs::read(&pending).unwrap()).unwrap();
    assert_eq!(changed["conflicting_session"], true);
    assert!(changed["confirmed_pane"].is_null());
    assert_eq!(agent::load(name).unwrap().unwrap().session_id, record.session_id);
    let mut moved = one;
    moved["tasks"][0]["id"] = "new".into();
    fs::write(&tasks, moved.to_string()).unwrap();
    hook("saved-id");
    assert!(pending.exists() && !verified.exists());
    assert!(launch(&original).is_err());
    let here = app_session::Original { task_id: "new", ..original };
    let malformed = home.join("inbox").join(name).join("bad.json");
    fs::write(&malformed, "interrupted").unwrap();
    app_session::resume_original(&cfg, name, &here).unwrap();
    assert!(!pending.exists() && verified.exists());
    assert_eq!(fs::read_to_string(home.join("launch-count")).unwrap(), "run\n");
    // Without proof this live process is just the fixture sleeper. Idle alone cannot confirm it.
    fs::remove_file(verified).unwrap();
    assert!(app_session::resume_original(&cfg, name, &here).is_err());
}

#[test]
fn conversations_are_measured_and_idle_ones_close_resumably() {
    let Some(_ending) = in_private_tmux("conversations_are_measured_and_idle_ones_close_resumably") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    server(&socket);
    let (waiting, waiting_pid) = conversation(&socket, &home, "claude-waiting", Status::NeedsReply, Some("saved-1"));
    let (working, working_pid) = conversation(&socket, &home, "claude-working", Status::Running, Some("saved-2"));
    let (unsaved, unsaved_pid) = conversation(&socket, &home, "claude-unsaved", Status::NeedsReply, None);
    let waiting_pane = waiting.pane_id.clone().unwrap();

    // 1. Measured from the pane's process: it and its two children, with their memory.
    let pane_pid: i32 = tmux(&socket, &["display-message", "-p", "-t", &waiting_pane, "#{pane_pid}"]).parse().unwrap();
    assert_eq!(pane_pid, waiting_pid);
    let procs = memory::Procs::snapshot();
    let u = procs.usage(waiting_pid);
    assert_eq!(u.processes, 3, "the sleeper and its two children: {u:?}");
    assert!(u.bytes > 1_000_000, "{u:?}");
    let children = procs.tree(waiting_pid);

    // 2. `shifu status --json` carries it, keys as before plus `memory`; exited ones have none.
    let out = Command::new(env!("CARGO_BIN_EXE_shifu")).args(["status", "--json"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let rows: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let row = rows.as_array().unwrap().iter().find(|r| r["name"] == "claude-waiting").unwrap();
    assert!(row["memory"]["bytes"].as_u64().unwrap() > 1_000_000, "{row}");
    assert_eq!(row["memory"]["processes"], 3, "{row}");
    assert_eq!(row["status"], "needs_reply");
    let text = Command::new(env!("CARGO_BIN_EXE_shifu")).arg("status").output().unwrap();
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains(" MB  [claude-waiting]"), "{text}");

    // 3. Only an idle conversation that can be resumed by id is closed.
    assert!(close(&working).is_err());
    assert!(close(&unsaved).is_err());
    assert!(alive(working_pid) && alive(unsaved_pid));
    assert_eq!(agent::load(&working.name).unwrap().unwrap(), working, "not even rewritten");
    assert_eq!(agent::load(&unsaved.name).unwrap().unwrap(), unsaved);
    // A pane that is not positively its own is left alone, even when the record says it waits.
    let impostor = Agent { name: "claude-impostor".into(), pane_id: tmux(&socket, &["display-message", "-p", "-t", "=keep:", "#{pane_id}"]).into(), ..waiting.clone() };
    agent::save(&impostor).unwrap();
    let impostor = agent::load(&impostor.name).unwrap().unwrap();
    assert!(close(&impostor).unwrap_err().contains("not confirmed"));
    agent::remove(&impostor.name).unwrap();

    close(&waiting).unwrap();
    assert_eq!(tmux(&socket, &["display-message", "-p", "-t", &waiting_pane, "#{pane_dead}"]), "1", "the pane stays, dead, to resume in");
    wait_for("the agent's children did not end", || children.iter().all(|p| !alive(*p)));
    let closed = agent::load(&waiting.name).unwrap().unwrap();
    assert_eq!(closed.status, Status::Exited);
    assert_eq!(closed.session_id.as_deref(), Some("saved-1"), "kept for resuming the same conversation");
    assert_eq!(closed.pane_id, waiting.pane_id);
    assert_eq!(closed.last_message, waiting.last_message);
    assert_eq!(closed.effective_status(&Tmux::from_env().panes()), Status::Exited);
    assert!(!memory::Procs::snapshot().contains(waiting_pid));
    // The others run on.
    assert!(alive(working_pid) && alive(unsaved_pid));
    // Closing it again is refused: it is no longer waiting.
    assert!(close(&waiting).is_err());
}

/// Closing waits for an agent that does not end on SIGHUP. Whatever happens meanwhile must stop the escalation and
/// leave the record alone: a hook saving under the record lock (even in the same second, with the same status), the
/// pane getting another process, or the app's own check (open Codex questions) turning up something.
#[test]
fn closing_stops_when_the_conversation_or_its_process_changes() {
    let Some(_ending) = in_private_tmux("closing_stops_when_the_conversation_or_its_process_changes") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    server(&socket);
    let in_background = |seen: app_session::Seen| std::thread::spawn(move || app_session::close_idle(&seen, &|_| Ok(())));

    // 1. It starts working during the grace period: not killed, and its newer status stays.
    let (busy, busy_pid) = conversation_with(&socket, &home, "claude-busy", Status::NeedsReply, Some("saved-b"), true);
    let closing = in_background(seen_of(&busy));
    std::thread::sleep(Duration::from_millis(1500));
    {
        let _lock = agent::lock().unwrap();
        let now = agent::load(&busy.name).unwrap().unwrap();
        agent::save(&Agent { status: Status::Running, status_since: now.status_since + 1, turn_done: false, ..now }).unwrap();
    }
    assert!(closing.join().unwrap().is_err(), "closed a conversation that started working");
    assert!(alive(busy_pid), "killed a conversation that started working");
    assert_eq!(agent::load(&busy.name).unwrap().unwrap().status, Status::Running, "its newer status was overwritten");

    // 2. The same, in the same second and with the same timestamp, and then its process ends by itself: the final
    //    save must not write Exited over the newer record.
    let (quick, quick_pid) = conversation_with(&socket, &home, "claude-quick", Status::NeedsReply, Some("saved-q"), true);
    let closing = in_background(seen_of(&quick));
    std::thread::sleep(Duration::from_millis(1500));
    let newer = {
        let _lock = agent::lock().unwrap();
        let now = agent::load(&quick.name).unwrap().unwrap();
        agent::save(&Agent { status: Status::Running, turn_done: false, ..now.clone() }).unwrap();
        // SAFETY: a pid this test started.
        unsafe { libc::kill(quick_pid, libc::SIGKILL) };
        agent::load(&quick.name).unwrap().unwrap()
    };
    assert_eq!(newer.status_since, quick.status_since, "same timestamp as the offer");
    let _ = closing.join().unwrap();
    assert_eq!(agent::load(&quick.name).unwrap().unwrap(), newer, "wrote over a newer record");

    // 3. Its pane gets another process during the grace period: that one is not signalled.
    let (moved, moved_pid) = conversation_with(&socket, &home, "claude-moved", Status::NeedsReply, Some("saved-m"), true);
    let pane = moved.pane_id.clone().unwrap();
    let closing = in_background(seen_of(&moved));
    std::thread::sleep(Duration::from_millis(1500));
    tmux(&socket, &["respawn-pane", "-k", "-t", &pane, "-e", "SHIFU_ID=claude-moved", "sleep 600"]);
    let replacement: i32 = tmux(&socket, &["display-message", "-p", "-t", &pane, "#{pane_pid}"]).parse().unwrap();
    assert_ne!(replacement, moved_pid);
    assert!(closing.join().unwrap().is_err());
    assert!(alive(replacement), "signalled the pane's new process");
    // The old process ignored respawn's SIGHUP; it is this test's own, so it is ended here.
    // SAFETY: a pid this test started.
    unsafe { libc::kill(moved_pid, libc::SIGKILL) };

    // 4. The app's check is asked again before the escalation: a question tool that appears meanwhile stops it.
    let (late, late_pid) = conversation_with(&socket, &home, "claude-late", Status::NeedsReply, Some("saved-l"), true);
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let closing = std::thread::spawn({
        let (seen, asked) = (seen_of(&late), asked.clone());
        move || app_session::close_idle(&seen, &|_| {
            // The first look and the one before SIGHUP pass; the one before SIGKILL finds a question.
            if asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 { Ok(()) } else { Err("a question is open".into()) }
        })
    });
    assert_eq!(closing.join().unwrap().unwrap_err(), "a question is open");
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert!(alive(late_pid), "killed after the check said no");
    assert_eq!(agent::load(&late.name).unwrap().unwrap(), late);
    // SAFETY: a pid this test started.
    unsafe { libc::kill(late_pid, libc::SIGKILL) };

    // 5. The user opens it on screen while the close waits to escalate: it stops there.
    let (shown, shown_pid) = conversation_with(&socket, &home, "claude-shown", Status::NeedsReply, Some("saved-s"), true);
    let closing = in_background(seen_of(&shown));
    std::thread::sleep(Duration::from_millis(1500));
    app_session::set_on_screen(vec!["claude-other".into(), shown.name.clone()]);
    let outcome = closing.join().unwrap();
    app_session::set_on_screen(Vec::new());
    assert!(outcome.is_err(), "closed a conversation the user had just opened");
    assert!(alive(shown_pid), "killed a conversation on screen");
    assert_eq!(agent::load(&shown.name).unwrap().unwrap(), shown);
    // One already on screen is not even signalled.
    app_session::set_on_screen(vec![shown.name.clone()]);
    assert!(close(&shown).is_err());
    app_session::set_on_screen(Vec::new());
    // SAFETY: a pid this test started.
    unsafe { libc::kill(shown_pid, libc::SIGKILL) };

    // 6. It comes on screen from another thread while the last check before SIGHUP runs (the transcript scan): the
    //    signal must not go out.
    let (raced, raced_pid) = conversation(&socket, &home, "claude-raced", Status::NeedsReply, Some("saved-x"));
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let outcome = app_session::close_idle(&seen_of(&raced), &|_| {
        // The first look passes; during the one right before SIGHUP the page reports the conversation on screen.
        if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            let name = raced.name.clone();
            std::thread::spawn(move || app_session::set_on_screen(vec![name])).join().unwrap();
        }
        Ok(())
    });
    app_session::set_on_screen(Vec::new());
    assert!(outcome.is_err(), "signalled a conversation that came on screen during the last check");
    assert!(alive(raced_pid));
    assert_eq!(agent::load(&raced.name).unwrap().unwrap(), raced);
    // SAFETY: a pid this test started.
    unsafe { libc::kill(raced_pid, libc::SIGKILL) };

    // 7. A record with no finished turn on record (one from before this marker, or one asking a question) is not
    //    closed, and neither is one that changed since the user saw it.
    let (older, older_pid) = conversation(&socket, &home, "claude-older", Status::NeedsReply, Some("saved-o"));
    let mut text: serde_json::Value = serde_json::to_value(&older).unwrap();
    text.as_object_mut().unwrap().remove("turn_done");
    text.as_object_mut().unwrap().remove("rev");
    fs::write(home.join("agents/claude-older.json"), text.to_string()).unwrap();
    let older = agent::load(&older.name).unwrap().unwrap();
    assert!(!older.turn_done);
    assert!(close(&older).is_err(), "closed a record from before the marker");
    let finished = { agent::save(&Agent { turn_done: true, ..older.clone() }).unwrap(); agent::load(&older.name).unwrap().unwrap() };
    let stale = app_session::Seen { rev: finished.rev - 1, ..seen_of(&finished) };
    assert!(app_session::close_idle(&stale, &|_| Ok(())).is_err());
    assert!(alive(older_pid));
    // As seen, it closes.
    close(&finished).unwrap();
    wait_for("the agent did not end", || !alive(older_pid));
}

fn seen_of(a: &Agent) -> app_session::Seen {
    app_session::Seen { name: a.name.clone(), session_id: a.session_id.clone().unwrap_or_default(), rev: a.rev, sleep: false }
}

#[test]
fn codex_bordered_box_sleeps_only_when_empty_and_alone() {
    let Some(_ending) = in_private_tmux("codex_bordered_box_sleeps_only_when_empty_and_alone") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    server(&socket);
    let hint = "\x1b[2mAsk Codex to do anything\x1b[0m";
    let clear = home.join("clear.jsonl");
    let open = home.join("open.jsonl");
    let line = format!("{{\"type\":\"tool_result\",\"output\":\"{}\"}}\n", "x".repeat(32768));
    write_new(&clear, &line.repeat(32));
    let call = r#"{"type":"response_item","payload":{"type":"function_call","name":"request_user_input","call_id":"q","arguments":"{\"questions\":[{\"title\":\"Ready?\"}]}"}}"#;
    write_new(&open, &format!("{call}\n"));
    for (name, text, alone) in [
        ("codex-draft", "Ask Codex to do anything", true),
        ("codex-busy", hint, false),
        ("codex-question", hint, true),
        ("codex-later", hint, true),
        ("codex-exit", hint, true),
        ("codex-empty", hint, true),
    ] {
        let screen = format!("SHIFU_TEST_CODEX_COMPOSER={text}");
        let mut env = vec![screen.as_str()];
        if alone { env.push("SHIFU_TEST_ALONE=1"); }
        let (agent, pid) = conversation_env(&socket, &home, name, Status::NeedsReply, Some("saved-codex"), &env);
        agent::save(&Agent { kind: Kind::Codex, command: "codex".into(), ..agent }).unwrap();
        let before = agent::load(name).unwrap().unwrap();
        let scans = std::cell::Cell::new(0);
        let result = app_session::close_idle(&app_session::Seen { sleep: true, ..seen_of(&before) }, &|_| {
            scans.set(scans.get() + 1);
            if name == "codex-exit" && scans.get() == 1 {
                // An independent exit during the initial read. This private test server owns the pane.
                tmux(&socket, &["kill-pane", "-t", before.pane_id.as_deref().unwrap()]);
                wait_for("the agent did not exit", || !alive(pid));
            }
            let asked = name == "codex-question" || (name == "codex-later" && scans.get() == 2);
            match shifu::codex_questions::strict_questions(if asked { &open } else { &clear })? {
                0 => Ok(()),
                _ => Err("unanswered question".into()),
            }
        });
        match name {
            "codex-busy" => assert_eq!(scans.get(), 0, "a running job already ruled sleep out"),
            "codex-exit" => {
                assert!(result.is_err(), "Shifu did not put this conversation to sleep");
                assert_eq!(scans.get(), 1);
                assert_eq!(agent::load(name).unwrap().unwrap(), before);
                continue;
            }
            "codex-question" | "codex-later" => {
                assert_eq!(result.as_ref().unwrap_err(), "unanswered question");
                assert_eq!(scans.get(), if name == "codex-later" { 2 } else { 1 });
            }
            _ => assert!(scans.get() >= 2, "{name} needs a fresh check before the signal"),
        }
        if name == "codex-empty" {
            result.unwrap();
            wait_for("the empty agent did not sleep", || !alive(pid));
            let after = agent::load(name).unwrap().unwrap();
            assert!(after.asleep);
            assert_eq!(after.session_id, before.session_id);
        } else {
            let refused = result.unwrap_err();
            if name == "codex-draft" {
                assert!(refused.contains(shifu::lang::tr("未发送的文字", "unsent text")), "{refused}");
                assert!(!refused.contains(text), "{refused}");
            }
            assert!(alive(pid));
            assert_eq!(agent::load(name).unwrap().unwrap(), before);
        }
    }
}

#[test]
fn a_failed_capture_keeps_codex_awake_without_logging_the_terminal_error() {
    const TEST: &str = "a_failed_capture_keeps_codex_awake_without_logging_the_terminal_error";
    if std::env::var_os("SHIFU_MEMORY_TEST_CHILD").is_none() {
        let dir = TestDir::new("sleep-no-capture");
        let wrapper = common::tmux_without_capture(dir.path());
        let real = shifu::tmux::find_tmux_bin();
        let out = run_in_private_tmux(TEST, &[("SHIFU_TMUX", wrapper.as_os_str()), ("REAL_TMUX", real.as_os_str())], |_| {});
        assert!(out.status.success(), "{}", report(&out));
        return;
    }
    let _ending = in_private_tmux(TEST).unwrap();
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    server(&socket);
    let env = ["SHIFU_TEST_ALONE=1", "SHIFU_TEST_CODEX_COMPOSER=\x1b[2mAsk Codex to do anything\x1b[0m"];
    let (agent, pid) = conversation_env(&socket, &home, "codex-unread", Status::NeedsReply, Some("saved"), &env);
    agent::save(&Agent { kind: Kind::Codex, command: "codex".into(), ..agent }).unwrap();
    let before = agent::load("codex-unread").unwrap().unwrap();
    let refused = app_session::close_idle(&app_session::Seen { sleep: true, ..seen_of(&before) }, &|_| Ok(())).unwrap_err();
    assert!(refused.contains(shifu::lang::tr("读取终端窗格失败", "could not read the terminal pane")), "{refused}");
    let log = fs::read_to_string(home.join("sleep.log")).unwrap();
    assert!(log.contains(&refused) && !log.contains("private error"), "{log}");
    assert!(alive(pid));
    assert_eq!(agent::load("codex-unread").unwrap().unwrap(), before);
}

/// Shifu's own sleep of a waiting conversation (#361): it ends as the close by hand does and is marked asleep, which
/// any later status clears; one that started a program listening on a port is left running.
#[test]
fn sleep_marks_it_asleep_and_spares_one_serving_a_port() {
    let Some(_ending) = in_private_tmux("sleep_marks_it_asleep_and_spares_one_serving_a_port") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    server(&socket);
    let sleep = |a: &Agent| app_session::close_idle(&app_session::Seen { sleep: true, ..seen_of(a) }, &|_| Ok(()));

    let empty = "SHIFU_TEST_COMPOSER=";
    let alone = "SHIFU_TEST_ALONE=1";
    // Started first, so their jobs run while the cases below do: one started with the agent, one by a helper later.
    let job_ready = home.join("job-claude-job");
    let (working_on, working_on_pid) = conversation_env(&socket, &home, "claude-job", Status::NeedsReply, Some("saved-j"), &["SHIFU_TEST_JOB=1", empty, alone]);
    let helper_ready = home.join("helper-job-claude-helped");
    let (helped, helped_pid) = conversation_env(&socket, &home, "claude-helped", Status::NeedsReply, Some("saved-h"), &["SHIFU_TEST_HELPER_JOB=1", empty, alone]);
    // A reply being typed, or a box that cannot be read, keeps it awake.
    let (drafting, drafting_pid) = conversation_env(&socket, &home, "claude-drafting", Status::NeedsReply, Some("saved-d"), &["SHIFU_TEST_COMPOSER=half a reply", alone]);
    // No helpers: a running child would block sleep before the input box is checked.
    let (unread, unread_pid) = conversation_env(&socket, &home, "claude-unread", Status::NeedsReply, Some("saved-u"), &[alone]);
    for (a, pid, reason) in [
        (&drafting, drafting_pid, shifu::lang::tr("未发送的文字", "unsent text")),
        (&unread, unread_pid, shifu::lang::tr("无法确认输入框为空", "could not confirm that the input box was empty")),
    ] {
        let refused = sleep(a).unwrap_err();
        assert!(refused.contains(reason), "{refused}");
        let log = fs::read_to_string(home.join("sleep.log")).unwrap();
        assert!(log.contains(&refused) && !log.contains("half a reply"), "{log}");
        assert!(alive(pid), "{}", a.name);
        assert_eq!(agent::load(&a.name).unwrap().unwrap(), *a, "not even rewritten");
    }

    let (plain, plain_pid) = conversation_env(&socket, &home, "claude-plain", Status::NeedsReply, Some("saved-p"), &[empty, alone, "SHIFU_TEST_CAFFEINATE=1"]);
    sleep(&plain).unwrap();
    wait_for("the agent did not end", || !alive(plain_pid));
    let slept = agent::load(&plain.name).unwrap().unwrap();
    assert_eq!((slept.status, slept.asleep, slept.session_id.as_deref()), (Status::Exited, true, Some("saved-p")));
    let row = shifu::bridge::rows().into_iter().find(|r| r.name == plain.name).unwrap();
    assert!(row.asleep, "shown as asleep");
    // A resume (or any status but Exited) ends the sleep, even when the copy saved still says asleep.
    agent::save(&Agent { status: Status::Starting, ..slept.clone() }).unwrap();
    assert!(!agent::load(&plain.name).unwrap().unwrap().asleep);
    // The person's own close keeps a draft too: nothing in Process Monitor tells of it (#652).
    for (a, pid, reason) in [
        (&drafting, drafting_pid, shifu::lang::tr("未发送的文字", "unsent text")),
        (&unread, unread_pid, shifu::lang::tr("无法确认输入框为空", "could not confirm that the input box was empty")),
    ] {
        let refused = close(a).expect_err("closed over what stands in its input box");
        assert!(refused.contains(reason) && !refused.contains("half a reply"), "{refused}");
        assert!(alive(pid), "{}", a.name);
        assert_eq!(agent::load(&a.name).unwrap().unwrap(), *a, "not even rewritten");
    }
    // A close by hand marks it asleep too: it comes back the same way.
    let (by_hand, by_hand_pid) = conversation(&socket, &home, "claude-by-hand", Status::NeedsReply, Some("saved-h"));
    close(&by_hand).unwrap();
    wait_for("the agent did not end", || !alive(by_hand_pid));
    assert!(agent::load(&by_hand.name).unwrap().unwrap().asleep);

    // Its own dev server would end with it: not put to sleep (where lsof can tell; elsewhere it is refused too).
    let (serving, serving_pid) = conversation_env(&socket, &home, "claude-serving", Status::NeedsReply, Some("saved-s"), &["SHIFU_TEST_LISTEN=1", empty, alone]);
    wait_for("the listener did not start", || home.join("listening-claude-serving").exists());
    let refused = app_session::close_idle(&app_session::Seen { sleep: true, ..seen_of(&serving) },
        &|_| panic!("an open port already ruled sleep out")).unwrap_err();
    assert!(refused.contains("port") || refused.contains("端口"), "{refused}");
    assert!(alive(serving_pid));
    assert_eq!(agent::load(&serving.name).unwrap().unwrap(), serving, "not even rewritten");
    // The person can still close it by hand.
    close(&serving).unwrap();
    wait_for("the agent did not end", || !alive(serving_pid));

    // A job still going keeps it awake until the job has finished by itself, whoever started it and when (review,
    // 2026-12-06): the agent at its own start, or a helper of its later.
    for (who, pid, ready) in [(&working_on, working_on_pid, &job_ready), (&helped, helped_pid, &helper_ready)] {
        wait_for_long("the job did not start", || fs::read_to_string(ready).is_ok_and(|t| t.trim().parse::<i32>().is_ok()));
        let refused = sleep(who).unwrap_err();
        assert!(refused.contains("program") || refused.contains("程序"), "{}: {refused}", who.name);
        assert!(alive(pid));
        let done = done(ready);
        wait_for_long("the job did not finish", || fs::read_to_string(&done).is_ok_and(|t| !t.trim().is_empty()));
        assert_eq!(fs::read_to_string(&done).unwrap().trim(), "0", "{}: the job was ended before it finished", who.name);
        // SAFETY: a pid this test started.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }

    // Its own SessionEnd hook writes Exited while the close waits for it to end: still asleep afterwards.
    let (ending, ending_pid) = conversation_env(&socket, &home, "claude-ending", Status::NeedsReply, Some("saved-e"), &["SHIFU_TEST_IGNORE_HUP=1", empty, alone]);
    let closing = std::thread::spawn({
        let seen = app_session::Seen { sleep: true, ..seen_of(&ending) };
        move || app_session::close_idle(&seen, &|_| Ok(()))
    });
    std::thread::sleep(Duration::from_millis(1000));
    {
        let _lock = agent::lock().unwrap();
        let now = agent::load(&ending.name).unwrap().unwrap();
        agent::save(&Agent { status: Status::Exited, turn_done: false, ..now }).unwrap();
        // SAFETY: a pid this test started.
        unsafe { libc::kill(ending_pid, libc::SIGKILL) };
    }
    closing.join().unwrap().unwrap();
    let ended = agent::load(&ending.name).unwrap().unwrap();
    assert_eq!((ended.status, ended.asleep), (Status::Exited, true));

    // Every outcome is a line of the sleep log (#513), each refusal with the reason it gave.
    use shifu::sleep_log::Event;
    let log = shifu::sleep_log::entries(&home);
    let of = |a: &Agent| log.iter().filter(|e| e.name == a.name).map(|e| (e.event, e.reason.clone())).collect::<Vec<_>>();
    assert_eq!(of(&plain), [(Event::Slept, String::new())]);
    assert_eq!(of(&by_hand), [(Event::Closed, String::new())]);
    assert_eq!(of(&serving), [(Event::KeptAwake, refused), (Event::Closed, String::new())]);
    assert_eq!(of(&ending), [(Event::Slept, String::new())]);
    for a in [&drafting, &unread] {
        let lines = of(a);
        assert!(matches!(lines.as_slice(), [(Event::KeptAwake, slept), (Event::LeftOpen, closed)] if slept.contains(&a.name) && closed.contains(&a.name)), "{}: {lines:?}", a.name);
    }
    for a in [&working_on, &helped] {
        let lines = of(a);
        assert!(matches!(lines.as_slice(), [(Event::KeptAwake, why)] if why.contains(&a.name)), "{}: {lines:?}", a.name);
    }
    // SAFETY: pids this test started.
    unsafe { libc::kill(drafting_pid, libc::SIGKILL); libc::kill(unread_pid, libc::SIGKILL) };
}

/// A task in Past Tasks stays there through what this Mac really does to its conversations (#636): Shifu's own sleep, the
/// loss of every pane (a Mac restart), and the records written again at the next start of another conversation.
#[test]
fn a_past_task_stays_through_a_real_sleep_and_a_lost_server() {
    let Some(_ending) = in_private_tmux("a_past_task_stays_through_a_real_sleep_and_a_lost_server") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    server(&socket);
    let cfg = app_session::Config { home: home.clone(), socket: socket.clone(), shifu_bin: "/usr/bin/false".into(), user_statusline: None };
    let (empty, alone) = ("SHIFU_TEST_COMPOSER=", "SHIFU_TEST_ALONE=1");
    let (first, first_pid) = conversation_env(&socket, &home, "claude-first", Status::NeedsReply, Some("saved-1"), &[empty, alone]);
    let (second, second_pid) = conversation_env(&socket, &home, "claude-second", Status::NeedsReply, Some("saved-2"), &[empty, alone]);
    // An older Codex, whose box has no rules around it.
    let codex = |typed: &str| format!("SHIFU_TEST_SCREEN=\x1b[1m»\x1b[0m {typed}\n\n  \x1b[2mGPT-6.2-Sol xhigh · Main\x1b[0m\n  \x1b[2m← for agents · ? for shortcuts\x1b[0m");
    let (third, third_pid) = conversation_env(&socket, &home, "codex-third", Status::NeedsReply, Some("saved-3"), &[&codex("\x1b[2mAsk Codex to do anything\x1b[0m"), alone]);
    agent::save(&Agent { kind: Kind::Codex, command: "codex".into(), ..third }).unwrap();
    let third = agent::load("codex-third").unwrap().unwrap();
    write_new(&home.join("tasks.json"), &format!(r#"{{"current":"t-1","tasks":[{{"id":"t-1","project":"{0}","name":"Task","created_at":1,"agents":["claude-first","claude-second","codex-third"]}}]}}"#, home.display()));
    let look = |kept: Option<&str>| app_session::past::check(&cfg, "t-1", kept, &|_| Ok(0)).unwrap();
    let moved = look(None);
    assert!(moved.reasons.is_empty() && moved.unclear.is_empty(), "{moved:?}");
    let stays = |when: &str| {
        let found = look(Some(&moved.fingerprint));
        assert!(found.fingerprint == moved.fingerprint && found.reasons.is_empty() && found.unclear.is_empty(), "{when}: {found:?}");
    };
    stays("awake");
    // Words typed there past Shifu's window are seen in the box alone, and a box that is not drawn yet may hold some. The task
    // shows and its choice is kept.
    let (mut others, mut missed) = (vec![], vec![]);
    for (which, (member, shown)) in [(&second, "SHIFU_TEST_COMPOSER=half a reply".to_string()), (&second, "SHIFU_TEST_SCREEN=❯ an earlier prompt".into()),
        (&second, "SHIFU_TEST_COMPOSER=\n  GPT-5 migration plan\n  Preserve the customer notes.".into()), (&third, codex("half a reply"))].into_iter().enumerate() {
        let (other, pid) = conversation_env(&socket, &home, &format!("typing-{which}"), Status::NeedsReply, Some("saved-4"), &[&shown, alone]);
        others.push(pid);
        agent::save(&Agent { pane_id: other.pane_id, ..member.clone() }).unwrap();
        let found = look(Some(&moved.fingerprint));
        assert!(found.fingerprint == moved.fingerprint && found.reasons.is_empty(), "{shown}: {found:?}");
        if found.unclear != [format!("{}: the input box has a draft or cannot be read", member.name)] { missed.push(shown); }
        agent::save(member).unwrap();
    }
    assert!(missed.is_empty(), "not seen: {missed:#?}");
    stays("its own box is empty");
    app_session::close_idle(&app_session::Seen { sleep: true, ..seen_of(&first) }, &|_| Ok(())).unwrap();
    wait_for("the agent did not end", || !alive(first_pid));
    assert!(agent::load("claude-first").unwrap().unwrap().asleep);
    stays("one asleep, one awake");

    tmux(&socket, &["kill-server"]);
    wait_for("the panes did not close", || !alive(second_pid) && !alive(third_pid) && !others.iter().any(|pid| alive(*pid)));
    wait_for("the server did not end", || Tmux::from_env().known_panes().is_ok_and(|panes| panes.is_empty()));
    stays("every pane lost");
    let launch = Command::new(env!("CARGO_BIN_EXE_shifu")).args(["new", "/usr/bin/true"]).arg(&home).output().unwrap();
    let after = agent::load("claude-second").unwrap().unwrap();
    assert_eq!((after.status, after.asleep, after.pane_id.is_none()), (Status::Exited, false, true), "{launch:?}");
    assert_ne!(after.rev, second.rev);
    stays("their records written again");
    // One that is not in Past Tasks is not moved so: only the first one is asleep.
    let ended = "it ended without going to sleep: open it again and let it finish a turn first";
    assert_eq!(look(None).unclear, [format!("claude-second: {ended}"), format!("codex-third: {ended}")]);
}

/// Shifu's own sleep leaves running a conversation whose present launch holds a live computer-use grant (#511): waking
/// it would be a new launch, and the approval would end with this one. Once the grant is taken back, it sleeps; a
/// close by hand is the person's word and goes ahead either way. Debug builds only: a release build's computer-use
/// folder is the person's own, whatever the home (`record::fixed_dir`).
#[cfg(all(target_os = "macos", debug_assertions))]
#[test]
fn sleep_spares_a_conversation_holding_a_computer_use_grant() {
    use shifu::computer::{grants, record};
    let Some(_ending) = in_private_tmux("sleep_spares_a_conversation_holding_a_computer_use_grant") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    // The computer-use folder this child's Shifu reads: in its own temporary home, never the person's.
    let fixed = record::fixed_dir().unwrap();
    assert!(fixed.starts_with(&home), "{} is not in {}", fixed.display(), home.display());
    server(&socket);
    let sleep = |a: &Agent| app_session::close_idle(&app_session::Seen { sleep: true, ..seen_of(a) }, &|_| Ok(()));
    let now = std::time::SystemTime::now();
    // Launched as Shifu launches it (`computer::with_launch_token`), and approved as the app approves a request.
    let launch = |name: &str| {
        let token = grants::new_token().unwrap();
        grants::register_launch(&fixed, &token, &std::path::absolute(&home).unwrap(), name, None, now).unwrap();
        token
    };
    let approved = |name: &str, token: &str| {
        let held = grants::launch_of(&fixed, &grants::sha256_hex(token), now).unwrap();
        let ask = grants::Ask { apps: vec!["com.apple.TextEdit".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "fill in the form".into() };
        let card = grants::Card { launch: Some(&held), standalone: false };
        let asked = grants::request_with(&fixed, &held.caller(), &card, token, None, &ask, now).unwrap();
        grants::approve(&fixed, asked["result"]["requestId"].as_str().unwrap(), now).unwrap();
        assert_eq!(held.conversation, name);
    };
    let quiet = ["SHIFU_TEST_COMPOSER=", "SHIFU_TEST_ALONE=1"];

    let (granted, granted_pid) = conversation_env(&socket, &home, "claude-granted", Status::NeedsReply, Some("saved-g"), &quiet);
    let token = launch("claude-granted");
    approved("claude-granted", &token);
    let refused = app_session::close_idle(&app_session::Seen { sleep: true, ..seen_of(&granted) },
        &|_| panic!("a live approval already ruled sleep out")).unwrap_err();
    assert!(refused.contains("computer-use") || refused.contains("电脑操作"), "{refused}");
    assert!(alive(granted_pid));
    assert_eq!(agent::load(&granted.name).unwrap().unwrap(), granted, "not even rewritten");
    // Taken back, it holds nothing a sleep would end: it sleeps.
    grants::revoke(&fixed, grants::Which::Token(&grants::sha256_hex(&token)), now).unwrap();
    sleep(&granted).unwrap();
    wait_for("the agent did not end", || !alive(granted_pid));
    assert!(agent::load(&granted.name).unwrap().unwrap().asleep);

    // A grant of the same name's earlier launch, or of another conversation, is not this launch's: it sleeps.
    let (relaunched, relaunched_pid) = conversation_env(&socket, &home, "claude-relaunched", Status::NeedsReply, Some("saved-r"), &quiet);
    approved("claude-relaunched", &launch("claude-relaunched"));
    launch("claude-relaunched");
    approved("claude-other", &launch("claude-other"));
    sleep(&relaunched).unwrap();
    wait_for("the agent did not end", || !alive(relaunched_pid));

    // A close by hand goes ahead with a live grant.
    let (by_hand, by_hand_pid) = conversation_env(&socket, &home, "claude-by-hand", Status::NeedsReply, Some("saved-h"), &quiet);
    approved("claude-by-hand", &launch("claude-by-hand"));
    assert!(sleep(&by_hand).is_err());
    close(&by_hand).unwrap();
    wait_for("the agent did not end", || !alive(by_hand_pid));

    // An agent that ignores the hangup is given time to end: a grant approved meanwhile stops the kill.
    let (stubborn, stubborn_pid) = conversation_env(&socket, &home, "claude-stubborn", Status::NeedsReply, Some("saved-s"), &["SHIFU_TEST_IGNORE_HUP=1", quiet[0], quiet[1]]);
    let token = launch("claude-stubborn");
    let closing = std::thread::spawn({
        let seen = app_session::Seen { sleep: true, ..seen_of(&stubborn) };
        move || app_session::close_idle(&seen, &|_| Ok(()))
    });
    std::thread::sleep(Duration::from_secs(2));
    approved("claude-stubborn", &token);
    let refused = closing.join().unwrap().unwrap_err();
    assert!(refused.contains("computer-use") || refused.contains("电脑操作"), "{refused}");
    assert!(alive(stubborn_pid));
    // SAFETY: a pid this test started.
    unsafe { libc::kill(stubborn_pid, libc::SIGKILL) };
}

/// Claude's Stop with work still coming, as Claude's hooks docs give it (Stop input, 2026-12-22): one shell task in
/// flight and one recurring cron.
const STOP_WITH_PENDING_WORK: &str = r#"{"session_id":"saved-p","transcript_path":"~/.claude/projects/.../00893aaf-19fa-41d2-8238-13269b9b3ca0.jsonl","cwd":"/Users/...","permission_mode":"default","hook_event_name":"Stop","stop_hook_active":true,"last_assistant_message":"I've completed the refactoring. Here's a summary...","background_tasks":[{"id":"task-001","type":"shell","status":"running","description":"tail logs","command":"tail -f /var/log/syslog"}],"session_crons":[{"id":"cron-001","schedule":"0 9 * * 1-5","recurring":true,"prompt":"check the build"}]}"#;

/// A Claude conversation whose last Stop said background tasks or wakeups are still coming is left running by Shifu's
/// sleep and by a close (#529): they live in its process, and a resume does not bring them back. Once a Stop reports
/// nothing pending, it sleeps.
#[test]
fn sleep_spares_a_conversation_with_work_still_coming() {
    let Some(_ending) = in_private_tmux("sleep_spares_a_conversation_with_work_still_coming") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    server(&socket);
    let sleep = |a: &Agent| app_session::close_idle(&app_session::Seen { sleep: true, ..seen_of(a) }, &|_| Ok(()));
    // The hook's own step and save, as `shifu hook claude Stop` makes them.
    let stop = |name: &str, raw: &str| {
        let _lock = agent::lock().unwrap();
        let before = agent::load(name).unwrap().unwrap();
        agent::save(&shifu::hook::apply_event(&before, "Stop", &shifu::hook::parse_input(raw), 2)).unwrap();
    };
    let quiet = ["SHIFU_TEST_COMPOSER=", "SHIFU_TEST_ALONE=1"];

    let (pending, pending_pid) = conversation_env(&socket, &home, "claude-pending", Status::NeedsReply, Some("saved-p"), &quiet);
    stop(&pending.name, STOP_WITH_PENDING_WORK);
    let waiting = agent::load(&pending.name).unwrap().unwrap();
    assert_eq!((waiting.status, waiting.turn_done, waiting.pending_work), (Status::NeedsReply, true, true));
    for refused in [sleep(&waiting).unwrap_err(), close(&waiting).unwrap_err()] {
        assert!(refused.contains("background tasks") || refused.contains("后台任务"), "{refused}");
    }
    assert!(alive(pending_pid));
    assert_eq!(agent::load(&pending.name).unwrap().unwrap(), waiting, "not even rewritten");

    // Its next Stop says nothing is pending (the task ended, the cron was deleted): it sleeps.
    let none = STOP_WITH_PENDING_WORK.split(r#","background_tasks""#).next().unwrap().to_owned() + r#","background_tasks":[],"session_crons":[]}"#;
    stop(&pending.name, &none);
    let finished = agent::load(&pending.name).unwrap().unwrap();
    assert_eq!((finished.turn_done, finished.pending_work), (true, false));
    sleep(&finished).unwrap();
    wait_for("the agent did not end", || !alive(pending_pid));
    assert!(agent::load(&pending.name).unwrap().unwrap().asleep);
}

/// Restart from a conversation's menu: its own agent is ended, working or on screen, and started again in the same
/// pane on the same saved conversation; the record keeps its id, name and label. Refused, with nothing signalled, for
/// one its saved id cannot bring back (none saved, or never given a turn) and for a pane that is not positively its
/// own. The agent CLIs here are scripts
/// that note how they were started and then run the sleeper, so the restarted agent is one a later Restart can end;
/// its label counts the starts, so that each writes a ready file of its own (`ready-restarted-<name>-<n>`).
#[test]
fn restart_ends_its_own_agent_and_resumes_the_same_conversation() {
    let Some(_ending) = in_private_tmux("restart_ends_its_own_agent_and_resumes_the_same_conversation") else { return };
    let home = agent::shifu_home();
    let socket = std::env::var("SHIFU_SOCKET").unwrap();
    // Claude starts as `claude` from PATH: only the fake below is found there, never a real CLI. This child process
    // runs this one test alone, and tmux passes a command's PATH on to the panes it starts.
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    // SAFETY: this process runs only this test, on this thread, and nothing reads the environment meanwhile.
    unsafe { std::env::set_var("PATH", format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display())) };
    server(&socket);
    let cfg = app_session::Config { home: home.clone(), socket: socket.clone(), shifu_bin: env!("CARGO_BIN_EXE_shifu").into(), user_statusline: None };
    let restart = |name: &str| app_session::restart_conversation(&cfg, name, true);
    let fake = |name: &str, path: std::path::PathBuf| {
        common::write_script(&path, format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\nexport SHIFU_TEST_SLEEPER=restarted-{name}-$(grep -c '' '{log}') SHIFU_TEST_ALONE=1\nexec '{exe}' --exact sleeper --nocapture\n",
            log = home.join(format!("started-{name}")).display(),
            exe = std::env::current_exe().unwrap().display(),
        ));
        path.to_string_lossy().into_owned()
    };
    let starts = |name: &str| fs::read_to_string(home.join(format!("started-{name}"))).unwrap_or_default();
    let pane_pid = |pane: &str| tmux(&socket, &["display-message", "-p", "-t", pane, "#{pane_dead} #{pane_pid}"]);

    // No saved id to resume by: refused before anything is signalled, the record untouched.
    let (unsaved, unsaved_pid) = conversation(&socket, &home, "claude-unsaved", Status::Running, None);
    let refused = restart(&unsaved.name).unwrap_err();
    assert!(refused.contains("no saved conversation") || refused.contains("没有存下"), "{refused}");
    assert!(alive(unsaved_pid));
    assert_eq!(agent::load(&unsaved.name).unwrap().unwrap(), unsaved, "not even rewritten");

    // An id from its startup alone, never given a turn: a relaunch would start blank, so it is refused too.
    let (untouched, untouched_pid) = conversation(&socket, &home, "codex-untouched", Status::Idle, Some("startup-only"));
    agent::save(&Agent { kind: Kind::Codex, command: "codex".into(), prompted: Some(false), ..untouched }).unwrap();
    let untouched = agent::load("codex-untouched").unwrap().unwrap();
    assert!(!app_session::restartable(&untouched));
    assert!(restart(&untouched.name).is_err());
    assert!(alive(untouched_pid));
    assert_eq!(agent::load(&untouched.name).unwrap().unwrap(), untouched, "not even rewritten");

    // A record naming a pane that is not positively its own (the server's first pane): nothing is signalled.
    let keep = tmux(&socket, &["display-message", "-p", "-t", "=keep:", "#{pane_id}"]);
    let keep_pid = pane_pid(&keep);
    agent::save(&Agent { name: "claude-impostor".into(), pane_id: Some(keep.clone()), session_id: Some("saved-x".into()), ..unsaved.clone() }).unwrap();
    assert!(restart("claude-impostor").unwrap_err().contains("not confirmed"));
    assert_eq!(pane_pid(&keep), keep_pid, "the pane's process runs on");
    agent::remove("claude-impostor").unwrap();

    // Not confirmed, and working by the time the backend looks (a turn began after the menu's snapshot): refused.
    let (busy, busy_pid) = conversation(&socket, &home, "claude-busy", Status::Running, Some("busy-saved"));
    let refused = app_session::restart_conversation(&cfg, &busy.name, false).unwrap_err();
    assert!(refused.contains("Restart again") || refused.contains("再选一次"), "{refused}");
    assert!(alive(busy_pid));
    assert_eq!(agent::load(&busy.name).unwrap().unwrap(), busy, "not even rewritten");

    // A working Codex conversation, on screen and in front: ended and resumed by its id in the same pane.
    let (codex, codex_pid) = conversation(&socket, &home, "codex-working", Status::Running, Some("codex-saved"));
    let command = fake("codex-working", home.join("fake-codex"));
    agent::save(&Agent { kind: Kind::Codex, command: command.clone(), label: Some("Keep my label".into()), ..codex.clone() }).unwrap();
    app_session::set_on_screen(vec![codex.name.clone()]);
    restart(&codex.name).unwrap();
    wait_for("the old agent did not end", || !alive(codex_pid));
    wait_for("the restarted agent did not start", || home.join("ready-restarted-codex-working-1").exists());
    let started = starts("codex-working");
    assert!(started.contains("resume") && started.contains("codex-saved"), "{started}");
    let after = agent::load(&codex.name).unwrap().unwrap();
    assert_eq!((after.pane_id.as_deref(), after.session_id.as_deref(), after.label.as_deref()), (codex.pane_id.as_deref(), Some("codex-saved"), Some("Keep my label")));
    assert_eq!((after.status, after.asleep), (Status::Idle, false), "a saved Codex conversation resumes idle");
    let pane = codex.pane_id.clone().unwrap();
    let new_pid: i32 = pane_pid(&pane).strip_prefix("0 ").expect("the pane runs again").parse().unwrap();
    assert_ne!(new_pid, codex_pid);
    // The restarted agent is its own too: a second Restart ends it and resumes once more.
    restart(&codex.name).unwrap();
    wait_for("the restarted agent did not end", || !alive(new_pid));
    wait_for("it did not start a third time", || starts("codex-working").lines().count() == 2);
    app_session::set_on_screen(Vec::new());

    // A Claude conversation that ignores SIGHUP: the restart escalates to SIGKILL, then resumes it.
    let (stubborn, stubborn_pid) = conversation_with(&socket, &home, "claude-stubborn", Status::NeedsReply, Some("claude-saved"), true);
    fake("claude-stubborn", bin.join("claude"));
    // Waiting on the person after a finished turn: one click, not confirmed, is enough.
    app_session::restart_conversation(&cfg, &stubborn.name, false).unwrap();
    assert!(!alive(stubborn_pid));
    wait_for("the restarted agent did not start", || home.join("ready-restarted-claude-stubborn-1").exists());
    assert!(starts("claude-stubborn").contains("claude-saved"), "{}", starts("claude-stubborn"));
    assert_eq!(agent::load(&stubborn.name).unwrap().unwrap().session_id.as_deref(), Some("claude-saved"));

    // One already ended is resumed as it is.
    let ended_pid: i32 = pane_pid(stubborn.pane_id.as_deref().unwrap()).strip_prefix("0 ").unwrap().parse().unwrap();
    // SAFETY: a pid this test started.
    unsafe { libc::kill(ended_pid, libc::SIGKILL) };
    wait_for("the pane did not die", || pane_pid(stubborn.pane_id.as_deref().unwrap()).starts_with('1'));
    restart(&stubborn.name).unwrap();
    wait_for("it was not resumed", || starts("claude-stubborn").lines().count() == 2);
    // SAFETY: pids this test started.
    unsafe { libc::kill(unsaved_pid, libc::SIGKILL); libc::kill(untouched_pid, libc::SIGKILL); libc::kill(busy_pid, libc::SIGKILL) };
}

/// Only conversations whose input box Shifu can read are offered for closing: one of another kind would only be refused,
/// or lose what stands in its box (#652).
#[test]
fn only_conversations_with_a_readable_input_box_are_offered_to_close() {
    let of = |kind, session: Option<&str>| -> Agent {
        serde_json::from_value(serde_json::json!({ "name": "one", "kind": kind, "command": "agent", "cwd": "/", "created_at": 1,
            "status": "needs_reply", "status_since": 1, "session_id": session })).unwrap()
    };
    for kind in [agent::Kind::Claude, agent::Kind::Codex] {
        assert!(app_session::offered_to_close(&of(kind, Some("saved"))), "{kind:?}");
        assert!(!app_session::offered_to_close(&of(kind, None)), "{kind:?}");
    }
    let other = of(agent::Kind::Antigravity, Some("saved"));
    assert!(app_session::resumable_later(&other) && !app_session::offered_to_close(&other));
}

/// Closes `a` as last read, with nothing more for the app to check.
fn close(a: &Agent) -> Result<(), String> {
    app_session::close_idle(&seen_of(a), &|_| Ok(()))
}

fn proc(pid: i32, ppid: i32, exe: &str) -> app_session::Proc {
    app_session::Proc { pid, ppid, pgid: 100, zombie: false, exe: Some(exe.into()) }
}

#[test]
fn only_what_is_safe_to_stop_may_run_under_a_sleep() {
    let mut claude = vec![
        app_session::Proc { pid: 100, ppid: 50, pgid: 100, zombie: false, exe: Some("/Users/x/.local/bin/claude".into()) },
        proc(101, 100, "/usr/bin/caffeinate"),
        app_session::Proc { pid: 102, ppid: 100, pgid: 100, zombie: true, exe: None },
        // Someone else's process.
        app_session::Proc { pid: 900, ppid: 1, pgid: 900, zombie: false, exe: Some("/bin/zsh".into()) },
    ];
    assert!(app_session::strays(&claude, 100).is_empty());
    // A program named like caffeinate is not it; nor is anything caffeinate runs.
    claude.push(proc(103, 100, "/tmp/caffeinate"));
    claude.push(proc(104, 101, "/usr/local/bin/writer"));
    // Codex's helpers may be running code: its bundled Node, node_repl, a plugin's server (review, 2026-12-06).
    claude.push(proc(105, 100, "/Applications/ChatGPT.app/Contents/Resources/cua_node/bin/node"));
    claude.push(proc(106, 100, "/Applications/ChatGPT.app/Contents/Resources/cua_node/bin/node_repl"));
    claude.push(proc(107, 100, "/opt/homebrew/bin/node"));
    // A job started with the agent through a shell that became it, and one left in its group after its parent ended.
    claude.push(proc(108, 100, "/bin/sleep"));
    claude.push(app_session::Proc { pid: 109, ppid: 1, pgid: 100, zombie: false, exe: Some("/bin/sleep".into()) });
    // A grandchild of a known-safe helper's sibling is reached too.
    claude.push(proc(110, 106, "/bin/sleep"));
    // Unknown file: not safe.
    claude.push(app_session::Proc { pid: 111, ppid: 100, pgid: 100, zombie: false, exe: None });
    let mut found = app_session::strays(&claude, 100);
    found.sort();
    assert_eq!(found, (103..=111).collect::<Vec<_>>());
    assert_eq!(app_session::strays(&claude[1..], 100), vec![100], "a list without the agent vouches for nothing");
}
