//! A message for a sleeping conversation arrives once that conversation is back, whoever sent it and however long the
//! start takes, exactly once and only in the original conversation; a program that exits at once leaves it asleep and
//! retryable (#637).
//!
//! Each test runs in a child of its own, on a private tmux server, with a stand-in agent (`stand_in`, this program) in
//! the pane: it does what its test tells it to (load for as long as it likes, show a menu, take words typed too early,
//! go on to another conversation, exit), sends the hooks a real one would or leaves them out, and writes down every
//! prompt submitted to it. The waits are 30 times shorter than real ones (`SHIFU_TEST_WAKE_FASTER`), so a start of 12
//! seconds is one of 0.4 seconds here.
mod common;

use common::child::{self, issue, issued, write_new};
use serde_json::{Value, json};
use shifu::inbox::{self, InboxPump, Phase, SentAs};
use shifu::sleep_log::Event;
use shifu::{agent::{self, Agent, Kind}, app_session, status::Status, tmux::Tmux};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How this file names the sockets it makes for its children (`common::child::issue`).
const SOCKET: &str = "shifu-wake-test";
const SHIFU: &str = env!("CARGO_BIN_EXE_shifu");
/// Codex is proven back by the writer lock a program of its pane holds, which Shifu reads with macOS's own `lsof`. Elsewhere
/// only a hook proves it.
const READS_LOCKS: bool = cfg!(target_os = "macos");
/// The session the conversation is in to begin with.
const FIRST: &str = "0a1b2c3d-0000-4000-8000-000000000000";
/// Another one the person goes on to.
const SECOND: &str = "0a1b2c3d-0000-4000-8000-000000000001";

/// Control-underscore, which means nothing to the stand-in: read, everything sent before it has been read.
const MARK: u8 = 0x1f;
/// The seeds the walks take instead of their own, `<first>-<last>`.
const SEEDS: &str = "SHIFU_TEST_WALK";

/// The stand-in agent, in a pane of a test's own; does nothing in a normal run. `SHIFU_TEST_STAND_IN` is the
/// conversation's name, which names its files in the home the test made for its child (`child::fake_agent_home`). Run
/// `n` of it reads what to do from `plan-<name>` and then from `do-<name>-<n>-1`, `-2` and so on, and writes how it
/// stands to `truth-<name>-<n>` and each prompt submitted to it to `got-<name>-<n>-<k>`.
#[test]
fn stand_in() {
    let Some(label) = std::env::var_os("SHIFU_TEST_STAND_IN") else { return };
    let (home, name) = child::fake_agent_home(SOCKET, "the stand-in agent", &label);
    let session = std::env::var("SHIFU_TEST_SESSION").unwrap();
    let kind = kind_of(&name).0.as_str();
    // SAFETY: a zeroed termios is filled in by tcgetattr before use; both calls act on this process's own terminal.
    unsafe {
        let mut mode: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(0, &mut mode), 0, "the stand-in runs only in a terminal");
        libc::cfmakeraw(&mut mode);
        assert_eq!(libc::tcsetattr(0, libc::TCSANOW, &mode), 0);
    }
    let run = (1..).find(|n| fs::OpenOptions::new().write(true).create_new(true).open(home.join(format!("run-{name}-{n}"))).is_ok()).unwrap();
    let plan: Value = serde_json::from_slice(&fs::read(home.join(format!("plan-{name}"))).unwrap()).unwrap();
    let mut it = StandIn {
        home, name, kind, run, hooks: plan["hook"].as_str().unwrap().into(), started: session.clone(), named: session.clone(), session, locks: Vec::new(),
        lock: plan["lock"].as_str().map(str::to_owned), hint: plan["hint"].as_str().unwrap_or("Ask Codex to do anything").into(),
        below: plan["below"].as_str().unwrap_or("").into(), codex_home: plan["codex_home"].as_str().unwrap_or("user/.codex").into(),
        phase: plan["mode"].as_str().unwrap().into(), draft: plan["draft"].as_str().unwrap_or("").into(), unread: Vec::new(), told: false, told_new: false,
        ready: false, astray: false, done: 0, prompts: 0, marks: 0, turn: None, late: plan["late"].as_u64(), behind: false,
    };
    it.live();
}

/// npm's `codex.js`, which stays as the parent of the real program and ends when it does. Does nothing in a normal run.
#[test]
fn launcher() {
    let Some(label) = std::env::var_os("SHIFU_TEST_STAND_IN") else { return };
    child::fake_agent_home(SOCKET, "the launcher", &label);
    let ended = Command::new(std::env::current_exe().unwrap()).args(["--exact", "stand_in", "--nocapture"]).status().unwrap();
    std::process::exit(ended.code().unwrap_or(1));
}

/// The kind of the conversation `name`, and the program it starts.
fn kind_of(name: &str) -> (Kind, &'static str) {
    match name.split('-').next().unwrap() {
        "codex" => (Kind::Codex, "codex"),
        "opencode" => (Kind::OpenCode, "opencode"),
        "pi" => (Kind::Pi, "pi"),
        "agy" => (Kind::Antigravity, "agy"),
        _ => (Kind::Claude, "claude"),
    }
}

struct StandIn {
    home: PathBuf,
    name: String,
    kind: &'static str,
    run: usize,
    /// When it sends the hook that says the saved conversation is back: `early` (while it still loads), `now` (with the
    /// box), or only when told to (`never`).
    hooks: String,
    /// The conversation it was started for, the one it is in, and the last one its hooks have named.
    started: String,
    session: String,
    named: String,
    /// Codex: the writer lock of every conversation it has been in. The real one (0.180.0-alpha.5.1) keeps them all.
    locks: Vec<fs::File>,
    /// Codex: the conversation whose lock it takes instead of its own, or none at all (an empty name).
    lock: Option<String>,
    /// What Codex writes in an empty box, and what it asks below one.
    hint: String,
    below: String,
    /// Where Codex keeps its files: in the home of the person this child stands for (`elsewhere`).
    codex_home: String,
    /// `load`, `load with a box` (as Codex shows it at times), `menu`, `box`, `approval`, or `exit`.
    phase: String,
    draft: String,
    unread: Vec<u8>,
    /// A hook has said it is back in the conversation it was started for; one has said it is in another.
    told: bool,
    told_new: bool,
    /// Its box has been empty while it held the writer lock of the conversation it was started for (Codex), or in that
    /// conversation (Claude).
    ready: bool,
    /// Something was pasted while no input box was there to take it.
    astray: bool,
    done: usize,
    prompts: usize,
    /// How many times it has read `MARK`.
    marks: usize,
    /// Sends, one after another, the hooks of its turns and the one that says it is back, while it goes on taking keys and
    /// drawing, as the agents do: a message may be pasted as soon as Shifu has read a hook, before the hook's own process
    /// has ended, and one that is not drawn in time counts as interrupted.
    turn: Option<std::thread::JoinHandle<()>>,
    /// How long it stands still after a paste before it draws it, in milliseconds, and then again before it reads what came
    /// behind it: an agent on a busy Mac. 0: it never draws one.
    late: Option<u64>,
    /// A paste has not been drawn.
    behind: bool,
}

impl StandIn {
    fn live(&mut self) {
        if self.phase == "exit" { self.exit() }
        self.draw();
        self.write_truth();
        if self.hooks == "early" { self.resumed() }
        if self.phase == "box" { self.show_box() }
        let end = Instant::now() + Duration::from_secs(600);
        while Instant::now() < end {
            let next = self.home.join(format!("do-{}-{}-{}", self.name, self.run, self.done + 1));
            // It takes keys only with a box or a prompt up: one that still loads leaves them in the terminal.
            let awake = matches!(self.phase.as_str(), "box" | "approval");
            if let Ok(what) = fs::read_to_string(&next) {
                // Every key sent before this was asked for comes first: tmux may still be writing them.
                let (marks, what) = what.split_once(' ').unwrap();
                let (marks, late) = (marks.parse::<usize>().unwrap(), Instant::now() + Duration::from_secs(5));
                while self.marks < marks && Instant::now() < late { if self.read(10) { self.take_keys() } }
                let what = what.to_owned();
                self.end_turn();
                self.act(&what);
                self.end_turn();
                self.done += 1;
                self.write_truth();
            } else if awake && self.read(10) {
                self.take_keys();
                self.write_truth();
            } else if self.turn.as_ref().is_some_and(|turn| turn.is_finished()) {
                self.end_turn();
                self.write_truth();
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Waits until every hook has been sent.
    fn end_turn(&mut self) {
        if let Some(turn) = self.turn.take() {
            turn.join().unwrap();
            self.said();
        }
    }

    fn act(&mut self, what: &str) {
        let words: Vec<&str> = what.split(' ').collect();
        match words[..] {
            ["box"] if matches!(self.phase.as_str(), "load" | "load with a box" | "menu") => self.show_box(),
            ["hook"] if self.session == self.started && !self.told => self.resumed(),
            // By itself, with nobody going anywhere.
            ["names", id] => send_hook(self.kind, id, "SessionStart", json!({"source": "resume"})),
            ["new", id, ref lost @ ..] if self.phase == "box" => {
                self.session = id.into();
                self.told_new = false;
                self.draft.clear();
                self.take_lock();
                self.draw();
                // Claude says at once that the person went on, unless that hook is lost. Codex says so only with the first
                // prompt there (`submit`).
                if self.kind == "claude" && lost.is_empty() {
                    self.hook("SessionStart", json!({"source": "clear"}));
                    self.said();
                }
            }
            ["approval"] if self.phase == "box" && self.draft.is_empty() => {
                self.phase = "approval".into();
                self.draw();
                self.hook("PermissionRequest", json!({"tool_name": "Bash", "tool_input": {"command": "make"}}));
                self.said();
            }
            ["approve"] if self.phase == "approval" => {
                self.hook("PostToolUse", json!({"tool_name": "Bash", "tool_input": {"command": "make"}}));
                self.phase = "box".into();
                self.draw();
                self.hook("Stop", json!({"last_assistant_message": "Done."}));
            }
            ["exit"] => self.exit(),
            _ => {}
        }
    }

    fn exit(&mut self) -> ! {
        self.phase = "gone".into();
        self.write_truth();
        std::process::exit(1);
    }

    fn show_box(&mut self) {
        self.phase = "box".into();
        self.take_lock();
        // What was typed while it loaded is in the box from the first time it is drawn.
        if self.read(0) {
            self.astray |= self.unread.starts_with(b"\x1b[200~");
            self.take_keys();
        }
        self.draw();
        self.write_truth();
        if self.hooks == "now" { self.resumed() }
        self.write_truth();
    }

    fn resumed(&mut self) {
        self.send(vec![("SessionStart", json!({"source": "resume"}))]);
        self.write_truth();
    }

    fn send(&mut self, hooks: Vec<(&'static str, Value)>) {
        let (kind, session, before) = (self.kind, self.session.clone(), self.turn.take());
        self.turn = Some(std::thread::spawn(move || {
            if let Some(before) = before { before.join().unwrap() }
            for (event, input) in hooks { send_hook(kind, &session, event, input) }
        }));
    }

    fn said(&mut self) {
        if self.session == self.started { self.told = true } else { self.told_new = true }
        self.named = self.session.clone();
    }

    fn take_lock(&mut self) {
        if self.kind != "codex" { return }
        let locks = self.home.join(&self.codex_home).join("thread-writer-locks");
        fs::create_dir_all(&locks).unwrap();
        let held = self.lock.as_ref().unwrap_or(&self.session);
        if held.is_empty() { return }
        let lock = locks.join(format!("{held}.lock"));
        self.locks.push(fs::OpenOptions::new().create(true).append(true).open(lock).unwrap());
    }

    /// Reads what is there within `wait` milliseconds; whether there was anything.
    fn read(&mut self, wait: i32) -> bool {
        let mut any = false;
        loop {
            let mut fd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
            // SAFETY: one pollfd of this frame, and its count.
            if unsafe { libc::poll(&mut fd, 1, if any { 0 } else { wait }) } <= 0 { return any }
            let mut bytes = [0; 4096];
            let n = std::io::stdin().lock().read(&mut bytes).unwrap_or(0);
            if n == 0 { std::process::exit(0) }
            self.unread.extend(&bytes[..n]);
            any = true;
        }
    }

    fn take_keys(&mut self) {
        while let Some(&key) = self.unread.first() {
            if key == 0x1b {
                let (open, close) = (b"\x1b[200~", b"\x1b[201~");
                if self.unread.len() < open.len() || !self.unread.starts_with(open) { return }
                let Some(end) = self.unread.windows(close.len()).position(|w| w == close) else { return };
                let text = String::from_utf8_lossy(&self.unread[open.len()..end]).replace('\r', "\n");
                self.unread.drain(..end + close.len());
                if self.phase == "box" { self.draft.push_str(&text) } else { self.astray = true }
                match self.late {
                    Some(0) => self.behind = true,
                    Some(still) => {
                        self.write_truth();
                        std::thread::sleep(Duration::from_millis(still));
                        self.draw();
                        std::thread::sleep(Duration::from_millis(150));
                    }
                    None => {}
                }
            } else {
                self.unread.remove(0);
                match key {
                    b'\r' if self.phase == "box" => self.submit(),
                    b'\n' if self.phase == "box" => self.draft.push('\n'),
                    0x15 => self.draft.clear(),
                    MARK => self.marks += 1,
                    _ if self.phase == "box" => self.draft.push(key as char),
                    _ => {}
                }
            }
        }
        if self.phase != "load" { self.draw() }
    }

    fn submit(&mut self) {
        if self.draft.is_empty() { return }
        let text = std::mem::take(&mut self.draft);
        self.prompts += 1;
        // The first prompt of a conversation it has said nothing about yet.
        let unsaid = self.session != self.started && !self.told_new && self.turn.is_none();
        let got = json!({"session": self.session, "text": text, "unsaid": unsaid}).to_string();
        write_new(&self.home.join(format!("got-{}-{}-{}", self.name, self.run, self.prompts)), &got);
        self.draw();
        let mut hooks = vec![("UserPromptSubmit", json!({"prompt": text})), ("Stop", json!({"last_assistant_message": "Done."}))];
        if self.kind == "codex" && unsaid { hooks.insert(0, ("SessionStart", json!({"source": "startup"}))) }
        self.send(hooks);
    }

    fn draw(&mut self) {
        // Bracketed pastes, as both agents ask for them, so that a paste is told from typing.
        let mut screen = String::from("\x1b[?2004h\x1b[2J\x1b[H");
        let rule = "─".repeat(60);
        // The cursor stays at the end of the draft.
        let draft = if self.behind || self.draft.is_empty() { String::new() } else { self.draft.replace('\n', "\r\n  ") + "\x1b7" };
        match (self.phase.as_str(), self.kind) {
            ("load with a box", _) => screen.push_str("Resuming session\r\n\r\n› \x1b[2mAsk Codex to do anything\x1b[0m\r\n\r\n  gpt-5\r\n"),
            ("load", _) => screen.push_str("Resuming session\r\n"),
            ("menu", _) => screen.push_str("A new version is out\r\n\r\n› 1. Update now\r\n  2. Skip\r\n"),
            ("approval", _) => screen.push_str("Run make?\r\n\r\n› 1. Yes\r\n  2. No\r\n"),
            (_, "codex") if draft.is_empty() => screen.push_str(&format!("\r\n› \x1b[2m{}\x1b[0m\r\n\r\n  gpt-5\r\n{}", self.hint, self.below)),
            (_, "codex") => screen.push_str(&format!("\r\n› {draft}\x1b[2m\x1b[0m\r\n\r\n  gpt-5\r\n")),
            _ => screen.push_str(&format!("{rule}\r\n❯ {draft}\r\n{rule}\r\n  ⏵⏵ \x1b[2mbypass\x1b[0m")),
        }
        if screen.contains("\x1b7") { screen.push_str("\x1b8") }
        let mut out = std::io::stdout().lock();
        out.write_all(screen.as_bytes()).unwrap();
        out.flush().unwrap();
        self.ready |= self.phase == "box" && self.draft.is_empty() && (self.kind == "codex" || self.session == self.started);
    }

    fn hook(&self, event: &str, input: Value) {
        send_hook(self.kind, &self.session, event, input);
    }

    fn write_truth(&self) {
        let truth = json!({
            "pid": std::process::id(), "phase": self.phase, "started": self.started, "session": self.session, "named": self.named, "draft": self.draft,
            "told": self.told, "told_new": self.told_new, "ready": self.ready, "astray": self.astray, "done": self.done, "busy": self.turn.is_some(),
        });
        let path = self.home.join(format!("truth-{}-{}", self.name, self.run));
        let new = path.with_extension("new");
        write_new(&new, &truth.to_string());
        fs::rename(new, path).unwrap();
    }
}

fn send_hook(kind: &str, session: &str, event: &str, input: Value) {
    send_hook_from(&std::env::var("SHIFU_ID").unwrap(), kind, session, event, input);
}

/// As the program of the conversation `name` says it.
fn send_hook_from(name: &str, kind: &str, session: &str, event: &str, mut input: Value) {
    input["session_id"] = session.into();
    let mut child = Command::new(SHIFU).args(["hook", kind, event]).env("SHIFU_ID", name)
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    child.wait().unwrap();
}

/// Runs `test` again in a child with its own home and tmux server: true in the parent, which then has nothing left to do.
/// The child gets no login shell, which would put this machine's own agents first: its PATH is a folder of stand-ins in
/// its home and then the system's own folders (`World::new` checks what a pane finds there).
fn elsewhere(test: &str) -> bool {
    elsewhere_with(test, 30, false)
}

/// `faster`: how many times shorter the waits are. `logged`: Shifu runs tmux through a script that writes each command
/// down in `tmux-calls` in the child's home, fails to say what panes were started with while `tmux-deaf` is there, and
/// before it starts something in a pane runs the tmux command in `tmux-taken`, once.
fn elsewhere_with(test: &str, faster: u32, logged: bool) -> bool {
    if std::env::var_os("SHIFU_WAKE_TEST_CHILD").is_some() {
        // SAFETY: getppid cannot fail.
        issued(SOCKET, Some(unsafe { libc::getppid() })).unwrap_or_else(|why| {
            panic!("refusing to run {test}: {why}. It runs only as a child its own test starts; run the test without SHIFU_WAKE_TEST_CHILD")
        });
        return false;
    }
    let tmux = shifu::tmux::find_tmux_bin();
    let (home, server) = issue(SOCKET, "wake", tmux.clone());
    let user = home.join("user");
    fs::create_dir(&user).unwrap();
    let mut client = tmux.clone();
    if logged {
        client = home.join("tmux-logged");
        let [calls, deaf, taken, tmux] = [home.join("tmux-calls"), home.join("tmux-deaf"), home.join("tmux-taken"), tmux.clone()].map(|p| shifu::launch::sh_quote(p.to_str().unwrap()));
        common::write_script(&client, format!("#!/bin/sh\necho \"$*\" >> {calls}\n\
            case \"$*\" in *pane_start_command*) if [ -e {deaf} ]; then exit 1; fi;;\n\
            *respawn-pane*) if [ -e {taken} ]; then first=$(cat {taken}); rm {taken}; eval \"{tmux} -L $SHIFU_SOCKET $first\"; fi;; esac\nexec {tmux} \"$@\"\n"));
    }
    let mut child = Command::new(std::env::current_exe().unwrap());
    common::clean_env(&mut child, &user);
    let output = server.env(&mut child).args(["--exact", test, "--nocapture"])
        .env("PATH", format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", home.join("bin").display())).env("SHELL", "/bin/sh")
        .env("SHIFU_WAKE_TEST_CHILD", "1").env("SHIFU_TEST_WAKE_FASTER", faster.to_string())
        .env("SHIFU_HOME", home.path()).env("SHIFU_SOCKET", server.name()).env("SHIFU_TMUX", &client)
        .envs(std::env::var_os(SEEDS).map(|seeds| (SEEDS, seeds)))
        .output().unwrap();
    drop(server);
    assert!(output.status.success(), "{}", child::report(&output));
    if test.contains("walk") { println!("{}", child::report(&output)) }
    true
}

/// One conversation and everything around it, in a child.
struct World {
    home: PathBuf,
    cfg: app_session::Config,
    tmux: Tmux,
    name: String,
    /// The app's queue.
    pump: Mutex<InboxPump>,
    /// Whoever sends keys to the program: the queue or the person, one at a time, as in the app.
    keys: Mutex<()>,
    /// Run `.0` of the stand-in has been sent `MARK` `.1` times.
    marks: Mutex<(usize, usize)>,
}

impl World {
    /// The conversation `codex-…` or `claude-…`, asleep in session `FIRST` and never started here.
    fn new(name: &str) -> World {
        let home = agent::shifu_home();
        let socket = std::env::var("SHIFU_SOCKET").unwrap();
        let tmux = |args: &[&str]| Command::new(shifu::tmux::find_tmux_bin()).args(["-L", &socket]).args(args).output().unwrap().status.success();
        // One server for every conversation of this child; a pane whose program ended stays, as in the app's.
        assert!(tmux(&["has-session", "-t", "keep"]) || tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "keep", "sleep 600"]));
        assert!(tmux(&["set", "-g", "remain-on-exit", "on"]));
        let bin = home.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(home.join("agents")).unwrap();
        let runner = shifu::launch::sh_quote(std::env::current_exe().unwrap().to_str().unwrap());
        let program = kind_of(name).1;
        for program in ["claude", "codex", program] {
            // The saved id is the last word every one of them is resumed with. `starts_by` says how the stand-in is started:
            // in the pane's own process, or as a child of what stays there, a launcher or this shell or one in the other; or
            // not at all.
            common::write_script(&bin.join(program), format!("#!/bin/sh\nif [ \"$1\" = --check-stand-in ]; then exit 0; fi\nfor id do :; done\nexport SHIFU_TEST_STAND_IN=\"$SHIFU_ID\" SHIFU_TEST_SESSION=\"$id\"\n\
                how=\nif [ -e \"$SHIFU_HOME/start-$SHIFU_ID\" ]; then read -r how < \"$SHIFU_HOME/start-$SHIFU_ID\"; fi\ncase $how in\n\
                launcher) exec {runner} --exact launcher --nocapture;;\n\
                shell) {runner} --exact stand_in --nocapture; exit $?;;\n\
                both) {runner} --exact launcher --nocapture; exit $?;;\n\
                fails) sleep 0.3; exit 1;;\nesac\nexec {runner} --exact stand_in --nocapture\n"));
            // Before anything is started by that name: a pane of this server, opened as a wake opens one, finds this file.
            let found = home.join(format!("found-{program}-{name}"));
            let quoted = shifu::launch::sh_quote(found.to_str().unwrap());
            assert!(tmux(&["new-session", "-d", &format!("command -v {program} > {quoted}.new; mv {quoted}.new {quoted}")]));
            wait_for("a pane did not say what it would start", || found.exists());
            assert_eq!(fs::read_to_string(&found).unwrap().trim(), bin.join(program).to_str().unwrap());
        }
        // On macOS the first execution of a newly written script can exceed both the shortened
        // wake wait and the 500 ms exit check. Verify the stand-in itself before timing launches.
        #[cfg(target_os = "macos")]
        assert!(Command::new(bin.join(program)).arg("--check-stand-in").status().unwrap().success());
        agent::save(&Agent {
            name: name.into(), kind: kind_of(name).0, command: bin.join(program).display().to_string(),
            cwd: home.to_string_lossy().into(), created_at: 1, status: Status::Exited, status_since: 1, window_id: None, pane_id: None,
            session_id: Some(FIRST.into()), last_message: Some("Done".into()), waiting_for: None, approval: None, model: None, effort: None,
            label: None, turn_done: false, silent: false, prompted: Some(true), asleep: true, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
        }).unwrap();
        let cfg = app_session::Config { home: home.clone(), socket, shifu_bin: SHIFU.into(), user_statusline: None };
        let world = World { home, cfg, tmux: Tmux::from_env(), name: name.into(), pump: Mutex::default(), keys: Mutex::default(), marks: Mutex::default() };
        world.plan("box", "now");
        world
    }

    fn plan(&self, mode: &str, hook: &str) {
        self.plan_with(mode, hook, json!({}));
    }

    /// `more`: what else `StandIn` reads from its plan, where it is not as in a Codex of today.
    fn plan_with(&self, mode: &str, hook: &str, mut more: Value) {
        more["mode"] = mode.into();
        more["hook"] = hook.into();
        fs::write(self.home.join(format!("plan-{}", self.name)), more.to_string()).unwrap();
    }

    fn starts_by(&self, how: &str) {
        fs::write(self.home.join(format!("start-{}", self.name)), format!("{how}\n")).unwrap();
    }

    fn record(&self) -> Agent {
        agent::load(&self.name).unwrap().unwrap()
    }

    /// The record as the app shows it and hands it to its queue.
    fn shown(&self) -> Agent {
        let record = self.record();
        let status = record.effective_status(&self.tmux.known_panes().unwrap());
        Agent { status, asleep: record.asleep && status == Status::Exited, ..record }
    }

    /// One look of the app's queue, as it takes twice a second.
    fn tick(&self) {
        // Around all of it, not only the delivery: the queue holds the inbox then, which a hook of the program waits for,
        // and whoever has the keys here waits for the program.
        let _keys = self.keys.lock().unwrap();
        let shown = self.shown();
        let mut pump = self.pump.lock().unwrap();
        if let Err(e) = pump.tick(&self.home, &[shown], &self.tmux, |_| Some(())) {
            println!("the queue: {e}");
        }
    }

    fn pending(&self) -> bool {
        self.home.join("agents").join(format!(".wake-{}", self.name)).exists()
    }

    fn click(&self) -> Result<(), String> {
        app_session::resume_agent(&self.cfg, &self.name)
    }

    fn shifu(&self, args: &[&str]) -> Command {
        let mut command = Command::new(SHIFU);
        command.args(args).stdin(Stdio::null());
        command
    }

    /// `shifu tell --queue`: wakes it, and does not wait for the queue.
    fn tell(&self, text: &str) -> Output {
        self.shifu(&["tell", &self.name, "--queue", text]).output().unwrap()
    }

    fn runs(&self) -> usize {
        (1..).take_while(|n| self.home.join(format!("run-{}-{n}", self.name)).exists()).count()
    }

    /// What run `n` of the stand-in last said about itself.
    fn truth_of(&self, n: usize) -> Option<Value> {
        let mut truth: Value = serde_json::from_slice(&fs::read(self.home.join(format!("truth-{}-{n}", self.name))).ok()?).unwrap();
        // SAFETY: signal 0 only asks whether the process exists; it is one this test started.
        let alive = unsafe { libc::kill(truth["pid"].as_i64().unwrap() as i32, 0) == 0 };
        truth["alive"] = (alive && truth["phase"] != "gone").into();
        Some(truth)
    }

    fn truth(&self) -> Option<Value> {
        self.truth_of(self.runs())
    }

    fn live(&self) -> Option<Value> {
        self.truth().filter(|t| t["alive"] == true)
    }

    /// Tells the stand-in that runs what to do, and waits until it has done it and sent its hooks. Nothing when none
    /// runs, and never in the middle of a delivery.
    fn act(&self, what: &str) {
        let _keys = self.keys.lock().unwrap();
        self.do_now(what);
    }

    fn do_now(&self, what: &str) {
        let (Some(truth), run) = (self.live(), self.runs()) else { return };
        let next = truth["done"].as_u64().unwrap() + 1;
        let mut marks = self.marks.lock().unwrap();
        if marks.0 != run { *marks = (run, 0) }
        if matches!(truth["phase"].as_str(), Some("box" | "approval")) && let Some(pane) = self.record().pane_id
            && self.tmux.run(["send-keys", "-t", &pane, "-H", &format!("{MARK:x}")]).is_ok() {
            marks.1 += 1;
        }
        write_new(&self.home.join(format!("do-{}-{run}-{next}.new", self.name)), &format!("{} {what}", marks.1));
        fs::rename(self.home.join(format!("do-{}-{run}-{next}.new", self.name)), self.home.join(format!("do-{}-{run}-{next}", self.name))).unwrap();
        wait_for(&format!("the stand-in did not do {what:?}"), || self.truth_of(run).is_none_or(|t| t["alive"] == false || t["done"].as_u64() >= Some(next)));
    }

    /// The person's own keys, never in the middle of a delivery (the app holds its keyboard then).
    fn person(&self, what: &str) {
        let _keys = self.keys.lock().unwrap();
        if self.live().is_none() { return }
        let Some(pane) = self.record().pane_id else { return };
        // Everything sent before is read before this, and this before anything sent after it.
        self.do_now("nothing");
        let key = match what { "submit" => "Enter", "clear" => "C-u", text => text };
        self.tmux.run(["send-keys", "-t", &pane, key]).unwrap();
        self.do_now("nothing");
    }

    /// Every prompt submitted to the stand-in: the conversation it was in, and the text.
    fn got(&self) -> Vec<(String, String)> {
        self.prompts().into_iter().map(|(session, text, _)| (session, text)).collect()
    }

    /// `got`, and whether it was the first prompt in a conversation the program had said nothing about.
    fn prompts(&self) -> Vec<(String, String, bool)> {
        let start = format!("got-{}-", self.name);
        fs::read_dir(&self.home).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&start)).filter_map(|e| {
            let got: Value = serde_json::from_slice(&fs::read(e.path()).ok()?).ok()?;
            Some((got["session"].as_str()?.into(), got["text"].as_str()?.into(), got["unsaid"] == true))
        }).collect()
    }

    /// The queue's own records of messages holding `text`, which a question keeps in a file of its own.
    fn messages(&self, text: &str) -> Vec<shifu::inbox::Input> {
        let Ok(files) = fs::read_dir(self.home.join("inbox").join(&self.name)) else { return Vec::new() };
        files.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json") && !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| serde_json::from_slice::<shifu::inbox::Input>(&fs::read(e.path()).unwrap()).unwrap())
            .filter(|input| input.text.contains(text)
                || input.full_text.as_ref().is_some_and(|path| fs::read_to_string(path).unwrap().contains(text)))
            .collect()
    }

    fn phase(&self, text: &str) -> Option<Phase> {
        self.messages(text).first().map(|m| m.phase.clone())
    }

    fn events(&self, event: Event) -> usize {
        shifu::sleep_log::entries(&self.home).iter().filter(|e| e.event == event && e.name == self.name).count()
    }

    /// Shifu put it to sleep: its program ended.
    fn sleep(&self) {
        self.act("exit");
        wait_for("the pane did not end", || self.shown().status == Status::Exited);
        let _lock = agent::lock().unwrap();
        let record = self.record();
        // As after a restart of the Mac, for every other one: its pane is gone, and the next start opens a new one.
        if self.runs() % 2 == 0 && let Some(pane) = &record.pane_id { let _ = self.tmux.run(["kill-pane", "-t", pane]); }
        agent::save(&Agent { status: Status::Exited, asleep: true, ..record }).unwrap();
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn said(output: &Output) -> String {
    child::report(output)
}

/// Codex loads for longer than its caller waits, and sends no hook. The click is no error, and the app's queue finds the
/// conversation back when it looks at it anyway: it stops showing as starting, and the message held for it goes in.
#[test]
fn a_codex_that_loads_for_long_gets_its_message_with_nobody_doing_anything() {
    if !READS_LOCKS || elsewhere("a_codex_that_loads_for_long_gets_its_message_with_nobody_doing_anything") { return }
    let world = World::new("codex-slow");
    world.plan("load", "never");
    world.click().unwrap();
    let told = world.tell("while it starts");
    assert!(told.status.success(), "{}", said(&told));
    for _ in 0..3 { world.tick() }
    assert_eq!((world.shown().status, world.pending(), world.phase("while it starts")), (Status::Starting, true, Some(Phase::Queued)));
    world.act("box");
    wait_for("the conversation was back and still showed as starting", || { world.tick(); world.shown().status != Status::Starting });
    assert!(!world.pending());
    wait_for("the message did not go in", || { world.tick(); world.phase("while it starts") == Some(Phase::Received) });
    assert_eq!(world.got(), [(FIRST.into(), "while it starts".into())]);
    assert_eq!((world.runs(), world.events(Event::Woke), world.events(Event::WakeFailed)), (1, 1, 0));
}

/// An agent on a busy Mac draws what was pasted a second later. The message gets its Enter then, once; the pane is the
/// queue's alone until it has, and nothing else waits.
#[test]
fn a_message_drawn_a_second_late_goes_in_once() {
    if elsewhere("a_message_drawn_a_second_late_goes_in_once") { return }
    for name in ["claude-late", "codex-late"] {
        let world = World::new(name);
        world.plan_with("box", "now", json!({"late": 1000}));
        let told = world.tell("read the blue file");
        assert!(told.status.success(), "{}", said(&told));
        wait_for("the message was not typed", || { world.tick(); world.truth().is_some_and(|truth| truth["draft"] == "read the blue file") });
        assert_eq!(world.got(), vec![]);
        // Its own hooks go on meanwhile.
        let begun = Instant::now();
        inbox::turn_ended(&world.home, &world.record()).unwrap();
        assert!(begun.elapsed() < Duration::from_millis(500), "{name}: a hook waited {:?}", begun.elapsed());
        wait_for("the message did not go in", || { std::thread::sleep(Duration::from_millis(100)); world.tick(); world.phase("read the blue file") == Some(Phase::Received) });
        assert_eq!((world.got(), world.runs()), (vec![(FIRST.into(), "read the blue file".into())], 1), "{name}");
    }
}

/// The same, and the box never holds the message alone, or the conversation is another by then: no Enter, and the message
/// is not typed again.
#[test]
fn a_message_that_is_not_drawn_or_not_alone_in_the_box_is_left_there() {
    if elsewhere("a_message_that_is_not_drawn_or_not_alone_in_the_box_is_left_there") { return }
    for kind in ["claude", "codex"] {
        for what in ["undrawn", "typed", "footer", "moved"] {
            let world = World::new(&format!("{kind}-{what}"));
            world.plan_with("box", "now", json!({"late": if what == "undrawn" { 0 } else { 1000 }}));
            let told = world.tell("read the blue file");
            assert!(told.status.success(), "{}", said(&told));
            let phase = || world.phase("read the blue file");
            wait_for("the message was not typed", || { world.tick(); phase() == Some(Phase::Delivering) });
            let (begun, record) = (Instant::now(), world.record());
            let keys = |keys: &[&str]| world.tmux.run([&["send-keys", "-t", record.pane_id.as_deref().unwrap()], keys].concat()).unwrap();
            let (typed, limit) = match what {
                // By someone in a terminal of their own (`tmux attach`), before the agent has read on.
                "typed" => { keys(&["-l", " and more"]); ("read the blue file and more", 2400) }
                // Ctrl-J starts a new line in both agents; the line reads as the one Codex draws under its box.
                "footer" => { keys(&["C-j"]); keys(&["-l", "gpt-5 too"]); ("read the blue file\ngpt-5 too", 2400) }
                "moved" => { send_hook_from(&world.name, kind, SECOND, "SessionStart", json!({"source": "clear"})); ("read the blue file", 0) }
                _ => ("read the blue file", 2400),
            };
            let settled = || { world.tick(); phase() != Some(Phase::Delivering) };
            if what == "moved" { assert!(settled(), "{kind}: it still waits for a conversation that is gone") }
            wait_for("the message was not given up", || { std::thread::sleep(Duration::from_millis(100)); settled() });
            assert!(begun.elapsed() >= Duration::from_millis(limit), "{kind} {what}: given up after {:?}", begun.elapsed());
            for _ in 0..3 { world.tick() }
            assert_eq!((phase(), world.got()), (Some(Phase::Unknown), vec![]), "{kind} {what}");
            wait_for("the box does not hold what was typed", || world.truth().unwrap()["draft"] == typed);
        }
    }
}

/// npm's Codex runs as the child of its launcher, and any agent can run behind a wrapper script: the writer lock is held
/// below the pane's own process then, at any depth. It proves the conversation back as soon as it is (#643).
#[test]
fn a_codex_behind_a_launcher_is_proven_back_by_the_lock_it_holds() {
    // The real waits, of which only a lock that is not found takes any: thirty seconds.
    if !READS_LOCKS || elsewhere_with("a_codex_behind_a_launcher_is_proven_back_by_the_lock_it_holds", 1, false) { return }
    for how in ["launcher", "shell", "both"] {
        let world = World::new(&format!("codex-{how}"));
        world.starts_by(how);
        world.plan("box", "never");
        let begun = Instant::now();
        let told = world.tell("to the one below");
        assert!(told.status.success(), "{how}: {}", said(&told));
        assert!(!world.pending() && begun.elapsed() < Duration::from_secs(15), "{how}: its lock was not found");
        let pane = world.tmux.run(["display-message", "-p", "-t", &world.record().pane_id.unwrap(), "#{pane_pid}"]).unwrap();
        assert_ne!(pane.trim(), world.live().unwrap()["pid"].to_string(), "{how}: the stand-in is the pane's own process");
        wait_for("the message did not go in", || { world.tick(); world.phase("to the one below") == Some(Phase::Received) });
        assert_eq!((world.got(), world.runs()), (vec![(FIRST.into(), "to the one below".into())], 1));
    }
}

/// A Codex whose lock is held outside its pane (by its daemon, or by another Codex in the same session: here by this test),
/// or that takes none, and that sends no hook, can prove nothing. Its message waits its whole time and then goes in. The
/// second one stands for 0.140.0, which has no locks and other words in its empty box; the third has a launcher that sets
/// another Codex home, where its receipts are read from then on.
#[test]
fn a_codex_that_can_prove_nothing_gets_its_message_when_the_whole_wait_is_over() {
    // Three seconds for the whole wait, well over what a start and a sender take by themselves.
    if elsewhere_with("a_codex_that_can_prove_nothing_gets_its_message_when_the_whole_wait_is_over", 10, false) { return }
    for (name, plan, held) in [
        ("codex-daemon", json!({"lock": ""}), true), ("codex-old", json!({"lock": "", "hint": "Explain this codebase"}), false),
        ("codex-moved", json!({"codex_home": "user/codex-elsewhere"}), false),
    ] {
        let world = World::new(name);
        let locks = world.home.join("user/.codex/thread-writer-locks");
        fs::create_dir_all(&locks).unwrap();
        let _held = held.then(|| fs::File::create(locks.join(format!("{FIRST}.lock"))).unwrap());
        world.plan_with("box", "never", plan);
        let begun = Instant::now();
        let told = world.tell("without proof");
        assert!(told.status.success(), "{name}: {}", said(&told));
        assert!(begun.elapsed() >= Duration::from_secs(3), "{name}: it was taken to be back before the whole wait was over");
        assert!(!world.pending(), "{name}: the wait goes on");
        let receipt: Value = serde_json::from_slice(&fs::read(world.home.join(format!("agents/.resumed-{name}"))).unwrap()).unwrap();
        let moved = READS_LOCKS && name == "codex-moved";
        assert!(receipt["codex_home"].as_str().unwrap().ends_with(if moved { "/user/codex-elsewhere" } else { "/user/.codex" }), "{receipt}");
        wait_for("the message did not go in", || { world.tick(); world.phase("without proof") == Some(Phase::Received) });
        assert_eq!((world.got(), world.runs()), (vec![(FIRST.into(), "without proof".into())], 1));
    }
}

/// The other way round: the wait is over, and what shows says that the conversation is not back, or not this one.
#[test]
fn a_codex_that_is_not_back_or_in_another_conversation_gets_nothing_however_long_it_takes() {
    if elsewhere("a_codex_that_is_not_back_or_in_another_conversation_gets_nothing_however_long_it_takes") { return }
    let none = json!({"lock": ""});
    // A wrapper that opens a conversation of its own holds the lock of that one.
    let astray = if READS_LOCKS { json!({"lock": SECOND}) } else { none.clone() };
    for (name, mode, plan, meanwhile) in [
        ("codex-loads", "load with a box", &none, ""), ("codex-menu", "menu", &none, ""), ("codex-words", "box", &none, "words"),
        ("codex-named", "box", &none, "names"), ("codex-astray", "box", &astray, ""),
        // The box is there, with a question below it, or a draft that ends in the mark the box starts with.
        ("codex-asks", "box", &json!({"lock": "", "below": "\r\nDo you trust the files in this folder?\r\nEnter to confirm\r\n"}), ""),
        ("codex-mark", "box", &json!({"lock": "", "draft": "half a reply\n›"}), ""),
    ] {
        if name == "codex-astray" && !READS_LOCKS { continue }
        let world = World::new(name);
        world.plan_with(mode, "never", plan.clone());
        std::thread::scope(|scope| {
            let told = scope.spawn(|| world.tell("not yet"));
            wait_for("the stand-in never ran", || world.live().is_some() && world.record().pane_id.is_some());
            match meanwhile { "words" => world.person("words"), "names" => world.act(&format!("names {SECOND}")), _ => {} }
            let told = told.join().unwrap();
            assert!(told.status.success(), "{name}: {}", said(&told));
        });
        let more = Instant::now() + Duration::from_millis(700);
        while Instant::now() < more { world.tick(); std::thread::sleep(Duration::from_millis(30)); }
        assert_eq!((world.pending(), world.phase("not yet"), world.got()), (true, Some(Phase::Queued), vec![]), "{name}");
        // A hook that names the conversation it was started for still ends the wait.
        world.person("clear");
        world.act("box");
        world.act("hook");
        wait_for("the message did not go in", || { world.tick(); world.phase("not yet") == Some(Phase::Received) });
    }
}

/// opencode, Pi and Antigravity send nothing that could prove a wake, and nothing asks for the proof. A click on one returns
/// once its program runs, and so do End and Restart that come meanwhile. Quitting it unused is no failed wake, which a
/// program that ends at once still is (#643).
#[test]
fn a_kind_that_can_prove_nothing_opens_without_waiting_for_a_proof() {
    // The real waits: ten seconds for each start that is waited for.
    if elsewhere_with("a_kind_that_can_prove_nothing_opens_without_waiting_for_a_proof", 1, false) { return }
    let soon = |what: &str, begun: Instant| assert!(begun.elapsed() < Duration::from_secs(6), "{what} took {:?}", begun.elapsed());
    for kind in ["opencode", "pi", "agy"] {
        let world = World::new(&format!("{kind}-quick"));
        world.starts_by("fails");
        assert!(world.click().is_err());
        assert_eq!((world.shown().asleep, world.pending(), world.events(Event::WakeFailed)), (true, false, 1), "{kind}");
        world.starts_by("itself");
        world.plan("box", "never");
        let begun = Instant::now();
        world.click().unwrap();
        soon("a click", begun);
        assert!(!world.pending() && world.live().is_some() && world.shown().status != Status::Exited, "{kind}");
        world.act("exit");
        wait_for("the pane did not end", || world.shown().status == Status::Exited);
        for _ in 0..3 { world.tick() }
        assert_eq!((world.shown().asleep, world.events(Event::WakeFailed), world.events(Event::Woke)), (false, 1, 1), "{kind}");
        for what in ["Restart", "End"] {
            let world = World::new(&format!("{kind}-{}", what.to_lowercase()));
            world.plan("box", "never");
            std::thread::scope(|scope| {
                let click = scope.spawn(|| world.click());
                wait_for("the stand-in never ran", || world.live().is_some() && world.record().pane_id.is_some());
                let begun = Instant::now();
                if what == "End" { app_session::kill_agent(&world.name).unwrap() } else { app_session::restart_conversation(&world.cfg, &world.name, true).unwrap() }
                soon(what, begun);
                click.join().unwrap().unwrap();
            });
        }
    }
}

/// Such an agent that opens another conversation than the saved one holds up nobody either, and is followed there once its
/// start has worked.
#[test]
fn a_kind_that_can_prove_nothing_is_followed_to_another_conversation() {
    if elsewhere("a_kind_that_can_prove_nothing_is_followed_to_another_conversation") { return }
    let world = World::new("opencode-named");
    world.plan("load", "never");
    std::thread::scope(|scope| {
        let click = scope.spawn(|| world.click());
        wait_for("the stand-in never ran", || world.live().is_some() && world.record().pane_id.is_some());
        world.act(&format!("names {SECOND}"));
        click.join().unwrap().unwrap();
    });
    assert!(!world.pending(), "the start is still waited for");
    world.act(&format!("names {SECOND}"));
    assert_eq!((world.record().session_id.as_deref(), world.pending()), (Some(SECOND), false));
}

/// Another program can take a conversation's free pane just before the wake starts in it. Whatever it shows, and however
/// long that goes on, it is not what the wake started, and gets no message.
#[test]
fn a_program_that_took_the_pane_gets_no_message() {
    if elsewhere_with("a_program_that_took_the_pane_gets_no_message", 30, true) { return }
    let world = World::new("codex-taken");
    world.click().unwrap();
    world.sleep();
    let pane = world.record().pane_id.unwrap();
    let other = "printf '\\n› \\033[2mAsk Codex to do anything\\033[0m\\n\\n  gpt-5\\n'; exec sleep 60";
    write_new(&world.home.join("tmux-taken"), &format!("respawn-pane -t {pane} {}", shifu::launch::sh_quote(other)));
    assert!(!world.tell("too early").status.success());
    assert!(!world.home.join("tmux-taken").exists() && world.pending(), "nothing took the pane");
    // The wait of this one is the whole of it.
    assert!(world.tell("for the other one").status.success());
    let more = Instant::now() + Duration::from_millis(700);
    while Instant::now() < more { world.tick(); std::thread::sleep(Duration::from_millis(30)); }
    let screen = world.tmux.run(["capture-pane", "-p", "-t", &pane]).unwrap();
    assert!(screen.contains("Ask Codex to do anything") && !screen.contains("for the other one"), "{screen}");
    assert_eq!((world.pending(), world.phase("for the other one"), world.runs()), (true, Some(Phase::Queued), 1));
}

/// Words typed before the box is there make its proof impossible (the box is not empty), and are no failed start: a click
/// says nothing. The conversation is found back once the person has dealt with their words.
#[test]
fn words_typed_before_the_box_is_there_are_no_error() {
    if elsewhere("words_typed_before_the_box_is_there_are_no_error") { return }
    for name in ["codex-early", "claude-early"] {
        let world = World::new(name);
        world.plan("load", "never");
        std::thread::scope(|scope| {
            let click = scope.spawn(|| world.click());
            wait_for("the stand-in never ran", || world.live().is_some() && world.record().pane_id.is_some());
            world.person("typed");
            world.act("box");
            assert_eq!(click.join().unwrap(), Ok(()));
        });
        assert_eq!(world.live().unwrap()["draft"], "typed");
        assert!(world.tell("behind the draft").status.success());
        for _ in 0..3 { world.tick() }
        assert_eq!((world.pending(), world.phase("behind the draft")), (true, Some(Phase::Queued)));
        world.person("submit");
        wait_for("the message did not go in", || { world.tick(); world.phase("behind the draft") == Some(Phase::Received) });
        let mut got = world.got();
        got.sort_by_key(|(_, text)| text != "typed");
        assert_eq!(got, [(FIRST.into(), "typed".into()), (FIRST.into(), "behind the draft".into())]);
    }
}

/// Opening a finished, sleeping conversation to look at it wakes it. Its task can go to Past Tasks as while it slept, once the
/// conversation is really back in its pane (#645), and a question it slept on still keeps it in the list.
#[test]
fn a_conversation_that_was_opened_lets_its_task_go_to_past_tasks_as_while_it_slept() {
    if elsewhere("a_conversation_that_was_opened_lets_its_task_go_to_past_tasks_as_while_it_slept") { return }
    // Not /bin/sh: Linux's stays above the program it runs, which is then not the pane's own process but one below it.
    // SAFETY: nothing else in this child, which runs this test alone, reads or changes its environment now.
    unsafe { std::env::set_var("SHELL", "/bin/bash") };
    for name in ["codex-opened", "claude-opened"] {
        let world = World::new(name);
        fs::write(world.home.join("tasks.json"), json!({"current": "t-1", "tasks": [{"id": "t-1", "project": world.home, "name": "Task", "created_at": 1, "agents": [name]}]}).to_string()).unwrap();
        let look = |kept: Option<&str>| {
            let found = app_session::past::check(&world.cfg, "t-1", kept, &|_| Ok(0)).unwrap();
            (found.fingerprint, found.reasons.into_iter().chain(found.unclear).collect::<Vec<_>>())
        };
        let against = || look(None).1;
        // The same look at a task that was moved while it slept, and is there already.
        let against_staying = |kept: &str| { let (mark, left) = look(Some(kept)); assert_eq!(mark, kept); left };
        let none: [String; 0] = [];
        let movable = |when: &str| {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                let left = against();
                if left.is_empty() { return }
                assert!(Instant::now() < deadline, "{when}, its task cannot be moved: {left:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        assert_eq!(against(), none, "{name} sleeps");
        let kept = look(None).0;
        world.click().unwrap();
        wait_for("the conversation was not back", || { world.tick(); !world.pending() && world.shown().status == Status::Idle });
        movable("it is back");
        assert_eq!(against_staying(&kept), none, "back");
        world.person("half a reply");
        assert_eq!(against(), [format!("{name}: the input box has a draft or cannot be read")]);
        world.person("submit");
        wait_for("the turn did not finish", || world.record().turn_done);
        assert_eq!(world.record().wait.slept, None);
        movable("it finished a turn");
        world.sleep();
        agent::save(&Agent { waiting_for: Some("Shall I merge?".into()), wait: world.record().wait.ended(), ..world.record() }).unwrap();
        let asks = [format!("{name}: an answer or approval is pending")];
        assert_eq!(against(), asks, "asleep");
        world.click().unwrap();
        wait_for("the conversation was not back again", || { world.tick(); !world.pending() && world.shown().status == Status::Idle });
        assert_eq!(against(), asks, "opened");
        // What Codex asks as it starts, below a box that is empty.
        if name.starts_with("claude") { continue }
        world.sleep();
        agent::save(&Agent { waiting_for: None, wait: Default::default(), ..world.record() }).unwrap();
        assert_eq!(against(), none, "asleep on nothing");
        let kept = look(None).0;
        world.plan_with("box", "now", json!({"below": "\r\nDo you trust the files in this folder?\r\nEnter to confirm\r\n"}));
        world.click().unwrap();
        wait_for("the conversation was not back a third time", || { world.tick(); !world.pending() && world.shown().status == Status::Idle });
        let asks = [format!("{name}: the input box has a draft or cannot be read")];
        assert_eq!((against(), against_staying(&kept)), (asks.to_vec(), asks.to_vec()));
        // Its box is there, and nothing says yet that it is this conversation.
        world.sleep();
        assert_eq!((against(), against_staying(&kept)), (vec![], vec![]));
        world.plan_with("load with a box", "never", json!({}));
        world.click().unwrap();
        assert!(world.pending());
        let starts = [format!("{name}: it is still starting: try again in a moment")];
        assert_eq!((against(), against_staying(&kept)), (starts.to_vec(), starts.to_vec()));
        world.act("box");
        world.act("hook");
        wait_for("the conversation was not back a fourth time", || { world.tick(); !world.pending() && world.shown().status == Status::Idle });
        movable("it is back after a long start");
        assert_eq!(against_staying(&kept), none, "back after a long start");
    }
}

/// A scheduled job has no UTF-8 locale. tmux then writes `_` for a tab and for every byte outside ASCII, and the wake
/// could not tell the two folders apart that it asks for (#637).
#[test]
fn a_caller_without_a_utf8_locale_proves_codex_back() {
    if !READS_LOCKS || elsewhere("a_caller_without_a_utf8_locale_proves_codex_back") { return }
    let world = World::new("codex-job");
    world.plan("box", "never");
    let mut tell = world.shifu(&["tell", &world.name, "--queue", "from a job"]);
    for name in ["LANG", "LC_ALL", "LC_CTYPE"] { tell.env_remove(name); }
    let told = tell.output().unwrap();
    assert!(told.status.success(), "{}", said(&told));
    assert!(!world.pending(), "the caller itself did not find the conversation back");
    assert_eq!(world.shown().status, Status::Idle);
}

/// What `shifu tell` reads of every pane, in a locale without UTF-8: the process and the title are there, as they are.
#[test]
fn panes_are_read_whole_without_a_utf8_locale() {
    if elsewhere("panes_are_read_whole_without_a_utf8_locale") { return }
    let world = World::new("claude-title");
    world.click().unwrap();
    let pane = world.record().pane_id.unwrap();
    world.tmux.run(["select-pane", "-t", &pane, "-T", "写 周报"]).unwrap();
    let mut status = world.shifu(&["status", "--json"]);
    for name in ["LANG", "LC_ALL", "LC_CTYPE"] { status.env_remove(name); }
    let rows = said(&status.output().unwrap());
    assert!(rows.contains("写 周报"), "{rows}");
}

/// The person opens another conversation in a program whose wake nobody has confirmed. The record follows them, as it does
/// after any other start, and what was sent to the conversation they left is not typed into the one they went to.
#[test]
fn a_new_conversation_after_a_late_wake_is_followed_and_gets_no_message_of_the_old_one() {
    if elsewhere("a_new_conversation_after_a_late_wake_is_followed_and_gets_no_message_of_the_old_one") { return }
    // Claude says it at once, or, when that hook is lost, with the first prompt in the new conversation, as Codex does.
    for (name, lost) in [("codex-new", ""), ("claude-new", ""), ("claude-lost", " lost")] {
        let world = World::new(name);
        world.plan("load", "never");
        assert!(world.tell("for the old one").status.success());
        // Its box is never seen empty, so only a hook could prove it back.
        world.person("typed");
        world.act("box");
        world.person("clear");
        world.act(&format!("new {SECOND}{lost}"));
        if name != "claude-new" {
            world.person("typed there");
            for _ in 0..3 { world.tick() }
            world.person("submit");
        }
        wait_for("the record did not follow the person", || { world.tick(); world.record().session_id.as_deref() == Some(SECOND) });
        assert!(!world.pending());
        assert!(world.tell("for the new one").status.success());
        wait_for("the message for the new one did not go in", || { world.tick(); world.phase("for the new one") == Some(Phase::Received) });
        assert_eq!(world.phase("for the old one"), Some(Phase::Cancelled));
        assert!(world.got().iter().all(|(session, text)| session == SECOND && !text.contains("the old one")), "{:?}", world.got());
        assert_eq!((world.runs(), world.events(Event::Woke)), (1, 1));
    }
}

/// Whoever needs the proof waits 30 seconds for it, for either agent, where a click waits 10: here 3 seconds and 1, and a
/// start that takes 1.6, which is one of 16.
#[test]
fn a_message_waits_for_a_start_a_click_does_not_wait_for() {
    if elsewhere_with("a_message_waits_for_a_start_a_click_does_not_wait_for", 10, false) { return }
    for name in ["codex-wait", "claude-wait"] {
        let world = World::new(name);
        world.plan("load", if READS_LOCKS && name.starts_with("codex") { "never" } else { "now" });
        // No queue looks at it here: only the caller can find it back.
        std::thread::scope(|scope| {
            let told = scope.spawn(|| world.tell("after a long start"));
            wait_for("the stand-in never ran", || world.live().is_some());
            std::thread::sleep(Duration::from_millis(1600));
            assert!(!told.is_finished(), "{name}: the sender gave up before the conversation was back");
            world.act("box");
            let told = told.join().unwrap();
            assert!(told.status.success(), "{}", said(&told));
        });
        assert!(!world.pending(), "the caller did not wait for the conversation");
        assert_eq!(world.phase("after a long start"), Some(Phase::Queued));
    }
}

/// A click on a start that fails says so, at once or later, and the conversation is asleep again with its message.
#[test]
fn a_program_that_exits_leaves_the_conversation_asleep_with_its_messages() {
    if elsewhere("a_program_that_exits_leaves_the_conversation_asleep_with_its_messages") { return }
    for name in ["codex-exit", "claude-exit"] {
        let world = World::new(name);
        world.plan("exit", "never");
        assert!(world.click().is_err());
        let told = world.tell("never queued");
        assert!(!told.status.success() && world.messages("never queued").is_empty(), "{}", said(&told));
        assert!(world.shown().asleep && !world.pending());
        // One that ends after its caller stopped waiting is found by the queue.
        world.plan("load", "never");
        assert!(world.tell("kept").status.success());
        world.act("exit");
        wait_for("the queue did not notice the end", || { world.tick(); world.shown().asleep });
        assert_eq!((world.pending(), world.phase("kept")), (false, Some(Phase::Queued)));
        world.plan("box", "now");
        world.click().unwrap();
        wait_for("the message did not go in", || { world.tick(); world.phase("kept") == Some(Phase::Received) });
        assert_eq!(world.got(), [(FIRST.into(), "kept".into())]);
        assert_eq!(world.events(Event::Woke), 1);
    }
}

/// A caller killed after it wrote its attempt down and before it started anything leaves the conversation as it was:
/// asleep, and woken by the next message.
#[test]
fn an_attempt_that_never_started_anything_is_in_nobodys_way() {
    if elsewhere("an_attempt_that_never_started_anything_is_in_nobodys_way") { return }
    for name in ["codex-never", "claude-never"] {
        let world = World::new(name);
        world.plan("load", "never");
        world.click().unwrap();
        let attempt = world.home.join("agents").join(format!(".wake-{name}"));
        let written = fs::read_to_string(&attempt).unwrap();
        world.act("exit");
        wait_for("the queue did not notice the end", || { world.tick(); world.shown().asleep });
        for _ in 0..3 { world.tick() }
        write_new(&attempt, &written);
        for _ in 0..3 { world.tick() }
        assert!(world.shown().asleep && world.shown().status == Status::Exited);
        world.plan("box", "now");
        let told = world.tell("wakes it");
        assert!(told.status.success(), "{}", said(&told));
        wait_for("the message did not go in", || { world.tick(); world.phase("wakes it") == Some(Phase::Received) });
        assert!(!world.pending() && world.runs() == 2);
    }
}

/// Only a conversation whose wake is unfinished is looked at: any other costs the queue no tmux command.
#[test]
fn the_queue_asks_tmux_nothing_about_a_conversation_without_an_unfinished_wake() {
    if elsewhere_with("the_queue_asks_tmux_nothing_about_a_conversation_without_an_unfinished_wake", 30, true) { return }
    let world = World::new("claude-calm");
    let calls = || fs::read_to_string(world.home.join("tmux-calls")).unwrap().lines().count();
    let look = |shown: &Agent| {
        let before = calls();
        world.pump.lock().unwrap().tick(&world.home, std::slice::from_ref(shown), &world.tmux, |_| Some(())).unwrap();
        calls() - before
    };
    assert_eq!(look(&world.shown()), 0, "asleep");
    world.plan("load", "never");
    world.click().unwrap();
    assert!(look(&world.shown()) > 0, "unfinished");
    world.act("box");
    world.act("hook");
    assert!(!world.pending());
    let shown = world.shown();
    assert_eq!([look(&shown), look(&shown), look(&shown)], [0, 0, 0], "back");
}

/// A wake that ends because the person went on elsewhere leaves no moment in which the old conversation looks open.
#[test]
fn a_wake_is_over_only_once_the_record_has_moved_on() {
    if elsewhere("a_wake_is_over_only_once_the_record_has_moved_on") { return }
    for name in ["codex-moving", "claude-moving"] {
        let world = World::new(name);
        world.plan("load", "never");
        world.click().unwrap();
        world.act("box");
        assert!(world.pending());
        // Whatever the hook that ends the wake has to wait for: here the log it writes to.
        let log = fs::OpenOptions::new().create(true).truncate(false).write(true).open(world.home.join(".sleep.log.lock")).unwrap();
        log.lock().unwrap();
        std::thread::scope(|scope| {
            let moved = scope.spawn(|| {
                world.act(&format!("new {SECOND}"));
                if name.starts_with("codex") { for what in ["mine", "submit"] { world.person(what) } }
            });
            wait_for("the wake did not end", || !world.pending() || world.record().session_id.as_deref() == Some(SECOND));
            assert_eq!(world.record().session_id.as_deref(), Some(SECOND), "{name}: the wake was over before the record moved");
            log.unlock().unwrap();
            moved.join().unwrap();
        });
        assert!(!world.pending());
    }
}

/// A late answer to `shifu ask` finds the asker by its name only (#642). So one that comes while a conversation of that name
/// is being woken is refused, as it was before a message could wait for a wake; what `tell` sends then does wait.
#[test]
fn a_late_answer_does_not_wait_for_a_conversation_that_is_being_woken() {
    if elsewhere("a_late_answer_does_not_wait_for_a_conversation_that_is_being_woken") { return }
    for name in ["claude-asks", "codex-asks"] {
        let (asker, target) = (World::new(name), World::new(&format!("claude-knows-{name}")));
        for world in [&asker, &target] { world.click().unwrap() }
        let asked = asker.shifu(&["ask", &target.name, "--wait", "0", "the question"]).env("SHIFU_ID", name).output().unwrap();
        assert!(asked.status.success(), "{}", said(&asked));
        let id = fs::read_dir(asker.home.join("asks")).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .map(|e| serde_json::from_slice::<Value>(&fs::read(e.path()).unwrap()).unwrap())
            .find(|ask| ask["asker"] == name).unwrap()["id"].as_str().unwrap().to_owned();
        asker.sleep();
        asker.plan("load", "never");
        asker.click().unwrap();
        assert!(asker.pending());
        let replied = target.shifu(&["reply", &id, "the answer"]).output().unwrap();
        assert!(!replied.status.success() && said(&replied).contains("cannot receive queued input"), "{name}: {}", said(&replied));
        assert!(asker.messages("the answer").is_empty());
        assert_eq!(fs::read_to_string(asker.home.join("asks").join(format!("{id}.reply"))).unwrap(), "the answer");
        assert!(asker.tell("told meanwhile").status.success());
        assert_eq!(asker.phase("told meanwhile"), Some(Phase::Queued));
    }
}

/// tmux not saying which pane is whose is no sign that none is open: nothing else is started, and nothing is given up.
#[test]
fn a_pane_that_cannot_be_looked_for_is_not_taken_for_none() {
    if elsewhere_with("a_pane_that_cannot_be_looked_for_is_not_taken_for_none", 30, true) { return }
    let world = World::new("claude-deaf");
    world.plan("load", "now");
    world.click().unwrap();
    let pane = world.record().pane_id.unwrap();
    agent::save(&Agent { pane_id: None, window_id: None, ..world.record() }).unwrap();
    let deaf = world.home.join("tmux-deaf");
    write_new(&deaf, "");
    let told = world.tell("too early");
    assert!(!told.status.success() && said(&told).contains(shifu::lang::tr("尚未确认接回原对话", "Resume is unconfirmed")), "{}", said(&told));
    assert!(world.pending() && world.runs() == 1 && world.messages("too early").is_empty());
    fs::remove_file(deaf).unwrap();
    assert!(world.tell("in time").status.success());
    assert_eq!((world.record().pane_id, world.runs()), (Some(pane), 1));
}

/// A sender that read the record a moment before the proof came still has its message taken; one of a conversation that has
/// ended since has not.
#[test]
fn a_start_that_was_proven_meanwhile_takes_a_message() {
    // One second for the click: beside the other tests, the first start of a program just built can take a third of one.
    if elsewhere_with("a_start_that_was_proven_meanwhile_takes_a_message", 10, false) { return }
    let world = World::new("claude-meanwhile");
    world.plan("box", "now");
    world.click().unwrap();
    let read_before = Agent { status: Status::Starting, ..world.record() };
    assert!(!world.pending() && world.record().status != Status::Starting);
    let send = |id: &str, text: &str| inbox::enqueue_sent(&world.home, &read_before, id, text, None, SentAs::Tell, None, None);
    send("meanwhile", "in the meantime").unwrap();
    wait_for("the message did not go in", || { world.tick(); world.phase("in the meantime") == Some(Phase::Received) });
    world.sleep();
    assert!(send("ended", "too late").is_err());
}

/// Two senders at one slow start wait for it together, not one after the other.
#[test]
fn two_senders_wait_for_a_slow_start_at_the_same_time() {
    if elsewhere_with("two_senders_wait_for_a_slow_start_at_the_same_time", 10, false) { return }
    let world = World::new("claude-two");
    world.plan("load", "never");
    let begun = Instant::now();
    std::thread::scope(|scope| {
        let quiet = world.keys.lock().unwrap();
        let senders: Vec<_> = ["one", "two"].map(|n| world.shifu(&["tell", &world.name, "--queue", n]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()).into();
        drop(quiet);
        for mut sender in senders { scope.spawn(move || assert!(sender.wait().unwrap().success())); }
    });
    // Three seconds each here.
    let took = begun.elapsed();
    assert!((Duration::from_secs(3)..Duration::from_millis(4800)).contains(&took), "they waited {took:?}");
    assert_eq!((world.runs(), world.phase("one"), world.phase("two")), (1, Some(Phase::Queued), Some(Phase::Queued)));
}

/// Two senders at one start: the second finds the conversation already back. macOS shows nobody the environment of a shell
/// that stays as the agent's parent, so only the receipt of the wake can tell it that this is the member's pane.
#[test]
fn a_second_sender_finds_a_conversation_behind_a_shell() {
    if elsewhere_with("a_second_sender_finds_a_conversation_behind_a_shell", 10, false) { return }
    for name in ["codex-second", "claude-second"] {
        let world = World::new(name);
        world.starts_by("shell");
        world.plan("load", "now");
        std::thread::scope(|scope| {
            let senders = ["one", "two"].map(|n| { let world = &world; scope.spawn(move || world.tell(n)) });
            wait_for("the stand-in never ran", || world.live().is_some());
            // Both have read that it sleeps, and one waits for the other's start.
            std::thread::sleep(Duration::from_millis(600));
            world.act("box");
            for told in senders { let told = told.join().unwrap(); assert!(told.status.success(), "{name}: {}", said(&told)); }
        });
        for text in ["one", "two"] { wait_for("a message did not go in", || { world.tick(); world.phase(text) == Some(Phase::Received) }) }
        assert_eq!((world.got().len(), world.runs()), (2, 1));
    }
}

/// Whoever wakes it can be killed right after its pane was opened and before that is written down. The program in it is the
/// one that is waited for, by the queue and by the next to write to it: no second one is started.
#[test]
fn a_start_whose_caller_was_killed_goes_on_in_the_pane_it_opened() {
    if elsewhere("a_start_whose_caller_was_killed_goes_on_in_the_pane_it_opened") { return }
    for name in ["codex-killed", "claude-killed"] {
        for (next, status) in [("the queue", Status::Starting), ("a message", Status::Starting), ("a message", Status::Idle)] {
            // `Idle`: the record still names the pane it had before, and a hook came before the new one was written down.
            let world = World::new(&format!("{name}-{}-{}", next.replace(' ', "-"), if status == Status::Idle { "idle" } else { "starting" }));
            world.plan("load", "now");
            world.click().unwrap();
            let pane = world.record().pane_id.unwrap();
            let named = (status == Status::Idle).then(|| "%99999".to_owned());
            agent::save(&Agent { status, pane_id: named, window_id: None, ..world.record() }).unwrap();
            if next == "the queue" { world.tick() } else { assert!(world.tell("to the same one").status.success()) }
            assert_eq!(world.record().pane_id, Some(pane), "{next} did not find the pane");
            world.act("box");
            wait_for("the conversation did not come back", || { world.tick(); !world.pending() });
            assert_eq!((world.runs(), world.events(Event::Woke)), (1, 1));
            // A message sent to it may have gone in by now, and been answered: only without one is it known to rest.
            if next == "the queue" { assert_eq!(world.shown().status, Status::Idle); }
        }
    }
}

/// A small generator, so that a walk is the same for the same seed on every machine.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % sides
    }

    fn of<'a>(&mut self, choices: &[&'a str]) -> &'a str {
        choices[self.roll(choices.len() as u64) as usize]
    }
}

/// A message somebody sent, and what its sender was told.
struct Sent {
    text: String,
    /// Taken (`Some(true)`), refused, or its sender was killed before it said.
    taken: Option<bool>,
    /// Its time was over when it was sent, or it was cancelled: it must never go in.
    stopped: bool,
}

/// What no test here asks for, because nothing outside Codex can tell: after `/new` it sends no hook before the first prompt
/// there, and keeps the old conversation's writer lock. A message still waiting for the old one can then become that first
/// prompt. The walk counts how often it does. Everything after it is held to the rule again.
const KNOWN_LIMIT: &str = "(known limit: a waiting message was the first prompt after a silent /new)";

/// How many of `sent` met `KNOWN_LIMIT`.
fn strayed(world: &World, sent: &[Sent]) -> usize {
    let prompts = world.prompts();
    sent.iter().filter(|message| world.messages(&message.text).first().is_some_and(|now| prompts.iter().any(|(session, prompt, unsaid)| {
        *unsaid && Some(session) != now.session_id.as_ref() && (*prompt == now.text || prompt.contains(&message.text))
    }))).count()
}

/// What the rule says about how things stand, given what the program itself says. `Ok` with a word for the state once
/// they stand as they should; `Err` with what is still wrong.
fn settled(world: &World, sent: &[Sent], story: &str) -> Result<String, String> {
    let truth = world.truth();
    let record = world.record();
    let shown = world.shown();
    let pending = world.pending();
    let is = |key: &str| truth.as_ref().is_some_and(|t| t[key] == true);
    let word = |key: &str| truth.as_ref().and_then(|t| t[key].as_str()).unwrap_or_default().to_owned();
    let (phase, draft, went_on) = (word("phase"), !word("draft").is_empty(), word("session") != word("started"));
    let mut open = false;
    if world.runs() > 0 && truth.is_none() { return Err("the stand-in is starting".into()) }
    if !is("alive") {
        if shown.status != Status::Exited { return Err(format!("its program ended and it shows as {:?}", shown.status)) }
        // One whose caller was killed before it started anything: the record still says asleep, as before, and the next
        // wake replaces the attempt (`an_attempt_that_never_started_anything_is_in_nobodys_way`).
        if pending && !record.asleep { return Err("its program ended and the wake is still open".into()) }
        // One that had come back and then ended by itself has ended; any other is asleep as before.
        if !shown.asleep && !is("told") && !is("told_new") && !is("ready") { return Err("a start that failed did not leave it asleep".into()) }
    } else {
        let by_lock = record.kind == Kind::Codex;
        // What its hooks have said, or, for Codex, its locks: it keeps that of the conversation it was started for wherever
        // the person goes in it. Where they cannot be read, its empty box counts once the whole wait is over. Whether a look
        // must find the wake over by then, and whether one can have.
        let said = is("told") || word("named") != word("started");
        let must = said || by_lock && phase == "box" && !draft;
        if !said && !(by_lock && is("ready")) && !pending { return Err("nothing proved the wake, and it is over".into()) }
        if must && pending { return Err("it is back and the wake is still open".into()) }
        if must && record.session_id != Some(word("named")) { return Err("the record is in another conversation than the program has said".into()) }
        if record.pane_id.is_none() { return Err("the record does not name the pane its program runs in".into()) }
        if pending != (shown.status == Status::Starting) { return Err(format!("the wake is {} and it shows as {:?}", if pending { "open" } else { "over" }, shown.status)) }
        if phase == "approval" && shown.status != Status::NeedsApproval { return Err("an approval does not show".into()) }
        if is("busy") { return Err("it is still in a turn".into()) }
        // Whether a held message is still held or goes in while the program has not said where it is: see `KNOWN_LIMIT`.
        open = must && phase == "box" && !draft && (!went_on || is("told_new"));
    }
    let got = world.prompts();
    let mut held = 0;
    for message in sent {
        let text = &message.text;
        let records = world.messages(text);
        let inside: Vec<_> = got.iter().filter(|(_, prompt, _)| prompt.contains(text.as_str()) || records.iter().any(|r| r.text == *prompt)).collect();
        if records.len() > 1 || inside.len() > 1 { panic!("{text} went in twice: {records:?} {inside:?}\n{story}") }
        match message.taken {
            Some(true) if records.is_empty() => panic!("{text} was taken and is nowhere\n{story}"),
            Some(false) if !records.is_empty() => panic!("{text} was refused and is queued: {records:?}\n{story}"),
            _ => {}
        }
        let Some(now) = records.first() else { assert!(inside.is_empty(), "{text} went in without a record"); continue };
        if message.stopped && !inside.is_empty() { panic!("{text} was stopped and went in\n{story}") }
        if let Some((_, _, unsaid)) = inside.first().filter(|(session, ..)| Some(session) != now.session_id.as_ref()) {
            // Only as the very first prompt there, and only once: it never counts as received, nor is it sent again.
            if *unsaid && record.kind == Kind::Codex && now.phase == Phase::Written { continue }
            panic!("{text} went into another conversation: {now:?} {inside:?}\n{story}");
        }
        match &now.phase {
            Phase::Received if inside.len() == 1 => {}
            Phase::Cancelled if inside.is_empty() => {
                if !message.stopped && now.session_id == record.session_id && !now.reason.as_deref().is_some_and(|why| why.contains("identity")) {
                    panic!("{text} was cancelled for no reason: {now:?}\n{story}");
                }
            }
            Phase::Queued if inside.is_empty() => {
                if open { return Err(format!("{text} is still held though its conversation is open: {now:?}")) }
                held += 1;
            }
            Phase::Unknown => {
                let screen = record.pane_id.as_ref().map(|pane| world.tmux.run(["capture-pane", "-p", "-t", pane]));
                panic!("the delivery of {text} was interrupted: {now:?}\n{story}\ntruth {truth:?}\nrecord {record:?}\nscreen {screen:?}")
            }
            other => return Err(format!("{text} is {other:?}, and is in the conversation {} times", inside.len())),
        }
    }
    assert!((1..=world.runs()).all(|n| world.truth_of(n).is_none_or(|t| t["astray"] == false)), "a message was pasted where no input box was\n{story}");
    let phase = if is("alive") { phase.as_str() } else if shown.asleep { "asleep" } else { "ended" };
    Ok(format!("{phase}{}{}{}{}", if draft && is("alive") { " +words" } else { "" }, if went_on && is("alive") { " +went on" } else { "" },
        if pending { " +unproven" } else { "" }, if held > 0 { " +held" } else { "" }))
}

/// Waits until things stand as the rule says, and stay so.
fn settle(world: &World, sent: &[Sent], story: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut last = String::new();
    loop {
        match settled(world, sent, story) {
            Ok(state) if state == last => return state,
            Ok(state) => last = state,
            Err(why) => {
                last.clear();
                assert!(Instant::now() < deadline, "{why}\n{story}\ntruth {:?}\nrecord {:?}", world.truth(), world.record());
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// `steps` random steps from `seed`: people and agents wake the conversation, write to it, are killed at it, type and
/// go elsewhere, while its program starts, stalls, asks and ends as it likes, and the app's queue looks at it all the
/// time. After every step the rule must hold; in the end everything taken has arrived.
fn walk(name: &str, seed: u64, steps: usize, seen: &mut BTreeMap<String, usize>) {
    let world = &World::new(name);
    let mut dice = Dice(seed);
    let mut sent: Vec<Sent> = Vec::new();
    let mut story = format!("{name}, seed {seed}:");
    let mut sessions = 0;
    let mut astray = 0;
    let over = AtomicBool::new(false);
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> {
        fn drop(&mut self) { self.0.store(true, Ordering::Relaxed) }
    }
    std::thread::scope(|scope| {
        let _stop = Stop(&over);
        scope.spawn(|| while !over.load(Ordering::Relaxed) {
            world.tick();
            std::thread::sleep(Duration::from_millis(30));
        });
        for step in 0..steps {
            let mut count = |what: String| *seen.entry(what).or_default() += 1;
            if world.shown().status == Status::Exited {
                // One that ended by itself is put to sleep, or no message would wake it.
                if !world.record().asleep { world.sleep() }
                let mode = dice.of(&["box", "box", "box", "load", "load", "menu", "exit"]);
                let hook = dice.of(&["now", "early", "never", "never"]);
                let how = dice.of(&["itself", "itself", "launcher", "shell", "both"]);
                // Codex only: it takes no lock that could prove it.
                let bare = name.starts_with("codex") && dice.roll(4) == 0;
                world.plan_with(mode, hook, if bare { json!({"lock": ""}) } else { json!({}) });
                world.starts_by(how);
                if bare { count("(starts without a lock)".into()) }
                if how != "itself" { count(format!("(starts below its launcher: {how})")) }
                story.push_str(&format!("\n{step}: asleep, would start by {how} as {mode} with its hook {hook}{}", if bare { " and no lock" } else { "" }));
            }
            let (runs, asleep, live) = (world.runs(), world.shown().asleep, world.live());
            let phase = live.as_ref().map_or(String::new(), |t| t["phase"].as_str().unwrap().into());
            let unproven = world.pending();
            let session = world.record().session_id;
            // Who comes to it in this step.
            let mut clicks = 0;
            let mut commands = Vec::new();
            let visitors = dice.roll(4);
            if asleep && visitors > 1 { count("(several, asleep)".into()) }
            for _ in 0..visitors {
                let who = dice.of(&["click", "tell", "tell", "ask", "resume", "expired"]);
                if matches!(who, "click" | "resume") && !asleep && !unproven { continue }
                let kill = matches!(who, "tell" | "ask" | "resume") && dice.roll(4) == 0;
                story.push_str(&format!("\n{step}: {who}{}", if kill { ", killed" } else { "" }));
                count(format!("({who}{}{})", if kill { ", killed" } else { "" }, if asleep { ", asleep" } else if unproven { ", unproven" } else { "" }));
                if who == "click" {
                    clicks += 1;
                    continue;
                }
                let text = format!("message {}.", sent.len() + 1);
                let mut command = match who {
                    "resume" => world.shifu(&["resume", name]),
                    "ask" => world.shifu(&["ask", name, "--wait", "1", &text]),
                    "expired" => world.shifu(&["tell", name, "--queue", "--expires-at", "1", &text]),
                    _ => world.shifu(&["tell", name, "--queue", &text]),
                };
                if dice.roll(2) == 0 { for name in ["LANG", "LC_ALL", "LC_CTYPE"] { command.env_remove(name); } }
                let at = (who != "resume").then(|| {
                    sent.push(Sent { text, taken: None, stopped: who == "expired" });
                    sent.len() - 1
                });
                commands.push((command, at, kill.then(|| Duration::from_millis(dice.roll(500)))));
            }
            // Started while no other thread here is starting a program: on macOS a new process can get a copy of a pipe
            // another thread has just made, and one that waits for that thread then keeps it waiting for ever.
            let quiet = world.keys.lock().unwrap();
            let mut callers: Vec<_> = commands.into_iter()
                .map(|(mut command, at, kill)| (command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(), at, kill)).collect();
            drop(quiet);
            let clicks: Vec<_> = (0..clicks).map(|_| scope.spawn(|| world.click())).collect();
            // What the program or the person at it does meanwhile.
            let mut choices = vec!["nothing", "nothing"];
            match phase.as_str() {
                "load" | "menu" => choices.extend(["box", "box", "box", "hook", "words", "exit"]),
                "box" if unproven && live.as_ref().is_some_and(|t| t["draft"] != "") => choices.extend(["submit", "clear", "hook", "new", "new", "new", "new"]),
                "box" if live.as_ref().is_some_and(|t| t["draft"] != "") => choices.extend(["submit", "submit", "clear", "clear", "hook", "new", "exit"]),
                "box" if unproven => choices.extend(["words", "hook", "new", "new", "exit", "approval"]),
                "box" => choices.extend(["words", "new", "approval", "exit"]),
                "approval" => choices.extend(["approve", "approve", "approve"]),
                _ => choices.extend(["box", "words", "hook", "exit", "new"]),
            }
            let mut what = dice.of(&choices);
            // Shifu puts it to sleep only with an empty box and nobody writing to it.
            if phase == "box" && !unproven && callers.is_empty() && clicks.is_empty() && live.is_some_and(|t| t["draft"] == "") { what = dice.of(&["sleep", "sleep", what]) }
            let wait = dice.roll(500);
            story.push_str(&format!("\n{step}: after {wait} ms {what}"));
            std::thread::scope(|inner| {
                inner.spawn(|| {
                    std::thread::sleep(Duration::from_millis(wait));
                    match what {
                        "nothing" => {}
                        "words" => world.person("words"),
                        "submit" | "clear" => world.person(what),
                        "new" => {
                            sessions += 1;
                            world.act(&format!("new 0a1b2c3d-0000-4000-8000-{sessions:012x}"));
                        }
                        "sleep" => world.sleep(),
                        _ => world.act(what),
                    }
                });
                for (child, _, kill) in &mut callers {
                    if let Some(after) = kill {
                        std::thread::sleep(*after);
                        let _ = child.kill();
                    }
                }
            });
            let mut answers = Vec::new();
            for (child, at, kill) in callers {
                let output = child.wait_with_output().unwrap();
                let finished = kill.is_none() || output.status.code().is_some();
                if let Some(at) = at && finished { sent[at].taken = Some(output.status.success()) }
                if finished { answers.push((at.is_some(), output.status.success(), said(&output))) }
            }
            answers.extend(clicks.into_iter().map(|click| match click.join().unwrap() { Ok(()) => (false, true, String::new()), Err(e) => (false, false, e) }));
            let state = settle(world, &sent, &story);
            story.push_str(&format!(" => {state}"));
            let now = strayed(world, &sent);
            if now > astray {
                story.push_str(&format!(" {KNOWN_LIMIT}"));
                count(KNOWN_LIMIT.into());
                astray = now;
            }
            // A start is refused, or reported, only when it failed; a message also when the record followed the person
            // elsewhere under it, or an approval is up.
            let moved = world.record().session_id != session;
            let failed = (runs.max(1)..=world.runs()).any(|n| world.truth_of(n).is_none_or(|t| t["alive"] == false));
            for (message, ok, answer) in answers {
                let still = answer.contains("still running");
                let excused = failed || still && !message || message && (moved || phase == "approval" || what == "approval");
                assert!(ok || excused, "refused for no reason: {answer}\n{story}");
            }
            count(state);
        }
        // The program comes up at last, whatever it was at: everything taken for the conversation it is in goes in.
        if world.shown().status == Status::Exited {
            if !world.record().asleep { world.sleep() }
            world.plan("box", "now");
            world.click().unwrap_or_else(|e| panic!("{e}\n{story}"));
        }
        for what in ["box", "approve", "hook"] { world.act(what) }
        world.person("clear");
        if world.live().is_some_and(|t| t["session"] != t["started"] && t["told_new"] == false) {
            world.person("here");
            world.person("submit");
        }
        let state = settle(world, &sent, &story);
        assert_eq!(state.replace(" +went on", ""), "box", "something is still held\n{story}");
    });
    assert!(world.events(Event::Woke) <= world.runs(), "more wakes than starts\n{story}");
    println!("{story}\n{} messages, {} starts", sent.len(), world.runs());
}

fn walks(test: &str, name: &str, own: u64) {
    if elsewhere(test) { return }
    let mut seen = BTreeMap::new();
    let given = std::env::var(SEEDS).ok();
    let (first, last) = given.as_deref().and_then(|s| s.split_once('-')).map_or((own, own), |(a, b)| (a.parse().unwrap(), b.parse().unwrap()));
    for seed in first..=last { walk(&format!("{name}-{seed}"), seed, 40, &mut seen) }
    println!("states and visitors reached: {seen:#?}");
    // Seeds given by hand are there to look for a broken rule; one walk of theirs may miss a state.
    if given.is_some() { return }
    // How long each thing takes decides some of the way, so only what this seed comes to every time is asked for.
    for what in ["asleep", "unproven", "held", "words", "went on", "killed", "several", "below its launcher"] {
        assert!(seen.keys().any(|state| state.contains(what)), "the walk never came to {what:?}: {seen:#?}");
    }
}

#[test]
fn a_random_walk_keeps_the_rule_for_codex() {
    walks("a_random_walk_keeps_the_rule_for_codex", "codex-walk", 1);
}

#[test]
fn a_random_walk_keeps_the_rule_for_claude() {
    walks("a_random_walk_keeps_the_rule_for_claude", "claude-walk", 2);
}
